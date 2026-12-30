//! How readily the user is heard (sensitivity) and how long a pause ends what they say (pause length), three levels
//! each, as Kalino's settings set them (set_sensitivity, set_pause). They are read as each turn begins and each window
//! is judged, so a change counts from the next thing said. Medium is how the endpointer heard before there were
//! levels, its numbers unchanged.
//!
//! Sensitivity is applied to what the judge says of each window (Leveled), so the endpointer and its threshold QUIET
//! stay as they are: High raises the speech probability so that QUIET_HIGH counts as QUIET does, for a quiet voice.
//! Low begins a turn only at a window no more than BELOW decibels under the user's own speech level as heard so far,
//! so that a voice across the room (a colleague's) does not begin one; once the turn is under way nothing is barred,
//! for a soft syllable of the user's in the middle would end it too soon (on 34 real recordings, barring every window
//! 12 dB under would have taken 11% of the speakers' own voiced windows). Until that level is known it bars nothing.

use crate::endpoint::{Judge, HOLD, QUIET};
use crate::listen::PAUSE;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// The levels of each, by the names the settings keep, in the order they are offered.
pub const SENSITIVITIES: [&str; 3] = ["high", "medium", "low"];
pub const PAUSES: [&str; 3] = ["short", "medium", "long"];
/// The level both start at, and the one an unknown name gives.
pub const MEDIUM: &str = "medium";

/// The speech probability from which a window counts as speech at High (QUIET at the others).
const QUIET_HIGH: f64 = 0.25;
/// At Low, how far under the user's own speech level (dB) a window may be and still count as speech.
const BELOW: f64 = 12.0;
/// Quiet windows (160 ms each) before Smart Turn is asked, and that end the turn whatever it says: Short, Long.
const SHORT: (usize, usize) = (4, 6);
const LONG: (usize, usize) = (9, 14);
/// How fast the user's speech level follows a louder window, and a quieter one: it keeps to the loud side of what is
/// heard, the user's own voice, close to the microphone.
const RISE: f64 = 0.3;
const FALL: f64 = 0.02;
/// Below this a window has no level worth learning from (dBFS).
const FLOOR: f64 = -70.0;

static SENSITIVITY: AtomicU8 = AtomicU8::new(1);
static PAUSE_AT: AtomicU8 = AtomicU8::new(1);
/// The user's speech level as heard so far, in dBFS, as f64 bits; NaN until some speech was heard.
static LEVEL: AtomicU64 = AtomicU64::new(0x7ff8_0000_0000_0000);

fn at(levels: &[&str], name: &str) -> u8 {
    levels.iter().position(|l| *l == name).or_else(|| levels.iter().position(|l| *l == MEDIUM)).unwrap_or(1) as u8
}

/// The sensitivity, by its name in SENSITIVITIES (another name: Medium).
pub fn set_sensitivity(name: &str) {
    let now = at(&SENSITIVITIES, name);
    if SENSITIVITY.swap(now, Ordering::SeqCst) != now {
        forget_level();                         // learned at another sensitivity
    }
}

/// The pause length, by its name in PAUSES (another name: Medium).
pub fn set_pause(name: &str) {
    PAUSE_AT.store(at(&PAUSES, name), Ordering::SeqCst);
}

/// Quiet windows before Smart Turn is asked whether the user has finished, and quiet windows that end the turn
/// whatever it says.
pub fn pause() -> (usize, usize) {
    match PAUSE_AT.load(Ordering::SeqCst) {
        0 => SHORT,
        2 => LONG,
        _ => (PAUSE, HOLD),
    }
}

/// Quiet windows that make a lull (Endpointer::lulling), as the pause length has it: twice as many at Long, where the
/// user means to pause mid-sentence.
pub fn lull() -> usize {
    if PAUSE_AT.load(Ordering::SeqCst) == 2 { 2 * crate::endpoint::LULL } else { crate::endpoint::LULL }
}

/// How many times the usual hold the words being spoken hold still before the model is asked from them, as the pause
/// length has it: twice at Long.
pub fn hold_times() -> f64 {
    if PAUSE_AT.load(Ordering::SeqCst) == 2 { 2.0 } else { 1.0 }
}

/// A window's loudness: the root mean square of its 16-bit little-endian samples, in dB of full scale.
pub fn loudness(window: &[u8]) -> f64 {
    let n = window.len() / 2;
    if n == 0 {
        return f64::NEG_INFINITY;
    }
    let sum: f64 = window.chunks_exact(2).map(|s| f64::from(i16::from_le_bytes([s[0], s[1]])).powi(2)).sum();
    10.0 * (sum / n as f64 / f64::from(i16::MAX).powi(2)).log10()
}

/// The user's speech level as heard so far (dBFS), once there is one.
pub fn level() -> Option<f64> {
    Some(f64::from_bits(LEVEL.load(Ordering::SeqCst))).filter(|l| !l.is_nan())
}

/// The user's speech level forgotten, as for another microphone.
pub fn forget_level() {
    LEVEL.store(f64::NAN.to_bits(), Ordering::SeqCst);
}

/// A window's speech probability `p` as the sensitivity has it: raised at High, so that QUIET_HIGH counts as QUIET;
/// none at Low, before the turn is `under_way`, where the window is more than BELOW under the user's speech level. A
/// window taken as speech teaches that level; one kept out at Low that the judge took for speech lowers it all the
/// same, so a level a cough or a louder microphone left behind comes down to the voice heard now.
pub fn speech(p: f64, window: &[u8], under_way: bool) -> f64 {
    let (at, db) = (SENSITIVITY.load(Ordering::SeqCst), loudness(window));
    let p = if at == 0 { (p * QUIET / QUIET_HIGH).min(1.0) } else { p };
    if p >= QUIET && db > FLOOR {
        let next = match level() {
            None => db,
            Some(l) => l + if db > l { RISE } else { FALL } * (db - l),
        };
        LEVEL.store(next.to_bits(), Ordering::SeqCst);
    }
    let kept_out = at == 2 && !under_way && level().is_some_and(|l| db < l - BELOW);
    if kept_out { 0.0 } else { p }
}

/// The judge of one turn, its speech probabilities as the sensitivity has them (speech), the turn under way from its
/// first window taken as speech; whether the turn is over, as the judge says.
pub struct Leveled<J: Judge> {
    judge: J,
    under_way: bool,
}

impl<J: Judge> Leveled<J> {
    pub fn new(judge: J) -> Leveled<J> {
        Leveled { judge, under_way: false }
    }
}

impl<J: Judge> Judge for Leveled<J> {
    fn speech(&mut self, window: &[u8]) -> Result<f64, String> {
        let p = speech(self.judge.speech(window)?, window, self.under_way);
        self.under_way |= p >= QUIET;
        Ok(p)
    }
    fn done(&mut self, audio: &[u8]) -> Result<f64, String> {
        self.judge.done(audio)
    }
}
