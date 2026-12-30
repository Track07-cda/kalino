//! The Kalino agent's window: the page (client/ui) in the system's web view, through wry and tao (WebKitGTK's on Linux,
//! WebView2 on Windows), and on Linux the tray icon with its menu, through tray-icon (the Windows agent has a tray of
//! its own, client/win). A library of its own, which the agent loads as it starts where the system has what it needs
//! (crates/agent/src/window.rs says what passes between the two): the agent's program then names no library a desktop
//! without the web view lacks (WebKitGTK on Linux; on Windows WebView2's loader, beside this library, and the WebView2
//! Runtime). The page comes from its folder alone, under its own scheme; the web view goes nowhere else and opens no
//! other window. Beside it, the island (the page as #island at the top of the screen). Everything here runs on the
//! thread the agent calls RUN on.

use kalino_agent_core::bridge;
use kalino_agent_core::window::{self as shared, Happened, Layout, Told};
use serde_json::Value;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Window, WindowBuilder};
use wry::http::{Request, Response};
use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder};

#[cfg(target_os = "linux")]
use linux::*;
#[cfg(target_os = "linux")]
use tao::platform::unix::EventLoopBuilderExtUnix;
#[cfg(windows)]
use tao::platform::windows::EventLoopBuilderExtWindows;
#[cfg(windows)]
use win::*;

/// What the agent asks of the window (DO), and a tray menu item picked, as the window's loop takes them.
enum Command {
    Eval(String),
    EvalIsland(String),
    IslandFit(f64, f64),
    IslandDrag,
    IslandLoaded,
    Show(Layout, bool),
    Hide,
    Minimize,
    Drag,
    Folder(String, String),
    Menu(Vec<Value>),
    Quit,
    #[cfg_attr(windows, allow(dead_code))]      // Linux's tray: the Windows agent's tray is its own
    Picked(String),
}

/// The running window's loop, for DO from any thread; and what DO was asked before it ran, for it in order.
static LOOP: Mutex<(Option<EventLoopProxy<Command>>, Vec<Command>)> = Mutex::new((None, Vec::new()));

/// The library's two calls (window::RUN, window::DO), the only names it gives other programs, said in its own code as
/// a linker's directive: a Windows build linked by Zig is given no list of them (cargo-zigbuild leaves the .def file
/// out), and would give every name it has (20 thousand, a third of its size).
#[cfg(all(windows, target_env = "gnu"))]
#[link_section = ".drectve"]
#[used]
static EXPORTS: [u8; 52] = *b" -export:kalino_window_run -export:kalino_window_do ";

/// RUN (window::Run): the window made from its setup (window::setup), run on this thread until the agent quits it.
/// 0 once it has; 1 where it could not be made (no display, or a library missing) or failed.
///
/// # Safety
/// `setup` is `len` bytes of JSON text; `told` is called on this thread with each thing that happens.
#[no_mangle]
pub unsafe extern "C" fn kalino_window_run(setup: *const u8, len: usize, told: Told) -> i32 {
    let text = std::slice::from_raw_parts(setup, len);
    let Ok(Value::Object(setup)) = serde_json::from_slice::<Value>(text) else { return 1 };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&setup, told))).unwrap_or(1)
}

