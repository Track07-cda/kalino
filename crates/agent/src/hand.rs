//! The user between actions: their hand on the mouse and keys (Hand), whether they are heard (Ear), the key they tap
//! to be heard (TriggerKey), and what the tray icon shows of it all (MenuState).

use crate::keys;
use crate::lang;
use crate::wire::{epoch, Json};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Wait on `cond` until `done` says so or `timeout` seconds are up.
fn wait_until<'a, T>(cond: &Condvar, mut guard: std::sync::MutexGuard<'a, T>, timeout: f64,
                     done: impl Fn(&T) -> bool) -> std::sync::MutexGuard<'a, T> {
    let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
    while !done(&guard) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        guard = cond.wait_timeout(guard, deadline - now).unwrap().0;
    }
    guard
}

#[derive(Default)]
struct Moves {
    moves: i64,
    presses: i64,
    moved_at: Option<f64>,
    escapes: Option<i64>,       // None until keys are heard
    pairs: i64,
    last_escape: Option<f64>,   // when (monotonic seconds) the press that may start a pair came
    escaped_at: Option<f64>,
}

/// The user's hand between actions: how many times the user has moved the pointer, clicked, scrolled or typed
/// (events the agent did not make), and how many of those were a click, a scroll or a key press (the user taking
/// over; the pointer only moving is not). Esc is counted apart: every press, and how many of them came within
/// `TWICE` seconds of the one before (Esc twice; a third press starts a pair of its own). What Esc does is the
/// core's to decide.
pub struct Hand {
    state: Mutex<Moves>,
    cond: Condvar,
}

pub const TWICE: f64 = 0.5;

impl Hand {
    pub fn new() -> Hand {
        Hand { state: Mutex::new(Moves::default()), cond: Condvar::new() }
    }

    pub fn moved(&self, press: bool) {
        let mut s = self.state.lock().unwrap();
        s.moves += 1;
        s.presses += press as i64;
        s.moved_at = Some(epoch());
        self.cond.notify_all();
    }

    /// Keys are heard from now on: /esc counts presses instead of answering that it cannot.
    pub fn hearing(&self) {
        let mut s = self.state.lock().unwrap();
        s.escapes.get_or_insert(0);
        self.cond.notify_all();
    }

    /// The user pressed Esc, `now` seconds on a monotonic clock.
    pub fn escaped(&self, now: f64) {
        let mut s = self.state.lock().unwrap();
        *s.escapes.get_or_insert(0) += 1;
        if s.last_escape.map_or(false, |t| now - t < TWICE) {
            s.pairs += 1;
            s.last_escape = None;
        } else {
            s.last_escape = Some(now);
        }
        s.escaped_at = Some(epoch());
        self.cond.notify_all();
    }

    /// Once the moves are more than `after`, or `timeout` is up.
    pub fn wait(&self, after: i64, timeout: f64) -> Json {
        let s = wait_until(&self.cond, self.state.lock().unwrap(), timeout, |s| s.moves > after);
        obj(json!({"moves": s.moves, "presses": s.presses, "at": s.moved_at}))
    }

    /// Once the presses of Esc are more than `after`, or `timeout` is up; "escapes" is null while keys are not heard.
    pub fn wait_escapes(&self, after: i64, timeout: f64) -> Json {
        let s = wait_until(&self.cond, self.state.lock().unwrap(), timeout, |s| s.escapes.unwrap_or(0) > after);
        obj(json!({"escapes": s.escapes, "twice": s.pairs, "at": s.escaped_at}))
    }
}

pub fn obj(v: Value) -> Json {
    match v {
        Value::Object(m) => m,
        _ => Json::new(),
    }
}

struct EarState {
    on: bool,
    all: bool,
    kept: bool,                                 // all the time as the setting has it, which listen(true) goes back to
    asked_at: f64,
}

