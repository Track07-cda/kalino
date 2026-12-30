//! What the agent keeps itself in a file of its own (folder::WINDOW), from one start to the next: only what an older
//! agent's file held of the core's settings (the key the user taps to be heard and whether they are heard all the
//! time, the core's to keep: its config message), handed to the core once (older), then left out of the file. What
//! else an older file holds (where its panel was) is not read. And the keys as the core's config message has them
//! (keys_in).

use crate::bridge;
use crate::hand::RIGHT_CTRL;
use crate::wire::Json;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The keys tapped to be heard, as the core last said (right Ctrl until it does).
    pub trigger: Vec<u16>,
    /// What an older agent's file kept of the core's two, by the core's names (listen_key, always_listen), until the
    /// core has them.
    pub older: Json,
}

impl Settings {
    /// The settings a file holds; what it lacks is as at the first start.
    pub fn of(v: &Value) -> Settings {
        let trigger: Vec<u16> = v["trigger"].as_array().map_or(vec![], |a| {
            a.iter().filter_map(|k| k.as_u64()).filter_map(|k| u16::try_from(k).ok()).collect()
        });
        let mut older = Json::new();
        if !trigger.is_empty() && trigger != [RIGHT_CTRL] {
            older.insert("listen_key".into(), json!(trigger));
        }
        if let Some(always) = v["always_listen"].as_bool() {
            older.insert("always_listen".into(), json!(always));
        }
        Settings { trigger: vec![RIGHT_CTRL], older }
    }

    /// The settings as the file holds them: what an older file kept for the core while the core does not have it yet
    /// (under the names that file gave them).
    pub fn json(&self) -> Value {
        let mut out = Json::new();
        if let Some(keys) = self.older.get("listen_key") {
            out.insert("trigger".into(), keys.clone());
        }
        if let Some(always) = self.older.get("always_listen") {
            out.insert("always_listen".into(), always.clone());
        }
        Value::Object(out)
    }

    pub fn load(file: &Path) -> Settings {
        let held = std::fs::read(file).ok();
        Settings::of(&held.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null))
    }

    pub fn save(&self, file: &Path) {
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::write(file, serde_json::to_vec_pretty(&self.json()).unwrap_or_default());
    }
}

/// The keys tapped to be heard as a config message of the core's has them (listen_key, which the agent sends it with
/// bridge::configure); none where it carries no keys, and the ones there are stay.
pub fn keys_in(config: &Json) -> Vec<u16> {
    bridge::setting(config, bridge::LISTEN_KEY).and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|k| k.as_u64()).filter_map(|k| u16::try_from(k).ok()).collect())
        .unwrap_or_default()
}
