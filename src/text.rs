//! What happens to a transcript before it is typed: whisper's stage directions and the fillers go, a few spoken
//! commands are obeyed, capitals and the final period are put right, and the owner's own words are spelled their way.

use regex::{Captures, Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    It,
    En,
}

impl Language {
    /// As whisper names it. "auto" is sent too: with no language the server assumes English and translates.
    pub fn code(self) -> &'static str {
        match self {
            Language::Auto => "auto",
            Language::It => "it",
            Language::En => "en",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cleanup {
    Off,
    Light,
    #[default]
    Standard,
}

const FILLERS_IT: &str = "ehm|eh|mmm|uhm|ah|boh|beh";
const FILLERS_EN: &str = "um|uh|erm|hmm|uhh|mm";
/// Dropped only between commas: bare, they often carry meaning ("I mean it").
const PHRASES_EN: &str = "you know|i mean|sort of|kind of";

fn re(pattern: &str) -> Regex {
    RegexBuilder::new(pattern).case_insensitive(true).build().expect("a pattern written in this file")
}

macro_rules! pattern {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| re($pattern));
    };
}

pattern!(STAGE, r"\[[A-Z_ ]{2,}\]|\((?:musica|music|applausi?|applause|silenzio|rumore)\)");
pattern!(SPACES, r"\s+");
// "scratch that": the sentence so far goes, through the command. Greedy, so the last command in a sentence wins.
pattern!(SCRATCH, r"(^|[.?!]\s*)[^.?!]*\b(?:scratch that|cancella(?: quello)?|annulla)\b\s*");
// With the commas and the period the model puts around a command it takes for a phrase.
pattern!(NEW_LINE, r"[\s,]*\b(?:new line|a capo|nuova riga)\b[\s,.]*");
pattern!(NEW_PARAGRAPH, r"[\s,]*\b(?:new paragraph|nuovo paragrafo)\b[\s,.]*");
pattern!(DROP_IT, &format!(r"\b(?:{FILLERS_IT})\b(?:[ ,]|$)"));
pattern!(DROP_EN, &format!(r"\b(?:{FILLERS_EN})\b(?:[ ,]|$)"));
pattern!(DROP_ALL, &format!(r"\b(?:{FILLERS_IT}|{FILLERS_EN})\b(?:[ ,]|$)"));
pattern!(PHRASE_INSIDE, &format!(r",\s*(?:{PHRASES_EN})\s*,"));
pattern!(PHRASE_LAST, &format!(r",\s*(?:{PHRASES_EN})\s*([.?!]|$)"));
pattern!(BLANKS, " +");
pattern!(DOTS, r"\.{2,}");

pub fn cleanup(text: &str, language: Language, level: Cleanup) -> String {
    if level == Cleanup::Off {
        return text.trim().to_string();
    }
    let s = STAGE.replace_all(text, " ");
    let mut s = SPACES.replace_all(&s, " ").trim().to_string();
    if level == Cleanup::Standard {
        s = SCRATCH.replace_all(&s, "$1").into_owned();
        s = NEW_LINE.replace_all(&s, "\n").into_owned();
        s = NEW_PARAGRAPH.replace_all(&s, "\n\n").into_owned();
        s = capitals(&drop_fillers(&s, language));
    }
    punctuation(&s).trim().to_string()
}

fn drop_fillers(s: &str, language: Language) -> String {
    let fillers = match language {
        Language::It => &DROP_IT,
        Language::En => &DROP_EN,
        Language::Auto => &DROP_ALL,
    };
    let mut s = fillers.replace_all(s, "").into_owned();
    if language != Language::It {
        s = PHRASE_INSIDE.replace_all(&s, "").into_owned();
        s = PHRASE_LAST.replace_all(&s, "$1").into_owned();
    }
    // Spaces only: the line breaks a command just made stay.
    BLANKS.replace_all(&s, " ").trim().to_string()
}

/// A capital at the start, after a line break and after a sentence end. An ellipsis does not end a sentence.
fn capitals(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let starts = |i: usize| {
        if i == 0 || chars[i - 1] == '\n' {
            return true;
        }
        let Some(mark) = chars[..i].iter().rposition(|c| !c.is_whitespace()) else { return false };
        mark + 1 < i && ".?!".contains(chars[mark]) && (mark == 0 || chars[mark - 1] != '.')
    };
    let mut out = String::with_capacity(s.len());
    for (i, c) in chars.iter().enumerate() {
        if c.is_alphabetic() && starts(i) { out.extend(c.to_uppercase()) } else { out.push(*c) }
    }
    out
}

fn punctuation(s: &str) -> String {
    let s = s.replace(" ,", ",").replace(" .", ".");
    // ".." is a slip, "..." is meant.
    let mut s = DOTS.replace_all(&s, |run: &Captures| if run[0].len() == 2 { ".".into() } else { run[0].to_string() }).into_owned();
    if s.split_whitespace().count() >= 3 && s.ends_with(char::is_alphanumeric) {
        s.push('.');
    }
    s
}

/// Whisper keeps about 224 tokens of prompt: a longer list is cut at a whole word.
const MAX_PROMPT: usize = 600;

/// The owner's own words, one per line: names a speech model cannot know. `heard = meant` corrects a mishearing.
#[derive(Debug, Default, PartialEq)]
pub struct Words {
    words: Vec<String>,
    fixes: Vec<(String, String)>,
}

