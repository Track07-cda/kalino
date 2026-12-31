//! Kalino's settings besides the providers' (providers.rs): settings.json in Kalino's folder (lang's, which keeps the
//! language there too), which only the core reads and writes. The window's settings and the agent's menu change it through the run (the configure event, menu.rs) and
//! kalino config from a terminal; every value goes through check() here first. A switch given to kalino start (--effort,
//! --fast) counts for that run alone, over what is kept here. ITEMS is the one list of them: the window draws what the
//! config message carries, and the agents take their own two (listen_key, always_listen) from it.

use kalino_base::lang::tr;
use kalino_base::places;
use kalino_desktop::own;
use kalino_voice::levels;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The kinds of value a setting takes, as the config message names them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Folder,
    Keys,
    Switch,
    Choice,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Folder => "folder",
            Kind::Keys => "keys",
            Kind::Switch => "switch",
            Kind::Choice => "choice",
        }
    }
}

/// One setting: its name, where the settings show it (group: the general ones, with the model in use, the voice or the
/// records), the
/// kind of value it takes, its title and a line on it (English, said in the user's language where shown), and a
/// choice's choices.
pub struct Item {
    pub name: &'static str,
    pub group: &'static str,
    pub kind: Kind,
    pub title: &'static str,
    pub help: &'static str,
    pub choices: &'static [&'static str],
}

/// How deep a model thinks (kalino start --effort, the setting effort).
pub const EFFORTS: [&str; 3] = ["xhigh", "medium", "low"];

/// The most steps one reply of the model's takes (kalino start --act-most, the setting steps): 12 until 12-27, 15 until
/// 12-28, the user's choice since, 30 unless they choose.
pub const STEPS: [&str; 4] = ["10", "15", "30", "50"];
const STEPS_UNCHOSEN: &str = "30";

/// The most a speech API may spend in all, in US dollars (the setting audio_cap): the ledger's cap (hearing's billed).
pub const AUDIO_CAPS: [&str; 5] = ["1", "2", "5", "10", "20"];
const AUDIO_CAP_UNCHOSEN: &str = "5";

/// "lang" left to the system: the first of its languages that Kalino speaks, else English (lang::current).
pub const SYSTEM: &str = "system";

pub const ITEMS: [Item; 11] = [
    Item { name: "lang", group: "general", kind: Kind::Choice, title: "Language", help: "", choices: &[] },
    Item { name: "records", group: "records", kind: Kind::Folder, title: "Data location",
           help: "", choices: &[] },
    Item { name: "listen_key", group: "voice", kind: Kind::Keys, title: "Listening shortcut",
           help: "Change it in the menu bar", choices: &[] },
    Item { name: "always_listen", group: "voice", kind: Kind::Switch, title: "Always listen", help: "", choices: &[] },
    Item { name: "sensitivity", group: "voice", kind: Kind::Choice, title: "Sensitivity", help: "",
           choices: &levels::SENSITIVITIES },
    Item { name: "pause", group: "voice", kind: Kind::Choice, title: "Pause length", help: "", choices: &levels::PAUSES },
    Item { name: "fast", group: "model", kind: Kind::Switch, title: "Fast mode",
           help: "Faster replies; uses more of the ChatGPT plan", choices: &[] },
    Item { name: "effort", group: "model", kind: Kind::Choice, title: "Thinking level", help: "", choices: &EFFORTS },
    Item { name: "steps", group: "model", kind: Kind::Choice, title: "Max steps per reply", help: "", choices: &STEPS },
    Item { name: "check_updates", group: "general", kind: Kind::Switch, title: "Check for updates automatically",
           help: "", choices: &[] },
    Item { name: "audio_cap", group: "voice", kind: Kind::Choice, title: "Speech spending cap", help: "",
           choices: &AUDIO_CAPS },
];

/// The settings file: the one lang keeps the language in.
pub fn config_file() -> PathBuf {
    kalino_base::lang::settings()
}

/// A choice's choices: the language one's the system's and every language Kalino speaks (lang::languages).
pub fn choices(item: &Item) -> Vec<&'static str> {
    if item.name == "lang" {
        std::iter::once(SYSTEM).chain(kalino_base::lang::languages()).collect()
    } else {
        item.choices.to_vec()
    }
}

