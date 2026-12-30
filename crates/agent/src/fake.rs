//! A stand-in desktop for tests and for `kalino-agent --fake`, the same as the Mac agent's FakeDesktop: a 640 by
//! 400 screen that answers actions the way an app would, a little later and in two redraws (a click draws a square
//! where it landed, typing a line of text echoed at once, a key a mark in the corner), two windows, and a microphone
//! playing a tone. The core's client (crates/desktop/src/agent.rs) is tested against it. It is one display, its screen;
//! a test may give it more (displays), each shown as a plain grey picture of its own, and move its windows onto one
//! (shift).

use crate::action::Action;
use crate::desktop::Desktop;
use crate::display::Display;
use crate::frame::{shrink, Frame, Region};
use crate::keys;
use crate::picture::{png, Format};
use crate::rest::Redraws;
use crate::wire::{monotonic, stale, unable, Error, Json};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const WIDTH: usize = 640;
/// The ref of the one control the stand-in lists (an Open button); an action naming any other ref is stale.
pub const LISTED: &str = "e1";
pub const HEIGHT: usize = 400;

struct Screen {
    pixels: Vec<u8>,
    focused: usize,
    caret: usize,
}

pub struct FakeDesktop {
    redraws: Arc<Redraws>,
    screen: Arc<Mutex<Screen>>,
    pub delay: f64,                 // how long an app takes to redraw after an action
    pub shown: Mutex<Vec<Json>>,
    pub opened: Mutex<Vec<String>>,     // the pages open() was asked to open
    pub grabs: AtomicUsize,             // how many times the screen was read
    pub lists: bool,                    // whether it reads a list of controls (an older agent reads none)
    pub displays: Mutex<Vec<Display>>,  // the first is the screen
    pub shift: Mutex<(i64, i64)>,       // how far its windows are from where they start
    pub pointer: Mutex<Option<(f64, f64)>>,
    pub performed: Mutex<Vec<Action>>,  // the actions it ran, as the agent gave them
}

/// The stand-in's one display: its screen, at the desktop's top left.
pub fn screen_display() -> Display {
    Display::plain("1", 0.0, 0.0, WIDTH as f64, HEIGHT as f64, true)
}

impl FakeDesktop {
    pub fn new() -> FakeDesktop {
        FakeDesktop { redraws: Arc::new(Redraws::new()),
                      screen: Arc::new(Mutex::new(Screen { pixels: vec![40; WIDTH * HEIGHT * 4], focused: 1, caret: 0 })),
                      delay: 0.03, shown: Mutex::new(Vec::new()), opened: Mutex::new(Vec::new()),
                      grabs: AtomicUsize::new(0), lists: true, displays: Mutex::new(vec![screen_display()]),
                      shift: Mutex::new((0, 0)), pointer: Mutex::new(None), performed: Mutex::new(Vec::new()) }
    }

    /// Something on the screen that moves on its own (a video, a blinking caret): a small square at the top right
    /// turned light or dark, at once, a redraw.
    pub fn blink(&self) {
        let (x, y) = (WIDTH as i64 - 24, 4);
        {
            let mut s = self.screen.lock().unwrap();
            let i = (y as usize * WIDTH + x as usize) * 4;
            let grey = if s.pixels[i] == 230 { 30 } else { 230 };
            for row in y..y + 16 {
                for col in x..x + 16 {
                    let i = (row as usize * WIDTH + col as usize) * 4;
                    s.pixels[i..i + 4].copy_from_slice(&[grey, grey, grey, 255]);
                }
            }
        }
        self.redraws.note(Region::at(x, y, 16, 16).as_slice());
    }

    /// A box of one grey drawn by "the app" after `delay` and again a moment later, each a redraw; `echoed` (typed
    /// text) at once and again `delay` later.
    fn draw(&self, x: i64, y: i64, w: i64, h: i64, grey: u8, echoed: bool) {
        let (screen, redraws, delay) = (self.screen.clone(), self.redraws.clone(), self.delay);
        let paint = move || {
            {
                let mut s = screen.lock().unwrap();
                for row in y.max(0)..y.saturating_add(h).min(HEIGHT as i64) {
                    for col in x.max(0)..x.saturating_add(w).min(WIDTH as i64) {
                        let i = (row as usize * WIDTH + col as usize) * 4;
                        s.pixels[i..i + 4].copy_from_slice(&[grey, grey, grey, 255]);
                    }
                }
            }
            redraws.note(Region::at(x, y, w, h).as_slice());
        };
        if echoed {
            paint();                    // at once: a thread let run late would miss the look
        }
        std::thread::spawn(move || {
            for _ in 0..if echoed { 1 } else { 2 } {
                std::thread::sleep(Duration::from_secs_f64(delay));
                paint();
            }
        });
    }
}

impl Desktop for FakeDesktop {
    fn redraws(&self) -> Option<Arc<Redraws>> {
        Some(self.redraws.clone())
    }

    fn displays(&self) -> Vec<Display> {
        self.displays.lock().unwrap().clone()
    }

    fn pointer(&self) -> Option<(f64, f64)> {
        *self.pointer.lock().unwrap()
    }