/// Whether the microphone reaches the host: while the user has asked to be heard (the trigger key or the tray menu)
/// or all the time ("always"). Otherwise /mic carries silence: the stream stays open and no words reach the core. What
/// the user's own switches do is protocol/'s (listen, always): the one to hear them now, or nothing at all (listen),
/// and the one to hear them all the time (set_always); whether anything is heard is `hears`, what the window shows.
pub struct Ear {
    state: Mutex<EarState>,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    /// Called after either switch is set (the tray icon showing whether the user is heard), on the setter's thread.
    pub changed: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Ear {
    pub fn new(always: bool, clock: Box<dyn Fn() -> f64 + Send + Sync>) -> Ear {
        Ear { state: Mutex::new(EarState { on: false, all: always, kept: always, asked_at: f64::NEG_INFINITY }), clock,
              changed: Mutex::new(None) }
    }

    fn tell(&self) {
        if let Some(f) = self.changed.lock().unwrap().as_ref() {
            f();
        }
    }

    pub fn listening(&self) -> bool {
        self.state.lock().unwrap().on
    }

    /// Hearing for now, on or off; all the time stays as it is (the core's own end of a request, and the trigger key).
    pub fn set_listening(&self, on: bool) {
        {
            let mut s = self.state.lock().unwrap();
            if on && !s.on {
                s.asked_at = (self.clock)();
            }
            s.on = on;
        }
        self.tell();
    }

    /// The user's own switch (the window's microphone, the tray's Start and Stop listening): on, they are heard now,
    /// and all the time again where the setting has it; off, nothing is heard at all, all the time included, until
    /// they turn it on again or ask for all the time.
    pub fn listen(&self, on: bool) {
        {
            let mut s = self.state.lock().unwrap();
            if on && !s.on {
                s.asked_at = (self.clock)();
            }
            s.on = on;
            s.all = on && s.kept;
        }
        self.tell();
    }

    /// Stops hearing the user, unless they asked to be heard within the last `within` seconds: the host's stop a
    /// while after a finished sentence does not cut short the next request, begun meanwhile.
    pub fn stop_unless_asked_within(&self, within: f64) {
        let stopped = {
            let mut s = self.state.lock().unwrap();
            if s.on && (self.clock)() - s.asked_at >= within {
                s.on = false;
                true
            } else {
                false
            }
        };
        if stopped {
            self.tell();
        }
    }

    pub fn always(&self) -> bool {
        self.state.lock().unwrap().all
    }

    /// The setting: whether the user is to be heard all the time, which the microphone turned on again goes back to;
    /// whatever is heard now (the microphone turned off hears nothing, the setting on or not). A setting that comes
    /// again is checked against this, never against `always`: else the microphone turned off would be opened again.
    pub fn setting(&self) -> bool {
        self.state.lock().unwrap().kept
    }

    /// Hearing all the time, on or off (the setting); off leaves hearing for now as it is.
    pub fn set_always(&self, all: bool) {
        {
            let mut s = self.state.lock().unwrap();
            s.all = all;
            s.kept = all;
        }
        self.tell();
    }

    /// The user tapped to be heard or not (the trigger key, the tray icon), as on a Mac: once, the user's own switch
    /// (listen), heard now where nothing was heard, else nothing heard at all; twice quickly, heard all the time (the
    /// setting). Whether it was twice, for the setting to be kept.
    pub fn tapped(&self, twice: bool) -> bool {
        if twice {
            self.set_always(true);
        } else {
            self.listen(!self.hears());
        }
        twice
    }

    /// Whether any sound reaches the host now, for whatever reason: what `pass` lets through, and what the window's
    /// microphone and the tray say (protocol/: listening).
    pub fn hears(&self) -> bool {
        let s = self.state.lock().unwrap();
        s.on || s.all
    }

    /// A piece of the microphone as it goes to the host: itself while heard, else silence as long.
    pub fn pass(&self, piece: &[u8]) -> Vec<u8> {
        if self.hears() {
            piece.to_vec()
        } else {
            vec![0; piece.len()]
        }
    }

    pub fn state(&self) -> Json {
        let s = self.state.lock().unwrap();
        obj(json!({"listening": s.on, "always": s.all, "hears": s.on || s.all}))
    }
}

/// The core's states: the id /show sends with each status line (crates/base/src/protocol.rs, Overlay).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CoreState {
    Listening, Acting, Choosing, Done, Paused, Halted, Resumed, Stopped, Stuck, Offline, Online,
}

