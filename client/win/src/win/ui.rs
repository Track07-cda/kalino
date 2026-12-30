//! What the user sees and does on the agent's own thread, the one with the message loop: the overlay (a status
//! line at the top, a ring where the agent is about to act, a subtitle at the bottom with the words heard; with the
//! island, the status line and the words heard are the island's, and the overlay has the ring alone), the
//! tray icon and its menu; and on a thread of their own the low-level hooks on the user's hand (their mouse moves and
//! clicks, and unless --no-keys their keys too, the key they tap to be heard and Esc). The user is heard all the time
//! from the start, as the setting has it, as on a Mac: a tap on the key or a click on the tray icon hears nothing at
//! all, the next hears them again, and two quickly hear them all the time. The overlay lets every click through and
//! is left out of the agent's own picture. The tray's menu is the window's side's (crate::app: window::menu, the Mac's
//! menu bar's), with the keys' own items where the keys are watched; what the core shows goes to that side too, for
//! the window, whose settings change the keys here too (App::changes_keys).

use super::board;
use super::input::{masked, Input, MARK};
use super::own;
use super::paint::{lettered, put, text_width};
use super::screen::{pixels_of, scale, Dib};
use crate::display::Display;
use crate::agent::Agent;
use crate::app::App;
use crate::bridge;
use crate::canvas::lay;
use crate::hand::{Chord, CoreState, Outcome, Taps, TriggerKey, RIGHT_CTRL};
use crate::keys;
use crate::lang;
use crate::pose;
use crate::settings::{self, Settings};
use crate::signal;
use crate::tray::{Look, TrayMark};
use crate::window::{item, Happened};
use crate::wire::{epoch, monotonic, Json};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_REFRESH: u32 = WM_APP + 2;
const WM_TAPPED: u32 = WM_APP + 3;      // the trigger key, once or (wParam 1) twice quickly
const WM_ESCAPE: u32 = WM_APP + 4;
const WM_CAPTURED: u32 = WM_APP + 5;
const WM_SHOWN: u32 = WM_APP + 6;
const WM_VOICE: u32 = WM_APP + 7;       // the user speaks

/// The ids of the keys' own items in the tray's menu (window::menu has the rest).
const CHANGE_KEYS: &str = "keys";
const RESET_KEYS: &str = "reset keys";

const MOVE: usize = 1;              // the tray window's timer: the mark may look different

const LINE_STAYS: f64 = 3.0;        // seconds a status line stays, but for acting and choosing
const RING_STAYS: f64 = 1.5;
const CAPTION_STAYS: f64 = 4.0;     // seconds the subtitle stays after the last words came
const MOVED: f64 = 3.0;             // logical units the pointer may be from where the last action left it
const EVERY: f64 = 0.03;            // a moving pointer counts at most this often

#[derive(Default)]
struct Shown {
    line: String,
    line_until: Option<f64>,        // None: stays
    ring: Option<(f64, f64)>,
    ring_until: f64,
    caption: String,
    caption_until: f64,
}

pub struct Ui {
    input: Arc<Input>,
    agent: OnceLock<Arc<Agent>>,
    shown: Mutex<Shown>,
    on: Mutex<Option<Display>>,     // the display the overlay covers: the one in use
    trigger: Mutex<TriggerKey>,
    clicks: Mutex<Taps>,            // on the tray icon
    settings: Mutex<Settings>,
    app: OnceLock<Arc<App>>,        // the window's side
    items: Mutex<Vec<Value>>,       // the tray's menu as the window's side last gave it (window::menu)
    windowed: AtomicBool,           // the window is there: its library loaded, and made
    last_move: Mutex<f64>,
    keys_watched: AtomicBool,
    tray: AtomicIsize,
    overlay: AtomicIsize,
}

static UI: OnceLock<Ui> = OnceLock::new();

fn settings_file() -> std::path::PathBuf {
    crate::place::home().join(crate::folder::WINDOW)
}

pub fn init(input: Arc<Input>) {
    let s = Settings::load(&settings_file());
    let _ = UI.set(Ui { input, agent: OnceLock::new(), shown: Mutex::new(Shown::default()), on: Mutex::new(None),
                        trigger: Mutex::new(TriggerKey::new(&s.trigger)), clicks: Mutex::new(Taps::default()),
                        settings: Mutex::new(s), app: OnceLock::new(), items: Mutex::new(Vec::new()),
                        windowed: AtomicBool::new(false),
                        last_move: Mutex::new(0.0), keys_watched: AtomicBool::new(false), tray: AtomicIsize::new(0),
                        overlay: AtomicIsize::new(0) });
}

