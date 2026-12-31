//! The page in the agent's window and the agent: what the page sends goes where protocol/ says, the core's messages
//! reach the page as they are, in order, kept for a page that loads late or again, nothing in them breaks the script
//! that carries them, and the page's files come from its folder alone. The same cases as the Mac's
//! (tests/swift/KalinoCoreTests/BridgeTests.swift).
use super::*;
use crate::transcript::Transcript;
use std::path::Path;

fn protocol() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol")
}

fn schema() -> Value {
    serde_json::from_str(&std::fs::read_to_string(protocol().join("schema.json")).unwrap()).unwrap()
}

/// The names a definition of the schema is one of: hostEvent -> ["stop", "quit", ...].
fn one_of(name: &str) -> Vec<String> {
    schema()["$defs"][name]["oneOf"].as_array().unwrap().iter()
        .map(|r| r["$ref"].as_str().unwrap().rsplit('/').next().unwrap().to_string()).collect()
}

/// The samples whose names start with `prefix` and a dash, sorted: their names and their text.
fn samples(prefix: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = std::fs::read_dir(protocol().join("samples")).unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_str().unwrap();
            n.starts_with(&format!("{prefix}-")) && n.ends_with(".json")
        })
        .map(|p| (p.file_name().unwrap().to_str().unwrap().to_string(), std::fs::read_to_string(&p).unwrap()))
        .collect();
    found.sort();
    found
}

fn sample(name: &str) -> Json {
    object(&std::fs::read_to_string(protocol().join("samples").join(format!("{name}.json"))).unwrap())
}

fn object(text: &str) -> Json {
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => m,
        _ => Json::new(),
    }
}

/// The messages a script from showing hands the page.
fn shown(script: Option<String>) -> Vec<Value> {
    let Some(script) = script else { return Vec::new() };
    let head = format!("window.{DELIVER}(");
    assert!(script.starts_with(&head) && script.ends_with(");"), "{script}");
    serde_json::from_str::<Vec<Value>>(&script[head.len()..script.len() - 2]).unwrap()
}

fn values(messages: &[Json]) -> Vec<Value> {
    messages.iter().map(|m| Value::Object(m.clone())).collect()
}

#[test]
fn the_host_events_and_the_messages_are_the_schemas() {
    assert_eq!(HostEvent::ALL.iter().map(|e| e.name()).collect::<Vec<_>>(), one_of("hostEvent"));
    assert_eq!(Shown::ALL.iter().map(|s| s.name()).collect::<Vec<_>>(), one_of("show"));
    let schema = schema();
    for kind in Shown::ALL {                            // each message has its own name for a key
        let required = schema["$defs"][kind.name()]["required"].as_array().unwrap();
        assert!(required.contains(&json!(kind.name())), "{}", kind.name());
    }
    for e in HostEvent::ALL {
        assert_eq!(HostEvent::named(e.name()), Some(e));
    }
}

#[test]
fn the_apps_own_message_is_the_schemas() {
    let host = &schema()["$defs"]["hostMessage"]["properties"]["host"]["properties"];
    assert_eq!(json!(HostView::ALL.iter().map(|v| v.name()).collect::<Vec<_>>()), host["view"]["enum"]);
    assert_eq!(view(HostView::Settings), sample("app-view-settings"));
    assert_eq!(kind(&view(HostView::Settings)), None, "none of the core's");
    let missing = Standing { missing: Some(vec!["screen".into(), "input".into()]), ..Standing::default() };
    assert_eq!(standing(&missing), sample("app-permissions"));
    let heard = Standing { listening: Some(true), always: Some(false), keys: Some("Right Command".into()),
                           ..Standing::default() };
    assert_eq!(standing(&heard), sample("app-listening"));
    let all_the_time = Standing { listening: Some(true), always: Some(true), keys: Some("Right Command".into()),
                                  ..Standing::default() };
    assert_eq!(standing(&all_the_time), sample("app-always"), "heard all the time: listening too");
    let core = sample("app-core");
    let said: Vec<String> = serde_json::from_value(core["host"]["core"]["lines"].clone()).unwrap();
    assert!(!said.is_empty());
    assert_eq!(standing(&Standing { core: Some((false, said)), ..Standing::default() }), core);
    assert_eq!(host["core"]["properties"]["lines"]["maxItems"], json!(CORE_LINES));
    let many: Vec<String> = (1..=30).map(|n| format!("line {n}")).collect();
    let newest = standing(&Standing { core: Some((true, many.clone())), ..Standing::default() });
    assert_eq!(newest["host"]["core"]["lines"], json!(many[many.len() - CORE_LINES..]), "the newest twenty");
}

