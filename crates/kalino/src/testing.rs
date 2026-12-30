//! What the tests of this crate share: a home of their own for the whole test run, so that nothing a test does reaches
//! the user's settings, keys or records. Every test that reads where
//! things are kept calls home() first. Nor the user's own API keys: a provider whose environment variable gives a key
//! has none here.

use std::path::PathBuf;
use std::sync::OnceLock;

/// The test run's home, Kalino's folder in it (.kalino), and the folders earlier versions kept things in (.config,
/// .local/share, .cache) in it too, set once for the process; the user's language English.
pub fn home() -> &'static PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = std::env::temp_dir().join(format!("kalino-tests-{}", std::process::id())).join("u");
        std::fs::create_dir_all(home.join(".config")).expect("a home for the tests");
        std::env::set_var(kalino_wire::folder::VARIABLE, home.join(".kalino"));
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
        std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
        std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
        std::env::set_var("KALINO_LANG", "en");
        for v in ["ANTHROPIC_API_KEY", "DEEPSEEK_API_KEY", "GEMINI_API_KEY", "OPENAI_API_KEY", "OPENAI_BASE_URL",
                  "ANTHROPIC_BASE_URL"] {
            std::env::remove_var(v);
        }
        home
    })
}

/// Text written with the test run's home in it, as written with the home the fixtures were recorded with (/home/u).
pub fn as_recorded(text: &str) -> String {
    text.replace(&home().display().to_string(), "/home/u")
}

/// Held by a test that writes the test run's own settings file, or reads what others may write there, so that each
/// sees the file as it left it.
pub static SETTINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// SETTINGS held, a test that failed holding it notwithstanding.
pub fn settings_held() -> std::sync::MutexGuard<'static, ()> {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A file of protocol/, the one definition of the messages between the core and its windows, as JSON.
fn protocol(name: &str) -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol").join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A sample of protocol/samples, by its file's name.
pub fn sample(name: &str) -> serde_json::Value {
    protocol(&format!("samples/{name}"))
}

/// Why `message` is not what protocol/schema.json's $defs/`def` defines, as far as the definitions of the messages the
/// core reads and sends use JSON Schema (an object's properties, those it must have and whether it may have others; a
/// string, a number, an integer and its least, a boolean, an array and its items; a constant, an enum, a reference,
/// one of several); None when it is.
pub fn unlike(def: &str, message: &serde_json::Value) -> Option<String> {
    let schema = protocol("schema.json");
    against(&schema, &schema["$defs"][def], message, def)
}

fn against(schema: &serde_json::Value, s: &serde_json::Value, m: &serde_json::Value, at: &str) -> Option<String> {
    use serde_json::Value;
    if let Some(name) = s.get("$ref").and_then(Value::as_str).and_then(|r| r.rsplit('/').next()) {
        return against(schema, &schema["$defs"][name], m, at);
    }
    if let Some(choices) = s.get("enum").and_then(Value::as_array).filter(|c| !c.contains(m)) {
        return Some(format!("{at}: {m} is none of {choices:?}"));
    }
    if s.get("const").is_some_and(|c| c != m) {
        return Some(format!("{at}: {m} is not {}", s["const"]));
    }
    for key in ["anyOf", "oneOf"] {
        let ways = s.get(key).and_then(Value::as_array);
        if ways.is_some_and(|ways| ways.iter().all(|w| against(schema, w, m, at).is_some())) {
            return Some(format!("{at}: {m} is none of its {key}"));
        }
    }
    let kind = s.get("type").and_then(Value::as_str).unwrap_or("");
    let is = match kind {
        "object" => m.is_object(),
        "string" => m.is_string(),
        "number" => m.is_number(),
        "integer" => m.is_i64() || m.is_u64(),
        "boolean" => m.is_boolean(),
        "array" => m.is_array(),
        _ => true,
    };
    if !is {
        return Some(format!("{at}: {m} is not of the kind {kind}"));
    }
    if let (Some(least), Some(n)) = (s.get("minimum").and_then(Value::as_f64), m.as_f64()) {
        if n < least {
            return Some(format!("{at}: {n} is less than {least}"));
        }
    }
    if let Some(items) = m.as_array().and(s.get("items")) {
        return m.as_array().into_iter().flatten().enumerate()
            .find_map(|(i, item)| against(schema, items, item, &format!("{at}[{i}]")));
    }
    let Some(o) = m.as_object().filter(|_| kind == "object") else { return None };
    let mut required = s["required"].as_array().into_iter().flatten().filter_map(Value::as_str);
    if let Some(k) = required.find(|k| !o.contains_key(*k)) {
        return Some(format!("{at}: it has no {k}"));
    }
    let properties = s["properties"].as_object();
    for (k, v) in o {
        match (properties.and_then(|p| p.get(k)), s.get("additionalProperties")) {
            (Some(p), _) => {
                if let Some(why) = against(schema, p, v, &format!("{at}.{k}")) {
                    return Some(why);
                }
            }
            (None, Some(Value::Bool(false))) => return Some(format!("{at}: {k} is none of its properties")),
            (None, Some(other)) => {
                if let Some(why) = against(schema, other, v, &format!("{at}.{k}")) {
                    return Some(why);
                }
            }
            (None, None) => {}
        }
    }
    None
}

// The lines this kalino says otherwise than Python's record, and the record read through them: tests/rust/renamed.rs,
// which every crate's tests share.
