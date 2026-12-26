//! The speech engine: whisper.cpp's own server, kept loaded so a dictation never waits for the model.
//! It listens on 127.0.0.1 only, on a free port, and Windows ends it with Snail, even after a crash.

use std::fs::File;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A cold 574 MB model on a busy machine has taken over a minute.
const LOAD: Duration = Duration::from_secs(180);
/// Ten minutes of speech take longer than a sentence.
const TRANSCRIBE: Duration = Duration::from_secs(180);

#[derive(Clone, Debug)]
pub struct Config {
    pub server: PathBuf,
    pub model: PathBuf,
    /// Voice detection. Not optional: without it whisper writes words out of silence.
    pub vad: PathBuf,
    pub threads: usize,
    pub log: PathBuf,
}

pub struct Engine {
    config: Config,
    child: Child,
    port: u16,
    #[cfg(windows)]
    _job: job::Job,
}

impl Engine {
    /// Starts the server and waits until the model is loaded.
    pub fn start(config: Config) -> Result<Engine, String> {
        for (what, path) in [("speech engine", &config.server), ("speech model", &config.model), ("voice detection model", &config.vad)] {
            if !path.is_file() {
                return Err(format!("{what} not found: {}", path.display()));
            }
        }
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
        let log = File::create(&config.log).map_err(|e| format!("{}: {e}", config.log.display()))?;
        let mut command = Command::new(&config.server);
        command
            .args(["--host", "127.0.0.1", "--no-timestamps", "--vad"])
            .args(["--port", &port.to_string(), "--threads", &config.threads.to_string()])
            .arg("--model").arg(&config.model)
            .arg("--vad-model").arg(&config.vad)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            // Voice detection runs on the CPU: other work at 100% must not starve it.
            const HIGH_PRIORITY_CLASS: u32 = 0x80;
            command.creation_flags(CREATE_NO_WINDOW | HIGH_PRIORITY_CLASS);
        }
        let mut child = command.spawn().map_err(|e| format!("speech engine: {e}"))?;
        #[cfg(windows)]
        let job = job::Job::holding(&child).inspect_err(|_| { let _ = child.kill(); })?;
        let mut engine = Engine { config, child, port, #[cfg(windows)] _job: job };
        engine.wait_loaded()?;
        Ok(engine)
    }

    fn wait_loaded(&mut self) -> Result<(), String> {
        let start = Instant::now();
        let url = format!("http://127.0.0.1:{}/health", self.port);
        while start.elapsed() < LOAD {
            if self.exited() {
                return Err(format!("the speech engine stopped while loading, see {}", self.config.log.display()));
            }
            if agent(Duration::from_secs(2)).get(&url).call().is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("the speech engine did not load in time".into())
    }

    fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// A WAV file in, its words out. An engine that died since the last dictation is started again first.
    pub fn transcribe(&mut self, wav: &[u8], language: &str, prompt: &str) -> Result<String, String> {
        if self.exited() {
            *self = Engine::start(self.config.clone())?;
        }
        let (kind, body) = form(wav, &[("response_format", "json"), ("temperature", "0"), ("language", language), ("prompt", prompt)]);
        let mut answer = agent(TRANSCRIBE)
            .post(format!("http://127.0.0.1:{}/inference", self.port))
            .header("content-type", kind)
            .send(&body[..])
            .map_err(|e| format!("speech engine: {e}"))?;
        let answer = answer.body_mut().read_to_string().map_err(|e| format!("speech engine: {e}"))?;
        let answer: serde_json::Value = serde_json::from_str(&answer).map_err(|_| "the speech engine gave no text")?;
        match answer["text"].as_str() {
            Some(text) => Ok(text.trim().to_string()),
            None => Err(format!("speech engine: {}", answer["error"].as_str().unwrap_or("no text in its answer"))),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    // No proxy: this only ever talks to this computer.
    ureq::Agent::config_builder().timeout_global(Some(timeout)).proxy(None).build().into()
}

fn form(wav: &[u8], fields: &[(&str, &str)]) -> (String, Vec<u8>) {
    // Longer than any field, and followed by nothing a dictation or a word list would hold.
    const EDGE: &str = "snail-7d1f0c52a9e84b3f9a6e2c0b85d3417e";
    let mut body = Vec::with_capacity(wav.len() + 1024);
    for (name, value) in fields.iter().filter(|(_, value)| !value.is_empty()) {
        body.extend(format!("--{EDGE}\r\ncontent-disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    body.extend(format!("--{EDGE}\r\ncontent-disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\ncontent-type: audio/wav\r\n\r\n").bytes());
    body.extend(wav);
    body.extend(format!("\r\n--{EDGE}--\r\n").bytes());
    (format!("multipart/form-data; boundary={EDGE}"), body)
}

/// A job object: when Snail's handle closes, however Snail ends, Windows ends the engine too.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::*;

    pub struct Job(HANDLE);
    // A job handle may be used and closed from any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn holding(child: &std::process::Child) -> Result<Job, String> {
            let attach = || unsafe {
                let job = Job(CreateJobObjectW(None, None)?);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
                AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
                windows::core::Result::Ok(job)
            };
            attach().map_err(|e| format!("speech engine: {e}"))
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a real engine: SNAIL_HOME with its settings, and SNAIL_WAV, a recording of someone speaking.
    /// `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn writes_down_speech_and_comes_back_after_a_crash() {
        let home = crate::store::home().unwrap();
        let s = crate::store::settings(&home).unwrap();
        let wav = std::fs::read(std::env::var("SNAIL_WAV").unwrap()).unwrap();
        let config = Config { server: home.join(s.server), model: home.join(s.model), vad: home.join(s.vad), threads: s.threads, log: home.join("test.log") };
        let mut engine = Engine::start(config).unwrap();
        let first = engine.transcribe(&wav, "auto", "").unwrap();
        assert!(first.split_whitespace().count() > 3, "{first}");
        engine.child.kill().unwrap();
        engine.child.wait().unwrap();
        assert_eq!(engine.transcribe(&wav, "auto", "").unwrap(), first);
        let silence = crate::mic::wav(&vec![0; 32_000]);
        assert_eq!(engine.transcribe(&silence, "auto", "").unwrap(), "");
    }
}
