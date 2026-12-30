use crate::access::{self, Access, Acted, Near};
use crate::apps;
use crate::audio;
use crate::control::Control;
use crate::input;
use crate::marks::Marks;
use crate::screen::Screen;
use kalino_agent_core::{
    action::Action,
    app::App,
    desktop::Desktop,
    display::Display,
    frame::Frame,
    hand::obj,
    picture::{encode, Format},
    rest::Redraws,
    wire::{unable, Error, Json},
};
use serde_json::{json, Value};
use std::sync::{atomic::Ordering::SeqCst, Arc, OnceLock};
use std::time::Duration;

pub struct Linux {
    pub screen: Arc<Screen>,
    pub marks: Marks,
    pub control: Arc<Control>,
    pub access: Access,
    pub app: OnceLock<Arc<App>>,         // the window's side, where the agent has its window
}
impl Desktop for Linux {
    fn generation(&self) -> u64 {
        self.control.generation.load(SeqCst)
    }
    fn observed(&self, generation: u64) {
        self.control.observed.store(generation, SeqCst)
    }
    fn check_input(&self, generation: u64) -> Result<(), Error> {
        if self.generation() != generation {
            return unable("input interrupted");
        }
        self.control.check()
    }
    fn redraws(&self) -> Option<Arc<Redraws>> {
        self.screen.redraws.clone()
    }
    fn displays(&self) -> Vec<Display> {
        self.screen.displays()
    }
    /// The active window, where it is not one of the agent's own; else as every desktop finds it (the focused one
    /// listed, or the frontmost).
    fn front(&self) -> Option<[f64; 4]> {
        let active = self.screen.active();
        if active > 1 && active != self.screen.root && !self.screen.mine(active) {
            if let Some(b) = self.screen.place(active) {
                return Some(b);
            }
        }
        let windows = self.windows();
        let w = self.focused(&windows)?;
        let n = |k: &str| w[k].as_f64();
        Some([n("x")?, n("y")?, n("w")?, n("h")?])
    }
    fn pointer(&self) -> Option<(f64, f64)> {
        self.screen.pointer()
    }
    fn grab(&self, on: &Display) -> Result<Frame, Error> {
        self.screen.grab(on)
    }
    fn perform(&self, a: &Action) -> Result<(), Error> {
        if !a.target.is_empty() && matches!(a.kind.as_str(), "click" | "type" | "press" | "select" | "set_value") {
            return self.by_ref(a);
        }
        let mut lent = self.control.action.lock().unwrap();
        let mut run = || input::perform(a, &self.control, &mut lent, &self.screen);
        let r = match a.kind.as_str() {
            "click" | "move" | "drag" | "scroll" | "mouse_down" | "mouse_up" => {
                self.screen.through(run)
            }
            _ => run(),
        };
        if lent.any() {
            self.control.give_keys_back_later()
        }
        if r.is_err() {
            self.control.release_all()
        } else if a.kind == "click" {
            self.marks.click(a.point());
        }
        r
    }
    fn composed(&self, f: &Frame, on: &Display, width: usize) -> Result<Frame, Error> {
        Ok(self.screen.compose(f, on, width))
    }
    fn encode(&self, f: &Frame, fmt: Format) -> Result<Vec<u8>, Error> {
        encode(f, fmt).map_err(Error::Unable)
    }
    fn windows(&self) -> Vec<Value> {
        self.screen.windows()
    }
    fn focus(&self) -> (String, String) {
        self.screen.focus()
    }
    fn reads_elements(&self) -> bool {
        true
    }
    /// The focused window's controls, with its app's open menus and popups, read through AT-SPI as the walk of
    /// kalino_agent_core::controls reads them (Access::elements); nothing where the window cannot be told apart by
    /// its title, as for GET /near.
    fn elements(&self) -> (Vec<Value>, bool) {
        let windows = self.windows();
        let Some(window) = self.focused(&windows) else {
            return (Vec::new(), false);
        };
        let title = window["title"].as_str().unwrap_or_default();
        if title.is_empty() || windows.iter().filter(|w| w["title"] == title).count() != 1 {
            return (Vec::new(), false);
        }
        let (sw, sh, _) = self.screen();
        let middle = |p: &str, l: &str| (window[p].as_i64().unwrap_or(0) + window[l].as_i64().unwrap_or(0) / 2) as i32;
        self.access.elements((middle("x", "w"), middle("y", "h"), title), (sw, sh), &|x, y, t| lands(&windows, x, y, t))
    }
    fn reads_controls(&self) -> bool {
        true
    }
    fn element_at(&self, x: i32, y: i32) -> Option<Value> {
        let windows = self.windows();
        let title = front(&windows, x, y)
            .and_then(|w| w["title"].as_str())
            .unwrap_or_default();
        Some(self.access.read(x, y, title, None))
    }
    /// A reach that covers the display in use (`whole`) reads the window with the keyboard's focus whole, from any
    /// point, NO_POINT too; never one of the agent's own.
    fn near(&self, x: i32, y: i32, reach: i32, budget: Option<Duration>, whole: bool) -> Option<Value> {
        let windows = self.windows();
        let (sw, sh, _) = self.screen();
        let empty = || Some(json!({"near":[],"ms":0}));
        let found = if whole {
            self.focused(&windows)
        } else {
            front(&windows, x, y)
        };
        let Some(window) = found else {
            return empty();
        };
        let title = window["title"].as_str().unwrap_or_default();
        if title.is_empty()
            || (!whole && (x < 0 || y < 0 || x as f64 >= sw || y as f64 >= sh || reach as f64 > sw))
            || windows.iter().filter(|w| w["title"] == title).count() != 1
        {
            return empty();
        }
        // read whole from the window's middle, which the reach takes in all of it from
        let middle = |p: &str, l: &str| (window[p].as_i64().unwrap_or(0) + window[l].as_i64().unwrap_or(0) / 2) as i32;
        let (u, v) = if whole { (middle("x", "w"), middle("y", "h")) } else { (x, y) };
        let ask = Near { reach, budget, screen: (sw as i32, sh as i32), whole };
        let mut answer = self.access.read(u, v, title, Some(ask));
        let current = self.windows();
        let still = if whole { current.contains(window) } else { front(&current, u, v) == Some(window) };
        if !still {
            return empty();
        }
        if let Some(items) = answer["near"].as_array_mut() {
            items.retain(|item| {
                if item[access::POPUP] == true {
                    return true; // over the windows of X, where they cannot be told apart
                }
                let f = &item["frame"];
                let center = |p: &str, w: &str| {
                    (f[p].as_f64().unwrap_or_default() + f[w].as_f64().unwrap_or_default() * 0.5)
                        .round_ties_even() as i32
                };
                let (u, v) = (center("x", "w"), center("y", "h"));
                u >= 0
                    && v >= 0
                    && (u as f64) < sw
                    && (v as f64) < sh
                    && front(&current, u, v) == Some(window)
            });
            for item in items.iter_mut().filter_map(Value::as_object_mut) {
                item.shift_remove(access::POPUP);
            }
        }
        Some(answer)
    }
    fn health(&self) -> Json {
        obj(
            json!({"platform":"Linux","apps":true,"dock":apps::dock(),"input":"xtest","missing":[],
            "permissions":{"screen":true,"input":true,"microphone":self.has_microphone()}}),
        )
    }
    fn show(&self, what: &Json, _on: &Display) {
        if let Some(app) = self.app.get() {
            app.show(what)
        }
    }
    fn open(&self, url: &str) -> bool {
        apps::browse(url)
    }
    fn has_microphone(&self) -> bool {
        audio::has_microphone()
    }
    fn microphone(&self, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
        audio::microphone(take)
    }
    fn has_playing(&self) -> bool {
        audio::has_playing()
    }
    fn playing(&self, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
        audio::playing(take)
    }
}

