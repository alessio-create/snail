//! What Snail keeps, all in one folder on this computer: the settings and every dictation.

use crate::text::{Cleanup, Language};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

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
            fs::write(&file, serde_json::to_string_pretty(&settings).expect("plain data")).map_err(|e| say(&e))?;
            Ok(settings)
        }
        Err(e) => Err(say(&e)),
    }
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
    let mut file = OpenOptions::new().create(true).append(true).open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    file.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// Newest first. A damaged line is skipped, the rest are still there.
pub fn history(home: &Path) -> Vec<Dictation> {
    let text = fs::read(home.join("history.ndjson")).unwrap_or_default();
    String::from_utf8_lossy(&text).lines().rev().filter_map(|line| serde_json::from_str(line).ok()).collect()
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
}