impl Words {
    pub fn parse(list: &str) -> Self {
        let mut out = Words::default();
        for line in list.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let word = match line.split_once('=') {
                None => line,
                Some((heard, meant)) => {
                    let (heard, meant) = (heard.trim(), meant.trim());
                    if heard.is_empty() || meant.is_empty() {
                        continue;
                    }
                    out.fixes.push((heard.into(), meant.into()));
                    meant
                }
            };
            if !out.words.iter().any(|w| w == word) {
                out.words.push(word.into());
            }
        }
        out
    }

    /// What the model is told before it listens, so it leans towards these words. Empty when there are none.
    pub fn prompt(&self) -> String {
        let mut list = String::new();
        for word in &self.words {
            if list.chars().count() + word.chars().count() + 2 > MAX_PROMPT {
                break;
            }
            if !list.is_empty() {
                list.push_str(", ");
            }
            list.push_str(word);
        }
        if list.is_empty() { list } else { format!("Glossary: {list}.") }
    }

    /// The corrections, then every listed word in its own capitals.
    pub fn apply(&self, transcript: &str) -> String {
        let mut out = transcript.to_string();
        for (heard, meant) in &self.fixes {
            out = replace_whole(&out, heard, meant);
        }
        for word in &self.words {
            out = replace_whole(&out, word, word);
        }
        out
    }
}

/// `phrase` as whole words, any capitals, any spacing between them.
fn replace_whole(text: &str, phrase: &str, with: &str) -> String {
    let find = re(&phrase.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s+"));
    let (mut out, mut copied, mut from) = (String::new(), 0, 0);
    while let Some(m) = find.find_at(text, from) {
        let inside = text[..m.start()].ends_with(char::is_alphanumeric) || text[m.end()..].starts_with(char::is_alphanumeric);
        if inside {
            from = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        out.push_str(&text[copied..m.start()]);
        out.push_str(with);
        copied = m.end();
        from = m.end();
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(s: &str) -> String {
        cleanup(s, Language::Auto, Cleanup::Standard)
    }

    #[test]
    fn cleans_a_transcript() {
        for (said, typed) in [
            ("   ", ""),
            ("ehm eh mmm", ""),
            ("ehm ciao mondo", "Ciao mondo"),
            ("ehmm ciao mondo", "Ehmm ciao mondo."),
            ("likely non era un filler", "Likely non era un filler."),
            ("è già più tardi però va bene così", "È già più tardi però va bene così."),
            ("aspetta... va bene", "Aspetta... va bene."),
            ("aspetta.. va bene", "Aspetta. va bene."),
            ("ciao", "Ciao"),
            ("ciao a te", "Ciao a te."),
            ("ciao [MUSICA] a tutti (applausi) grazie", "Ciao a tutti grazie."),
            ("she is, you know, tired", "She is tired."),
            ("i mean it, so listen", "I mean it, so listen."),
            ("ciao, ehm, come stai oggi", "Ciao, come stai oggi."),
        ] {
            assert_eq!(auto(said), typed, "{said}");
        }
    }

    #[test]
    fn obeys_spoken_commands() {
        for (said, typed) in [
            ("voglio la pizza. anzi scratch that voglio la pasta", "Voglio la pizza. Voglio la pasta."),
            ("vado al mare ma cancella vado in montagna", "Vado in montagna."),
            ("scratch that voglio la pasta", "Voglio la pasta."),
            ("primo punto a capo secondo punto", "Primo punto\nSecondo punto."),
            ("capitolo uno nuovo paragrafo capitolo due", "Capitolo uno\n\nCapitolo due."),
            ("Open the page, new line, and send it.", "Open the page\nAnd send it."),
            ("Primo punto. A capo. Secondo punto.", "Primo punto.\nSecondo punto."),
        ] {
            assert_eq!(auto(said), typed, "{said}");
        }
    }

    #[test]
    fn levels_do_less() {
        assert_eq!(cleanup("  ehm ciao..   mondo  ", Language::Auto, Cleanup::Off), "ehm ciao..   mondo");
        assert_eq!(cleanup("ehm ciao , mondo ..", Language::Auto, Cleanup::Light), "ehm ciao, mondo.");
    }

    #[test]
    fn owner_words() {
        let list = Words::parse("Snail\nAirtable\n\n  Claude Code  \nart table = Airtable\nnail = Snail\ncloud code = Claude Code\n= nothing\nbroken =");
        assert_eq!(list.prompt(), "Glossary: Snail, Airtable, Claude Code.");
        assert_eq!(list.apply("i opened nail and the art  table base, then cloud code"), "i opened Snail and the Airtable base, then Claude Code");
        assert_eq!(list.apply("snails and a thumbnail, SNAIL's"), "snails and a thumbnail, Snail's");
        assert_eq!(Words::parse("c++ = C++\n(ok) = [OK]\n$5 = $50").apply("pay c++ now (ok) for $5"), "pay C++ now [OK] for $50");
        assert_eq!(Words::parse(" \n").prompt(), "");
        let long = (0..200).map(|i| format!("Word{i}")).collect::<Vec<_>>().join("\n");
        assert!(Words::parse(&long).prompt().len() <= 620);
    }
}