/// The window's side (shell::open), once it is made: the core's messages go to it, and the tray's menu is its.
pub fn hold(app: Arc<App>) {
    if let Some(u) = UI.get() {
        let _ = u.app.set(app);
    }
}

pub fn app() -> Option<&'static Arc<App>> {
    UI.get()?.app.get()
}

/// The tray's menu as the window's side has it now (window::menu), for the next time it is opened; from any thread.
pub fn menu_now(items: Vec<Value>) {
    if let Some(u) = UI.get() {
        *u.items.lock().unwrap_or_else(PoisonError::into_inner) = items;
    }
}

/// Whether the window is there (shell): without it, the tray's menu has none of the window's items.
pub fn windowed(on: bool) {
    if let Some(u) = UI.get() {
        u.windowed.store(on, Ordering::Relaxed);
    }
}

/// Kalino quits: its icon taken out of the tray first, which would stay there until the pointer went over it.
pub fn quit() -> ! {
    if let Some(u) = UI.get() {
        let hwnd = HWND(u.tray.load(Ordering::Relaxed) as *mut _);
        let data = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1,
                                     ..Default::default() };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }
    crate::place::log("quit");
    std::process::exit(0);
}

fn ui() -> &'static Ui {
    UI.get().expect("ui::init first")
}

pub fn keys_watched() -> bool {
    UI.get().map_or(false, |u| u.keys_watched.load(Ordering::Relaxed))
}

fn post(to: &AtomicIsize, msg: u32, w: usize) {
    let h = to.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(w), LPARAM(0));
        }
    }
}

/// The overlay, over the display in use (`on`): {"status", "label", "ring": [x, y], "box": [x, y, w, h]} in pixels of
/// the virtual screen; {} clears; {"caption"} alone sets the subtitle and leaves the rest as it is. With the window
/// (the island), the ring alone. From any thread.
pub fn show(what: &Json, on: &Display) {
    let Some(u) = UI.get() else { return };
    *u.on.lock().unwrap_or_else(PoisonError::into_inner) = Some(on.clone());
    if let Some(app) = u.app.get() {
        app.show(what);                             // for the window (listening all the time is done there)
    }
    if what.contains_key("config") {
        took_config(u, what);                       // Kalino's settings: the keys
        return;
    }
    if what.contains_key("chat") || what.contains_key("providers") || what.contains_key("download") {
        return;                                     // the window's alone
    }
    let island = u.windowed.load(Ordering::Relaxed);
    let now = monotonic();
    {
        let mut s = u.shown.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(text) = what.get("caption").and_then(Value::as_str) {
            s.caption = if island { String::new() } else { text.to_string() };
            s.caption_until = now + CAPTION_STAYS;
            if what.len() == 1 {
                drop(s);
                post(&u.overlay, WM_SHOWN, 0);
                return;
            }
        } else if what.is_empty() {
            s.caption.clear();
        }
        let status = what.get("status").and_then(Value::as_str).unwrap_or("");
        let label = what.get("label").and_then(Value::as_str).unwrap_or("");
        let state = what.get("state").and_then(Value::as_str).unwrap_or("");
        s.line = if island || (CoreState::idle(state) && label.is_empty()) { String::new() } else {
            [status, label].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(&lang::tr(": ", &[]))
        };
        let acting = CoreState::acts(state);
        s.line_until = if !s.line.is_empty() && !acting { Some(now + LINE_STAYS) } else { None };
        let num = |k: &str| what.get(k).and_then(Value::as_array).map_or(vec![], |a| a.iter().filter_map(Value::as_f64).collect::<Vec<f64>>());
        let (ring, boxed) = (num("ring"), num("box"));
        s.ring = if ring.len() == 2 { Some((ring[0], ring[1])) } else if boxed.len() == 4 {
            Some((boxed[0] + boxed[2] / 2.0, boxed[1] + boxed[3] / 2.0))
        } else { None };
        s.ring_until = now + RING_STAYS;
    }
    post(&u.overlay, WM_SHOWN, 0);
}

fn caption(text: &str) {
    let mut m = Json::new();
    m.insert("caption".into(), json!(text));
    let Some(on) = ui().on.lock().unwrap_or_else(PoisonError::into_inner).clone().or_else(primary) else { return };
    show(&m, &on);
}

/// The primary monitor, as a display.
fn primary() -> Option<Display> {
    super::screen::displays().into_iter().find(|d| d.main)
}

// ------------------------------------------------------------------ drawing