/// What a choice is called where it is shown: a language by its name, the system's and a level of thinking in the user's
/// language.
fn label(item: &Item, choice: &str) -> String {
    match (item.name, choice) {
        ("lang", SYSTEM) => tr("Follow the system", &[]),
        ("lang", "en") => "English".to_string(),
        ("lang", "zh") => tr("Chinese", &[]),
        ("effort", "xhigh") => tr("High", &[]),
        ("effort", "medium") => tr("Medium", &[]),
        ("effort", "low") => tr("Low", &[]),
        ("sensitivity", "high") => tr("High", &[]),
        ("sensitivity" | "pause", "medium") => tr("Medium", &[]),
        ("sensitivity", "low") => tr("Low", &[]),
        ("pause", "short") => tr("Short", &[]),
        ("pause", "long") => tr("Long", &[]),
        ("steps", n) => n.to_string(),
        ("audio_cap", n) => format!("${n}"),
        _ => tr(choice, &[]),
    }
}

/// The item named so.
pub fn item(name: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.name == name)
}

/// Whether a setting is one the system `os` names (os_of) has: keys only where its agent watches a key to be heard by.
pub fn on(item: &Item, os: &str) -> bool {
    item.kind != Kind::Keys || own::system(os).listen_key.is_some()
}

/// The item named so, where the system `os` has it (on); why not, in the user's language, else.
pub fn item_on(name: &str, os: &str) -> Result<&'static Item, String> {
    item(name).filter(|i| on(i, os)).ok_or_else(|| tr("There is no setting {name}", &[("name", name)]))
}

/// The name Rust gives the system an agent says it runs on (its /health platform), by which settings.json keeps
/// listen_key; this machine's where it says none, or one Kalino does not know.
pub fn os_of(platform: &str) -> &'static str {
    own::systems().iter().find(|(_, s)| s.platform == platform).map_or(std::env::consts::OS, |(name, _)| *name)
}

/// What settings.json keeps, as it is in the file ({} when there is no file). A file that cannot be read is said once
/// and left as it is; meanwhile the defaults stand, but for the microphone (UNREAD).
pub fn kept() -> Map<String, Value> {
    kept_in(&config_file())
}

static SAID_UNREAD: AtomicBool = AtomicBool::new(false);

/// What stands for settings.json while it is there and cannot be read, with no reading of it before to go on with: the
/// microphone hears only when asked, and the releases are looked at only when asked, as the file may say and cannot
/// tell; the rest, the defaults.
pub const UNREAD: [(&str, bool); 2] = [("always_listen", false), ("check_updates", false)];

pub fn kept_in(file: &Path) -> Map<String, Value> {
    read_in(file).unwrap_or_else(|| UNREAD.iter().map(|(k, v)| (k.to_string(), json!(v))).collect())
}

/// What settings.json keeps ({} when there is no file), or None when the file is there and cannot be read or holds no
/// JSON object (said once): for whoever has settings read before to go on with those, never with the defaults.
pub fn read_in(file: &Path) -> Option<Map<String, Value>> {
    match places::read_private(file) {
        Ok(Value::Object(m)) => Some(m),
        other => {
            if !SAID_UNREAD.swap(true, Ordering::SeqCst) {
                let why = match other {
                    Err(e) => e.to_string(),
                    _ => tr("it is no JSON object", &[]),
                };
                eprintln!("kalino: {}", tr("{file} cannot be read ({why}); default settings apply until it can, and \
                                            the microphone listens only on request",
                                           &[("file", &file.display().to_string()), ("why", &why)]));
            }
            None
        }
    }
}

/// A setting's default on the system `os` names (os_of).
pub fn default_of(item: &Item, os: &str) -> Value {
    match item.name {
        "records" => json!(places::kalino().join(places::RUNS).display().to_string()),
        "listen_key" => json!(own::system(os).listen_key.into_iter().collect::<Vec<_>>()),
        "always_listen" | "check_updates" => json!(true),
        "fast" => json!(false),
        "lang" => json!(SYSTEM),
        "steps" => json!(STEPS_UNCHOSEN),
        "audio_cap" => json!(AUDIO_CAP_UNCHOSEN),
        "sensitivity" | "pause" => json!(levels::MEDIUM),
        _ => json!("low"),
    }
}