/// DO (window::Do): a command for the window (window::eval, show, hide, minimize, drag, choose_folder, menu_now, quit),
/// from any thread; one that comes before RUN has made the window waits for it.
///
/// # Safety
/// `command` is `len` bytes of JSON text.
#[no_mangle]
pub unsafe extern "C" fn kalino_window_do(command: *const u8, len: usize) {
    let text = std::slice::from_raw_parts(command, len);
    let Ok(Value::Object(c)) = serde_json::from_slice::<Value>(text) else { return };
    let command = if let Some(script) = c.get("eval").and_then(Value::as_str) {
        if c.get("in").and_then(Value::as_str) == Some(shared::ISLAND) {
            Command::EvalIsland(script.into())
        } else {
            Command::Eval(script.into())
        }
    } else if let Some(layout) = c.get("show").and_then(Value::as_str).and_then(Layout::named) {
        Command::Show(layout, c.get("quiet").and_then(Value::as_bool).unwrap_or(false))
    } else if c.contains_key("hide") {
        Command::Hide
    } else if c.contains_key("minimize") {
        Command::Minimize
    } else if c.contains_key("drag") {
        Command::Drag
    } else if let Some(f) = c.get("folder") {
        let field = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Command::Folder(field("name"), field("at"))
    } else if let Some(items) = c.get("menu").and_then(Value::as_array) {
        Command::Menu(items.clone())
    } else if c.contains_key("quit") {
        Command::Quit
    } else {
        return;
    };
    let mut sent = LOOP.lock().unwrap();
    match &sent.0 {
        Some(proxy) => {
            let _ = proxy.send_event(command);
        }
        None => sent.1.push(command),
    }
}