/// A ring of `radius` and `width` pixels round (cx, cy), in system blue.
fn ring(canvas: &mut [u8], cw: i32, ch: i32, cx: f64, cy: f64, radius: f64, width: f64) {
    let reach = (radius + width) as i32 + 2;
    for y in (cy as i32 - reach).max(0)..(cy as i32 + reach).min(ch) {
        for x in (cx as i32 - reach).max(0)..(cx as i32 + reach).min(cw) {
            let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
            let a = (width / 2.0 + 0.5 - (d - radius).abs()).clamp(0.0, 1.0);
            if a > 0.0 {
                let o = ((y * cw + x) * 4) as usize;
                canvas[o..o + 4].copy_from_slice(&[(255.0 * a) as u8, (122.0 * a) as u8, 0, (255.0 * a) as u8]);
            }
        }
    }
}

/// What the overlay shows: its box on the screen, its scale, the status line, the ring and the subtitle.
#[derive(Clone, PartialEq)]
struct Drawn {
    at: (i32, i32, i32, i32),
    scale: f64,
    line: String,
    ring: Option<(f64, f64)>,
    caption: String,
}

thread_local! {
    static CANVAS: std::cell::RefCell<Option<Dib>> = const { std::cell::RefCell::new(None) };
    static DRAWN: std::cell::RefCell<Option<Drawn>> = const { std::cell::RefCell::new(None) };
}

/// The overlay drawn anew where what it shows has changed since it was last drawn; on the agent's thread.
fn render(hwnd: HWND) {
    let u = ui();
    let now = monotonic();
    let Some(on) = u.on.lock().unwrap_or_else(PoisonError::into_inner).clone().or_else(primary) else { return };
    let (ox, oy, w, h) = pixels_of(&on);
    let s = on.scale;
    let (line, ring_at, cap) = {
        let mut sh = u.shown.lock().unwrap_or_else(PoisonError::into_inner);
        if sh.line_until.map_or(false, |t| now >= t) {
            sh.line.clear();
            sh.line_until = None;
        }
        if now >= sh.ring_until {
            sh.ring = None;
        }
        if now >= sh.caption_until {
            sh.caption.clear();
        }
        (sh.line.clone(), sh.ring, sh.caption.clone())
    };
    let drawn = Drawn { at: (ox, oy, w, h), scale: s, line: line.clone(), ring: ring_at, caption: cap.clone() };
    if DRAWN.with(|d| d.borrow().as_ref() == Some(&drawn)) {
        return;
    }
    CANVAS.with(|c| {
        let mut c = c.borrow_mut();
        if c.as_ref().map_or(true, |d| d.w != w || d.h != h) {
            *c = None;
            *c = Dib::new(w, h).ok();
        }
        unsafe {
            let mut r = RECT::default();
            let found = GetWindowRect(hwnd, &mut r).is_ok();
            if !found || (r.left, r.top, r.right - r.left, r.bottom - r.top) != (ox, oy, w, h) {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), ox, oy, w, h, SWP_NOACTIVATE);
            }
        }
        let Some(d) = c.as_mut() else { return };
        let px = d.pixels_mut();
        px.fill(0);
        let k = |v: f64| (v * s).round() as i32;
        if !line.is_empty() {
            let size = k(15.0);
            let mut text = line.clone();
            while text_width(&text, size) > w * 4 / 5 && text.chars().count() > 2 {
                text = text.chars().take(text.chars().count() - 2).collect::<String>() + "…";
                text = text.replacen("……", "…", 1);
            }
            if let Some(l) = lettered(&text, size, (k(12.0), k(6.0))) {
                lay(px, w, h, &l, (w - l.w) / 2, k(36.0), k(8.0));
            }
        }
        if !cap.is_empty() {
            let size = k(22.0);
            let mut text = cap.clone();
            let mut cut = false;
            while text_width(&text, size) > w * 3 / 4 && text.chars().count() > 1 {
                text = text.chars().skip(2).collect();     // a long sentence shows its latest words
                cut = true;
            }
            if cut {
                text = format!("…{text}");
            }
            if let Some(l) = lettered(&text, size, (k(16.0), k(8.0))) {
                lay(px, w, h, &l, (w - l.w) / 2, h - k(90.0) - l.h, k(10.0));
            }
        }
        if let Some((x, y)) = ring_at {
            ring(px, w, h, x - ox as f64, y - oy as f64, 18.0 * s, 3.0 * s);
        }
        put(hwnd, d, (ox, oy));
        DRAWN.with(|d| *d.borrow_mut() = Some(drawn));
    });
}

// ------------------------------------------------------------------ the tray icon

