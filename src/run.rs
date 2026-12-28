//! A dictation from the key to the words on the page, told step by step to whoever shows it: the command line prints
//! the steps, the app draws them.

use crate::dictation::{Dictation, Do, Event};
use crate::engine::{Config, Engine};
use crate::hotkey::{self, Hotkey, Press};
use crate::mic::{self, Heard, Mic};
use crate::paste::{Pasted, paste};
use crate::store::{self, Settings};
use crate::text::{Words, cleanup};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often the voice is drawn while it is heard.
const LEVEL: Duration = Duration::from_millis(60);
const BARS: usize = 9;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Signal {
    /// The shortcut is watched and nothing is going on.
    Ready,
    Listening,
    /// How loud the last steps of speech were, oldest first, 0 to 1.
    Level { bars: Vec<f32> },
    Writing { spoken_ms: u64 },
    /// `on_clipboard`: Windows refused the keys, the words wait on the clipboard.
    Pasted { dictation: store::Dictation, on_clipboard: bool },
    /// Nothing was heard.
    Nothing,
    Problem { message: String },
    /// The shortcut was pressed while the last dictation is still being written.
    Busy,
}

/// What the owner can ask for besides pressing the shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Throw away the dictation going on.
    Cancel,
    /// settings.json has changed.
    Reload,
}

enum Tell {
    Key(Press),
    Done,
    Ask(Ask),
}

type Watch = Option<Sender<Option<Hotkey>>>;

pub fn start_engine(home: &Path, settings: &Settings) -> Result<Engine, String> {
    Engine::start(Config {
        server: home.join(&settings.server),
        model: home.join(&settings.model),
        vad: home.join(&settings.vad),
        threads: settings.threads,
        log: home.join("engine.log"),
    })
}

