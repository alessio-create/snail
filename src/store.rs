//! What Snail keeps, all in one folder on this computer: the settings and every dictation.

use crate::text::{Cleanup, Language};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Press to start, press to stop.
    #[default]
    Toggle,
    /// Speak while the key is held.
    Hold,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub hotkey: String,
    pub mode: Mode,
    /// Empty: the microphone Windows uses.
    pub microphone: String,
    pub language: Language,
    pub cleanup: Cleanup,
    /// The owner's own words, one per line; `heard = meant` corrects.
    pub words: String,
    /// The words stay on the clipboard after they are typed: a missed paste is one Ctrl+V away.
    pub keep_on_clipboard: bool,
    /// Relative paths start from Snail's folder.
    pub server: PathBuf,
    pub model: PathBuf,
    pub vad: PathBuf,
    pub threads: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: "Ctrl+Win".into(),
            mode: Mode::default(),
            microphone: String::new(),
            language: Language::default(),
            cleanup: Cleanup::default(),
            words: String::new(),
            keep_on_clipboard: true,
            server: "engine/whisper-server.exe".into(),
            model: "models/ggml-large-v3-turbo-q5_0.bin".into(),
            vad: "models/ggml-silero-v5.1.2.bin".into(),
            threads: std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).max(1)),
        }
    }
}

/// SNAIL_HOME, or .snail in the user's folder.
pub fn home() -> Result<PathBuf, String> {
    let dir = std::env::var_os("SNAIL_HOME").map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(".snail"))).ok_or("no user folder")?;
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// The settings, written out in full the first time. A file that cannot be read is an error, never overwritten.
pub fn settings(home: &Path) -> Result<Settings, String> {
    let file = home.join("settings.json");
    let say = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    match fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| say(&e)),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let settings = Settings::default();
            save_settings(home, &settings)?;
            Ok(settings)
        }
        Err(e) => Err(say(&e)),
    }
}

pub fn save_settings(home: &Path, settings: &Settings) -> Result<(), String> {
    replace(&home.join("settings.json"), serde_json::to_string_pretty(settings).expect("plain data").as_bytes())
}

/// A whole file or none of it: written beside the old one, then put in its place.
fn replace(file: &Path, content: &[u8]) -> Result<(), String> {
    let new = file.with_extension("new");
    let write = || {
        let mut out = fs::File::create(&new)?;
        out.write_all(content)?;
        out.sync_all()?;
        fs::rename(&new, file)
    };
    write().map_err(|e| format!("{}: {e}", file.display()))
}

/// One Snail at a time in a folder, the app or the command line: two would each type the words, a second one writing
/// the history would lose a line of the first, and two hooks on one shortcut have left a key stuck down. Hold what
/// this gives for as long as that lasts; Windows lets go of it when the program ends, however it ends.
// ponytail: per folder. Two folders (SNAIL_HOME) can still share a shortcut; a named Windows mutex if that happens.
pub fn alone(home: &Path) -> Result<fs::File, String> {
    let file = home.join("running.lock");
    let say = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    // Opened for writing, not for adding: Windows locks only a file it may write anywhere in.
    let lock = OpenOptions::new().create(true).truncate(false).write(true).open(&file).map_err(|e| say(&e))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(fs::TryLockError::WouldBlock) => Err("Snail is already running: quit it first (its icon is in the tray)".into()),
        Err(fs::TryLockError::Error(e)) => Err(say(&e)),
    }
}

/// One writer of the history at a time: a dictation remembered while another is forgotten must not be lost.
fn writing() -> MutexGuard<'static, ()> {
    static WRITING: Mutex<()> = Mutex::new(());
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dictation {
    /// Milliseconds since 1970.
    pub at: u64,
    pub text: String,
    /// As the model heard it.
    pub raw: String,
    /// How long you spoke, and how long Snail took.
    pub ms: u64,
    #[serde(default)]
    pub processing_ms: u64,
}