/// An icon of `n` by `n` pixels, BGRA with the colour not multiplied by the alpha.
fn icon(px: &[u8], n: i32) -> HICON {
    unsafe {
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: n,
            biHeight: -n, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return HICON::default() };
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
        let mask = CreateBitmap(n, n, 1, 1, None);
        let ii = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let h = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        h
    }
}

fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0u16; N];
    for (i, u) in text.encode_utf16().take(N - 1).enumerate() {
        out[i] = u;
    }
    out
}

/// Whether the user has the taskbar light (Settings, Personalisation, Colours).
fn light_taskbar() -> bool {
    let (mut light, mut size) = (0u32, std::mem::size_of::<u32>() as u32);
    let read = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                     w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut light as *mut u32 as *mut _),
                     Some(&mut size))
    };
    read.is_ok() && light != 0
}

/// Whether the user has Windows show no animations (Settings, Accessibility, Visual effects).
fn less_motion() -> bool {
    let mut moves = TRUE;
    let read = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut moves as *mut _ as *mut _),
                              SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    read.is_ok() && !moves.as_bool()
}

/// How loud the user is; None while no core hears them, and the mark rests.
fn heard(agent: &Agent) -> Option<f64> {
    let s = agent.menu_state();
    (s.hears() && s.connected).then(|| agent.loudness.now())
}

/// The tray icon as the taskbar has it.
struct Tray {
    mark: TrayMark,
    look: Look,
    icon: HICON,
    due: f64,                       // when the mark is looked at next
}

thread_local! {
    static TRAY: std::cell::RefCell<Option<Tray>> = const { std::cell::RefCell::new(None) };
}

impl Tray {
    /// The mark as it stands now, handed to the taskbar when it looks different or its words (`tip`) are to change, and
    /// looked at again when it next may look different.
    fn show(&mut self, hwnd: HWND, how: NOTIFY_ICON_MESSAGE, tip: Option<&str>, heard: Option<f64>) {
        let now = monotonic();
        let made = self.mark.step(now, self.look, heard).map(|px| icon(px, self.look.size));
        let rest = heard.map(|_| self.mark.rest(now));
        self.due = rest.map_or(f64::INFINITY, |r| now + r);
        unsafe {
            match rest {
                Some(r) => { SetTimer(Some(hwnd), MOVE, (r * 1000.0) as u32, None); }
                None => { let _ = KillTimer(Some(hwnd), MOVE); }
            }
        }
        if made.is_none() && tip.is_none() {
            return;
        }
        let data = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | if tip.is_some() { NIF_TIP } else { NOTIFY_ICON_DATA_FLAGS(0) },
            uCallbackMessage: WM_TRAY, hIcon: made.unwrap_or(self.icon), szTip: wide(tip.unwrap_or("")), ..Default::default() };
        unsafe {
            let _ = Shell_NotifyIconW(how, &data);
        }
        if let Some(new) = made {
            let old = std::mem::replace(&mut self.icon, new);
            if !old.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(old);
                }
            }
        }
    }
}

/// The tray icon and its words as things stand, added or shown anew.
fn tray(hwnd: HWND, add: bool) {
    let Some(agent) = ui().agent.get() else { return };
    let s = agent.menu_state();
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, (scale() * 96.0) as u32) }.max(16);
    let look = Look { size, light: light_taskbar(), connected: s.connected, still: less_motion() };
    TRAY.with(|t| match t.try_borrow_mut() {
        Ok(mut t) => {
            let t = t.get_or_insert_with(|| Tray { mark: TrayMark::new((epoch() * 1e6) as u64), look,
                                                   icon: HICON::default(), due: f64::INFINITY });
            t.look = look;
            let tip = lang::tr("Kalino: {line}", &[("line", &s.line())]);
            t.show(hwnd, if add { NIM_ADD } else { NIM_MODIFY }, Some(&tip), heard(agent));
        }
        // Come in while the taskbar takes an icon (a message sent to this window is handled then): done after it.
        Err(_) => post(&ui().tray, WM_REFRESH, 0),
    });
}

/// The mark looked at again: when it is due, or at a voice while it keeps still until its next glance.
fn moved(hwnd: HWND, voice: bool) {
    let Some(agent) = ui().agent.get() else { return };
    TRAY.with(|t| {
        if let Some(t) = t.try_borrow_mut().ok().as_mut().and_then(|t| t.as_mut()) {
            if !voice || t.due - monotonic() > 1.0 / pose::FPS {
                t.show(hwnd, NIM_MODIFY, None, heard(agent));
            }
        }
    });
}

