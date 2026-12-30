//! Windows as the agent's desktop: GDI's grabs of a monitor, SendInput's hands, the window list and the apps behind it,
//! WASAPI's microphone and what the computer plays, Kalino's window (shell), and the agent's own thread with the
//! overlay, the tray icon and the hooks on the user's hand. Positions are pixels of the virtual screen, every monitor's
//! together, each monitor at its own dpi (a display's unit is its scale of them); the picture is one pixel a logical
//! unit, as a Mac's is one pixel a point.

mod access;
mod screen;
mod controls;
mod board;
mod input;
mod apps;
mod mic;
mod playing;
mod paint;
mod own;
mod ui;
mod shell;

use crate::action::Action;
use crate::agent::Agent;
use crate::desktop::Desktop;
use crate::display::Display;
use crate::frame::{Frame, Region};
use crate::keys;
use crate::launch::Started;
use crate::picture::{encode, Format};
use crate::rest::Redraws;
use crate::wire::{bad, unable, Error, Json};
use input::Input;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SW_SHOWNORMAL};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

pub struct WinDesktop {
    screen: screen::Screen,
    covered: Mutex<Option<Frame>>,       // the picture while the secure screen is up
    input: Arc<Input>,
    apps: apps::Apps,
    controls: Option<controls::Controls>,
}

/// Before anything else: positions and sizes in pixels, each screen at its own scale.
pub fn init() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Whether this is the only agent running for the user; where it is not, a second start of the app asks the one that
/// runs to bring its window to the front (shell::asked_another): whether it did.
pub fn asked_another() -> bool {
    shell::asked_another()
}

/// kalino-agent.exe --window (shell::check): how to have Kalino's window, where it cannot be had here.
pub fn window_check() -> i32 {
    shell::check()
}

/// Whether this is the only agent running for the user.
pub fn first_instance() -> bool {
    unsafe {
        let h = CreateMutexW(None, true, w!("Local\\KalinoAgent"));
        let first = h.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS;
        std::mem::forget(h);                     // held until the process ends
        first
    }
}

impl WinDesktop {
    /// The window with the keyboard's focus, as GET /near reads it whole: the one in the foreground, or where that is
    /// one of this agent's own (Kalino's window), the frontmost app window that is not; and its app's open menus and popups
    /// (apps::popups); as their handles, the window first.
    fn focused(&self) -> Option<Vec<isize>> {
        let me = std::process::id();
        let front = unsafe { GetForegroundWindow() };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        let window = if !front.is_invalid() && pid != me {
            front
        } else {
            self.apps.windows().into_iter().next()?.hwnd
        };
        Some(std::iter::once(window).chain(apps::popups(window)).map(|h| h.0 as isize).collect())
    }
}

pub fn desktop() -> Arc<dyn Desktop> {
    let input = Arc::new(Input::new());
    ui::init(input.clone());
    Arc::new(WinDesktop { screen: screen::Screen::new(), covered: Mutex::new(None), input, apps: apps::Apps::new(),
                          controls: controls::Controls::new() })
}

/// The agent's own thread, with Kalino's window where the system can show it (shell), watching the user's keys too
/// where it was `started` with them; the app the user opened runs the core on this agent's `port`. Never returns.
pub fn run(agent: Arc<Agent>, started: Started, port: u16) -> ! {
    shell::open(&agent, &started, port);
    ui::run(agent, started.keys)
}

impl Desktop for WinDesktop {
    fn reads_controls(&self) -> bool {
        self.controls.is_some()
    }

    /// A reach that covers the display in use (`whole`) reads the window with the keyboard's focus whole, from any
    /// point, NO_POINT too.
    fn near(&self, x: i32, y: i32, reach: i32, budget: Option<Duration>, whole: bool) -> Option<Value> {
        let _aside = own::aside(&[(x as f64, y as f64)]);    // what is under Kalino's window, where the click goes
        let whole = if whole {
            match self.focused() {
                Some(window) => Some(window),
                None => return Some(crate::controls::near_json(&[], 0.0, false)),
            }
        } else {
            None
        };
        self.controls.as_ref().map(|c| c.near(x, y, reach, budget, whole))
    }

    fn element_at(&self, x: i32, y: i32) -> Option<Value> {
        let _aside = own::aside(&[(x as f64, y as f64)]);
        self.controls.as_ref().map(|c| c.at(x, y))
    }

