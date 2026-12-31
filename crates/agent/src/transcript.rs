//! The user's words as a page shows them (client/ui's transcript.ts), the same rules as the Mac's
//! (tests/swift/KalinoCoreTests/Transcript.swift): in one line for one stretch of talk, however many pieces the recognizer cut it
//! into (each piece with a key of its own, its words so far again as more come); anything else ends the stretch, a
//! piece that begins after it going in a new line; a piece's words stay in the line it began in. Compiled for the tests
//! alone: the measure the bridge's tests replay what it keeps for a page against (bridge::ShowLog), checked itself
//! against the cases every platform's conversation is (tests/data/transcript.json).

use std::collections::HashMap;

/// The user's words, one stretch of talk at a time.
#[derive(Default)]
pub struct Transcript {
    lines: Vec<Vec<String>>,                    // each line's pieces' words, in order
    places: HashMap<String, (usize, usize)>,    // each piece's line and place in it, by key
    open: bool,                                 // whether the conversation's last line is the user's (the stretch)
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
        self.open = false;
    }

    /// A piece's words so far (`key` empty: a piece that comes once): the text of the line they go in, that line (its
    /// number among the user's lines, from 0) and whether it is new; None when there is nothing new to show.
    pub fn hear(&mut self, text: &str, key: &str) -> Option<(String, usize, bool)> {
        if let Some(&(line, at)) = self.places.get(key).filter(|_| !key.is_empty()) {
            if self.lines[line][at] == text {
                return None;
            }
            self.lines[line][at] = text.to_string();
            return Some((joined(&self.lines[line]), line, false));
        }
        if text.is_empty() {
            return None;
        }
        let fresh = !self.open;
        if fresh {
            self.lines.push(Vec::new());
            self.open = true;
        }
        let line = self.lines.len() - 1;
        self.lines[line].push(text.to_string());
        if !key.is_empty() {
            self.places.insert(key.to_string(), (line, self.lines[line].len() - 1));
        }
        Some((joined(&self.lines[line]), line, fresh))
    }
}