/// Kalino's settings as the core keeps them (config): the keys tapped to be heard, done here (listening all the time
/// is the window's side's: App::show). What an older agent's file kept of them goes to the core once, where the core
/// has them at their defaults.
fn took_config(u: &Ui, what: &Json) {
    let keys = settings::keys_in(what);
    if !keys.is_empty() {
        u.trigger.lock().unwrap_or_else(PoisonError::into_inner).set(&keys);
    }
    let older = {
        let mut s = u.settings.lock().unwrap_or_else(PoisonError::into_inner);
        if !keys.is_empty() {
            s.trigger = keys;
        }
        if u.agent.get().is_some() { std::mem::take(&mut s.older) } else { Json::new() }
    };
    said_keys();
    let Some(agent) = u.agent.get() else { return };
    if !older.is_empty() {
        for (name, value) in older {
            if bridge::at_default(what, &name) {
                agent.inbox.post(bridge::configure(&name, value));
            }
        }
        u.settings.lock().unwrap_or_else(PoisonError::into_inner).save(&settings_file());
    }
}

/// A setting of the core's changed here (the keys, listening all the time): for the core to keep, which says it back.
fn keep_in_core(name: &str, value: Value) {
    if let Some(agent) = ui().agent.get() {
        agent.inbox.post(bridge::configure(name, value));
    }
}

fn key_names() -> String {
    let codes = ui().settings.lock().unwrap_or_else(PoisonError::into_inner).trigger.clone();
    match Chord::of(&codes) {
        Some(chord) => chord.name(),
        None => codes.iter().map(|&c| keys::display_name(c)).collect::<Vec<_>>().join(&lang::tr(" or ", &[])),
    }
}

/// The keys by their names, to the window (its settings show them so), where they are watched; none where they are
/// not (--no-keys, or the hook could not be set), and the window lists no shortcut.
fn said_keys() {
    if let Some(app) = app() {
        app.set_keys(&if keys_watched() { key_names() } else { String::new() });
    }
}

/// Whether the user is heard for this request, said on the screen.
fn said_listening(agent: &Agent) {
    let s = agent.menu_state();
    caption(&if !s.listening { String::new() } else if s.connected {
        lang::tr("Listening…", &[])
    } else {
        lang::tr("Not connected", &[])
    });
}

fn listen(on: bool) {
    let Some(agent) = ui().agent.get() else { return };
    agent.ear.set_listening(on);
    said_listening(agent);
}

/// The user chose to be heard all the time, or not to be: kept by the core for the next start, and said on the screen.
fn chose_always(on: bool) {
    keep_in_core(bridge::ALWAYS_LISTEN, json!(on));
    caption(&match on {
        false => lang::tr("Always listen: off", &[]),
        true => lang::tr("Always listen: on", &[]),
    });
}

/// The trigger key tapped or the tray icon clicked, once or twice quickly (Ear::tapped).
fn tapped(twice: bool) {
    let Some(agent) = ui().agent.get() else { return };
    if agent.ear.tapped(twice) {
        chose_always(true);
    } else {
        said_listening(agent);
    }
}

/// The next key the user presses taken as the shortcut (WM_CAPTURED): the tray's Change shortcut…, and the settings'
/// Change in the window. From any thread.
fn change_keys() {
    caption(&lang::tr("Press a new shortcut", &[]));
    ui().trigger.lock().unwrap_or_else(PoisonError::into_inner).capturing = true;
}

fn set_keys(codes: Vec<u16>) {
    ui().trigger.lock().unwrap_or_else(PoisonError::into_inner).set(&codes);
    ui().settings.lock().unwrap_or_else(PoisonError::into_inner).trigger = codes.clone();
    keep_in_core(bridge::LISTEN_KEY, json!(codes));
    caption(&lang::tr("Shortcut: {keys}", &[("keys", &key_names())]));
    said_keys();
}

/// The tray's menu: the window's side's items (window::menu), with the keys' own where they are watched (which they
/// are, how to change them, and the default back) before checking for updates; without a window, none of its items.
fn items() -> Vec<Value> {
    let windowed = ui().windowed.load(Ordering::Relaxed);
    let mut items: Vec<Value> = ui().items.lock().unwrap_or_else(PoisonError::into_inner).iter()
        .filter(|i| windowed || ![item::SETTINGS, item::SHOW].contains(&i["id"].as_str().unwrap_or(""))).cloned()
        .collect();
    if keys_watched() {
        let at = items.iter().position(|i| i["id"] == item::UPDATE).unwrap_or(items.len());
        let own = [json!({"label": lang::tr("Shortcut: {keys}", &[("keys", &key_names())])}),
                   json!({"id": CHANGE_KEYS, "label": lang::tr("Change shortcut…", &[])}),
                   json!({"id": RESET_KEYS, "label": lang::tr("Reset shortcut", &[])}),
                   json!({"separator": true})];
        items.splice(at..at, own);
    }
    items
}