/// One line per dictation, only ever added to: about 700 bytes each, so years of them stay a small file.
pub fn remember(home: &Path, dictation: &Dictation) -> Result<(), String> {
    let line = serde_json::to_string(dictation).expect("plain data") + "\n";
    let file = home.join("history.ndjson");
    let _one = writing();
    let mut file = OpenOptions::new().create(true).append(true).open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    file.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// Newest first. A damaged line is skipped, the rest are still there.
pub fn history(home: &Path) -> Vec<Dictation> {
    let text = fs::read(home.join("history.ndjson")).unwrap_or_default();
    String::from_utf8_lossy(&text).lines().rev().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// Takes one dictation out of the history. Every other line stays as it was, the damaged ones too.
pub fn forget(home: &Path, at: u64) -> Result<(), String> {
    let file = home.join("history.ndjson");
    let _one = writing();
    let all = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let is_it = |line: &&[u8]| serde_json::from_slice::<Dictation>(line).is_ok_and(|d| d.at == at);
    let kept = all.split_inclusive(|&byte| byte == b'\n').filter(|line| !is_it(line)).collect::<Vec<_>>().concat();
    if kept.len() == all.len() { Ok(()) } else { replace(&file, &kept) }
}

/// Adds the dictations of another history file that are not here yet, told apart by their time, and leaves the
/// history in the order they were said. Says how many came in. Lines are copied as they are written, so nothing a
/// line holds is lost; a damaged line of ours stays, at the top, and one of theirs is not taken.
pub fn import(home: &Path, from: &Path) -> Result<usize, String> {
    let at = |line: &[u8]| serde_json::from_slice::<Dictation>(line).ok().map(|d| d.at);
    fn lines(all: &[u8]) -> impl Iterator<Item = &[u8]> {
        all.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii).filter(|line| !line.is_empty())
    }
    let theirs = fs::read(from).map_err(|e| format!("{}: {e}", from.display()))?;
    // A file saved by Windows tools can start with a mark that would hide its first line.
    let theirs = theirs.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&theirs);
    let file = home.join("history.ndjson");
    let _alone = alone(home)?;
    let _one = writing();
    let ours = match fs::read(&file) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(format!("{}: {e}", file.display())),
        read => read.unwrap_or_default(),
    };
    let mut all: Vec<(u64, &[u8])> = lines(&ours).map(|line| (at(line).unwrap_or(0), line)).collect();
    let mut known: HashSet<u64> = all.iter().map(|line| line.0).collect();
    let before = all.len();
    all.extend(lines(theirs).filter_map(|line| Some((at(line)?, line))).filter(|line| known.insert(line.0)));
    let added = all.len() - before;
    if added > 0 {
        all.sort_by_key(|line| line.0);
        replace(&file, &all.iter().flat_map(|line| [line.1, b"\n".as_slice()]).collect::<Vec<_>>().concat())?;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("snail-test-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_fill_in_what_is_missing_and_never_overwrite_a_broken_file() {
        let home = folder("settings");
        assert_eq!(settings(&home).unwrap(), Settings::default());
        fs::write(home.join("settings.json"), "\u{feff}{\"mode\":\"hold\",\"language\":\"it\",\"unknown\":1}").unwrap();
        assert_eq!(settings(&home).unwrap(), Settings { mode: Mode::Hold, language: Language::It, ..Settings::default() });
        fs::write(home.join("settings.json"), "{\"mode\":").unwrap();
        assert!(settings(&home).is_err());
        assert_eq!(fs::read_to_string(home.join("settings.json")).unwrap(), "{\"mode\":");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn one_snail_in_a_folder_and_an_import_reads_past_a_byte_order_mark() {
        let home = folder("alone");
        let theirs = home.join("theirs.ndjson");
        fs::write(&theirs, "\u{feff}{\"at\":5,\"text\":\"a\",\"raw\":\"a\",\"ms\":1}\n").unwrap();
        let first = alone(&home).unwrap();
        assert!(alone(&home).is_err());
        assert!(import(&home, &theirs).is_err());
        drop(first);
        assert_eq!(import(&home, &theirs), Ok(1));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn history_is_newest_first_and_survives_a_damaged_line() {
        let home = folder("history");
        assert_eq!(history(&home), []);
        let said = |at| Dictation { at, text: "Però\nsì.".into(), raw: "però a capo sì".into(), ms: 1200, processing_ms: 300 };
        remember(&home, &said(1)).unwrap();
        fs::OpenOptions::new().append(true).open(home.join("history.ndjson")).unwrap().write_all(b"{\"at\":\n").unwrap();
        remember(&home, &said(2)).unwrap();
        assert_eq!(history(&home), [said(2), said(1)]);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn forgetting_one_dictation_keeps_every_other_line() {
        let home = folder("forget");
        let said = |at| Dictation { at, text: format!("number {at}"), raw: String::new(), ms: 900, processing_ms: 200 };
        remember(&home, &said(1)).unwrap();
        fs::OpenOptions::new().append(true).open(home.join("history.ndjson")).unwrap().write_all(b"{\"at\":2,\n").unwrap();
        remember(&home, &said(2)).unwrap();
        remember(&home, &said(3)).unwrap();
        let before = fs::read(home.join("history.ndjson")).unwrap();
        forget(&home, 7).unwrap();
        assert_eq!(fs::read(home.join("history.ndjson")).unwrap(), before, "not there: nothing is touched");
        forget(&home, 2).unwrap();
        assert_eq!(history(&home), [said(3), said(1)]);
        assert!(fs::read_to_string(home.join("history.ndjson")).unwrap().contains("{\"at\":2,\n"), "the damaged line");
        assert!(!home.join("history.new").exists());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn importing_adds_what_is_missing_once_and_keeps_the_order_of_time() {
        let home = folder("import");
        let said = |at, text: &str| Dictation { at, text: text.into(), raw: String::new(), ms: 900, processing_ms: 200 };
        let theirs = home.join("theirs.ndjson");
        let line = |d: &Dictation| serde_json::to_string(d).unwrap();
        let old = [line(&said(5, "five")), line(&said(10, "theirs")), "{\"at\":7,".into(), line(&said(20, "twenty")).replace('}', ",\"app\":\"notes\"}\r"), line(&said(20, "again"))];
        fs::write(&theirs, old.join("\n")).unwrap();
        assert_eq!(import(&home, &theirs), Ok(3), "into an empty history");
        fs::remove_file(home.join("history.ndjson")).unwrap();

        remember(&home, &said(10, "ours")).unwrap();
        fs::OpenOptions::new().append(true).open(home.join("history.ndjson")).unwrap().write_all(b"{\"at\":\n").unwrap();
        remember(&home, &said(30, "thirty")).unwrap();
        assert_eq!(import(&home, &theirs), Ok(2));
        assert_eq!(history(&home), [said(30, "thirty"), said(20, "twenty"), said(10, "ours"), said(5, "five")]);
        let written = fs::read_to_string(home.join("history.ndjson")).unwrap();
        assert!(written.starts_with("{\"at\":\n"), "our damaged line is kept");
        assert!(written.contains("\"app\":\"notes\""), "a line comes in as it was written");
        assert_eq!(import(&home, &theirs), Ok(0), "twice adds nothing");
        assert_eq!(fs::read_to_string(home.join("history.ndjson")).unwrap(), written);
        assert!(import(&home, &home.join("missing.ndjson")).is_err());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn saved_settings_are_read_back() {
        let home = folder("save");
        let mine = Settings { hotkey: "F9".into(), keep_on_clipboard: false, ..Settings::default() };
        save_settings(&home, &mine).unwrap();
        assert_eq!(settings(&home).unwrap(), mine);
        fs::remove_dir_all(home).unwrap();
    }
}