impl CoreState {
    pub const IDS: [(CoreState, &'static str); 11] = [
        (CoreState::Listening, "Listening"), (CoreState::Acting, "Acting"), (CoreState::Choosing, "Choose"),
        (CoreState::Done, "Done"), (CoreState::Paused, "Paused"), (CoreState::Halted, "All paused"),
        (CoreState::Resumed, "Resumed"), (CoreState::Stopped, "Stopped"), (CoreState::Stuck, "Stuck"),
        (CoreState::Offline, "Offline, waiting to reconnect"), (CoreState::Online, "Back online"),
    ];

    pub fn of(id: &str) -> Option<CoreState> {
        CoreState::IDS.iter().find(|(_, s)| *s == id).map(|(c, _)| *c)
    }

    /// Nothing under way: no state yet, or the core listening for a request (whether the user is heard is the tray
    /// icon's to say).
    pub fn idle(id: &str) -> bool {
        id.is_empty() || CoreState::of(id) == Some(CoreState::Listening)
    }

    /// The core doing a step, or waiting for the user to choose.
    pub fn acts(id: &str) -> bool {
        matches!(CoreState::of(id), Some(CoreState::Acting | CoreState::Choosing))
    }
}

/// What the tray icon shows, from where things stand: whether the user is heard (asked to be, or always), whether a
/// core is connected (it listens on /mic), and the core's last status (/show): its line, in the user's language, and
/// its state, the line's id (CoreState); and the item that updates Kalino as the core names it (bridge::update). As
/// the Mac agent's MenuState (client/mac/Sources/KalinoCore/TriggerKey.swift).
#[derive(Clone, Debug, PartialEq)]
pub struct MenuState {
    pub listening: bool,
    pub always: bool,
    pub connected: bool,
    pub status: String,
    pub state: String,
    pub update: Update,
}

/// The item that updates Kalino as the core's update names it: its words (the window's and the Mac's menu bar's),
/// whether picking it does anything, and this version; before the core has said, a look for one.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub title: String,
    pub pick: bool,
    pub current: String,
}

impl Default for Update {
    fn default() -> Update {
        Update { title: String::new(), pick: true, current: String::new() }
    }
}

impl MenuState {
    pub fn new(listening: bool, always: bool, connected: bool, status: &str, state: &str) -> MenuState {
        MenuState { listening, always, connected, state: state.into(),
                    status: if CoreState::idle(state) { String::new() } else { status.into() }, update: Update::default() }
    }

    pub fn hears(&self) -> bool {
        self.listening || self.always
    }

    pub fn acting(&self) -> bool {
        CoreState::acts(&self.state)
    }

    pub fn paused(&self) -> bool {
        matches!(CoreState::of(&self.state), Some(CoreState::Paused | CoreState::Halted))
    }

    pub fn stuck(&self) -> bool {
        matches!(CoreState::of(&self.state), Some(CoreState::Stuck | CoreState::Offline))
    }

    /// The Mac's SF Symbol for the icon; the tray draws its own from the same states.
    pub fn symbol(&self) -> &'static str {
        if self.acting() {
            "cursorarrow.click.2"
        } else if self.paused() {
            "pause.circle"
        } else if self.stuck() {
            "exclamationmark.triangle"
        } else if !self.connected {
            "bolt.slash"
        } else if self.hears() {
            "waveform"
        } else {
            "cursorarrow.rays"
        }
    }

    /// The line at the top of the menu, in the user's language.
    pub fn line(&self) -> String {
        self.line_in(lang::code())
    }

    /// The line at the top of the menu, in the language `code` names.
    pub fn line_in(&self, code: &str) -> String {
        let t = |line: &str| lang::tr_in(code, line, &[]);
        let heard = t(if self.always { "Always listening" } else if self.listening { "Listening" } else { "Not listening" });
        let core = if self.connected { String::new() } else { t("Not connected") };
        [core, heard, self.status.clone()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(&t(", "))
    }

    /// The menu's item that updates Kalino: the core's words, then this version after a tab (on the right in a
    /// Windows menu), and whether it can be picked.
    pub fn update_item(&self) -> (String, bool) {
        let u = &self.update;
        let title = if u.title.is_empty() { lang::tr("Check for updates", &[]) } else { u.title.clone() };
        (if u.current.is_empty() { title } else { format!("{title}\t{}", u.current) }, u.pick)
    }

    pub fn dict(&self) -> Json {
        obj(json!({"listening": self.listening, "always": self.always, "connected": self.connected,
                   "hears": self.hears(), "status": self.status, "state": self.state, "symbol": self.symbol(),
                   "red": self.hears(), "line": self.line()}))
    }
}

