//! What the agent needs from a desktop: a platform adapter or a stand-in. Its points and boxes are the desktop's own
//! (display::Display says in what units); the agent maps those of its API through the display in use.

use crate::action::Action;
use crate::display::Display;
use crate::frame::{Frame, Region};
use crate::picture::Format;
use crate::rest::Redraws;
use crate::wire::{self, unable, Error, Json};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub trait Desktop: Send + Sync {
    /// Platforms with an input monitor invalidate actions on takeover until a fresh observation.
    fn generation(&self) -> u64 { 0 }
    fn observed(&self, _generation: u64) {}
    fn check_input(&self, _generation: u64) -> Result<(), Error> { Ok(()) }
    /// Whether near() and element_at() read this desktop's controls (GET /near and /element are listed only then).
    fn reads_controls(&self) -> bool { false }
    /// GET /near's answer (controls::BUDGET, controls::PARTIAL): what bears a name within `reach` of (x, y), read for
    /// no longer than `budget` (without one, as 0.2.0 read it); with `whole` (the reach covers the display in use:
    /// controls::covers), the window with the keyboard's focus, whole, with its app's open menus and popups.
    fn near(&self, _x: i32, _y: i32, _reach: i32, _budget: Option<Duration>, _whole: bool) -> Option<Value> { None }
    fn element_at(&self, _x: i32, _y: i32) -> Option<Value> { None }

    /// The screen's redraws; None when the desktop cannot report them (then settling looks every rest::POLL).
    fn redraws(&self) -> Option<Arc<Redraws>>;
    /// The displays as they are now; one at least where there is a screen to show.
    fn displays(&self) -> Vec<Display>;
    /// The front window's box, never one of the agent's own: the focused window, or where that is none listed (the
    /// agent's own, or none), the frontmost one; None for no window.
    fn front(&self) -> Option<[f64; 4]> {
        let (focused, _) = self.focus();
        let me = Some(u64::from(std::process::id()));
        let windows = self.windows();
        let theirs = || windows.iter().filter(|w| w.get("pid").and_then(Value::as_u64) != me);
        let w = theirs().find(|w| w.get("id").and_then(Value::as_str) == Some(focused.as_str()))
            .or_else(|| theirs().next())?;
        let n = |k: &str| wire::number(w.get(k));
        Some([n("x")?, n("y")?, n("w")?, n("h")?])
    }
    /// Where the pointer is; None when the desktop cannot tell.
    fn pointer(&self) -> Option<(f64, f64)> { None }
    /// The strip along an edge of a display whose changes are not the screen moving (Redraws::set_quiet), as it is
    /// now, in the pixels of its picture.
    fn quiet(&self, _on: &Display) -> Option<Region> { None }
    /// A display now, without the pointer, in its pixels.
    fn grab(&self, on: &Display) -> Result<Frame, Error>;
    /// Run one action. Never a seq, a wait or a switch of display: the agent runs those itself.
    fn perform(&self, action: &Action) -> Result<(), Error>;
    /// A frame of a display as the host sees it: one pixel a logical unit, the pointer drawn in where it is, shrunk to
    /// `width` pixels wide when that is narrower.
    fn composed(&self, frame: &Frame, on: &Display, width: usize) -> Result<Frame, Error>;
    /// A picture written as JPEG or PNG.
    fn encode(&self, picture: &Frame, format: Format) -> Result<Vec<u8>, Error>;
    /// The windows front to back: [{"id", "app", "title", "x", "y", "w", "h", "pid"}], in logical units.
    fn windows(&self) -> Vec<Value>;
    /// The focused window's id ("" when no window has the focus) and its app's name.
    fn focus(&self) -> (String, String);
    /// Whether elements() reads the list of the front window's controls: GET /elements is listed only then, and the
    /// host turns the list on for no other agent.
    fn reads_elements(&self) -> bool { false }
    /// The list of the front window's controls (controls::elements_json): [{"ref", "role", "label", "value", "frame",
    /// "actions", "selected"}], each control's ref held across readings (controls::Refs); and whether the cap or the
    /// budget cut the reading short (controls::ELEMENTS_PARTIAL). Nothing where the desktop reads no list.
    fn elements(&self) -> (Vec<Value>, bool) { (Vec::new(), false) }
    /// What the desktop can and may do, for /health.
    fn health(&self) -> Json;
    /// The overlay, on the display in use (`on`): {"status", "label", "ring": [x, y], "box": [x, y, w, h]} on the
    /// desktop, or {} to clear it; {"caption"} the subtitle; {"chat": {...}} a line of the conversation.
    fn show(&self, what: &Json, on: &Display);
    /// Open a web page in the user's browser (a sign-in); whether it went.
    fn open(&self, url: &str) -> bool;
    /// Whether there is a microphone to stream.
    fn has_microphone(&self) -> bool;
    /// The microphone as 16 kHz mono 16-bit little-endian samples, handed over in about 0.1 s pieces until `take`
    /// answers false.
    fn microphone(&self, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error>;
    /// Whether playing() can record what the computer plays (GET /mic?played=1 gives it beside the microphone).
    fn has_playing(&self) -> bool { false }
    /// What the computer plays, all of it together before it reaches the speakers, in samples like the microphone's
    /// but pieces of about 0.02 s (duplex::CUSHION covers one that comes late); silence while nothing plays. It ends
    /// when `take` answers false, or when it cannot go on (the output went away): then it is started again.
    fn playing(&self, _take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
        unable("what the computer plays cannot be recorded here")
    }
}