/// A setting's value in what settings.json keeps (`kept`), on the system `os`: the default where it keeps none, or one
/// of another shape (written by hand). Nothing is made or written to read it: check() does that when it is set.
pub fn value_in(kept: &Map<String, Value>, item: &Item, os: &str) -> Value {
    held(kept, item, os).filter(|v| shaped(item, v)).cloned().unwrap_or_else(|| default_of(item, os))
}

/// What settings.json keeps for a setting on the system `os`, of whatever shape.
fn held<'a>(kept: &'a Map<String, Value>, item: &Item, os: &str) -> Option<&'a Value> {
    if item.kind == Kind::Keys { kept.get(item.name).and_then(|v| v.get(os)) } else { kept.get(item.name) }
}

/// Whether `v` is of the shape `item`'s values take.
fn shaped(item: &Item, v: &Value) -> bool {
    match item.kind {
        Kind::Switch => v.is_boolean(),
        Kind::Choice => v.as_str().is_some_and(|t| choices(item).contains(&t)),
        Kind::Keys => v.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|c| c.as_u64().is_some_and(|c| c <= 0xFFFF))),
        Kind::Folder => v.as_str().is_some_and(|t| Path::new(t).is_absolute()),
    }
}

/// Why what settings.json keeps for a setting on the system `os` does not count, in the user's language: one of another
/// shape (written by hand), for which its default counts; None where it keeps none, or one that counts.
pub fn unused(kept: &Map<String, Value>, item: &Item, os: &str) -> Option<String> {
    let held = held(kept, item, os).filter(|v| !shaped(item, v))?;
    Some(tr("{name} in the settings file is {value}, which is invalid; the default is used",
            &[("name", item.name), ("value", &held.to_string())]))
}

static SAID_UNUSED: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// The voice heard as the settings in `kept` say, on the system `os`: its sensitivity and pause length (crates/voice's
/// levels), from the next thing said on.
pub fn hear_as(kept: &Map<String, Value>, os: &str) {
    let named = |name: &str| value_in(kept, item(name).expect("a setting of ITEMS"), os).as_str().unwrap_or("").to_string();
    levels::set_sensitivity(&named("sensitivity"));
    levels::set_pause(&named("pause"));
}

/// A setting's value now, on this machine. One kept that does not count (unused) is said once.
pub fn value(name: &str) -> Value {
    let item = item(name).expect("a setting of ITEMS");
    let (kept, os) = (kept(), std::env::consts::OS);
    if let Some(why) = unused(&kept, item, os) {
        let mut said = SAID_UNUSED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !said.contains(&item.name) {
            said.push(item.name);
            eprintln!("kalino: {why}");
        }
    }
    value_in(&kept, item, os)
}

/// Where each run's record goes (the setting records).
pub fn records() -> PathBuf {
    PathBuf::from(value("records").as_str().unwrap_or_default())
}

/// How deep the model thinks unless this run says (the setting effort).
pub fn effort() -> String {
    value("effort").as_str().unwrap_or("low").to_string()
}

/// The most steps one reply of the model's takes unless this run says (the setting steps).
pub fn steps() -> i64 {
    steps_of(&value("steps"))
}

/// A value of the setting steps as a number of steps.
pub fn steps_of(value: &Value) -> i64 {
    value.as_str().and_then(|v| v.parse().ok()).unwrap_or_else(|| STEPS_UNCHOSEN.parse().expect("a number"))
}

/// Whether a ChatGPT plan is asked for its fast mode unless this run says (the setting fast).
pub fn fast() -> bool {
    value("fast").as_bool().unwrap_or(false)
}

/// Whether the releases are looked at once a day by themselves (update's daily), as `kept` (what settings.json keeps)
/// has it on the system `os` (the setting check_updates).
pub fn checks_updates(kept: &Map<String, Value>, os: &str) -> bool {
    value_in(kept, item("check_updates").expect("a setting of ITEMS"), os) == json!(true)
}