fn run(setup: &serde_json::Map<String, Value>, told: Told) -> i32 {
    let tell = move |h: Happened| {
        let t = h.text();
        told(t.as_ptr(), t.len());
    };
    let text = |k: &str| setup.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut event_loop = EventLoopBuilder::<Command>::with_user_event().with_any_thread(true).build();
    let mut layout = Layout::named(&text("layout")).unwrap_or(Layout::Panel);
    let icon = setup.get("icon").cloned().unwrap_or_default();
    let made = WindowBuilder::new().with_title(text("title")).with_visible(false).with_focused(false);
    let Ok(window) = own(made, &icon).build(&event_loop) else { return 1 };
    let mut context = context();
    let folder = PathBuf::from(text("folder"));
    let Some(webview) = page(&window, context.as_mut(), folder.clone(), text("script"), bridge::PAGE.into(), false,
                             move |t| tell(Happened::Page(t)),
                             move |done| tell(if done { Happened::Loaded } else { Happened::Unloading })) else {
        return 1;
    };
    made_here(&window);
    let mut island = Island::made(&event_loop, &icon, context.as_mut(), folder, text("script"), tell);
    if cfg!(target_os = "linux") {
        // WebKitGTK lays out no page in a hidden window: shown at once, small, till the page says its size
        if let Some(i) = &mut island {
            i.size = (48.0, 32.0);
            i.place(&event_loop);
        }
    }
    let mut tray = tray(setup.get("menu").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]), &icon);
    picked_in_tray(event_loop.create_proxy());
    if setup.get("shown").and_then(Value::as_bool).unwrap_or(false) {
        put(&window, layout, &event_loop);
        show(&window, false);
    }
    {
        let mut sent = LOOP.lock().unwrap();
        let proxy = event_loop.create_proxy();
        for waiting in sent.1.drain(..) {
            let _ = proxy.send_event(waiting);
        }
        sent.0 = Some(proxy);
    }
    event_loop.run_return(|event, target, flow| {
        *flow = island.as_ref().and_then(Island::settles).map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        match event {
            Event::UserEvent(Command::Eval(script)) => {
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(Command::EvalIsland(script)) => {
                if let Some(i) = &island {
                    let _ = i.view.evaluate_script(&script);
                }
            }
            Event::UserEvent(Command::IslandFit(w, h)) => {
                if let Some(i) = &mut island {
                    i.size = (w, h);
                    i.place(target);
                }
            }
            Event::UserEvent(Command::IslandDrag) => {
                if let Some(i) = &mut island {
                    i.drag(target);
                }
            }
            Event::UserEvent(Command::IslandLoaded) => {
                if let Some(i) = &mut island {
                    i.told.clear();
                    i.place(target);
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::Moved(_), .. }
                if island.as_ref().is_some_and(|i| i.window.id() == window_id) => {
                if let Some(i) = &mut island {
                    i.moved(target);
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if let Some(i) = &mut island {
                    i.settle(target);
                }
            }
            Event::UserEvent(Command::Show(asked, quiet)) => {
                if asked != layout || !window.is_visible() {
                    layout = asked;
                    put(&window, layout, target);
                }
                window.set_minimized(false);
                show(&window, quiet);
            }
            // with no tray (a desktop that shows no AppIndicator icons) nothing would bring a hidden window back, and
            // Kalino would go on listening out of sight: it is minimized, in the task bar, and closing it quits
            Event::UserEvent(Command::Hide) if trayless(&tray) => window.set_minimized(true),
            Event::UserEvent(Command::Hide) => window.set_visible(false),
            Event::UserEvent(Command::Minimize) => window.set_minimized(true),
            Event::UserEvent(Command::Drag) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(Command::Folder(name, at)) => {
                if let Some(folder) = choose_folder(&window, &at) {
                    tell(Happened::Chosen(name, folder));
                }
            }
            Event::UserEvent(Command::Menu(items)) => menu_now(&mut tray, &items, &icon),
            Event::UserEvent(Command::Quit) => *flow = ControlFlow::Exit,
            Event::UserEvent(Command::Picked(id)) => tell(Happened::Menu(id)),
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. }
                if window_id == window.id() && trayless(&tray) => {
                tell(Happened::Menu(shared::item::QUIT.into()));
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if window_id == window.id() => {
                window.set_visible(false);
                tell(Happened::Hidden);
            }
            _ => {}
        }
    });
    drop(island);
    drop(tray);
    drop(context);
    0
}

/// The page at `url` in a web view filling the window: its own files only, window.kalino made by `script`, what it
/// posts to `sent`, its loading to `loading` (true once loaded); `clear` for a see-through window.
#[allow(clippy::too_many_arguments)]
fn page(window: &Window, context: Option<&mut WebContext>, folder: PathBuf, script: String, url: String, clear: bool,
        sent: impl Fn(String) + 'static, loading: impl Fn(bool) + 'static) -> Option<WebView> {
    let home = origin();
    let made = match context {
        Some(c) => WebViewBuilder::new_with_web_context(c),
        None => WebViewBuilder::new(),
    };
    let made = made
        .with_custom_protocol(bridge::SCHEME.into(), move |_, request| served(&folder, &request))
        .with_url(url)
        .with_initialization_script(script)
        .with_transparent(clear)
        .with_ipc_handler(move |request: Request<String>| sent(request.into_body()))
        .with_navigation_handler(move |url| url.starts_with(&home))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_on_page_load_handler(move |event, _| loading(matches!(event, PageLoadEvent::Finished)))
        .with_devtools(false);
    built(made, window)
}

/// The island's window and page; where it is (its top middle, logical pixels) and whether docked.
struct Island {
    window: Window,
    view: WebView,
    size: (f64, f64),
    docked: bool,
    at: (f64, f64),
    moving: Option<Instant>,                    // last move of a drag
    looked: Instant,                            // last look at the button during a drag
    grab: Option<(f64, f64)>,                   // the pointer from its top middle as the drag began
    held: Option<(f64, f64)>,                   // the pointer last seen with the button down
    told: String,                               // last sent
}

/// Where the island was, kept in Kalino's folder.
const ISLAND_FILE: &str = "island.json";
/// How near a screen's top a drop docks it.
const SNAP: f64 = 40.0;
/// How often a drag looks whether the button is still down.
const LOOK: Duration = Duration::from_millis(30);
/// Where the button cannot be read: how long after the last move a drag is over.
const SETTLE: Duration = Duration::from_millis(300);

impl Island {
    /// Its window, shown once the page sends its size; None where it cannot be made.
    fn made(event_loop: &tao::event_loop::EventLoop<Command>, icon: &Value, context: Option<&mut WebContext>,
            folder: PathBuf, script: String, tell: impl Fn(Happened) + Copy + 'static) -> Option<Island> {
        let made = WindowBuilder::new().with_title("Kalino").with_visible(false).with_focused(false)
            .with_focusable(false).with_decorations(false).with_transparent(true).with_always_on_top(true)
            .with_resizable(false).with_inner_size(LogicalSize::new(48.0, 32.0));
        let window = own(apart(made), icon).build(event_loop).ok()?;
        let proxy = Mutex::new(event_loop.create_proxy());
        let loads = Mutex::new(event_loop.create_proxy());
        let sent = move |text: String| {
            let event: Value = serde_json::from_str(&text).unwrap_or_default();
            let number = |k: &str| event.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let asked = match event.get("kind").and_then(Value::as_str) {
                Some("fit") => Some(Command::IslandFit(number("width"), number("height"))),
                Some("drag") => Some(Command::IslandDrag),
                _ => None,
            };
            match asked {
                Some(c) => {
                    let _ = proxy.lock().unwrap().send_event(c);
                }
                None => tell(Happened::Page(text)),
            }
        };
        let loading = move |done: bool| {
            tell(if done { Happened::IslandLoaded } else { Happened::IslandUnloading });
            if done {
                let _ = loads.lock().unwrap().send_event(Command::IslandLoaded);
            }
        };
        let view = page(&window, context, folder, script, format!("{}#{}", bridge::PAGE, shared::ISLAND), true, sent,
                        loading)?;
        small(&view);
        made_here(&window);
        let kept: Value = std::fs::read_to_string(kalino_agent_core::folder::kalino().join(ISLAND_FILE)).ok()
            .and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let at = kept.get("at").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>())
            .filter(|a| a.len() == 2).map_or((f64::NAN, f64::NAN), |a| (a[0], a[1]));
        Some(Island { window, view, size: (0.0, 0.0), docked: kept.get("docked").and_then(Value::as_bool).unwrap_or(true),
                      at, moving: None, looked: Instant::now(), grab: None, held: None, told: String::new() })
    }

    /// The screen of a point (left, top, width, height), else the window's, else the first.
    fn screen(&self, target: &EventLoopWindowTarget<Command>, (x, y): (f64, f64)) -> (f64, f64, f64, f64) {
        let rect = |m: &tao::monitor::MonitorHandle| {
            let (p, s) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
            (p.x, p.y, s.width, s.height)
        };
        let all: Vec<_> = target.available_monitors().map(|m| rect(&m)).collect();
        all.iter().copied().find(|&(l, t, w, h)| x >= l && x < l + w && y >= t - 1.0 && y < t + h)
            .or_else(|| self.window.current_monitor().map(|m| rect(&m)))
            .or_else(|| all.first().copied())
            .unwrap_or((0.0, 0.0, 1280.0, 800.0))
    }

    /// Puts the window where the island is, at the page's size, and tells the page; during a drag only resizes.
    fn place(&mut self, target: &EventLoopWindowTarget<Command>) {
        let (w, h) = self.size;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let size = LogicalSize::new(w, h);
        self.window.set_min_inner_size(Some(size));     // GTK keeps a fixed window at its first size otherwise
        self.window.set_max_inner_size(Some(size));
        self.window.set_inner_size(size);
        if self.moving.is_none() {
            let unset = self.at.0.is_nan();
            let (l, t, sw, sh) = if unset { self.screen(target, (0.0, 0.0)) } else { self.screen(target, self.at) };
            self.at = if self.docked || unset {
                (l + sw / 2.0, t)
            } else {
                (self.at.0.clamp(l + w / 2.0, (l + sw - w / 2.0).max(l + w / 2.0)), self.at.1.clamp(t, (t + sh - h).max(t)))
            };
            self.window.set_outer_position(LogicalPosition::new((self.at.0 - w / 2.0).round(), self.at.1.round()));
        }
        let lies = serde_json::json!({"host": {"island": {"docked": self.docked, "notch": [0, 0]}}});
        if let Some(script) = bridge::json(&lies).and_then(|m| bridge::showing(&[m])) {
            if script != self.told {
                let _ = self.view.evaluate_script(&script);
                self.told = script;
            }
        }
        if !self.window.is_visible() {
            self.window.set_visible(true);
        }
    }

    /// Moves with the pointer, undocked, while the button that pressed it is down.
    fn drag(&mut self, target: &EventLoopWindowTarget<Command>) {
        if pressed() == Some(false) {
            return;                                 // the press is over: the page missed its end
        }
        self.docked = false;
        self.held = self.pointer();
        self.grab = self.held.map(|(x, y)| (x - self.at.0, y - self.at.1));
        self.moving = Some(Instant::now());
        self.looked = Instant::now();
        self.place(target);
        let _ = self.window.drag_window();
    }

    /// The pointer on the screen; None where the system does not tell it (Wayland).
    fn pointer(&self) -> Option<(f64, f64)> {
        let p = self.window.cursor_position().ok().filter(|p| p.x != 0.0 || p.y != 0.0)?;
        let p = p.to_logical::<f64>(self.window.scale_factor());
        Some((p.x, p.y))
    }

    fn moved(&mut self, target: &EventLoopWindowTarget<Command>) {
        if self.moving.is_some() {
            self.moving = Some(Instant::now());
            self.settle(target);
        }
    }

    /// When to look at the button again during a drag.
    fn settles(&self) -> Option<Instant> {
        self.moving.map(|_| self.looked + LOOK)
    }

    /// A drag looked at: over once the button is up (where it cannot be read, SETTLE after the last move); then docked
    /// if let go near a screen's top, else where it was let go; remembered.
    fn settle(&mut self, target: &EventLoopWindowTarget<Command>) {
        let Some(last) = self.moving else { return };
        self.looked = Instant::now();
        let now = self.pointer();
        if pressed().unwrap_or(last.elapsed() < SETTLE) {
            self.held = now.or(self.held);
            return;
        }
        self.moving = None;
        // the pointer as the button came up, at most LOOK ago (on X11 the window manager's place for the window, which
        // it may have held at a monitor's edge a while as it was dragged: tao reads the pointer from the window's
        // place); the last seen with it down where none is read
        let left = match (self.grab.take(), now.or(self.held.take())) {
            (Some((gx, gy)), Some((x, y))) => Some((x - gx, y - gy)),
            _ => self.window.outer_position().ok().map(|p| {
                let p = p.to_logical::<f64>(self.window.scale_factor());
                (p.x + self.size.0 / 2.0, p.y)
            }),
        };
        if let Some(at) = left {
            self.at = at;
            let (_, top, _, _) = self.screen(target, self.at);
            self.docked = self.at.1 <= top + SNAP;
        }
        self.place(target);
        let kept = serde_json::json!({"docked": self.docked, "at": [self.at.0, self.at.1]});
        let _ = std::fs::write(kalino_agent_core::folder::kalino().join(ISLAND_FILE), kept.to_string());
    }
}

/// What the page's scheme answers for a request: the file from the page's folder (bridge::page_file), sent with the
/// page's rules (bridge::PAGE_POLICY); else nothing there.
fn served(folder: &Path, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let made = match bridge::page_file(folder, request.uri().path()) {
        Some((bytes, kind)) => Response::builder().header("Content-Type", kind)
            .header("Content-Security-Policy", bridge::PAGE_POLICY).header("Cache-Control", "no-store")
            .body(Cow::Owned(bytes)),
        None => Response::builder().status(404).body(Cow::Borrowed(&b""[..])),
    };
    made.unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}

/// The window in a layout, where it opens on the screen it is on (window::placed): the panel docked, without a frame,
/// over other windows; the large one framed, to move and resize, as any window. Both stay in the task bar: a desktop
/// with no tray (GNOME's own) has nothing else to bring the window back with once it is minimized (as it is while
/// the user signs in to ChatGPT in the browser).
fn put(window: &Window, layout: Layout, target: &EventLoopWindowTarget<Command>) {
    let screen = window.current_monitor().or_else(|| target.primary_monitor());
    let free = screen.map_or((0.0, 0.0, 1280.0, 800.0), |m| {
        let (p, s) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
        (p.x, p.y, s.width, s.height)
    });
    let (x, y, w, h) = shared::placed(layout, free);
    let docked = layout == Layout::Panel;
    let size = LogicalSize::new(w, h);
    window.set_decorations(!docked);
    window.set_always_on_top(docked);
    // the panel held at its size (a window that may not be resized keeps the size GTK gives it first)
    window.set_min_inner_size(Some(if docked { size } else { LogicalSize::new(280.0, 240.0) }));
    window.set_max_inner_size(docked.then_some(size));
    window.set_inner_size(size);
    window.set_outer_position(LogicalPosition::new(x, y));
}

/// Linux's: WebKitGTK in GTK's window, GTK's folder chooser, and the tray through tray-icon.
#[cfg(target_os = "linux")]
mod linux {
    use super::Command;
    use kalino_agent_core::bridge;
    use kalino_agent_core::window as shared;
    use serde_json::Value;
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::sync::Mutex;
    use tao::event_loop::EventLoopProxy;
    use tao::platform::unix::WindowExtUnix;
    use tao::window::{Window, WindowBuilder};
    use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
    use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

    /// The window as tao makes it: WebKitGTK's own default.
    pub fn own(made: WindowBuilder, _icon: &Value) -> WindowBuilder {
        made
    }

    /// Out of the task bar.
    pub fn apart(made: WindowBuilder) -> WindowBuilder {
        use tao::platform::unix::WindowBuilderExtUnix;
        made.with_skip_taskbar(true)
    }

    /// A web view that may be as small as its window (WebKitGTK's asks for more by itself).
    pub fn small(view: &WebView) {
        use gtk::prelude::WidgetExt;
        view.webview().set_size_request(1, 1);
    }

    /// WebKitGTK's default context: its files where it keeps them.
    pub fn context() -> Option<WebContext> {
        None
    }

    /// Where the page is: its scheme as it is.
    pub fn origin() -> String {
        format!("{}://", bridge::SCHEME)
    }

    /// The web view in the window's box.
    pub fn built(made: WebViewBuilder, window: &Window) -> Option<WebView> {
        made.build_gtk(window.default_vbox()?).ok()
    }

    /// Nothing more once it is made.
    pub fn made_here(_window: &Window) {}

    /// Whether the pointer's first button is down: not read on Linux (None). While the window manager moves the
    /// window, GDK's reading of the button says it is up mid-drag, which ended drags at a monitor's edge (trials of
    /// 12-30 with two monitors): the drag ends SETTLE after its last move.
    pub fn pressed() -> Option<bool> {
        None
    }

    /// The window shown; `quiet`, mapped with the hint that it is not to be given the keyboard (_NET_WM_USER_TIME 0,
    /// which window managers keep to), so the app the user works in keeps it. tao makes the window without the focus
    /// but lets it take the focus once it is first drawn, and openbox gave it the keyboard on the conversation's first
    /// line.
    pub fn show(window: &Window, quiet: bool) {
        use gtk::prelude::GtkWindowExt;
        window.gtk_window().set_focus_on_map(!quiet);
        window.set_visible(true);
    }

    /// The system's folder chooser over the window, opened at `at` ("" for where it likes), till the user answers: the
    /// folder chosen, None when they cancel.
    pub fn choose_folder(window: &Window, at: &str) -> Option<String> {
        use gtk::prelude::{FileChooserExt, NativeDialogExt};
        let chooser = gtk::FileChooserNative::new(None, Some(window.gtk_window()), gtk::FileChooserAction::SelectFolder,
                                                  None, None);
        if !at.is_empty() {
            chooser.set_current_folder(at);
        }
        let chosen = if chooser.run() == gtk::ResponseType::Accept { chooser.filename() } else { None };
        chooser.destroy();
        chosen.map(|p| p.display().to_string())
    }

    /// The AppIndicator libraries tray-icon makes its icon with, in the order libappindicator-sys looks for them; where
    /// neither loads it panics, so the tray is asked for only where one does.
    const INDICATORS: [&CStr; 2] = [c"libayatana-appindicator3.so.1", c"libappindicator3.so.1"];

    extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    const RTLD_LAZY: c_int = 1;

    /// Whether this system has an AppIndicator library (INDICATORS), looked for once.
    fn has_indicator() -> bool {
        static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *FOUND.get_or_init(|| INDICATORS.iter().any(|name| {
            let handle = unsafe { dlopen(name.as_ptr(), RTLD_LAZY) };
            if !handle.is_null() {
                unsafe { dlclose(handle) };
            }
            !handle.is_null()
        }))
    }

    /// The tray icon with its menu; None where the system shows none (no AppIndicator library): the window goes on
    /// without.
    pub fn tray(items: &[Value], icon: &Value) -> Option<TrayIcon> {
        if !has_indicator() {
            return None;
        }
        let size = icon.get("size").and_then(Value::as_u64).unwrap_or(0) as u32;
        let rgba = icon.get("rgba").and_then(Value::as_str).and_then(shared::unhex).unwrap_or_default();
        let mut made = TrayIconBuilder::new().with_tooltip("Kalino").with_menu(Box::new(menu(items)));
        if let Ok(i) = Icon::from_rgba(rgba, size, size) {
            made = made.with_icon(i);
        }
        made.build().ok()
    }

    /// Whether nothing brings the window back once it is hidden: no tray, where the desktop shows no AppIndicator
    /// icons.
    pub fn trayless(tray: &Option<TrayIcon>) -> bool {
        tray.is_none()
    }

    /// A tray menu item picked goes to the window's loop.
    pub fn picked_in_tray(proxy: EventLoopProxy<Command>) {
        let proxy = Mutex::new(proxy);
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let _ = proxy.lock().unwrap().send_event(Command::Picked(e.id.0));
        })));
    }

    /// The tray's menu as it is now; the tray made where it had none yet.
    pub fn menu_now(tray: &mut Option<TrayIcon>, items: &[Value], icon: &Value) {
        match tray {
            Some(t) => t.set_menu(Some(Box::new(menu(items)))),
            None => *tray = self::tray(items, icon),
        }
    }

    /// The tray's menu from its items (window::menu): an item to pick by its id, one with "checked" to turn on or off,
    /// a line to read where there is no id, and a line between groups.
    fn menu(items: &[Value]) -> Menu {
        let m = Menu::new();
        for i in items {
            let label = i.get("label").and_then(Value::as_str).unwrap_or("");
            let _ = match (i.get("id").and_then(Value::as_str), i.get("checked").and_then(Value::as_bool)) {
                _ if i.get("separator").is_some() => m.append(&PredefinedMenuItem::separator()),
                (Some(id), Some(on)) => m.append(&CheckMenuItem::with_id(id, label, true, on, None)),
                (Some(id), None) => m.append(&MenuItem::with_id(id, label, true, None)),
                (None, _) => m.append(&MenuItem::new(label, false, None)),
            };
        }
        m
    }
}