impl Linux {
    /// The X screen's size in its pixels: the whole root, every display on it.
    fn screen(&self) -> (f64, f64, f64) {
        let (w, h) = self.screen.size().unwrap_or_default();
        (w.into(), h.into(), 1.)
    }

    /// The focused window; where that is none listed (a popup of its own has the focus, or Kalino's window has it:
    /// Screen::focus), the frontmost one.
    fn focused<'w>(&self, windows: &'w [Value]) -> Option<&'w Value> {
        let (focused, _) = self.focus();
        windows.iter().find(|w| w["id"] == focused.as_str()).or_else(|| windows.first())
    }

    /// An action on a control of the list, found again by its ref (the action's target, Access::act): a click where
    /// it shows (a press, a select or typing that AT-SPI cannot do there clicks it too, plainly), or what AT-SPI does
    /// to it; typing then goes where the keyboard is.
    fn by_ref(&self, a: &Action) -> Result<(), Error> {
        let windows = self.windows();
        let (sw, sh, _) = self.screen();
        if let Acted::At(x, y) = self.access.act(a, (sw, sh), &|x, y, t| lands(&windows, x, y, t))? {
            let mut click = Action::new("click", "", if a.kind == "click" { a.args.clone() } else { Json::new() });
            click.args.insert("x".into(), json!(x.round()));
            click.args.insert("y".into(), json!(y.round()));
            click.window = a.window.clone();
            self.perform(&click)?;
        }
        if a.kind == "type" {
            let mut typing = a.clone();
            typing.target.clear();
            return self.perform(&typing);
        }
        Ok(())
    }
}

/// Whether a click at (x, y) lands in the window of that title: the first window there, front to back (the agent's
/// own are none of them: a click goes through them).
fn lands(windows: &[Value], x: f64, y: f64, title: &str) -> bool {
    windows.iter().find(|w| holds(w, x as i64, y as i64)).map_or(false, |w| w["title"] == title)
}

/// The first window at (x, y), front to back.
fn front(windows: &[Value], x: i32, y: i32) -> Option<&Value> {
    windows.iter().find(|w| holds(w, x.into(), y.into()))
}

/// Whether a window's box holds the point (x, y).
fn holds(w: &Value, x: i64, y: i64) -> bool {
    let pos = |k: &str| w[k].as_i64().unwrap_or(0);
    (pos("x")..pos("x") + pos("w")).contains(&x) && (pos("y")..pos("y") + pos("h")).contains(&y)
}