/// The key the user taps to start and stop being heard, decided from the key events alone (the low-level keyboard
/// hook hands them over): a modifier tapped alone (pressed and let go within TAP seconds, no other key down
/// meanwhile) or an ordinary key (an F-key, the menu key) pressed with no modifier held; tapped again within AGAIN
/// seconds, twice. Or a combination (Chord), such as Ctrl+Alt+M: each press starts or stops being heard, and its key
/// is the shortcut's alone (Outcome::Chord, Swallowed), not the app's in front. Codes are Windows' virtual-key codes as
/// the hook reports them, left and right apart. As the Mac's (client/mac/Sources/KalinoCore/TriggerKey.swift), with
/// its timings.
pub struct TriggerKey {
    pub codes: HashSet<u16>,
    pub chord: Option<Chord>,
    /// The next key pressed is captured instead of acting: a modifier tapped alone, or a key with the modifiers held.
    pub capturing: bool,
    held: HashSet<u16>,
    down: Option<(u16, f64)>,       // a trigger modifier held down alone, and since when
    alone: Option<u16>,             // while capturing, the modifier pressed with no other key since
    chorded: bool,                  // the chord's key is down, pressed as the chord
    taps: Taps,
}

/// A combination: modifiers held, each named by its kind (left and right alike: MODIFIERS), then one other key
/// pressed. Kept as the shortcut's codes are, the modifiers first in MODIFIERS' order, its key last; one code alone is
/// a key tapped alone, as before there were combinations.
#[derive(Clone, Debug, PartialEq)]
pub struct Chord {
    pub mods: Vec<u16>,
    pub key: u16,
}

/// The kinds of modifier, as a combination names and writes them: Ctrl, Alt, Shift, Win.
pub const MODIFIERS: [u16; 4] = [0x11, 0x12, 0x10, 0x5B];

/// The kind of modifier a key is (MODIFIERS), left and right alike; None for any other key.
pub fn modifier_kind(vk: u16) -> Option<u16> {
    match vk {
        0x10 | 0xA0 | 0xA1 => Some(0x10),
        0x11 | 0xA2 | 0xA3 => Some(0x11),
        0x12 | 0xA4 | 0xA5 => Some(0x12),
        0x5B | 0x5C => Some(0x5B),
        _ => None,
    }
}

/// The kinds of the modifiers among `keys`, in MODIFIERS' order.
fn kinds(keys: impl Iterator<Item = u16>) -> Vec<u16> {
    let held: HashSet<u16> = keys.filter_map(modifier_kind).collect();
    MODIFIERS.iter().copied().filter(|m| held.contains(m)).collect()
}

impl Chord {
    /// The combination the shortcut's codes are: modifier kinds, then one other key; None for a key tapped alone.
    pub fn of(codes: &[u16]) -> Option<Chord> {
        let (key, mods) = codes.split_last()?;
        let named = !mods.is_empty() && mods.iter().all(|&m| MODIFIERS.contains(&m)) && kinds(mods.iter().copied()) == mods;
        (named && modifier_kind(*key).is_none()).then(|| Chord { mods: mods.to_vec(), key: *key })
    }

    /// Whether it types text: Shift alone with a key typing needs (a capital, a sign).
    pub fn types(&self) -> bool {
        self.mods == [0x10] && TriggerKey::typing(self.key)
    }

    /// Its codes, as the shortcut keeps them.
    pub fn codes(&self) -> Vec<u16> {
        self.mods.iter().copied().chain(std::iter::once(self.key)).collect()
    }

    /// Its name as Windows writes a shortcut, in the user's language: Ctrl+Alt+M.
    pub fn name(&self) -> String {
        self.mods.iter().map(|&m| if m == 0x5B { lang::tr("Win", &[]) } else { keys::display_name(m) })
            .chain(std::iter::once(keys::display_name(self.key))).collect::<Vec<_>>().join("+")
    }
}

pub const TAP: f64 = 0.45;
/// A tap this soon after another makes two of them.
pub const AGAIN: f64 = 0.5;
pub use crate::wire::RIGHT_CTRL;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Not the trigger's: the user's hand, as before.
    None,
    /// The trigger's (a half of its tap, or the capture's): not the user's hand.
    Mine,
    /// Tapped: start or stop being heard.
    Fired,
    /// Tapped again right after: be heard all the time.
    Twice,
    /// The keys pressed while capturing, to be the trigger from now on: a key alone, or a combination's (Chord).
    Captured(Vec<u16>),
    /// The combination pressed: start or stop being heard; its key is not the app's.
    Chord,
    /// The combination's key, repeated or let go: not the app's either.
    Swallowed,
}

