//! The agent's window: the page (client/ui) in a web view, and on Linux the tray icon with its menu, held by a library
//! of their own (client/tauri, the shell, built on the system's web view: WebKitGTK on Linux, WebView2 on Windows) that
//! the agent loads as it starts, where the system has what that needs. Without it the agent works as before. What
//! passes between the two is defined here once: two calls into the library (RUN, DO) and one back (Told), each with
//! JSON text; and the library once loaded (Shell), run on a thread of its own. The page itself talks as protocol/ says
//! (crate::bridge).

use crate::hand::MenuState;
use crate::lang;
use crate::mark;
use crate::pose::Pose;
use crate::wire::Json;
use serde_json::{json, Value};
use std::sync::OnceLock;

/// The library's file, beside the agent's program.
pub const LIBRARY: &str = if cfg!(windows) { "kalino_window.dll" } else { "libkalino_window.so" };
/// The library's two calls, by name.
pub const RUN: &str = "kalino_window_run";
pub const DO: &str = "kalino_window_do";

/// RUN: the window made from its setup (`setup`), with the agent's function for what happens there (Told); runs it on
/// the calling thread until the agent quits it: 0, or 1 where it could not be made.
pub type Run = unsafe extern "C" fn(setup: *const u8, len: usize, told: Told) -> i32;
/// DO: what the agent asks of the window (`command`), from any thread, once RUN has begun.
pub type Do = unsafe extern "C" fn(command: *const u8, len: usize);
/// What happens in the window (`happened`), on the window's thread.
pub type Told = extern "C" fn(happened: *const u8, len: usize);

/// The window's class on Windows, which the agent finds its window by: to keep it out of the way of the agent's own
/// clicks, and for a second start of the app to bring it to the front.
pub const CLASS: &str = "KalinoWindow";

/// Where this is set in the agent's environment (to anything but 0), the window on Windows shows in pictures of the
/// screen, the agent's own too, for a picture of the window itself; otherwise it is left out of every one of them, and
/// the model sees what is under it.
pub const IN_PICTURES: &str = "KALINO_WINDOW_IN_PICTURES";

/// Whether the window shows in pictures of the screen, by IN_PICTURES's value where the environment has one.
pub fn in_pictures(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// The library once loaded, by its two calls: the platform's agent finds them (client/linux/src/shell.rs,
/// client/win/src/win/shell.rs), and the window then runs on a thread of its own, in the agent's process.
pub struct Shell {
    run: Run,
    act: Do,
}

static SHELL: OnceLock<Shell> = OnceLock::new();
static TOLD: OnceLock<Box<dyn Fn(Happened) + Send + Sync>> = OnceLock::new();

impl Shell {
    /// The library's two calls, as the platform found them, kept for as long as the agent runs.
    pub fn found(run: Run, act: Do) -> &'static Shell {
        SHELL.get_or_init(|| Shell { run, act })
    }

    /// The library loaded already.
    pub fn loaded() -> Option<&'static Shell> {
        SHELL.get()
    }

    /// The window made from `setup` (setup) and run on a thread of its own; what happens there goes to `told`, on that
    /// thread, and `failed` is called there where it could not be made. Once only.
    pub fn run(&'static self, setup: &Json, told: impl Fn(Happened) + Send + Sync + 'static,
               failed: impl FnOnce() + Send + 'static) {
        if TOLD.set(Box::new(told)).is_err() {
            return;
        }
        let text = serde_json::to_string(setup).unwrap_or_default();
        let _ = std::thread::Builder::new().name("kalino-window".into()).spawn(move || {
            if unsafe { (self.run)(text.as_ptr(), text.len(), told_here) } != 0 {
                failed();
            }
        });
    }

    /// A command for the window (eval, show, hide, menu_now, quit…), from any thread.
    pub fn act(&self, command: &Json) {
        let text = serde_json::to_string(command).unwrap_or_default();
        unsafe { (self.act)(text.as_ptr(), text.len()) }
    }
}