#[test]
fn each_sample_goes_where_it_belongs() {
    let (events, hosts, shows) = (samples("event"), samples("host"), samples("show"));
    assert!(events.len() >= 7 && shows.len() >= 5);
    let kinds: std::collections::BTreeSet<String> = hosts.iter()
        .map(|(_, text)| object(text)["kind"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(kinds, HostEvent::ALL.iter().map(|e| e.name().to_string()).collect(), "a sample of each host event");
    for (name, text) in &events {
        assert_eq!(route(text), Route::Inbox(object(text)), "{name}");
    }
    for (name, text) in &hosts {
        let event = object(text);
        let kind = HostEvent::named(event["kind"].as_str().unwrap()).expect(name);
        assert_eq!(route(text), Route::Host(kind, event), "{name}");
    }
    let Route::Host(HostEvent::Layout, event) = route(r#"{"kind": "layout", "as": "window"}"#) else {
        panic!("a layout is not the app's")
    };
    assert_eq!(event["as"], "window", "what the app needs to know of it comes with it");
    for (name, text) in &shows {
        let named = name.trim_end_matches(".json").split('-').nth(1).unwrap();
        assert_eq!(kind(&object(text)).map(Shown::name), Some(named), "{name}");
    }
}

/// The item that updates Kalino as a providers message names it: its words, whether it can be picked, and this
/// version; a look for one where it names none; none from a message that is no providers message.
#[test]
fn the_update_item_is_the_one_the_providers_message_names() {
    let item = |title: &str, pick: bool| Some(Update { title: title.into(), pick, current: "0.2.6".into() });
    assert_eq!(update(&sample("show-providers")), item("Check for updates", true));
    assert_eq!(update(&sample("show-providers-newer")), item("Update to 0.3.0", true));
    assert_eq!(update(&sample("show-providers-updating")), item("Checking for updates…", false));
    assert_eq!(update(&sample("show-state-acting")), None);
    assert_eq!(update(&object(r#"{"providers": {}}"#)), Some(Update::default()), "a core with no item that updates");
}

#[test]
fn what_is_no_event_goes_nowhere() {
    for body in ["", "not json", "[1]", "\"stop\"", "{}", r#"{"kind": 3}"#, r#"{"kind": ""}"#, "7", r#"["kind"]"#] {
        assert_eq!(route(body), Route::Dropped, "{body}");
    }
    // An event of a kind the agent has no name for goes to the core as it is.
    let Route::Inbox(e) = route(r#"{"kind": "window", "size": "large"}"#) else { panic!("went elsewhere") };
    assert_eq!(e["size"], "large");
    assert_eq!((kind(&Json::new()), kind(&object(r#"{"voice": true}"#))), (None, None));
}

/// Words of every kind, and the two characters that end a line in a JavaScript string before ES2019.
const AWKWARD: [&str; 6] = ["quote \" and \\ backslash", "</script><script>alert(1)</script>", "line\nbreak\ttab",
                            "sep\u{2028}ara\u{2029}tors", "\u{5B8C}\u{6210} \u{1F600}", "${x} `tick` 'single'"];

#[test]
fn json_for_a_script_carries_every_character() {
    for words in AWKWARD {
        let message = json!({"chat": {"who": "assistant", "text": words, "detail": words}});
        let text = json(&message).unwrap();
        assert!(!text.contains('\u{2028}') && !text.contains('\u{2029}') && !text.contains('\n'), "{text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), message);
    }
    assert_eq!((json(&json!("a string alone")), json(&json!(7))), (None, None));
}

#[test]
fn the_script_hands_the_page_its_messages_in_one_call() {
    assert_eq!(showing(&[]), None);
    let messages: Vec<Value> = AWKWARD.iter().map(|w| json!({"caption": w})).collect();
    let script = showing(&messages.iter().map(|m| json(m).unwrap()).collect::<Vec<_>>());
    assert_eq!(shown(script), messages);
}

#[test]
fn the_host_script_is_the_protocols_with_the_language_and_its_lines() {
    let file = std::fs::read_to_string(protocol().join("host.js")).unwrap();
    assert_eq!(HOST_SCRIPT, file, "the one in protocol/, as it is there");
    let texts = object(r#"{"Done": "完成", "Stop \"it\"": "line\u2028two", "</script>": "x"}"#);
    let script = host("zh", &texts);
    assert!(!script.contains('\u{2028}'));
    let head = format!("({})(", file.trim_end());
    assert!(script.starts_with(&head) && script.ends_with(");"), "the file called with what the page is given");
    let given = object(&script[head.len()..script.len() - 2]);
    assert_eq!((given["lang"].as_str(), Value::Object(given["texts"].as_object().unwrap().clone())),
               (Some("zh"), Value::Object(texts)));
    for part in ["window.kalino = {", "window.ipc.postMessage(", "window.webkit.messageHandlers.kalino",
                 "send: (event) =>", "JSON.stringify(event)", "on: (h) =>",
                 &format!("Object.defineProperty(window, \"{DELIVER}\"")] {
        assert!(file.contains(part), "{part}");
    }
}

/// A folder of its own for a test, new each run, in the system's folder for such files.
fn scratch(name: &str) -> PathBuf {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("kalino-bridge-{name}-{}-{now}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_pages_files_are_where_kalino_ui_says_else_beside_the_program() {
    let here = Path::new("/home/someone/work");
    assert_eq!(folder(Some("/opt/ui/dist"), Path::new("/x/kalino-agent"), here), Path::new("/opt/ui/dist"));
    assert_eq!(folder(Some(""), Path::new("/x/kalino-agent"), here), Path::new("/x/ui"));
    assert_eq!(folder(None, Path::new("/x/kalino-agent"), here), Path::new("/x/ui"));
    assert_eq!(folder(Some("client/ui/../ui/dist"), Path::new("/x/kalino-agent"), here),
               Path::new("/home/someone/work/client/ui/dist"));
    #[cfg(unix)]
    {
        let top = scratch("link");
        let (real, bin) = (top.join("pkg"), top.join("bin"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(real.join("kalino-agent"), b"").unwrap();
        std::os::unix::fs::symlink(real.join("kalino-agent"), bin.join("kalino-agent")).unwrap();
        assert_eq!(folder(None, &bin.join("kalino-agent"), here), std::fs::canonicalize(&real).unwrap().join("ui"));
    }
}

#[test]
fn the_page_is_served_from_its_folder_and_from_nowhere_else() {
    let top = scratch("page");
    let ui = top.join("ui");
    std::fs::create_dir_all(ui.join("assets")).unwrap();
    std::fs::write(ui.join("index.html"), b"<!doctype html><title>Kalino</title>").unwrap();
    std::fs::write(ui.join("assets").join("index-1a2b.js"), b"console.log(1)").unwrap();
    std::fs::write(ui.join("assets").join("index-3c4d.css"), b"body{}").unwrap();
    std::fs::write(top.join("secret.txt"), b"not the page's").unwrap();
    let got = |path: &str| page_file(&ui, path);
    assert_eq!(got("/index.html"), Some((b"<!doctype html><title>Kalino</title>".to_vec(), "text/html; charset=utf-8")));
    assert_eq!(got("/"), got("/index.html"), "the folder's own address is its page");
    assert_eq!(got("/assets/index-1a2b.js").map(|f| f.1), Some("text/javascript; charset=utf-8"));
    assert_eq!(got("/assets/index-3c4d.css?v=1#x").map(|f| f.1), Some("text/css; charset=utf-8"));
    for out in ["/../secret.txt", "/assets/../../secret.txt", "/%2e%2e/secret.txt", "/assets/..\\..\\secret.txt",
                "//etc/passwd", "/nothing.js", "/assets"] {
        assert_eq!(got(out), None, "{out}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(top.join("secret.txt"), ui.join("out.txt")).unwrap();
        assert_eq!(got("/out.txt"), None, "a link out of the folder");
    }
    assert!(PAGE.starts_with(&format!("{SCHEME}://")) && PAGE_POLICY.contains("connect-src 'none'"));
}

fn line(who: &str, text: &str, key: &str) -> Json {
    let mut l = json!({"who": who, "text": text});
    if !key.is_empty() {
        l["key"] = json!(key);
    }
    object(&json!({"chat": l}).to_string())
}

fn kept(log: &ShowLog) -> Vec<Value> {
    log.messages().iter().map(|m| serde_json::from_str(m).unwrap()).collect()
}

fn msg(v: Value) -> Json {
    object(&v.to_string())
}

#[test]
fn what_comes_before_the_load_waits_in_order_then_each_goes_as_it_comes() {
    let mut log = ShowLog::new();
    let first = [msg(json!({"state": "Acting", "status": "Acting"})), line("user", "hi", "u1"),
                 msg(json!({"caption": "open"}))];
    for m in &first {
        assert_eq!(log.take(m), None);
    }
    assert_eq!(shown(log.load()), values(&first));
    let next = line("assistant", "Opened it", "");
    assert_eq!(shown(log.take(&next)), values(&[next.clone()]));
    log.unload();                                       // the page loads again: what comes meanwhile waits
    let meanwhile = line("note", "Done", "");
    assert_eq!(log.take(&meanwhile), None);
    assert_eq!(shown(log.load()), values(&[first[0].clone(), first[1].clone(), first[2].clone(), next, meanwhile]));
    assert_eq!((log.take(&msg(json!({"voice": true}))), log.take(&Json::new())), (None, None), "none for the page");
}

#[test]
fn the_latest_of_each_state_providers_caption_and_download_is_kept() {
    let mut log = ShowLog::new();
    let ones = [json!({"state": "Acting", "status": "Acting"}), json!({"providers": {"use": "a"}}),
                json!({"caption": "op"}), json!({"download": {"id": "asr", "done": 1, "state": "running"}}),
                json!({"download": {"id": "tts", "done": 1, "state": "running"}})];
    let later = [json!({"state": "Done", "status": "Done"}), json!({"providers": {"use": "b"}}),
                 json!({"caption": "open"}), json!({"download": {"id": "asr", "done": 9, "state": "done"}})];
    for m in ones.iter().chain(&later) {
        log.take(&msg(m.clone()));
    }
    assert_eq!(kept(&log), [later[0].clone(), later[1].clone(), later[2].clone(), later[3].clone(), ones[4].clone()]);
}

#[test]
fn the_apps_own_message_goes_in_order_once() {
    let mut log = ShowLog::new();
    let state = msg(json!({"state": "Acting", "status": "Acting"}));
    let user = line("user", "hi", "u1");
    let waiting = [log.take(&state), log.take(&view(HostView::Conversation)), log.take(&user),
                   log.take(&view(HostView::Settings))];      // the latest, in the place of the first
    assert!(waiting.iter().all(Option::is_none));
    assert_eq!(shown(log.load()), values(&[state.clone(), view(HostView::Settings), user.clone()]));
    let live = view(HostView::Conversation);                   // to a page that has loaded: at once
    assert_eq!(shown(log.take(&live)), values(&[live]));
    log.unload();                                              // a page loading again starts in its own view
    assert_eq!(shown(log.load()), values(&[state.clone(), user.clone()]));
    log.unload();
    log.take(&view(HostView::Settings));                       // told while it loads: given as it has loaded
    let note = line("note", "Done", "");
    log.take(&note);
    assert_eq!(shown(log.load()), values(&[state.clone(), user.clone(), view(HostView::Settings), note.clone()]));
    assert_eq!(kept(&log), values(&[state, user, note]));
}

#[test]
fn how_the_app_stands_is_kept_as_one_and_given_again() {
    let mut log = ShowLog::new();
    let state = msg(json!({"state": "Done", "status": "Done"}));
    let missing = Some(vec!["screen".to_string(), "input".to_string()]);
    log.take(&standing(&Standing { missing: missing.clone(), ..Standing::default() }));
    log.take(&state);
    log.take(&standing(&Standing { listening: Some(true), always: Some(true), keys: Some("Right Command".into()),
                                   ..Standing::default() }));
    log.take(&view(HostView::Settings));
    let all = standing(&Standing { missing, listening: Some(true), always: Some(true),
                                   keys: Some("Right Command".into()), core: None });
    assert_eq!(shown(log.load()), values(&[all, state.clone(), view(HostView::Settings)]));
    let now = standing(&Standing { missing: Some(Vec::new()), listening: Some(true), ..Standing::default() });
    assert_eq!(shown(log.take(&now)), values(&[now]), "to a page that has loaded: as it is");
    log.unload();                                              // loading again: how it stands now, once
    let latest = standing(&Standing { missing: Some(Vec::new()), listening: Some(true), always: Some(true),
                                      keys: Some("Right Command".into()), core: None });
    assert_eq!(shown(log.load()), values(&[latest, state]));
}

#[test]
fn a_keyed_line_is_rewritten_where_it_is_and_the_users_words_too() {
    let mut log = ShowLog::new();
    for m in [line("assistant", "Writing: 4 lines", "p9"), line("user", "and", "u1"), line("user", "and then", "u1"),
              line("assistant", "Wrote 12 lines", "p9"), line("user", "and then blue", "u1"), line("note", "Paused", ""),
              line("user", "and then blue please", "u1"), line("user", "", "u2")] {
        log.take(&m);
    }
    assert_eq!(kept(&log), values(&[line("assistant", "Wrote 12 lines", "p9"), line("user", "and then blue please", "u1"),
                                    line("note", "Paused", "")]));
}

#[test]
fn the_oldest_lines_go_first() {
    let mut log = ShowLog::new();
    log.take(&msg(json!({"providers": {"use": "a"}})));
    for k in 0..ShowLog::MOST * 2 {
        log.take(&line("assistant", &format!("step {k}"), ""));
    }
    let kept = kept(&log);
    assert!(kept.len() <= ShowLog::MOST + ShowLog::MOST / 4 && kept.len() >= ShowLog::MOST, "{}", kept.len());
    assert_eq!(kept[0], json!({"providers": {"use": "a"}}));
    assert_eq!(kept.last().unwrap(), &Value::Object(line("assistant", &format!("step {}", ShowLog::MOST * 2 - 1), "")));
}

/// The conversation's lines as a page shows them from the messages it is given: the user's words in the last line
/// while it is theirs, each piece's in the line it began in (Transcript), another line with an earlier one's key in that
/// one's place, a line with no words not at all.
fn render(messages: &[Value]) -> Vec<String> {
    let mut t = Transcript::default();
    let mut lines: Vec<String> = Vec::new();
    let mut keyed: HashMap<String, usize> = HashMap::new();
    let mut said: HashMap<usize, usize> = HashMap::new();       // each of the user's lines' place, by its number
    for m in messages {
        let Some(l) = m.get("chat") else { continue };
        let text = l["text"].as_str().unwrap_or("");
        if text.is_empty() {
            continue;
        }
        let who = l["who"].as_str().unwrap_or("note");
        let key = l["key"].as_str().unwrap_or("");
        if who == "user" {
            let Some((words, line, fresh)) = t.hear(text, key) else { continue };
            if fresh {
                said.insert(line, lines.len());
                lines.push(format!("user: {words}"));
            } else {
                lines[said[&line]] = format!("user: {words}");
            }
        } else if let Some(&i) = keyed.get(key).filter(|_| !key.is_empty()) {
            lines[i] = format!("{who}: {text}");
        } else {
            t.broken();
            lines.push(format!("{who}: {text}"));
            if !key.is_empty() {
                keyed.insert(key.to_string(), lines.len() - 1);
            }
        }
    }
    lines
}

/// A page given what was kept shows what one given every message as it came shows.
fn replays(messages: &[Json], load_at: Option<usize>) -> bool {
    let mut log = ShowLog::new();
    let mut live: Vec<Value> = Vec::new();
    for (k, m) in messages.iter().enumerate() {
        if Some(k) == load_at {
            live = shown(log.load());
        }
        live.extend(shown(log.take(m)));
    }
    log.unload();
    let again = render(&shown(log.load()));
    let all = render(&values(messages));
    again == all && (if load_at.is_none() { live.is_empty() } else { render(&live) == all })
}

#[test]
fn the_shared_conversations_come_back_as_they_were() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/transcript.json");
    let data: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let cases = data["talk"].as_array().unwrap();
    assert!(cases.len() >= 5);
    for c in cases {
        let messages: Vec<Json> = c["said"].as_array().unwrap().iter().map(|piece| match piece.as_array() {
            Some(p) if p.len() == 2 => line("user", p[1].as_str().unwrap(), p[0].as_str().unwrap()),
            _ => line("assistant", "between", ""),
        }).collect();
        assert!(replays(&messages, None) && replays(&messages, Some(messages.len() / 2)), "{c}");
    }
}

#[test]
fn any_conversation_comes_back_as_it_was() {
    let others = [msg(json!({"state": "Acting", "status": "Acting"})), msg(json!({"caption": "op"})),
                  msg(json!({"providers": {"use": "a"}}))];
    let mut seed: u64 = 7;
    let mut next = |n: usize| -> usize {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) % n as u64) as usize
    };
    for round in 0..300 {
        let mut messages: Vec<Json> = Vec::new();
        let mut said: HashMap<String, String> = HashMap::new();
        for _ in 0..5 + next(40) {
            match next(9) {
                0..=2 => {                              // a piece of talk, its words so far growing
                    let key = format!("u{}", next(4));
                    let word = ["open", "the", "mail", "now"][next(4)];
                    let words = said.get(&key).map_or(String::new(), |s| format!("{s} ")) + word;
                    let forget = next(6) == 0;
                    said.insert(key.clone(), if forget { String::new() } else { words.clone() });
                    let keyless = next(8) == 0;
                    messages.push(line("user", &words, if keyless { "" } else { &key }));
                }
                3 | 4 => {
                    let step = format!("step {}", next(50));
                    let key = if next(2) == 0 { String::new() } else { format!("a{}", next(3)) };
                    messages.push(line("assistant", &step, &key));
                }
                5 => messages.push(line(["note", "assistant", "user"][next(3)], "", "")),
                6 => {
                    let words = ["Done", "Paused", "Stuck"][next(3)];
                    let key = if next(4) == 0 { "n1" } else { "" };
                    messages.push(line("note", words, key));
                }
                _ => messages.push(others[next(3)].clone()),
            }
        }
        let load_at = if round % 3 == 0 { None } else { Some(next(messages.len())) };
        assert!(replays(&messages, load_at), "round {round}");
    }
}

/// The settings an app applies itself are settings the schema names, read from the config sample as it carries them.
#[test]
fn the_apps_own_settings_are_the_schemas() {
    let names = schema()["$defs"]["setting"]["enum"].clone();
    for name in [ALWAYS_LISTEN, LISTEN_KEY] {
        assert!(names.as_array().unwrap().contains(&json!(name)), "{name}");
    }
    let shown = object(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../protocol/samples/show-config.json")).unwrap());
    assert_eq!(setting(&shown, ALWAYS_LISTEN), Some(&json!(true)));
    assert_eq!(setting(&shown, LISTEN_KEY), Some(&json!([54])));
    assert_eq!(setting(&shown, "nothing"), None);
    assert_eq!(Value::Object(configure(ALWAYS_LISTEN, json!(false))),
               json!({"kind": "configure", "name": "always_listen", "value": false}));
}
