//! The page in the agent's window (client/ui) and the agent, talking as protocol/README.md says; the same as the Mac's
//! (client/mac/Sources/KalinoCore/Bridge.swift), for the agents in Rust. The page knows its host only as
//! window.kalino, which the agent puts in before anything of the page's runs (host): the user's language and its lines,
//! send(event) and on(handler). What the page sends comes to the agent as JSON text and goes where it belongs (route):
//! a host event is the agent's own to do, every other event goes to the inbox for the core as it is. The core's
//! messages go to the page as they are, in order, and with them the agent's own (ShowLog, showing). The page's files
//! come from one folder (folder, page_file), and from nowhere else.

use crate::wire::Json;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// A host event (protocol/schema.json, hostEvent): what the page asks of the app that holds it, done there and never
/// sent to the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostEvent {
    Stop,                                       // stop what is under way, as Esc does (the core hears it)
    Quit,                                       // quit Kalino
    Hide,                                       // hide the window (its close button)
    Minimize,                                   // minimize it to the taskbar
    Layout,                                     // show it docked at the side ("as": "panel") or large ("window")
    Permissions,                                // open where a permission is given ("open": its key)
    Listen,                                     // start or stop hearing the user ("on")
    Drag,                                       // move the window with the pointer, from a press on its head
    Unfold,                                     // from the island: show the window again
    Fit,                                        // from the island: its size ("width", "height")
    Folder,                                     // choose a folder setting's folder ("name") in the system's chooser
    Shortcut,                                   // take the next key pressed as the shortcut to be heard by
    Key,                                        // a key pressed in the window ("code", "down")
}

impl HostEvent {
    pub const ALL: [HostEvent; 13] = [HostEvent::Stop, HostEvent::Quit, HostEvent::Hide, HostEvent::Minimize,
                                      HostEvent::Layout, HostEvent::Permissions, HostEvent::Listen, HostEvent::Drag,
                                      HostEvent::Unfold, HostEvent::Fit, HostEvent::Folder, HostEvent::Shortcut,
                                      HostEvent::Key];

    pub fn name(self) -> &'static str {
        match self {
            HostEvent::Stop => "stop",
            HostEvent::Quit => "quit",
            HostEvent::Hide => "hide",
            HostEvent::Minimize => "minimize",
            HostEvent::Layout => "layout",
            HostEvent::Permissions => "permissions",
            HostEvent::Listen => "listen",
            HostEvent::Drag => "drag",
            HostEvent::Unfold => "unfold",
            HostEvent::Fit => "fit",
            HostEvent::Folder => "folder",
            HostEvent::Shortcut => "shortcut",
            HostEvent::Key => "key",
        }
    }

    pub fn named(name: &str) -> Option<HostEvent> {
        HostEvent::ALL.into_iter().find(|e| e.name() == name)
    }
}

/// What the core shows (protocol/schema.json, show), each message named by the one key it has: a state has "state",
/// a line of the conversation "chat", and so on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    State,
    Chat,
    Caption,
    Providers,
    Download,
    Config,
}

impl Shown {
    pub const ALL: [Shown; 6] = [Shown::State, Shown::Chat, Shown::Caption, Shown::Providers, Shown::Download,
                                 Shown::Config];

    pub fn name(self) -> &'static str {
        match self {
            Shown::State => "state",
            Shown::Chat => "chat",
            Shown::Caption => "caption",
            Shown::Providers => "providers",
            Shown::Download => "download",
            Shown::Config => "config",
        }
    }
}

/// The settings an app applies itself, by their names in the config message (protocol/schema.json, setting): whether
/// the user is heard all the time, and the keys they tap to be heard. Only the core keeps them: an app that changes
/// one sends it the change (configure) and applies what config says.
pub const ALWAYS_LISTEN: &str = "always_listen";
pub const LISTEN_KEY: &str = "listen_key";

/// A setting's value in a config message (None where it has none).
pub fn setting<'a>(message: &'a Json, name: &str) -> Option<&'a Value> {
    message.get("config")?.as_array()?.iter().find(|i| i.get("name").and_then(Value::as_str) == Some(name))?.get("value")
}

/// Whether a setting in a config message is at its default (one it does not carry is not).
pub fn at_default(message: &Json, name: &str) -> bool {
    let item = message.get("config").and_then(Value::as_array)
        .and_then(|items| items.iter().find(|i| i.get("name").and_then(Value::as_str) == Some(name)));
    item.is_some_and(|i| i.get("value").is_some() && i.get("value") == i.get("default"))
}

