//! The computer's displays and the one in use. Each picture an agent sends is of one display, and every point of the
//! agent's API (an action's, a window's box, a control's frame, the overlay's ring) is in that display's logical units
//! from its top left, the picture's pixels. The agent finds the display on the desktop, the system's own space, and
//! maps each point between the two through it (on_desktop, on_display).
//!
//! The display in use is the one the host chose (the action switch_display, by its number), while it stays connected;
//! else the one holding most of the front window; else the one with the pointer; else the main one (choose). The Mac
//! agent keeps the same rules (client/mac/Sources/KalinoCore/Display.swift).

use crate::wire::{number, Json};
use serde_json::{json, Value};

/// The key that names the display a request's points are on, by its id: an action's, a query's (GET /near, /element);
/// and in a reading, the display its picture is of. Without it, the display of the agent's last reading.
pub const DISPLAY: &str = "display";
/// The key of a reading's displays, the main one first (ordered).
pub const DISPLAYS: &str = "displays";
/// The key of a reading's display that holds most of the front window, by its id ("" when no window is in front).
pub const FRONT_DISPLAY: &str = "front_display";
/// The action that has the pictures after it show another display: args {"display": n}, n its number (from 1, as the
/// reading lists them), or FOLLOW.
pub const SWITCH: &str = "switch_display";
/// The number switch_display takes for the display of the front window, as by default.
pub const FOLLOW: i64 = 0;
/// The action that moves Kalino's own island: args {"display": n} (its number, as for SWITCH) and AT, where on that
/// display its top middle goes, as fractions of the display's width and height from its top left (at its top it docks):
/// the same on every display, whatever size its picture is sent at.
pub const ISLAND: &str = "move_island";
pub const AT: &str = "at";

/// One display. Its box is in the desktop's own units: points from the main display's top left on a Mac, pixels of
/// the virtual screen on Windows, pixels of the X screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// How the system names it, the same while it stays connected: a CGDirectDisplayID on a Mac, a monitor's device
    /// name on Windows, a RandR monitor's name on X.
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// The desktop's units in one of the display's logical units: its scale on Windows, whose desktop is in pixels;
    /// 1 elsewhere.
    pub unit: f64,
    /// Pixels in one logical unit (2 on a Retina display, 1.25 at 120 dpi).
    pub scale: f64,
    /// The main display: a Mac's with the menu bar, Windows' primary one, the X screen's primary output.
    pub main: bool,
}

/// A number as JSON: a whole one as an integer, as the desktops write their boxes.
fn written(v: f64) -> Value {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9e15 { json!(v as i64) } else { json!(v) }
}

impl Display {
    /// A display at (x, y) of w by h, one unit a pixel, as the X screen has them.
    pub fn plain(id: &str, x: f64, y: f64, w: f64, h: f64, main: bool) -> Display {
        Display { id: id.into(), x, y, w, h, unit: 1.0, scale: 1.0, main }
    }

    pub fn json(&self) -> Value {
        json!({"id": self.id, "x": written(self.x), "y": written(self.y), "w": written(self.w), "h": written(self.h),
               "unit": written(self.unit), "scale": written(self.scale), "main": self.main})
    }

    /// A display as json() writes it; None when it lacks a part, or has no size.
    pub fn from_json(v: &Value) -> Option<Display> {
        let n = |k: &str| number(v.get(k)).filter(|n| n.is_finite());
        let d = Display { id: v.get("id")?.as_str()?.to_string(), x: n("x")?, y: n("y")?, w: n("w")?, h: n("h")?,
                          unit: n("unit").unwrap_or(1.0), scale: n("scale").unwrap_or(1.0),
                          main: v.get("main").and_then(Value::as_bool).unwrap_or(false) };
        (d.w > 0.0 && d.h > 0.0 && d.unit > 0.0 && d.scale > 0.0).then_some(d)
    }

    /// Its size in logical units, the space its picture and points are in.
    pub fn size(&self) -> (f64, f64) {
        ((self.w / self.unit).round(), (self.h / self.unit).round())
    }

    /// A point of the display (logical units from its top left) on the desktop.
    pub fn on_desktop(&self, x: f64, y: f64) -> (f64, f64) {
        (self.x + x * self.unit, self.y + y * self.unit)
    }

    /// A point of the desktop in the display's logical units from its top left (off it where it lies elsewhere).
    pub fn on_display(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - self.x) / self.unit, (y - self.y) / self.unit)
    }

    /// A box with "x", "y", "w" and "h" on the desktop, as the display has it; what it lacks stays as it is.
    pub fn box_on_display(&self, b: &mut Json) {
        if let (Some(x), Some(y)) = (number(b.get("x")), number(b.get("y"))) {
            let (u, v) = self.on_display(x, y);
            b.insert("x".into(), written(u));
            b.insert("y".into(), written(v));
        }
        for k in ["w", "h"] {
            if let Some(n) = number(b.get(k)) {
                b.insert(k.into(), written(n / self.unit));
            }
        }
    }

    /// How much of a box on the desktop (x, y, w, h) lies on the display.
    pub fn overlap(&self, [x, y, w, h]: [f64; 4]) -> f64 {
        let across = (x + w).min(self.x + self.w) - x.max(self.x);
        let down = (y + h).min(self.y + self.h) - y.max(self.y);
        across.max(0.0) * down.max(0.0)
    }

    pub fn holds(&self, x: f64, y: f64) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    /// The pixels of its picture as grabbed: its box at its scale.
    pub fn pixels(&self) -> (usize, usize) {
        let to = |v: f64| (v / self.unit * self.scale).round().max(1.0) as usize;
        (to(self.w), to(self.h))
    }
}

/// Displays in the order they are numbered (from 1): the main one first, then from left to right, top to bottom.
pub fn ordered(mut list: Vec<Display>) -> Vec<Display> {
    list.sort_by(|a, b| b.main.cmp(&a.main).then(a.x.total_cmp(&b.x)).then(a.y.total_cmp(&b.y)));
    list
}

/// The display the agent shows of `list` (ordered): the one whose id is `chosen` (the host's, "" for none) while it is
/// there; else the one holding most of `front` (the front window's box on the desktop); else the one with the pointer;
/// else the main one.
pub fn choose<'a>(list: &'a [Display], chosen: &str, front: Option<[f64; 4]>, pointer: Option<(f64, f64)>)
    -> Option<&'a Display> {
    if let Some(d) = list.iter().find(|d| !chosen.is_empty() && d.id == chosen) {
        return Some(d);
    }
    let most = front.and_then(|f| {
        let (best, area) = list.iter().map(|d| (d, d.overlap(f))).fold((None, 0.0), |(b, a), (d, o)| {
            if o > a { (Some(d), o) } else { (b, a) }
        });
        best.filter(|_| area > 0.0)
    });
    most.or_else(|| pointer.and_then(|(x, y)| list.iter().find(|d| d.holds(x, y))))
        .or_else(|| list.iter().find(|d| d.main))
        .or_else(|| list.first())
}

/// The display that holds most of a box on the desktop (the front window's), of `list`; None when none holds any.
pub fn holding(list: &[Display], b: [f64; 4]) -> Option<&Display> {
    choose(list, "", Some(b), None).filter(|d| d.overlap(b) > 0.0)
}