/// `given` as a value of `item`, or why it cannot be one. A folder is made when it is missing and must take a file; a
/// switch takes true or false, and from a terminal on or off; keys are a list of key codes.
pub fn check(item: &Item, given: &Value) -> Result<Value, String> {
    let text = given.as_str().map(str::trim);
    match item.kind {
        Kind::Switch => match (given.as_bool(), text) {
            (Some(on), _) => Ok(json!(on)),
            (_, Some("on" | "true" | "yes")) => Ok(json!(true)),
            (_, Some("off" | "false" | "no")) => Ok(json!(false)),
            _ => Err(tr("{name} is on or off", &[("name", item.name)])),
        },
        Kind::Choice => match text.filter(|t| choices(item).contains(t)) {
            Some(t) => Ok(json!(t)),
            None => Err(tr("{name} is one of {choices}", &[("name", item.name), ("choices", &choices(item).join(", "))])),
        },
        Kind::Keys => {
            let codes: Option<Vec<u16>> = given.as_array()
                .map(|a| a.iter().map(|c| c.as_u64().and_then(|c| u16::try_from(c).ok())).collect())
                .and_then(|c: Option<Vec<u16>>| c.filter(|c| !c.is_empty()));
            codes.map(|c| json!(c)).ok_or_else(|| tr("{name} is a list of key codes", &[("name", item.name)]))
        }
        Kind::Folder => {
            let path = text.filter(|t| !t.is_empty()).ok_or_else(|| tr("{name} is a folder", &[("name", item.name)]))?;
            let path = spelled_out(path);
            if !path.is_absolute() {
                return Err(tr("{folder} is no full path of a folder", &[("folder", &path.display().to_string())]));
            }
            writable(&path).map_err(|why| tr("The folder {folder} cannot be written ({why})",
                                             &[("folder", &path.display().to_string()), ("why", &why.to_string())]))?;
            Ok(json!(path.display().to_string()))
        }
    }
}

/// A path with a leading ~ as the user's home folder.
pub fn spelled_out(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) =>
            places::home().join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(path),
    }
}

/// The folder made when missing, and a file written in it and taken away again.
fn writable(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let probe = folder.join(format!(".kalino-{}.tmp", std::process::id()));
    std::fs::write(&probe, b"")?;
    std::fs::remove_file(&probe)
}

/// Sets a setting to `given` on the system `os` (os_of), or back to its default (None), in settings.json: the value it
/// now has, or why it was not taken (nothing is written then).
pub fn set(name: &str, given: Option<&Value>, os: &str) -> Result<Value, String> {
    set_in(&config_file(), name, given, os)
}

/// Why a settings file that cannot be read was left as it is, in the user's language.
pub fn unreadable(file: &Path, e: &std::io::Error) -> String {
    tr("{file} cannot be read ({why}), so nothing was written over it",
       &[("file", &file.display().to_string()), ("why", &e.to_string())])
}

pub fn set_in(file: &Path, name: &str, given: Option<&Value>, os: &str) -> Result<Value, String> {
    let item = item_on(name, os)?;
    let checked = given.map(|g| check(item, g)).transpose()?;
    let mut kept = match places::read_private(file) {
        Ok(Value::Object(m)) => m,
        Ok(_) => Map::new(),
        Err(e) => return Err(unreadable(file, &e)),
    };
    match (item.kind, checked) {
        (Kind::Keys, held) => {
            let mut per = kept.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
            match held {
                Some(v) => per.insert(os.into(), v),
                None => per.remove(os),
            };
            if per.is_empty() { kept.remove(name) } else { kept.insert(name.into(), Value::Object(per)) };
        }
        (_, Some(v)) if name == "lang" && v == json!(SYSTEM) => {
            kept.remove(name);
        }
        (_, Some(v)) => {
            kept.insert(name.into(), v);
        }
        (_, None) => {
            kept.remove(name);
        }
    }
    places::write_private(file, &Value::Object(kept.clone())).map_err(|e| {
        tr("{file} cannot be written ({why})", &[("file", &file.display().to_string()), ("why", &e.to_string())])
    })?;
    Ok(value_in(&kept, item, os))
}