/// The later version a providers message names for Kalino's update (protocol/schema.json, status's update), which its
/// item updates to: empty where it names none; None for a message that is no providers message.
pub fn newer(message: &Json) -> Option<String> {
    let status = message.get(Shown::Providers.name())?;
    Some(status.get("update").and_then(|u| u.get("version")).and_then(Value::as_str).unwrap_or("").to_string())
}

/// The event that has the core keep a setting at `value` (protocol/schema.json, configure).
pub fn configure(name: &str, value: Value) -> Json {
    let mut e = Json::new();
    e.insert("kind".into(), json!("configure"));
    e.insert("name".into(), json!(name));
    e.insert("value".into(), value);
    e
}

/// A view of the page the app tells it to show (protocol/schema.json, hostMessage: {"host": {"view"}}).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostView {
    Conversation,
    Settings,
}

impl HostView {
    pub const ALL: [HostView; 2] = [HostView::Conversation, HostView::Settings];

    pub fn name(self) -> &'static str {
        match self {
            HostView::Conversation => "conversation",
            HostView::Settings => "settings",
        }
    }
}

/// Where an event from the page goes.
#[derive(Debug, PartialEq)]
pub enum Route {
    Host(HostEvent, Json),                      // the app's own to do: its kind, and the event as it came
    Inbox(Json),                                // for the core, as it came
    Dropped,                                    // no event: not a JSON object with a kind
}

/// Where what the page sent goes: its JSON text, as send posts each event.
pub fn route(body: &str) -> Route {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(event)) => match event.get("kind").and_then(Value::as_str) {
            Some(kind) if !kind.is_empty() => match HostEvent::named(kind) {
                Some(e) => Route::Host(e, event),
                None => Route::Inbox(event),
            },
            _ => Route::Dropped,
        },
        _ => Route::Dropped,
    }
}

/// What a message from the core is; None for one that is none of them (the overlay's own: {} clears it).
pub fn kind(message: &Json) -> Option<Shown> {
    Shown::ALL.into_iter().find(|s| message.contains_key(s.name()))
}

/// The most lines of the core's the page is shown (protocol/schema.json, hostMessage's core).
pub const CORE_LINES: usize = 20;

/// The app's message that has the page show a view.
pub fn view(v: HostView) -> Json {
    obj(json!({"host": {"view": v.name()}}))
}

/// How the app stands, for the page: the permissions still missing (by their keys), whether the user is heard now and
/// all the time, the keys that start and stop the listening (in the user's language), and whether the core it runs
/// runs, with the last lines it printed (newest last). What is None is left out of its message (standing).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Standing {
    pub missing: Option<Vec<String>>,
    pub listening: Option<bool>,
    pub always: Option<bool>,
    pub keys: Option<String>,
    pub core: Option<(bool, Vec<String>)>,
}

/// The app's message with how it stands (Standing), the core's lines at most CORE_LINES, the newest.
pub fn standing(s: &Standing) -> Json {
    let mut host = Map::new();
    if let Some((running, lines)) = &s.core {
        let newest = &lines[lines.len().saturating_sub(CORE_LINES)..];
        host.insert("core".into(), json!({"running": running, "lines": newest}));
    }
    if let Some(missing) = &s.missing {
        host.insert("permissions".into(), json!({"missing": missing}));
    }
    if let Some(listening) = s.listening {
        host.insert("listening".into(), json!(listening));
    }
    if let Some(always) = s.always {
        host.insert("always".into(), json!(always));
    }
    if let Some(keys) = &s.keys {
        host.insert("keys".into(), json!(keys));
    }
    obj(json!({"host": host}))
}

fn obj(v: Value) -> Json {
    match v {
        Value::Object(m) => m,
        _ => Json::new(),
    }
}