    fn redraws(&self) -> Option<Arc<Redraws>> {
        None
    }

    fn quiet(&self, on: &Display) -> Option<Region> {
        screen::taskbar(on)                      // its clock ticks, and Kalino's mark moves in it as the user speaks
    }

    fn displays(&self) -> Vec<Display> {
        screen::displays()
    }

    fn front(&self) -> Option<[f64; 4]> {
        self.apps.front()
    }

    fn pointer(&self) -> Option<(f64, f64)> {
        Some(Input::pointer())
    }

    /// While the secure screen is up nothing can be read: then the screen as it was last seen, darkened, and across it
    /// what is up, so that who looks at it waits for the user and goes on once they have answered.
    fn grab(&self, on: &Display) -> Result<Frame, Error> {
        let grabbed = self.screen.grab(on);
        let mut covered = self.covered.lock().unwrap();
        if grabbed.is_err() && access::secure() {
            let shown = match covered.take().filter(|c| (c.width, c.height) == on.pixels()) {
                Some(c) => c,
                None => match self.screen.last(on) {
                    Ok(last) => paint::covered(last, access::SECURE, on.scale),
                    Err(_) => return grabbed,           // no screen to darken either: what the grab met
                },
            };
            return Ok(covered.insert(shown).clone());
        }
        *covered = None;
        grabbed
    }

    fn perform(&self, a: &Action) -> Result<(), Error> {
        let at = a.point();
        let here = || at.unwrap_or_else(Input::pointer);
        // the pointer's work where Kalino's window is, from where the pointer is or to where it goes, goes through it
        let pointing = matches!(a.kind.as_str(), "click" | "mouse_down" | "mouse_up" | "move" | "drag" | "scroll");
        let points = if pointing { vec![here(), Input::pointer()] } else { Vec::new() };
        let _aside = own::aside(&points);
        let hold = keys::combo(&a.string("hold").unwrap_or_default()).0;
        let text = |k: &str| a.string(k).unwrap_or_default();
        match a.kind.as_str() {
            "click" => self.input.click(here(), &text("button"), a.int("count").unwrap_or(1), &hold),
            "mouse_down" | "mouse_up" => self.input.press(here(), a.kind == "mouse_down"),
            "move" => self.input.move_to(here(), 0.15),
            "drag" => self.input.drag(here(), 0.5),
            "keys" => self.input.combo(&text("combo")),
            "key_down" | "key_up" => self.input.key(&text("key"), a.kind == "key_down"),
            "type" => self.input.type_text(&text("text")),
            "scroll" => self.input.scroll(at, a.int("amount").unwrap_or(0), text("axis") == "h", &hold),
            "activate_app" => self.apps.activate(&text("app")),
            "open_with" => self.apps.open(&a.target, &text("app")),
            "press" | "select" | "set_value" => unable("Windows has no element refs yet: click where it is"),
            other => bad(format!("this desktop does not run {other}")),
        }
    }

    fn composed(&self, frame: &Frame, on: &Display, width: usize) -> Result<Frame, Error> {
        self.screen.composed(frame, on, width)
    }

    fn encode(&self, picture: &Frame, format: Format) -> Result<Vec<u8>, Error> {
        encode(picture, format).map_err(Error::Unable)
    }

    fn windows(&self) -> Vec<Value> {
        self.apps.list()
    }

    fn focus(&self) -> (String, String) {
        if let Some(c) = &self.controls {
            c.meet();
        }
        self.apps.focus()
    }

    fn health(&self) -> Json {
        let keys = ui::keys_watched();
        match json!({"platform": "Windows", "apps": true, "permissions": {"screen": true, "input": true, "microphone": true},
                     "missing": [], "keys_watched": keys, "elements": false, "input": "sendinput"}) {
            Value::Object(m) => m,
            _ => Json::new(),
        }
    }

    fn show(&self, what: &Json, on: &Display) {
        ui::show(what, on);
    }

    fn open(&self, url: &str) -> bool {
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
        r.0 as isize > 32
    }

    fn has_microphone(&self) -> bool {
        mic::there()
    }

    fn microphone(&self, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
        mic::stream(take)
    }

    fn has_playing(&self) -> bool {
        true
    }

    fn playing(&self, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Error> {
        playing::stream(take)
    }
}
