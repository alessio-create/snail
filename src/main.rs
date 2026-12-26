use snail::dictation::{Dictation, Do, Event};
use snail::engine::{Config, Engine};
use snail::mic::{self, Heard, Mic, RATE};
use snail::paste::{Pasted, paste};
use snail::store::{self, Settings};
use snail::text::{Words, cleanup};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HELP: &str = "snail                     dictate: press the shortcut, speak, press it again
snail transcribe <wav>    write down a 16 kHz WAV file
snail microphones         list the microphones
snail check               open the microphone for a second and say how it sounds (nothing is kept)";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => dictate(),
        ["transcribe", file] => transcribe(Path::new(file)),
        ["microphones"] => mic::devices().map(|names| names.iter().for_each(|n| println!("{n}"))),
        ["check"] => check(),
        _ => Err(HELP.into()),
    };
    if let Err(message) = done {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

fn start_engine(home: &Path, settings: &Settings) -> Result<Engine, String> {
    Engine::start(Config {
        server: home.join(&settings.server),
        model: home.join(&settings.model),
        vad: home.join(&settings.vad),
        threads: settings.threads,
        log: home.join("engine.log"),
    })
}

fn transcribe(file: &Path) -> Result<(), String> {
    let home = store::home()?;
    let settings = store::settings(&home)?;
    let sound = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let start = Instant::now();
    let mut engine = start_engine(&home, &settings)?;
    let loaded = start.elapsed();
    let words = Words::parse(&settings.words);
    let raw = engine.transcribe(&sound, settings.language.code(), &words.prompt())?;
    println!("{}", words.apply(&cleanup(&raw, settings.language, settings.cleanup)));
    eprintln!("model loaded in {} ms, written down in {} ms", loaded.as_millis(), (start.elapsed() - loaded).as_millis());
    Ok(())
}

fn check() -> Result<(), String> {
    let settings = store::settings(&store::home()?)?;
    let start = Instant::now();
    let mut mic = Mic::new(&settings.microphone);
    mic.prepare()?;
    let ready = start.elapsed();
    mic.start()?;
    while mic.is_empty() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let first = start.elapsed() - ready;
    std::thread::sleep(Duration::from_secs(1));
    let samples = mic.stop()?;
    println!("ready in {} ms, first sound {} ms later, {} ms heard, loudness {:.2}, {:?}", ready.as_millis(), first.as_millis(), millis(&samples), mic::loudness(&samples), mic::heard(&samples));
    Ok(())
}

fn millis(samples: &[i16]) -> u64 {
    samples.len() as u64 * 1000 / RATE as u64
}

fn dictate() -> Result<(), String> {
    let home = store::home()?;
    let settings = store::settings(&home)?;
    println!("loading the speech model...");
    let engine = Arc::new(Mutex::new(start_engine(&home, &settings)?));
    let (tell, events) = mpsc::channel();
    let press = tell.clone();
    snail::hotkey::watch(settings.hotkey.parse()?, move |p| { let _ = press.send(Event::Key(p)); })?;
    println!("ready: press {} and speak", settings.hotkey);

    let start = Instant::now();
    let mut dictation = Dictation::new(settings.mode);
    let mic = Arc::new(Mutex::new(Mic::new(&settings.microphone)));
    // Not fatal: it is tried again at every dictation.
    if let Err(message) = lock(&mic).prepare() {
        eprintln!("{message}");
    }
    loop {
        let event = match events.recv_timeout(Duration::from_secs(1)) {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) => Event::Tick,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // After sleep a prepared microphone can start and send nothing: a fresh one works.
        if event == Event::Tick && dictation.listening() && lock(&mic).is_empty() {
            let mut mic = lock(&mic);
            let _ = mic.prepare().and_then(|()| mic.start());
        }
        match dictation.step(event, start.elapsed()) {
            Some(Do::Listen) => match lock(&mic).start() {
                Ok(()) => println!("listening"),
                Err(message) => {
                    eprintln!("{message}");
                    let _ = tell.send(Event::Done);
                }
            },
            Some(Do::Discard) => drop(lock(&mic).stop()),
            Some(Do::SayBusy) => println!("still working"),
            Some(Do::WriteDown) => {
                let (home, settings, engine, tell, mic) = (home.clone(), settings.clone(), engine.clone(), tell.clone(), mic.clone());
                std::thread::spawn(move || {
                    match write_down(&mic, &home, &settings, &engine) {
                        Ok(message) => println!("{message}"),
                        Err(message) => eprintln!("{message}"),
                    }
                    let _ = tell.send(Event::Done);
                });
            }
            None => {}
        }
    }
}

/// One dictation at a time uses these: a panic in the last one must not end the next.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

fn write_down(mic: &Mutex<Mic>, home: &Path, settings: &Settings, engine: &Mutex<Engine>) -> Result<String, String> {
    // The last word is still being said when the key goes down.
    std::thread::sleep(Duration::from_millis(300));
    let samples = lock(mic).stop()?;
    match mic::heard(&samples) {
        Heard::Speech => {}
        Heard::Nothing => return Ok("nothing heard".into()),
        Heard::DeadMicrophone => return Err("the microphone is silent: unmute it, or restart the Windows Audio service".into()),
    }
    let start = Instant::now();
    let words = Words::parse(&settings.words);
    let raw = lock(engine).transcribe(&mic::wav(&samples), settings.language.code(), &words.prompt())?;
    let text = words.apply(&cleanup(&raw, settings.language, settings.cleanup));
    if text.is_empty() {
        return Ok("nothing heard".into());
    }
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let said = store::Dictation { at, text, raw, ms: millis(&samples), processing_ms: start.elapsed().as_millis() as u64 };
    // Kept before it is typed: whatever happens next, the words are not lost. A full disk must not stop the typing.
    let kept = store::remember(home, &said);
    let pasted = paste(&said.text)?;
    kept?;
    Ok(match pasted {
        Pasted::Typed => format!("typed, {} ms after you stopped", said.processing_ms),
        Pasted::OnClipboard => "on the clipboard: press Ctrl+V".into(),
    })
}
