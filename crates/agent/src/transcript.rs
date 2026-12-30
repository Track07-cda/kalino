//! The user's words as a page shows them (client/ui's transcript.ts), the same rules as the Mac's
//! (tests/swift/KalinoCoreTests/Transcript.swift): in one line for one stretch of talk, however many pieces the recognizer cut it
//! into (each piece with a key of its own, its words so far again as more come); anything else ends the stretch, the
//! user's words after it going in a new line with only what the lines above do not already show. Compiled for the tests
//! alone: the measure the bridge's tests replay what it keeps for a page against (bridge::ShowLog), checked itself
//! against the cases every platform's conversation is (tests/data/transcript.json).

use std::collections::HashMap;

/// The user's words, one stretch of talk at a time.
#[derive(Default)]
pub struct Transcript {
    heard: HashMap<String, String>,     // each piece's words heard so far, by key
    before: HashMap<String, String>,    // ...and those of them shown in lines above the last
    pieces: Vec<(String, String)>,      // the last line's, while it is the user's
}

/// Spaces and the punctuation a piece was cut at, which come off the start of its rest.
fn edge(c: char) -> bool {
    c.is_whitespace() || (c.is_ascii_punctuation() && !"$+<=>^`|~".contains(c))
        || matches!(c as u32, 0x2010..=0x2027 | 0x2030..=0x205E | 0x3000..=0x303F | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20
                              | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65)
}

/// Whether a character is Chinese, Japanese or Korean, a full-width form, or their punctuation.
fn wide(c: Option<char>) -> bool {
    c.map_or(false, |c| matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
                                           | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF))
}

/// Pieces of talk one after the other: a space between two, none where the end of one or the start of the next is
/// Chinese, Japanese or Korean (their own punctuation included).
pub fn joined<S: AsRef<str>>(parts: &[S]) -> String {
    let mut out = String::new();
    for p in parts.iter().map(AsRef::as_ref).filter(|p| !p.is_empty()) {
        if !out.is_empty() && !wide(out.chars().last()) && !wide(p.chars().next()) {
            out.push(' ');
        }
        out.push_str(p);
    }
    out
}

impl Transcript {
    /// Something other than the user's words came in the conversation: the stretch of talk is over.
    pub fn broken(&mut self) {
        self.pieces.clear();
    }

    /// A piece's words so far (`key` empty: a piece that comes once): the text of the line they go in, and whether
    /// that is the last line, rewritten, or a new one under it; None when there is nothing new to show.
    pub fn hear(&mut self, text: &str, key: &str) -> Option<(String, bool)> {
        let at = if key.is_empty() { None } else { self.pieces.iter().position(|p| p.0 == key) };
        if !key.is_empty() {
            if at.is_none() {
                if let Some(said) = self.heard.get(key).cloned() {
                    self.before.insert(key.into(), said);
                }
            }
            self.heard.insert(key.into(), text.into());
        }
        let earlier = if key.is_empty() { "" } else { self.before.get(key).map_or("", String::as_str) };
        let words = if earlier.is_empty() || !text.starts_with(earlier) { text.to_string() } else {
            text[earlier.len()..].trim_start_matches(edge).to_string()
        };
        if words.is_empty() {
            return None;
        }
        let last = !self.pieces.is_empty();
        match at {
            Some(i) => self.pieces[i].1 = words,
            None => self.pieces.push((key.into(), words)),
        }
        Some((joined(&self.pieces.iter().map(|p| p.1.as_str()).collect::<Vec<_>>()), last))
    }
}