/// Taps on one thing (the trigger key, the tray icon), each told apart from two in a row.
#[derive(Default)]
pub struct Taps {
    last: Option<f64>,              // the last tap, when it was not the second of two
}

impl Taps {
    /// A tap at `at`: Twice when it comes right after one, and the next tap starts over.
    pub fn tap(&mut self, at: f64) -> Outcome {
        let quick = self.last.map_or(false, |t| at - t < AGAIN);
        self.last = if quick { None } else { Some(at) };
        if quick { Outcome::Twice } else { Outcome::Fired }
    }
}

impl TriggerKey {
    pub fn new(codes: &[u16]) -> TriggerKey {
        let mut t = TriggerKey { codes: HashSet::new(), chord: None, capturing: false, held: HashSet::new(), down: None,
                                 alone: None, chorded: false, taps: Taps::default() };
        t.set(codes);
        t
    }

    /// The shortcut from now on: its codes as kept (Chord::of).
    pub fn set(&mut self, codes: &[u16]) {
        self.chord = Chord::of(codes);
        self.codes = if self.chord.is_some() { HashSet::new() } else { codes.iter().copied().collect() };
        self.chorded = false;
    }

    /// Keys typing needs, which make a poor trigger: letters, digits and signs, and the keys around them.
    pub fn typing(vk: u16) -> bool {
        matches!(vk, 0x08 | 0x09 | 0x0D | 0x14 | 0x1B | 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0xBA..=0xC0 | 0xDB..=0xDE)
    }

    /// Whether a key down is a repeat of one already held (Windows repeats a held key, modifiers too).
    pub fn repeating(&self, vk: u16) -> bool {
        self.held.contains(&vk)
    }

    /// The keys held whose release went unseen, let go: those `down` (the system's own state of a key) says are up.
    /// A key let go on the lock screen or the sign-in screen never comes up here, and held still it would keep every
    /// tap from being one alone.
    pub fn let_go(&mut self, down: impl Fn(u16) -> bool) {
        self.held.retain(|&vk| down(vk));
    }

    pub fn key_down(&mut self, vk: u16, at: f64) -> Outcome {
        let repeat = !self.held.insert(vk);
        if self.capturing {
            if repeat {
                return Outcome::Mine;
            }
            if keys::is_modifier_vk(vk) {               // a combination may follow; let go alone, it is the shortcut
                self.alone = (self.held.len() == 1).then_some(vk);
                return Outcome::Mine;
            }
            self.capturing = false;
            self.down = None;
            self.alone = None;
            let mods = kinds(self.held.iter().copied().filter(|&k| k != vk));
            return Outcome::Captured(mods.into_iter().chain(std::iter::once(vk)).collect());
        }
        if let Some(chord) = self.chord.as_ref().filter(|c| c.key == vk) {
            if repeat {
                return if self.chorded { Outcome::Swallowed } else { Outcome::None };
            }
            if kinds(self.held.iter().copied().filter(|&k| k != vk)) == chord.mods {
                self.chorded = true;
                return Outcome::Chord;
            }
        }
        let mine = self.codes.contains(&vk);
        if keys::is_modifier_vk(vk) {
            if repeat {
                return if mine { Outcome::Mine } else { Outcome::None };
            }
            if mine {
                self.down = if self.held.len() == 1 { Some((vk, at)) } else { None };
                return Outcome::Mine;
            }
            self.down = None;
            return Outcome::None;
        }
        self.down = None;                           // a key pressed while the modifier is held: a chord, not a tap
        if mine && !repeat && !self.held.iter().any(|&k| keys::is_modifier_vk(k)) {
            return self.taps.tap(at);
        }
        Outcome::None
    }

    pub fn key_up(&mut self, vk: u16, at: f64) -> Outcome {
        self.held.remove(&vk);
        if self.capturing {
            if self.alone == Some(vk) {
                self.capturing = false;
                self.alone = None;
                return Outcome::Captured(vec![vk]);
            }
            return Outcome::Mine;
        }
        if self.chorded && self.chord.as_ref().is_some_and(|c| c.key == vk) {
            self.chorded = false;
            return Outcome::Swallowed;
        }
        if !self.codes.contains(&vk) {
            return Outcome::None;
        }
        if keys::is_modifier_vk(vk) {
            let tapped = matches!(self.down, Some((code, t)) if code == vk && at - t < TAP);
            self.down = None;
            return if tapped { self.taps.tap(at) } else { Outcome::Mine };
        }
        Outcome::Mine
    }
}