/// What the library tells, on the window's thread (Told).
extern "C" fn told_here(what: *const u8, len: usize) {
    let bytes = unsafe { std::slice::from_raw_parts(what, len) };
    if let (Some(told), Ok(text)) = (TOLD.get(), std::str::from_utf8(bytes)) {
        told(Happened::read(text));
    }
}

/// The two ways the window shows, by the names the page asks for them with (protocol/schema.json, layout): the panel,
/// docked at the right of the screen, and a large window to move and resize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Panel,
    Window,
}

impl Layout {
    pub fn name(self) -> &'static str {
        match self {
            Layout::Panel => "panel",
            Layout::Window => "window",
        }
    }

    pub fn named(name: &str) -> Option<Layout> {
        [Layout::Panel, Layout::Window].into_iter().find(|l| l.name() == name)
    }
}

/// The layout that hides the window behind the island.
pub const TUCKED: &str = "island";

/// The panel's width, as the Mac's (WebPanel.width): the page fills what it is given.
pub const PANEL_WIDTH: f64 = 360.0;

/// The side of the icon the window is given (setup), in pixels, and its colour: Kalino's teal, which shows on a light
/// bar and a dark one.
pub const ICON: u32 = 32;
const TEAL: [u8; 3] = [0x20, 0x9d, 0x93];

/// Kalino's mark in teal, ICON pixels square, as RGBA: the Linux tray's icon and the Windows window's.
pub fn icon() -> Vec<u8> {
    icon_at(ICON)
}

/// Kalino's mark in teal, `size` pixels square, as RGBA.
pub fn icon_at(size: u32) -> Vec<u8> {
    let shape = mark::shape(size as i32, size as i32, &Pose::default());
    shape.cover.iter().flat_map(|&a| [TEAL[0], TEAL[1], TEAL[2], a]).collect()
}

/// The sizes of the icon file, in pixels: those Windows shows a program's icon at (the Start menu, the taskbar, a
/// folder's large icons).
pub const ICO_SIZES: [u32; 5] = [16, 24, 32, 48, 256];