/// Loads the speech model, then dictates at every press of the shortcut, until the program ends. It comes back only
/// when it cannot start.
pub fn dictate(home: &Path, asks: Receiver<Ask>, signal: impl Fn(Signal) + Send + Sync + 'static) -> Result<(), String> {
    let signal = Arc::new(signal);
    let mut settings = store::settings(home)?;
    let _alone = store::alone(home)?;
    let engine = Arc::new(Mutex::new(start_engine(home, &settings)?));
    let (tell, told) = mpsc::channel();
    let forward = tell.clone();
    std::thread::spawn(move || asks.iter().for_each(|ask| drop(forward.send(Tell::Ask(ask)))));
    let mut watch = None;
    let first = watch_for(&mut watch, &settings.hotkey, &tell);
    let mut watched = matches!(first, Signal::Ready);
    signal(first);

    let start = Instant::now();
    let mut dictation = Dictation::new(settings.mode);
    let mic = Arc::new(Mutex::new(Mic::new(&settings.microphone)));
    // Not fatal: it is tried again at every dictation.
    if let Err(message) = lock(&mic).prepare() {
        signal(Signal::Problem { message });
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let (mut reload, mut since) = (false, start.elapsed());
    loop {
        let event = match told.recv_timeout(if dictation.listening() { LEVEL } else { Duration::from_secs(1) }) {
            Ok(Tell::Key(press)) => Event::Key(press),
            Ok(Tell::Done) => Event::Done,
            Ok(Tell::Ask(Ask::Cancel)) => {
                cancelled.store(true, Relaxed);
                Event::Cancel
            }
            Ok(Tell::Ask(Ask::Reload)) => {
                reload = true;
                Event::Tick
            }
            Err(RecvTimeoutError::Timeout) => Event::Tick,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let now = start.elapsed();
        if event == Event::Tick && dictation.listening() {
            let mut mic = lock(&mic);
            // After sleep a prepared microphone can start and send nothing: a fresh one works.
            if mic.is_empty() && now - since >= Duration::from_secs(1) {
                let _ = mic.prepare().and_then(|()| mic.start());
                since = now;
            }
            signal(Signal::Level { bars: mic.levels(BARS) });
        }
        match dictation.step(event, now) {
            Some(Do::Listen) => {
                cancelled.store(false, Relaxed);
                since = now;
                match lock(&mic).start() {
                    Ok(()) => signal(Signal::Listening),
                    Err(message) => {
                        signal(Signal::Problem { message });
                        let _ = tell.send(Tell::Done);
                    }
                }
            }
            Some(Do::Discard) => {
                drop(lock(&mic).stop());
                signal(Signal::Ready);
            }
            Some(Do::SayBusy) => signal(Signal::Busy),
            Some(Do::WriteDown) => {
                let (home, settings, engine, tell, mic) = (home.to_path_buf(), settings.clone(), engine.clone(), tell.clone(), mic.clone());
                let (cancelled, signal) = (cancelled.clone(), signal.clone());
                std::thread::spawn(move || {
                    let end = write_down(&mic, &home, &settings, &engine, &cancelled, &*signal);
                    signal(end.unwrap_or_else(|message| Signal::Problem { message }));
                    let _ = tell.send(Tell::Done);
                });
            }
            None => {}
        }
        // Not while a dictation uses the microphone and the settings it started with.
        if reload && dictation.idle() {
            reload = false;
            signal(match store::settings(home) {
                Ok(new) => {
                    if new.microphone != settings.microphone {
                        let mut mic = lock(&mic);
                        *mic = Mic::new(&new.microphone);
                        let _ = mic.prepare();
                    }
                    // Watching Ctrl+Win asks Windows what else runs, which takes seconds on this loop: only for a new
                    // shortcut, or one that was refused. Another setting must not make the next press wait.
                    let again = new.hotkey != settings.hotkey || !watched;
                    dictation = Dictation::new(new.mode);
                    settings = new;
                    if again {
                        let said = watch_for(&mut watch, &settings.hotkey, &tell);
                        watched = matches!(said, Signal::Ready);
                        said
                    } else {
                        Signal::Ready
                    }
                }
                Err(message) => Signal::Problem { message },
            });
        }
    }
}

/// Watches for this shortcut from now on: Ready, or the Problem that keeps it from being watched.
fn watch_for(watch: &mut Watch, shortcut: &str, tell: &Sender<Tell>) -> Signal {
    let watched = shortcut.parse().and_then(|hotkey| {
        if hotkey == Hotkey::CtrlWin && companion_running() {
            // No hook of ours on Ctrl+Win, not even one already there for another shortcut.
            if let Some(change) = watch {
                let _ = change.send(None);
            }
            return Err("Another dictation app holds Ctrl+Win".into());
        }
        match watch {
            Some(change) => change.send(Some(hotkey)).map_err(|e| e.to_string()),
            None => {
                let press = tell.clone();
                *watch = Some(hotkey::watch(hotkey, move |p| drop(press.send(Tell::Key(p))))?);
                Ok(())
            }
        }
    });
    watched.map_or_else(|message| Signal::Problem { message }, |()| Signal::Ready)
}

/// Snail's old companion watches Ctrl+Win with a hook of its own, and two hooks on one shortcut have left the Windows
/// key stuck down. If Windows will not say what is running, the shortcut is watched.
fn companion_running() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let running = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", "(Get-CimInstance Win32_Process).CommandLine"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    running.is_ok_and(|all| String::from_utf8_lossy(&all.stdout).to_lowercase().contains(r"snail\companion\scripts\hook.ps1"))
}

/// One dictation at a time uses these: a panic in the last one must not end the next.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

fn write_down(mic: &Mutex<Mic>, home: &Path, settings: &Settings, engine: &Mutex<Engine>, cancelled: &AtomicBool, signal: &dyn Fn(Signal)) -> Result<Signal, String> {
    // The last word is still being said when the key goes down.
    std::thread::sleep(Duration::from_millis(300));
    let samples = lock(mic).stop()?;
    match mic::heard(&samples) {
        Heard::Speech => {}
        Heard::Nothing => return Ok(Signal::Nothing),
        Heard::DeadMicrophone => return Err("the microphone is silent: unmute it, or restart the Windows Audio service".into()),
    }
    signal(Signal::Writing { spoken_ms: mic::millis(&samples) });
    let start = Instant::now();
    let words = Words::parse(&settings.words);
    let raw = lock(engine).transcribe(&mic::wav(&samples), settings.language.code(), &words.prompt())?;
    // ponytail: the engine is not interrupted. A dictation cancelled while it is written is thrown away when it is done.
    if cancelled.load(Relaxed) {
        return Ok(Signal::Ready);
    }
    let text = words.apply(&cleanup(&raw, settings.language, settings.cleanup));
    if text.is_empty() {
        return Ok(Signal::Nothing);
    }
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let said = store::Dictation { at, text, raw, ms: mic::millis(&samples), processing_ms: start.elapsed().as_millis() as u64 };
    // Kept before it is typed: whatever happens next, the words are not lost. A full disk must not stop the typing.
    let kept = store::remember(home, &said);
    let pasted = paste(&said.text, settings.keep_on_clipboard)?;
    kept?;
    Ok(Signal::Pasted { dictation: said, on_clipboard: pasted == Pasted::OnClipboard })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signals_are_told_to_the_page_in_this_shape() {
        let dictation = store::Dictation { at: 5, text: "Sì.".into(), raw: "sì".into(), ms: 1200, processing_ms: 300 };
        let pasted = serde_json::to_value(Signal::Pasted { dictation, on_clipboard: false }).unwrap();
        let expected = serde_json::json!({"kind": "pasted", "onClipboard": false, "dictation": {"at": 5, "text": "Sì.", "raw": "sì", "ms": 1200, "processingMs": 300}});
        assert_eq!(pasted, expected);
        assert_eq!(serde_json::to_string(&Signal::Writing { spoken_ms: 900 }).unwrap(), r#"{"kind":"writing","spokenMs":900}"#);
        assert_eq!(serde_json::to_string(&Signal::Ready).unwrap(), r#"{"kind":"ready"}"#);
    }

    /// Needs Snail's old companion running. `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn leaves_ctrl_win_to_the_old_companion() {
        assert!(companion_running());
        let (tell, _told) = mpsc::channel();
        let mut watch = None;
        assert_eq!(watch_for(&mut watch, "Ctrl+Win", &tell), Signal::Problem { message: "Another dictation app holds Ctrl+Win".into() });
        assert!(watch.is_none(), "no hook of ours");
    }
}
