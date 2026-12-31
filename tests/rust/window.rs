//! What passes between the agent and its window's library, read back as it was written; the two layouts where the
//! page names them and where they open; the tray's menu.
use super::*;
use crate::hand::Update;
use std::path::Path;

#[test]
fn what_happens_in_the_window_is_read_as_it_was_told() {
    for h in [Happened::Page(r#"{"kind": "say", "text": "hi \"there\""}"#.into()), Happened::Loaded, Happened::Unloading,
              Happened::Menu(item::QUIT.into()), Happened::Hidden, Happened::Nothing] {
        assert_eq!(Happened::read(&h.text()), h);
    }
    assert_eq!(Happened::read("not json"), Happened::Nothing);
}

#[test]
fn the_layouts_are_the_ones_the_page_asks_for() {
    let schema: Value = serde_json::from_str(&std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol/schema.json")).unwrap()).unwrap();
    let asked = &schema["$defs"]["layout"]["properties"]["as"]["enum"];
    assert_eq!(asked, &json!([Layout::Panel.name(), Layout::Window.name(), TUCKED]), "protocol/schema.json, layout");
    assert_eq!((Layout::named("panel"), Layout::named("window"), Layout::named("big")),
               (Some(Layout::Panel), Some(Layout::Window), None));
}

#[test]
fn the_window_shows_in_pictures_only_where_asked() {
    assert!(!in_pictures(None));
    assert!(!in_pictures(Some("")));
    assert!(!in_pictures(Some("0")));
    assert!(in_pictures(Some("1")));
    assert!(in_pictures(Some("yes")));
}

#[test]
fn the_panel_opens_at_the_right_and_the_window_in_the_middle() {
    let screen = (0.0, 32.0, 1920.0, 1048.0);
    assert_eq!(placed(Layout::Panel, screen), (1920.0 - 360.0 - 16.0, 32.0 + 104.8, 360.0, 1048.0 * 0.7));
    assert_eq!(placed(Layout::Window, screen), ((1920.0 - 820.0) / 2.0, 32.0 + (1048.0 - 720.0) / 2.0, 820.0, 720.0));
    let small = placed(Layout::Window, (0.0, 0.0, 800.0, 600.0));
    assert_eq!((small.2, small.3), (720.0, 520.0), "a small screen: room left round it");
}

#[test]
fn the_menu_says_how_things_stand_and_each_item_has_its_id() {
    let s = MenuState::new(false, true, true, "", "");
    let items = menu(&s, false);
    let ids: Vec<&str> = items.iter().filter_map(|i| i["id"].as_str()).collect();
    assert_eq!(ids, [item::SETTINGS, item::ALWAYS, item::STOP, item::SHOW, item::UPDATE, item::QUIT]);
    assert_eq!(items[0]["label"], "Settings…");
    assert_eq!(items[1]["label"], json!(s.line()), "the line to read, with no id");
    assert_eq!(items.iter().filter(|i| i["separator"] == json!(true)).count(), 3, "between the groups");
    let named = |id: &str, shown: bool| menu(&s, shown).into_iter().find(|i| i["id"] == json!(id)).unwrap();
    assert_eq!(named(item::ALWAYS, false)["checked"], json!(true));
    assert_eq!(named(item::SHOW, false)["label"], "Show window");
    assert_eq!(named(item::SHOW, true)["label"], "Hide window");
    assert_eq!(named(item::UPDATE, false)["label"], "Check for updates", "before the core has said");
    let told = |title: &str, pick: bool| MenuState { update: Update { title: title.into(), pick, current: "0.2.6".into() },
                                                     ..s.clone() };
    let update = menu(&told("Update to 0.3.0", true), false).into_iter().find(|i| i["id"] == json!(item::UPDATE));
    assert_eq!(update.unwrap()["label"], "Update to 0.3.0\t0.2.6", "the core's words, this version on the right");
    let latest = menu(&told("Up to date", false), false);
    assert!(latest.iter().all(|i| i["id"] != json!(item::UPDATE)), "nothing to pick: a line to read");
    assert!(latest.iter().any(|i| i["label"] == json!("Up to date\t0.2.6") && i.get("id").is_none()));
}

#[test]
fn the_setup_carries_the_page_and_the_icon() {
    let icon = [0u8, 1, 127, 128, 255, 16];
    let s = setup("/opt/kalino/ui", "window.kalino = {};", Layout::Panel, false, vec![json!({"id": "quit"})], &icon, 1);
    assert_eq!((s["folder"].as_str(), s["layout"].as_str(), s["shown"].as_bool()),
               (Some("/opt/kalino/ui"), Some("panel"), Some(false)));
    assert_eq!(unhex(s["icon"]["rgba"].as_str().unwrap()), Some(icon.to_vec()));
    assert_eq!((unhex("0g"), unhex("abc")), (None, None));
    assert_eq!((eval("x()")["eval"].as_str(), show(Layout::Window, true)["show"].as_str()), (Some("x()"), Some("window")));
    assert_eq!((show(Layout::Panel, true)["quiet"].as_bool(), show(Layout::Panel, false)["quiet"].as_bool()),
               (Some(true), Some(false)));
}

/// The Linux agent's icon file (client/linux/kalino-mark.png, which its desktop entry shows) is the window's icon as
/// png() makes it; KALINO_WRITE_ICON=1 writes it anew there after the mark has changed.
#[test]
fn the_desktop_entrys_icon_is_the_windows_own() {
    let made = png();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/linux/kalino-mark.png");
    if std::env::var_os("KALINO_WRITE_ICON").is_some() {
        std::fs::write(&file, &made).unwrap();
    }
    assert_eq!(&made[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!((&made[12..16], &made[16..24]), (&b"IHDR"[..], &[0, 0, 1, 0, 0, 0, 1, 0][..]), "256 pixels square");
    assert_eq!(made[25], 6, "with its alpha (RGBA)");
    assert!(std::fs::read(&file).is_ok_and(|kept| kept == made),
            "client/linux/kalino-mark.png is not the window's icon: KALINO_WRITE_ICON=1 cargo test -p kalino-agent-core");
}

/// The Windows agent's icon file (client/win/kalino-mark.ico, which the Start menu's Kalino shows) is the window's icon
/// as ico() makes it; KALINO_WRITE_ICON=1 writes it anew there after the mark has changed.
#[test]
fn the_start_menus_icon_is_the_windows_own() {
    let made = ico();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/win/kalino-mark.ico");
    if std::env::var_os("KALINO_WRITE_ICON").is_some() {
        std::fs::write(&file, &made).unwrap();
    }
    let n = |at: usize| u32::from_le_bytes(made[at..at + 4].try_into().unwrap()) as usize;
    let last = 6 + 16 * (ICO_SIZES.len() - 1);
    assert_eq!((&made[..6], made.len()), (&[0, 0, 1, 0, ICO_SIZES.len() as u8, 0][..], n(last + 12) + n(last + 8)),
               "five images, the last ending the file");
    let first = n(18);                                          // the 16 pixel image: its header, then BGRA bottom up
    assert_eq!((n(first + 4), n(first + 8)), (16, 32));
    let teal = made[first + 40..first + 40 + 16 * 16 * 4].chunks_exact(4).find(|p| p[3] == 255).unwrap();
    assert_eq!(&teal[..3], &[0x93, 0x9d, 0x20], "Kalino's teal, as the window's icon has it");
    assert!(std::fs::read(&file).is_ok_and(|kept| kept == made),
            "client/win/kalino-mark.ico is not the window's icon: KALINO_WRITE_ICON=1 cargo test -p kalino-agent-core");
}

#[test]
fn the_library_is_named_as_the_shells_crate_builds_it() {
    let manifest = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/tauri/Cargo.toml"))
        .unwrap();
    let lib = manifest.split("[lib]").nth(1).unwrap();
    let name = lib.lines().find_map(|l| l.trim().strip_prefix("name = \"")?.strip_suffix('"')).unwrap();
    let built = if cfg!(windows) { format!("{name}.dll") } else { format!("lib{name}.so") };
    assert_eq!(LIBRARY, built, "client/tauri/Cargo.toml's [lib] name");
    assert!(manifest.contains("crate-type = [\"cdylib\""));
}