/// Windows': WebView2, its files in Kalino's folder; the window kept out of the agent's pictures, and opened by the
/// conversation without taking the keyboard. The tray and the folder chooser are the agent's own there (client/win).
#[cfg(windows)]
mod win {
    use super::Command;
    use kalino_agent_core::bridge;
    use kalino_agent_core::folder;
    use kalino_agent_core::window as shared;
    use serde_json::Value;
    use tao::event_loop::EventLoopProxy;
    use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
    use tao::window::{Icon, Window, WindowBuilder};
    use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
        fn SetForegroundWindow(window: isize) -> i32;
        fn SetWindowDisplayAffinity(window: isize, affinity: u32) -> i32;
        fn GetAsyncKeyState(key: i32) -> i16;
        fn GetSystemMetrics(index: i32) -> i32;
    }

    const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
    const VK_LBUTTON: i32 = 0x01;
    const VK_RBUTTON: i32 = 0x02;
    const SM_SWAPBUTTON: i32 = 23;

    /// The window made with the class the agent finds it by (window::CLASS), and Kalino's mark as its icon.
    pub fn own(made: WindowBuilder, icon: &Value) -> WindowBuilder {
        let size = icon.get("size").and_then(Value::as_u64).unwrap_or(0) as u32;
        let rgba = icon.get("rgba").and_then(Value::as_str).and_then(shared::unhex).unwrap_or_default();
        made.with_window_classname(shared::CLASS).with_window_icon(Icon::from_rgba(rgba, size, size).ok())
    }

    /// Out of the task bar, without the frameless shadow.
    pub fn apart(made: WindowBuilder) -> WindowBuilder {
        made.with_skip_taskbar(true).with_undecorated_shadow(false)
    }

    pub fn small(_view: &WebView) {}

    /// WebView2's files in Kalino's folder (folder::WEB_VIEW): beside the agent's program they would be where an
    /// install may not write.
    pub fn context() -> Option<WebContext> {
        Some(WebContext::new(Some(folder::kalino().join(folder::WEB_VIEW))))
    }

    /// Where the page is: WebView2 serves a scheme of the page's own as a secure site of its name (wry's way).
    pub fn origin() -> String {
        format!("https://{}.localhost/", bridge::SCHEME)
    }

    /// The web view in the window: never taking the keyboard by itself, with none of the browser's own menus and keys
    /// (reload, print, find).
    pub fn built(made: WebViewBuilder, window: &Window) -> Option<WebView> {
        made.with_https_scheme(true).with_focused(false).with_default_context_menus(false)
            .with_browser_accelerator_keys(false).build(window).ok()
    }

    /// Left out of every picture of the screen, the agent's too, while it shows on the screen: the model sees what is
    /// under it. Where the agent's environment asks (window::IN_PICTURES) it shows in the pictures as well.
    pub fn made_here(window: &Window) {
        if !shared::in_pictures(std::env::var(shared::IN_PICTURES).ok().as_deref()) {
            unsafe { SetWindowDisplayAffinity(window.hwnd(), WDA_EXCLUDEFROMCAPTURE) };
        }
    }

    /// Whether the mouse's primary button is down (the physical right one where the user swapped them).
    pub fn pressed() -> Option<bool> {
        let primary = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { VK_RBUTTON } else { VK_LBUTTON };
        Some(unsafe { GetAsyncKeyState(primary) } < 0)
    }

    /// The window shown, with the keyboard, in front; `quiet`, the keyboard given back at once to the window that had
    /// it (tao shows a window with the keyboard, each time one of its settings changes).
    pub fn show(window: &Window, quiet: bool) {
        let before = unsafe { GetForegroundWindow() };
        window.set_visible(true);
        if !quiet {
            window.set_focus();
        } else if before != 0 && before != window.hwnd() && unsafe { GetForegroundWindow() } == window.hwnd() {
            unsafe { SetForegroundWindow(before) };
        }
    }

    /// The agent opens the chooser itself.
    pub fn choose_folder(_window: &Window, _at: &str) -> Option<String> {
        None
    }

    /// The tray: the agent's own.
    pub struct Tray;

    pub fn tray(_items: &[Value], _icon: &Value) -> Option<Tray> {
        None
    }

    pub fn picked_in_tray(_proxy: EventLoopProxy<Command>) {}

    pub fn menu_now(_tray: &mut Option<Tray>, _items: &[Value], _icon: &Value) {}

    /// The agent's tray is always there, and brings the window back.
    pub fn trayless(_tray: &Option<Tray>) -> bool {
        false
    }
}