fn menu(hwnd: HWND) {
    let items = items();
    let picked = unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for (n, i) in items.iter().enumerate() {
            let label = HSTRING::from(i["label"].as_str().unwrap_or(""));
            let _ = match (i["id"].as_str(), i["checked"].as_bool()) {
                _ if i.get("separator").is_some() => AppendMenuW(m, MF_SEPARATOR, 0, None),
                (Some(_), on) => AppendMenuW(m, MF_STRING | if on == Some(true) { MF_CHECKED } else { MF_UNCHECKED },
                                             n + 1, &label),
                (None, _) => AppendMenuW(m, MF_STRING | MF_GRAYED, 0, &label),
            };
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None).0 as usize;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        id.checked_sub(1).and_then(|n| items.get(n)).and_then(|i| i["id"].as_str()).map(str::to_string)
    };
    match picked.as_deref() {
        Some(CHANGE_KEYS) => change_keys(),
        Some(RESET_KEYS) => set_keys(vec![RIGHT_CTRL]),
        Some(id) => {
            if let Some(app) = app() {
                app.happened(Happened::Menu(id.to_string()));
            }
        }
        None => {}
    }
}

static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static OPENED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static QUITTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A callback's work, kept from unwinding into Windows: a panic in it is logged, and `instead` comes back.
fn guarded<T>(what: &str, instead: T, work: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
        crate::place::log(&format!("{what} panicked; it goes on"));
        instead
    })
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    guarded("the tray's window", LRESULT(0), || tray_message(hwnd, msg, w, l))
}