/// Whether a setting counts with the provider in use (`using`, "" for none): fast mode only with a ChatGPT plan; the
/// steps per reply with none yet, and with a planner that takes them (`one_call`: providers' acts_in_one_call), so not
/// with Claude nor a Qwen on one's own server; the speech APIs' cap only while one of them hears the user (`billed`:
/// providers' billed_hearing).
pub fn counts(item: &Item, using: &str, one_call: bool, billed: bool) -> bool {
    match item.name {
        "fast" => using == "chatgpt",
        "steps" => using.is_empty() || one_call,
        "audio_cap" => billed,
        _ => true,
    }
}

/// The config message's items: every setting the system `os` has that counts with the provider in use (`using`, its
/// planner's actions in one call or not: `one_call`), as it is now there, in the user's language, with `refused` (a
/// setting's name and why the value given it was not taken) in that one's note.
pub fn items(kept: &Map<String, Value>, os: &str, using: &str, one_call: bool, billed: bool,
             refused: Option<(&str, &str)>) -> Value {
    Value::Array(ITEMS.iter().filter(|i| on(i, os) && counts(i, using, one_call, billed)).map(|i| {
        let mut one = Map::new();
        one.insert("name".into(), json!(i.name));
        one.insert("title".into(), json!(tr(i.title, &[])));
        one.insert("group".into(), json!(i.group));
        one.insert("kind".into(), json!(i.kind.name()));
        one.insert("value".into(), value_in(kept, i, os));
        one.insert("default".into(), default_of(i, os));
        if i.kind == Kind::Choice {
            let all = choices(i);
            one.insert("choices".into(), json!(all));
            one.insert("labels".into(), json!(all.iter().map(|c| label(i, c)).collect::<Vec<_>>()));
        }
        let why = refused.filter(|(name, _)| *name == i.name).map(|(_, why)| why.to_string())
            .or_else(|| unused(kept, i, os));
        if let Some(why) = why {                    // a line on it only for a refusal or a value that does not count
            one.insert("note".into(), json!(why));
        }
        Value::Object(one)
    }).collect())
}

/// What kalino config says: every setting this machine has, or the one named, with its value and default, as lines
/// for a terminal.
pub fn lines(kept: &Map<String, Value>, only: Option<&str>) -> Result<Vec<String>, String> {
    let os = std::env::consts::OS;
    let shown: Vec<&Item> = match only {
        Some(name) => vec![item_on(name, os)?],
        None => ITEMS.iter().filter(|i| on(i, os)).collect(),
    };
    Ok(shown.iter().map(|i| {
        let (now, by_default) = (said(&value_in(kept, i, os), os), said(&default_of(i, os), os));
        let mut line = format!("{} = {now}  ({}: {by_default})", i.name, tr("default", &[]));
        let about = [tr(i.title, &[]), if i.kind == Kind::Choice { choices(i).join(", ") } else { String::new() },
                     if i.help.is_empty() { String::new() } else { tr(i.help, &[]) }];
        line.push_str(&format!("\n    {}", about.iter().filter(|a| !a.is_empty()).cloned().collect::<Vec<_>>().join("; ")));
        if let Some(why) = unused(kept, i, os) {
            line.push_str(&format!("\n    {why}"));
        }
        line
    }).collect())
}

/// A value as a terminal shows it on the system `os`: a switch on or off, keys by the names their agent's menu gives
/// them, any other as it is.
fn said(v: &Value, os: &str) -> String {
    match v {
        Value::Bool(on) => (if *on { "on" } else { "off" }).into(),
        Value::String(s) => s.clone(),
        Value::Array(codes) => codes.iter().filter_map(|c| u16::try_from(c.as_u64()?).ok()).map(|c| {
            tr(&kalino_wire::wire::key_name(os == "macos", c), &[("code", &c.to_string())])
        }).collect::<Vec<_>>().join(&tr(" or ", &[])),
        other => other.to_string(),
    }
}