/// The window's icon as a Windows icon file (.ico) at ICO_SIZES, each image a 32-bit bitmap with its alpha: what the
/// Start menu's Kalino shows (client/win/kalino-mark.ico is this, and goes beside the agent; packaging/install.ps1).
pub fn ico() -> Vec<u8> {
    let images: Vec<Vec<u8>> = ICO_SIZES.iter().map(|&size| {
        let rgba = icon_at(size);
        let n = size as usize;
        let mask_row = n.div_ceil(32) * 4;                    // the AND mask, a bit a pixel, rows of whole 32 bits
        let mut image = Vec::with_capacity(40 + n * n * 4 + mask_row * n);
        for v in [40u32, size, size * 2] {                    // BITMAPINFOHEADER: its size, width, height (the mask's too)
            image.extend_from_slice(&v.to_le_bytes());
        }
        image.extend_from_slice(&1u16.to_le_bytes());         // one plane
        image.extend_from_slice(&32u16.to_le_bytes());        // 32 bits a pixel
        image.extend_from_slice(&[0u8; 24]);                  // no compression, and the rest none
        for row in (0..n).rev() {                             // bottom up, BGRA
            for p in rgba[row * n * 4..(row + 1) * n * 4].chunks_exact(4) {
                image.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        image.resize(image.len() + mask_row * n, 0);           // the alpha says what shows
        image
    }).collect();
    let mut out = Vec::new();
    for v in [0u16, 1, ICO_SIZES.len() as u16] {               // ICONDIR: reserved, an icon, how many images
        out.extend_from_slice(&v.to_le_bytes());
    }
    let mut at = 6 + 16 * images.len();
    for (&size, image) in ICO_SIZES.iter().zip(&images) {
        let side = if size >= 256 { 0 } else { size as u8 };   // 256 is written 0
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(image.len() as u32).to_le_bytes());
        out.extend_from_slice(&(at as u32).to_le_bytes());
        at += image.len();
    }
    for image in images {
        out.extend(image);
    }
    out
}

/// The side of the icon file beside the Linux agent, in pixels.
pub const PNG_SIZE: u32 = 256;

/// The window's icon as a PNG file, PNG_SIZE pixels square: what the Linux desktop entry shows (client/linux/
/// kalino-mark.png is this, and goes beside the agent; packaging/install.sh).
pub fn png() -> Vec<u8> {
    kalino_wire::picture::png_rgba(PNG_SIZE, PNG_SIZE, &icon_at(PNG_SIZE)).expect("the icon as PNG")
}

/// Where the window of a layout first opens on a screen's free area (x, y, w, h, from its top left): the panel at its
/// right, seven tenths of it high, a tenth down; the large window in its middle, 820 by 720 at most. As the Mac's.
pub fn placed(layout: Layout, (x, y, w, h): (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    match layout {
        Layout::Panel => (x + w - PANEL_WIDTH - 16.0, y + h * 0.1, PANEL_WIDTH, h * 0.7),
        Layout::Window => {
            let (ww, wh) = (820f64.min(w - 80.0), 720f64.min(h - 80.0));
            (x + (w - ww) / 2.0, y + (h - wh) / 2.0, ww, wh)
        }
    }
}

/// The window's setup, for RUN: the page's folder and the script that makes window.kalino in it (bridge::host), the
/// title, the layout it shows in first and whether it shows at once, the tray's menu (menu) and its icon (RGBA pixels,
/// `size` by `size`). The page is served as bridge says (SCHEME, PAGE, PAGE_POLICY).
pub fn setup(folder: &str, script: &str, layout: Layout, shown: bool, menu: Vec<Value>, icon: &[u8], size: u32)
    -> Json {
    obj(json!({"folder": folder, "script": script, "title": "Kalino", "layout": layout.name(), "shown": shown,
               "menu": menu, "icon": {"size": size, "rgba": hex(icon)}}))
}

/// What the agent asks of the window (DO): a script run in the page; show it in a layout; hide it; minimize it; move it
/// with the pointer (drag); the system's folder chooser for a setting; the tray's menu as it is now; quit.
pub fn eval(script: &str) -> Json {
    obj(json!({"eval": script}))
}

/// A script run in the island's page.
pub fn eval_island(script: &str) -> Json {
    obj(json!({"eval": script, "in": ISLAND}))
}

/// The island's page: index.html#island.
pub const ISLAND: &str = "island";

/// The window shown in a layout, for the user to work in; `quiet`, without taking the keyboard from the app they work
/// in (the conversation's first line opens it so).
pub fn show(layout: Layout, quiet: bool) -> Json {
    obj(json!({"show": layout.name(), "quiet": quiet}))
}

pub fn hide() -> Json {
    obj(json!({"hide": true}))
}

/// The window minimized to the taskbar: shown again (show) from the tray, or from the taskbar.
pub fn minimize() -> Json {
    obj(json!({"minimize": true}))
}

/// The window moved with the pointer while its button is down, as a title bar moves one.
pub fn drag() -> Json {
    obj(json!({"drag": true}))
}

/// The system's folder chooser over the window, for the folder setting `name`, opened at `at` ("" for where the
/// chooser likes): the folder chosen comes back as Happened::Chosen.
pub fn choose_folder(name: &str, at: &str) -> Json {
    obj(json!({"folder": {"name": name, "at": at}}))
}

pub fn menu_now(menu: Vec<Value>) -> Json {
    obj(json!({"menu": menu}))
}

pub fn quit() -> Json {
    obj(json!({"quit": true}))
}

/// What happens in the window (Told), as the agent reads it.
#[derive(Debug, PartialEq)]
pub enum Happened {
    Page(String),                               // what the page sent (bridge::route reads it)
    Loaded,                                     // the page has loaded (again)
    Unloading,                                  // the page is going: it loads again
    IslandLoaded,                               // the island's page has loaded (again)
    IslandUnloading,                            // the island's page is going
    Menu(String),                               // a tray menu item picked, by its id
    Hidden,                                     // the user closed the window: it is hidden
    Chosen(String, String),                     // a folder chosen for a setting (choose_folder): its name, the folder
    Nothing,
}

impl Happened {
    /// The JSON text the library tells it with.
    pub fn text(&self) -> String {
        match self {
            Happened::Page(t) => json!({"page": t}),
            Happened::Loaded => json!({"loaded": true}),
            Happened::Unloading => json!({"unloading": true}),
            Happened::IslandLoaded => json!({"island": "loaded"}),
            Happened::IslandUnloading => json!({"island": "unloading"}),
            Happened::Menu(id) => json!({"menu": id}),
            Happened::Hidden => json!({"hidden": true}),
            Happened::Chosen(name, folder) => json!({"chosen": {"name": name, "folder": folder}}),
            Happened::Nothing => json!({}),
        }.to_string()
    }

    pub fn read(text: &str) -> Happened {
        let Ok(Value::Object(m)) = serde_json::from_str::<Value>(text) else { return Happened::Nothing };
        if let Some(t) = m.get("page").and_then(Value::as_str) {
            Happened::Page(t.into())
        } else if m.contains_key("loaded") {
            Happened::Loaded
        } else if m.contains_key("unloading") {
            Happened::Unloading
        } else if let Some(i) = m.get("island").and_then(Value::as_str) {
            if i == "loaded" { Happened::IslandLoaded } else { Happened::IslandUnloading }
        } else if let Some(id) = m.get("menu").and_then(Value::as_str) {
            Happened::Menu(id.into())
        } else if m.contains_key("hidden") {
            Happened::Hidden
        } else if let Some(c) = m.get("chosen") {
            let field = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            Happened::Chosen(field("name"), field("folder"))
        } else {
            Happened::Nothing
        }
    }
}

/// The tray menu's items, by their ids (Happened::Menu).
pub mod item {
    pub const SETTINGS: &str = "settings";
    pub const ALWAYS: &str = "always";
    pub const STOP: &str = "stop";
    pub const SHOW: &str = "show";
    pub const UPDATE: &str = "update";
    pub const QUIT: &str = "quit";
}

/// The tray's menu as things stand (`s`), with the window shown or not: Settings…, how things stand (a line to read),
/// listening all the time, stopping what is under way, the window, updating (as the core words it, a line to read
/// where picking it does nothing) and quitting; each {"id", "label"}, with
/// "checked" for one that is on or off, no id for the line to read, and {"separator": true} between groups. The lines
/// are the Mac's menu bar's.
pub fn menu(s: &MenuState, shown: bool) -> Vec<Value> {
    let tr = |line: &str| lang::tr(line, &[]);
    let between = json!({"separator": true});
    let (update, pick) = s.update_item();
    vec![
        json!({"id": item::SETTINGS, "label": tr("Settings…")}),
        json!({"label": s.line()}),
        between.clone(),
        json!({"id": item::ALWAYS, "label": tr("Always listen"), "checked": s.always}),
        json!({"id": item::STOP, "label": tr("Stop")}),
        between.clone(),
        json!({"id": item::SHOW, "label": tr(if shown { "Hide window" } else { "Show window" })}),
        between,
        if pick { json!({"id": item::UPDATE, "label": update}) } else { json!({"label": update}) },
        json!({"id": item::QUIT, "label": tr("Quit Kalino")}),
    ]
}

fn obj(v: Value) -> Json {
    match v {
        Value::Object(m) => m,
        _ => Json::new(),
    }
}

/// Bytes as hexadecimal text, two digits each.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hexadecimal text as bytes; None for text that is not.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
#[path = "../../../tests/rust/window.rs"]
mod tests;