fn tray_message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let event = (l.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP {
                menu(hwnd);
            } else if event == WM_LBUTTONUP {               // a double click is two of these
                let click = ui().clicks.lock().unwrap_or_else(PoisonError::into_inner).tap(monotonic());
                tapped(click == Outcome::Twice);
            }
        }
        WM_REFRESH | WM_SETTINGCHANGE | WM_DISPLAYCHANGE => tray(hwnd, false),    // the taskbar's colour and size too
        WM_TIMER if w.0 == MOVE => moved(hwnd, false),
        WM_VOICE => moved(hwnd, true),
        WM_TAPPED => {
            if w.0 == 2 {                               // a shortcut of Alt or Win with a key: their release masked
                masked();
            }
            tapped(w.0 == 1);
        }
        WM_ESCAPE => {
            if ui().agent.get().map_or(false, |a| a.ear.listening()) {
                listen(false);
            }
        }
        WM_CAPTURED => {
            let codes = std::mem::take(&mut *CAPTURED.lock().unwrap_or_else(PoisonError::into_inner));
            match codes[..] {
                [] => {}
                [0x1B] => caption(""),
                [vk] if TriggerKey::typing(vk) => {
                    caption(&lang::tr("{key} can't be a shortcut", &[("key", &keys::display_name(vk))]));
                }
                _ if Chord::of(&codes).is_some_and(|c| c.types()) => {
                    let name = Chord::of(&codes).map(|c| c.name()).unwrap_or_default();
                    caption(&lang::tr("{key} can't be a shortcut", &[("key", &name)]));
                }
                _ => set_keys(codes),
            }
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => tray(hwnd, true),
        m if m != 0 && m == OPENED.load(Ordering::Relaxed) => {
            if let Some(app) = app() {
                app.open(None);
            }
        }
        m if m != 0 && m == QUITTED.load(Ordering::Relaxed) => match app() {
            Some(app) => app.quit(),
            None => quit(),
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    LRESULT(0)
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    guarded("the overlay", LRESULT(0), || match msg {
        WM_SHOWN | WM_TIMER | WM_DISPLAYCHANGE => {
            if msg == WM_DISPLAYCHANGE {
                DRAWN.with(|d| *d.borrow_mut() = None);
            }
            render(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    })
}

// ------------------------------------------------------------------ the user's hand

/// The keys the capture took (TriggerKey's Captured), for the tray's thread to make the shortcut (WM_CAPTURED).
static CAPTURED: Mutex<Vec<u16>> = Mutex::new(Vec::new());

unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let kept = code == HC_ACTION as i32 && guarded("the keyboard hook", false, || {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        let (vk, down) = (k.vkCode as u16, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN));
        hooked(vk, down);
        k.dwExtraInfo != MARK && seen_key(vk, down)
    });
    if kept {
        return LRESULT(1);                              // the shortcut's key: not the app's in front
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// How long after the hook saw a key its copy from the window may come.
const COPY_WITHIN: f64 = 0.5;

/// The keys the hook saw lately, the agent's own too (key, down, when, whether the window's copy of it came): each one
/// stands for one copy from the window (key_in_window), never for a second press.
static HOOKED: Mutex<Vec<(u16, bool, f64, bool)>> = Mutex::new(Vec::new());

fn hooked(vk: u16, down: bool) {
    let mut h = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    if down && h.iter().rev().find(|r| r.0 == vk).is_some_and(|r| r.1) {
        return;                                         // held down: a repeat, which the window does not send
    }
    h.push((vk, down, monotonic(), false));
    if h.len() > 16 {
        h.remove(0);
    }
}

/// A key pressed in Kalino's own window, as its page saw it: the hook misses keys typed there once the window is in
/// front, so one it has not seen goes as the hook's would; the copy of one it saw is taken once, as the hook took it.
fn key_in_window(code: &str, down: bool) {
    let Some(vk) = keys::vk_of_code(code) else { return };
    let now = monotonic();
    {
        let mut h = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(r) = h.iter_mut().find(|r| r.0 == vk && r.1 == down && !r.3 && now - r.2 < COPY_WITHIN) {
            r.3 = true;
            return;
        }
    }
    seen_key(vk, down);
}

/// A key pressed or let go, as the hook saw it; whether it is the shortcut's own, kept from the app in front.
fn seen_key(vk: u16, down: bool) -> bool {
    let u = ui();
    let Some(agent) = u.agent.get() else { return false };
    let now = monotonic();
    let (outcome, repeat) = {
        let mut t = u.trigger.lock().unwrap_or_else(PoisonError::into_inner);
        if down {
            t.let_go(board::down);
        }
        let repeat = down && t.repeating(vk);
        (if down { t.key_down(vk, now) } else { t.key_up(vk, now) }, repeat)
    };
    match outcome {
        Outcome::Fired => post(&u.tray, WM_TAPPED, 0),
        Outcome::Twice => post(&u.tray, WM_TAPPED, 1),
        Outcome::Chord => {                             // masked on the tray's thread, not in the hook
            let mask = u.trigger.lock().unwrap_or_else(PoisonError::into_inner).chord.as_ref()
                .is_some_and(|c| c.mods.iter().any(|&m| matches!(m, 0x12 | 0x5B)));
            post(&u.tray, WM_TAPPED, if mask { 2 } else { 0 });
            return true;
        }
        Outcome::Swallowed => return true,
        Outcome::Captured(codes) => {
            *CAPTURED.lock().unwrap_or_else(PoisonError::into_inner) = codes;
            post(&u.tray, WM_CAPTURED, 0);
        }
        Outcome::Mine => {}
        Outcome::None => {
            if !down || repeat || keys::is_modifier_vk(vk) {
                return false;                           // a modifier alone changes nothing on the screen
            }
            if vk == 0x1B {
                agent.hand.escaped(now);
                post(&u.tray, WM_ESCAPE, 0);
            } else if !own::in_front() {                // typing in Kalino's window is not the user's hand on the work
                agent.hand.moved(true);
            }
        }
    }
    false
}

unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        guarded("the mouse hook", (), || {
            let m = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
            if m.dwExtraInfo != MARK {
                seen_mouse(w.0 as u32, m.pt);
            }
        });
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

fn seen_mouse(event: u32, pt: POINT) {
    let u = ui();
    let Some(agent) = u.agent.get() else { return };
    if own::contains(pt.x, pt.y) {
        return;                                     // moving and clicking on Kalino's window is not the user's hand on
    }                                               // the agent's work
    match event {
        WM_MOUSEMOVE => {
            let now = monotonic();
            {
                let mut last = u.last_move.lock().unwrap_or_else(PoisonError::into_inner);
                if now - *last < EVERY {
                    return;
                }
                let (x, y, near) = (pt.x as f64, pt.y as f64, MOVED * scale());
                let left = u.input.placed();
                if (x - left.0).abs() <= near && (y - left.1).abs() <= near {
                    return;
                }
                *last = now;
            }
            agent.hand.moved(false);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            agent.hand.moved(true);
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ the loop

fn window(class: PCWSTR, proc_: WNDPROC, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, size: (i32, i32)) -> HWND {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let wc = WNDCLASSW { lpfnWndProc: proc_, hInstance: instance, lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(ex, class, w!("Kalino"), style, 0, 0, size.0, size.1, None, None, Some(instance), None)
            .unwrap_or_default()
    }
}

/// The hooks on the user's hand, the keyboard's with `keys` (--no-keys leaves it out, for an antivirus that takes a
/// program watching every key for a key logger), on a thread of their own that does nothing else: every key and every
/// move of the mouse on the desktop waits until a hook has returned, so it never waits on the overlay or the tray here,
/// and Windows, which takes away a hook slow to return without a word, has no cause to. Whether each was set: the
/// keyboard's, the mouse's.
fn hooks(keys: bool) -> (bool, bool) {
    let (set, sets) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("kalino-hooks".into()).spawn(move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let keyed = keys && SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), Some(instance), 0).is_ok();
        let moused = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), Some(instance), 0).is_ok();
        let _ = set.send((keyed, moused));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {   // the hooks are called in here
            DispatchMessageW(&msg);
        }
    });
    if started.is_err() {
        return (false, false);
    }
    sets.recv().unwrap_or((false, false))
}

/// The agent's thread: the overlay, the tray icon and the hooks (hooks), then the message loop. Never returns.
pub fn run(agent: Arc<Agent>, keys: bool) -> ! {
    let u = ui();
    let _ = u.agent.set(agent.clone());
    agent.ear.set_always(true);                     // all the time, until the core says otherwise (config)
    let (_, _, w, h) = primary().as_ref().map_or((0, 0, 1, 1), pixels_of);
    let overlay = window(w!("KalinoOverlay"), Some(overlay_proc),
                         WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                         WS_POPUP, (w, h));
    // by its class, Kalino's other programs ask it for the window or to quit (signal)
    let class = HSTRING::from(signal::TRAY_CLASS);
    let tray_window = window(PCWSTR(class.as_ptr()), Some(tray_proc), WINDOW_EX_STYLE(0), WS_OVERLAPPED, (0, 0));
    u.overlay.store(overlay.0 as isize, Ordering::Relaxed);
    u.tray.store(tray_window.0 as isize, Ordering::Relaxed);
    unsafe {
        if let Err(e) = SetWindowDisplayAffinity(overlay, WDA_EXCLUDEFROMCAPTURE) {
            crate::place::log(&format!("the overlay may show in the pictures: {e}"));
        }
        // Marked before it is first shown as no full-screen program (ITaskbarList2::MarkFullscreenWindow, remarks), which
        // Windows would take it for by its size, holding back every app's notifications.
        let _ = SetPropW(overlay, w!("NonRudeHWND"), Some(HANDLE(1 as *mut _)));
        let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);
        SetTimer(Some(overlay), 1, 250, None);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        OPENED.store(RegisterWindowMessageW(&HSTRING::from(signal::OPEN)), Ordering::Relaxed);
        QUITTED.store(RegisterWindowMessageW(&HSTRING::from(signal::QUIT)), Ordering::Relaxed);
    }
    let (keyboard_set, mouse_set) = hooks(keys);
    if keyboard_set {
        u.keys_watched.store(true, Ordering::Relaxed);
        agent.hand.hearing();
        if let Some(app) = app() {
            app.changes_keys(change_keys);          // the settings' Change in the window
            app.sees_keys_in_window(key_in_window);
        }
    } else if keys {
        crate::place::log("the keyboard hook could not be set: no trigger key, no Esc");
    }
    if !mouse_set {
        crate::place::log("the mouse hook could not be set: the user's hand is not watched");
    }
    let tw = tray_window.0 as isize;
    agent.loudness.heard(Box::new(|level| if level >= pose::SPEAKING {
        post(&ui().tray, WM_VOICE, 0);
    }));
    let before = agent.on_change.lock().unwrap_or_else(PoisonError::into_inner).take();   // the window's: told too
    *agent.on_change.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(move || {
        unsafe {
            let _ = PostMessageW(Some(HWND(tw as *mut _)), WM_REFRESH, WPARAM(0), LPARAM(0));
        }
        if let Some(b) = &before {
            b();
        }
    }));
    said_keys();
    tray(tray_window, true);
    for d in super::screen::displays() {
        let primary = if d.main { ", the primary one" } else { "" };
        crate::place::log(&format!("display {} is {} by {} pixels at ({}, {}), {:.2} pixels a unit{primary}", d.id, d.w,
                                   d.h, d.x, d.y, d.scale));
    }
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    crate::place::log("the message loop ended");
    std::process::exit(0);
}
