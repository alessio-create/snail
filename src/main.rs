use snail::mic::{self, Mic};
use snail::run::{self, Signal, start_engine};
use snail::store;
use snail::text::{Words, cleanup};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const HELP: &str = "snail                     dictate: press the shortcut, speak, press it again
snail transcribe <wav>    write down a 16 kHz WAV file
snail microphones         list the microphones
snail check               open the microphone for a second and say how it sounds (nothing is kept)
snail import <file>       add the dictations of another history (the old companion's) that are not here yet";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => dictate(),
        ["transcribe", file] => transcribe(Path::new(file)),
        ["microphones"] => mic::devices().map(|names| names.iter().for_each(|n| println!("{n}"))),
        ["check"] => check(),
        ["import", file] => store::home().and_then(|home| store::import(&home, Path::new(file))).map(|added| println!("{added} dictations added")),
        _ => Err(HELP.into()),
    };
    if let Err(message) = done {
        eprintln!("{message}");
        std::process::exit(1);
    }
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
    println!("ready in {} ms, first sound {} ms later, {} ms heard, loudness {:.2}, {:?}", ready.as_millis(), first.as_millis(), mic::millis(&samples), mic::loudness(&samples), mic::heard(&samples));
    Ok(())
}

fn dictate() -> Result<(), String> {
    let home = store::home()?;
    let shortcut = store::settings(&home)?.hotkey;
    println!("loading the speech model...");
    // Nobody asks the command line for anything: the shortcut is all there is.
    let (_nobody, asks) = std::sync::mpsc::channel();
    let ready = AtomicBool::new(false);
    run::dictate(&home, asks, move |signal| match signal {
        Signal::Ready => {
            ready.store(true, Relaxed);
            println!("ready: press {shortcut} and speak");
        }
        Signal::Listening => println!("listening"),
        Signal::Level { .. } | Signal::Writing { .. } => {}
        Signal::Pasted { dictation, on_clipboard: false } => println!("typed, {} ms after you stopped", dictation.processing_ms),
        Signal::Pasted { .. } => println!("on the clipboard: press Ctrl+V"),
        Signal::Nothing => println!("nothing heard"),
        Signal::Busy => println!("still working"),
        Signal::Problem { message } => {
            eprintln!("{message}");
            // A shortcut that cannot be watched leaves nothing to wait for.
            if !ready.load(Relaxed) {
                std::process::exit(1);
            }
        }
    })
}