/// An object or an array as JSON text to put in a script: JSON is JavaScript but for two characters it allows in a
/// string (U+2028, U+2029, line ends to JavaScript before ES2019), written here as escapes. None for what is neither.
pub fn json(value: &Value) -> Option<String> {
    if !value.is_object() && !value.is_array() {
        return None;
    }
    let text = serde_json::to_string(value).ok()?;
    Some(text.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029"))
}

/// What the agent calls in the page to hand it the core's messages, defined by the host's script (HOST_SCRIPT).
pub const DELIVER: &str = "__kalinoShow";

/// The script that hands the page messages from the core (each as `json` wrote it), in order; None for none.
pub fn showing(messages: &[String]) -> Option<String> {
    (!messages.is_empty()).then(|| format!("window.{DELIVER}([{}]);", messages.join(",")))
}

/// The host's side of window.kalino, the one for every app that holds the window (the Mac's too): a function of what
/// the page is given (protocol/host.js).
pub const HOST_SCRIPT: &str = include_str!("../../../protocol/host.js");

/// The script that makes window.kalino before the page's own scripts run (HOST_SCRIPT), given the language the core
/// speaks to the user in and its lines (crates/languages.json, keyed by their English).
pub fn host(lang: &str, texts: &Map<String, Value>) -> String {
    let given = json(&json!({"lang": lang, "texts": texts})).unwrap_or_else(|| r#"{"lang":"en","texts":{}}"#.into());
    format!("({})({given});", HOST_SCRIPT.trim_end())
}

/// The variable that names the page's folder for a build of one's own (a checkout's client/ui/dist).
pub const UI_VARIABLE: &str = "KALINO_UI";

/// Where the page's files are: `ui` (KALINO_UI) when it is set, made whole against `here`, the current folder; else the
/// folder ui beside the program at `program` (a link to it followed), where the packages put it.
pub fn folder(ui: Option<&str>, program: &Path, here: &Path) -> PathBuf {
    if let Some(set) = ui.filter(|s| !s.is_empty()) {
        return tidy(&here.join(set));
    }
    let real = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    real.parent().unwrap_or(Path::new("/")).join("ui")
}

/// Whether the page is in its folder (folder), its index.html there; else the line that says where it was looked for.
pub fn page_there(folder: &Path) -> Result<(), String> {
    if folder.join("index.html").is_file() {
        return Ok(());
    }
    Err(format!("The window's page is not at {} ({UI_VARIABLE} names its folder): no window", folder.display()))
}

/// A path with its "." and ".." parts worked out, as written (no link followed).
fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The scheme the window serves the page under: kalino://localhost/index.html, its files from the page's folder alone.
pub const SCHEME: &str = "kalino";
/// The page's first address.
pub const PAGE: &str = "kalino://localhost/index.html";
/// What the page may load and run, sent with it: its own files and nothing from elsewhere. Svelte sets styles on
/// elements, and the page's pictures may be written into it.
pub const PAGE_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                               img-src 'self' data:; font-src 'self' data:; connect-src 'none'; frame-src 'none'; \
                               object-src 'none'; base-uri 'none'; form-action 'none'";

/// A file of the page at `path` (an address's path: /index.html, /assets/index-1a2b.js), from `folder` and from nowhere
/// else: its bytes and its type. None for one not there, or for a path that would reach out of the folder.
pub fn page_file(folder: &Path, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path = path.trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if path.contains('\\') || path.contains('\0') {
        return None;
    }
    let wanted = Path::new(path);
    if !wanted.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let top = std::fs::canonicalize(folder).ok()?;
    let file = std::fs::canonicalize(top.join(wanted)).ok()?;
    if !file.starts_with(&top) || !file.is_file() {
        return None;
    }
    Some((std::fs::read(&file).ok()?, page_type(&file)))
}

/// A file's type by its ending, for the page's files.
fn page_type(file: &Path) -> &'static str {
    match file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// One message kept for the page (ShowLog).
struct Entry {
    slot: String,                               // what a later message rewrites: its kind, a line's key
    text: String,                               // the message as JSON
    line: bool,                                 // a line of the conversation
    breaks: bool,                               // a line of anything but the user's words: a stretch of talk ends
    once: bool,                                 // the app's own, given to the page once
}

/// The core's messages for the page, kept so that a page that loads late, or loads again (its process ended), is given
/// what it would have been given as they came: the lines of the conversation in order, a line sent again under its key
/// where the page would rewrite it, and the latest of everything else (how the run stands, the providers, each
/// download, the words heard). The user's words under a key are rewritten in place only within the last stretch of
/// talk, the line the page rewrites (client/ui's transcript); after another line comes between, they are a line of
/// their own. A line with no words is given as it comes and not kept. While the page has loaded, each message goes to
/// it at once. The app's own messages go in the same order: how it stands (standing), what each says the latest, kept
/// in one message where the first came and given again to a page that loads again; and the view it asks for (view),
/// the latest in place of one before it, given once (a page that loads again starts in its own first view).
#[derive(Default)]
pub struct ShowLog {
    kept: Vec<Entry>,
    at: HashMap<String, usize>,                 // the latest entry of each slot
    stretch: usize,                             // where the last stretch of the user's talk begins in kept
    lines: usize,                               // lines with no key so far, each a slot of its own
    standing: Json,                             // what the app has said of how it stands, the latest of each
    loaded: bool,
}

impl ShowLog {
    /// Lines kept beyond the rest; the oldest go first.
    pub const MOST: usize = 3000;

    pub fn new() -> ShowLog {
        ShowLog::default()
    }

    /// The messages kept, in the order a page loading now is given them.
    pub fn messages(&self) -> Vec<String> {
        self.kept.iter().map(|e| e.text.clone()).collect()
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// A message from the core, or the app's own: kept, and while the page has loaded the script that gives it to the
    /// page now.
    pub fn take(&mut self, message: &Json) -> Option<String> {
        let text = json(&Value::Object(message.clone()))?;
        if let Some(Value::Object(said)) = message.get("host") {
            let mut said = said.clone();
            let view = said.remove("view");
            if !said.is_empty() {
                let mut now = self.standing.clone();
                now.extend(said);
                if let Some(kept) = json(&json!({"host": now})) {
                    self.standing = now;
                    self.put(Entry { slot: "host".into(), text: kept, line: false, breaks: false, once: false }, true);
                }
            }
            if let Some(view) = view.filter(|_| !self.loaded) {
                if let Some(asked) = json(&json!({"host": {"view": view}})) {
                    self.put(Entry { slot: "host view".into(), text: asked, line: false, breaks: false, once: true },
                             true);
                }
            }
        } else {
            self.keep(kind(message)?, message, text.clone());
        }
        if self.loaded { showing(&[text]) } else { None }
    }

    /// The page has loaded: the script that gives it everything kept, in order (None: nothing yet).
    pub fn load(&mut self) -> Option<String> {
        self.loaded = true;
        let script = showing(&self.messages());
        if self.kept.iter().any(|e| e.once) {
            self.kept.retain(|e| !e.once);
            self.index();
        }
        script
    }

    /// The page is going (it loads again): what comes meanwhile is kept for when it has.
    pub fn unload(&mut self) {
        self.loaded = false;
    }

    fn keep(&mut self, k: Shown, message: &Json, text: String) {
        let mut slot = k.name().to_string();
        let mut in_place = true;
        let mut breaks = false;
        if k == Shown::Download {
            let id = message.get("download").and_then(|d| d.get("id")).and_then(Value::as_str).unwrap_or("");
            slot = format!("{slot} {id}");
        } else if k == Shown::Chat {
            let line = message.get("chat").and_then(Value::as_object);
            let said = |key: &str| line.and_then(|l| l.get(key)).and_then(Value::as_str).unwrap_or("");
            if said("text").is_empty() {
                return;
            }
            let key = said("key");
            let user = said("who") == "user";
            self.lines += key.is_empty() as usize;
            slot = if key.is_empty() {
                format!("line {}", self.lines)
            } else {
                format!("{}{key}", if user { "user " } else { "keyed " })
            };
            in_place = !key.is_empty() && (!user || self.at.get(&slot).is_some_and(|&i| i >= self.stretch));
            breaks = !user;
        }
        self.put(Entry { slot, text, line: k == Shown::Chat, breaks, once: false }, in_place);
    }

    /// An entry in place of the latest of its slot, where it may be and there is one; else after the rest.
    fn put(&mut self, e: Entry, in_place: bool) {
        if in_place {
            if let Some(&i) = self.at.get(&e.slot) {
                self.kept[i].text = e.text;
                return;
            }
        }
        self.at.insert(e.slot.clone(), self.kept.len());
        let breaks = e.breaks;
        self.kept.push(e);
        if breaks {
            self.stretch = self.kept.len();
        }
        if self.kept.len() > ShowLog::MOST + ShowLog::MOST / 4 {
            self.trim();
        }
    }

    /// The oldest lines out, down to MOST of everything kept; the rest of what is kept stays.
    fn trim(&mut self) {
        let mut out = self.kept.len() - ShowLog::MOST;
        self.kept.retain(|e| {
            if out == 0 || !e.line {
                return true;
            }
            out -= 1;
            false
        });
        self.index();
    }

    /// Where each slot's latest entry is, and the last stretch of talk, found again in what is kept.
    fn index(&mut self) {
        self.at.clear();
        self.stretch = 0;
        for (i, e) in self.kept.iter().enumerate() {
            self.at.insert(e.slot.clone(), i);
            if e.breaks {
                self.stretch = i + 1;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/rust/bridge.rs"]
mod tests;