    fn grab(&self, on: &Display) -> Result<Frame, Error> {
        self.grabs.fetch_add(1, Ordering::SeqCst);
        if self.displays.lock().unwrap().first().map_or(true, |d| d.id == on.id) {
            return Frame::new(WIDTH, HEIGHT, self.screen.lock().unwrap().pixels.clone()).map_err(Error::Unable);
        }
        let (w, h) = on.pixels();
        Frame::new(w, h, vec![90; w * h * 4]).map_err(Error::Unable)
    }

    fn perform(&self, a: &Action) -> Result<(), Error> {
        self.performed.lock().unwrap().push(a.clone());
        if !a.target.is_empty() && a.target != LISTED && matches!(a.kind.as_str(), "click" | "type" | "press" | "select"
                                                                                  | "set_value") {
            return stale(&a.target);        // a ref no reading of the list gave
        }
        match a.kind.as_str() {
            "click" if a.target == LISTED => self.draw(300, 200, 40, 20, 250, false),
            "click" => {
                if let Some((x, y)) = a.point() {
                    self.draw((x as i64).saturating_sub(24), (y as i64).saturating_sub(24), 48, 48, 250, false);
                }
            }
            "type" => {
                let n = a.string("text").unwrap_or_default().chars().count() as i64;
                let caret = {
                    let mut s = self.screen.lock().unwrap();
                    let c = s.caret as i64;
                    s.caret += n as usize;
                    c
                };
                self.draw(20 + caret * 8, 300, n * 8, 16, 200, true);
            }
            "keys" => {
                if keys::combo(&a.string("combo").unwrap_or_default()).1 != ["escape"] {
                    self.draw(WIDTH as i64 - 48, 0, 48, 48, 120, false);
                }
            }
            "scroll" => self.draw(100, 100, 200, 100, 90, false),
            "activate_app" => {
                let app = a.string("app").unwrap_or_default();
                let Some(i) = ["Finder", "Preview"].iter().position(|&n| n == app) else {
                    return unable(format!("no app named {app}"));
                };
                self.screen.lock().unwrap().focused = i + 1;
                self.draw(0, 0, WIDTH as i64, 20, 60 + i as u8 * 40, false);
            }
            "press" | "select" | "set_value" => self.draw(300, 200, 40, 40, 180, false),
            _ => {}                     // move, drag, mouse and key down or up: nothing to see
        }
        Ok(())
    }

    fn composed(&self, frame: &Frame, on: &Display, width: usize) -> Result<Frame, Error> {
        let logical = (on.size().0 as usize).max(1);
        Ok(shrink(frame, if width > 0 && width < logical { width } else { logical }))
    }

    fn encode(&self, picture: &Frame, _format: Format) -> Result<Vec<u8>, Error> {
        png(picture).map_err(Error::Unable)      // every format as PNG: the host reads what it gets
    }

    fn windows(&self) -> Vec<Value> {
        let f = self.screen.lock().unwrap().focused;
        let (dx, dy) = *self.shift.lock().unwrap();
        let all = [json!({"id": "0x00000001", "app": "Finder", "title": "Downloads", "x": 20 + dx, "y": 40 + dy, "w": 400, "h": 300, "pid": 101}),
                   json!({"id": "0x00000002", "app": "Preview", "title": "a.pdf", "x": 200 + dx, "y": 60 + dy, "w": 400, "h": 300, "pid": 102})];
        let id = format!("0x{f:08x}");
        let (mut front, back): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|w| w["id"] == id.as_str());
        front.extend(back);
        front
    }

    fn focus(&self) -> (String, String) {
        let f = self.screen.lock().unwrap().focused;
        (format!("0x{f:08x}"), if f == 1 { "Finder" } else { "Preview" }.into())
    }

    fn reads_elements(&self) -> bool {
        self.lists
    }

    fn elements(&self) -> (Vec<Value>, bool) {
        (vec![json!({"ref": LISTED, "role": "AXButton", "label": "Open", "value": "", "actions": ["AXPress"],
                     "selected": false, "frame": {"x": 300, "y": 200, "w": 40, "h": 20}})], false)
    }

    fn health(&self) -> Json {
        match json!({"fake": true, "permissions": {"screen": true, "accessibility": true, "input": true, "microphone": true},
                     "missing": []}) {
            Value::Object(m) => m,
            _ => unreachable!(),
        }
    }

    fn show(&self, what: &Json, _on: &Display) {
        self.shown.lock().unwrap().push(what.clone());
    }

    fn open(&self, url: &str) -> bool {
        self.opened.lock().unwrap().push(url.to_string());
        true
    }

    fn has_microphone(&self) -> bool {
        true
    }

    /// A 440 Hz tone, 0.1 s a piece, on the wall clock.
    fn microphone(&self, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
        tone(440.0, 1600, take)
    }

    fn has_playing(&self) -> bool {
        true
    }

    /// A tone an octave above the microphone's, 0.02 s a piece.
    fn playing(&self, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
        tone(880.0, 320, take)
    }
}

fn tone(hz: f64, samples: usize, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
    let mut n = 0u64;
    let start = monotonic();
    loop {
        let mut piece = Vec::with_capacity(2 * samples);
        for _ in 0..samples {
            let v = (8000.0 * (2.0 * std::f64::consts::PI * hz * n as f64 / 16000.0).sin()) as i16;
            piece.extend_from_slice(&v.to_le_bytes());
            n += 1;
        }
        let due = start + n as f64 / 16000.0 - monotonic();
        if due > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(due));
        }
        if !take(&piece) {
            return Ok(());
        }
    }
}
