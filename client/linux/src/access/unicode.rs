//! Wayland's non-ASCII runs. Probe without reading the field's contents. Only a known lack of EditableText
//! permits a paste. After InsertText, even a false reply can mean the application already changed the field.
use super::{real, registry, Access, Atspi, Dbus, Node, ACC, ACTIVE, EDITABLE, EDITABLE_TEXT, FOCUSED, OBJECTS, SENSITIVE,
            SHOWING, TEXT, TIMEOUT, VISIBLE, WINDOW};
use kalino_agent_core::{controls, wire::Error};
use std::{collections::HashMap, thread::sleep, time::{Duration, Instant}};

const DEFUNCT: u64 = 1 << 6;
const MULTI_LINE: u64 = 1 << 17;
const ACTIVE_WINDOW: u64 = ACTIVE | SHOWING | VISIBLE;
const REQUIRED: u64 = FOCUSED | SENSITIVE | VISIBLE | SHOWING;
const STALE: u64 = 1 << 27;
const READ_ONLY: u64 = 1 << 43;
const CHANGED: &str = "Cannot confirm a single focused text field. Check the screen before typing.";
const UNCONFIRMED: &str = "Unicode input unconfirmed. Text may already have been inserted. \
                           Check the screen before continuing. Do not repeat the input.";

type Result<T> = std::result::Result<T, Error>;

fn changed() -> Error {
    Error::Unable(CHANGED.into())
}

#[derive(Clone, Copy, PartialEq)]
enum Toolkit {
    Gtk4,
    Qt,
    Other,
}

// A Tab can pass through a checkbox or a button. Identifying focus does not authorize a write.
#[derive(Clone)]
pub(crate) struct Focus {
    window: Node,
    node: Node,
}

#[derive(Clone, PartialEq)]
struct Field {
    window: Node,
    node: Node,
    collection: bool, // pin the discovery method as well as the node
    multiline: bool,
    direct: Option<Toolkit>, // None only when the field reports no EditableText
    position: Option<(i32, i32)>, // Text can report the caret and count even without EditableText
}

fn writable(state: u64, role: &str) -> bool {
    state & (REQUIRED | STALE | DEFUNCT | READ_ONLY) == REQUIRED
        && (state & EDITABLE != 0 || role == "terminal")
        && !matches!(role, "unknown" | "invalid") && !controls::secret(role)
}

fn protected(attrs: &HashMap<String, String>) -> bool {
    attrs.iter().any(|(key, value)| {
        let value = value.trim().to_ascii_lowercase();
        match key.to_ascii_lowercase().as_str() {
            "type" | "input-type" | "text-input-type" | "html-type" => value == "password",
            "input-purpose" | "text-input-purpose" => matches!(value.as_str(), "password" | "pin"),
            "password" | "secure" | "protected" => matches!(value.as_str(), "true" | "1"),
            "autocomplete" | "html-autocomplete" => value.split_ascii_whitespace()
                .any(|w| matches!(w, "current-password" | "new-password" | "one-time-code")),
            _ => false,
        }
    })
}

impl Dbus<'_> {
    // tops() is a best-effort listing for screenshots. For a write a partial list cannot establish uniqueness.
    fn active_window(&self, until: Instant) -> Option<(Node, Node)> {
        let mut active = None;
        let apps = self.children(&registry()).ok()?;
        let mut left = OBJECTS.checked_sub(apps.len())?;
        for app in apps {
            if !real(&app) || Instant::now() >= until {
                return None;
            }
            let windows = self.children(&app).ok()?;
            left = left.checked_sub(windows.len())?;
            for window in windows {
                if !real(&window) || Instant::now() >= until {
                    return None;
                }
                let state = self.states(&window).ok()?;
                if state & (ACTIVE_WINDOW | STALE | DEFUNCT) == ACTIVE_WINDOW {
                    if active.is_some() || window.0 != app.0 || self.pid(&app).ok()? == std::process::id() {
                        return None;
                    }
                    active = Some((app.clone(), window));
                }
            }
        }
        active
    }

    fn focused(&self, window: &Node, until: Instant, discover: bool) -> Option<(Node, bool)> {
        // Two matches suffice to reject a stale FOCUSED bit on the former field.
        let rule = (vec![FOCUSED as i32, 0], 1i32, HashMap::<String, String>::new(), 1i32,
                    vec![0i32; 4], 1i32, Vec::<String>::new(), 1i32, false);
        let collection = self.on(window, "org.a11y.atspi.Collection").ok()?;
        let query = || collection.call::<_, _, Vec<Node>>("GetMatches", &(&rule, 1u32, 2i32, true));
        let mut matches = query();
        // Asking for the window's embedded documents can start a browser's accessibility bridge.
        // Only wait for initial discovery. After pinning a field, missing focus must stop the edit.
        if discover && matches.as_ref().is_ok_and(Vec::is_empty) && self.embeds(window).is_ok() {
            for _ in 0..5 {
                if Instant::now() >= until {
                    return None;
                }
                sleep(Duration::from_millis(10));
                matches = query();
                match matches.as_deref() {
                    Ok([]) => continue,
                    // The embedded document can briefly appear before its editable descendant.
                    Ok([n]) if n.0 == window.0 && real(n) && self.states(n).ok()? & EDITABLE == 0 => continue,
                    _ => break,
                }
            }
        }
        match matches {
            Ok(fields) if !fields.is_empty() => {
                let [one] = fields.as_slice() else { return None };
                return Some((one.clone(), true));
            }
            Err(ref e) if super::timed_out(e) => return None,
            _ => (),
        }
        // Some bridges do not implement Collection. Only trust a complete walk of this window.
        let mut pending = vec![window.clone()];
        let mut left = OBJECTS;
        let mut found = None;
        while let Some(node) = pending.pop() {
            left = left.checked_sub(1)?;
            if !real(&node) || node.0 != window.0 || Instant::now() >= until {
                return None;
            }
            let state = self.states(&node).ok()?;
            if state & SHOWING == 0 {
                continue;
            }
            if state & FOCUSED != 0 && found.replace(node.clone()).is_some() {
                return None;
            }
            let children = self.children(&node).ok()?;
            if children.len() + pending.len() > left {
                return None;
            }
            pending.extend(children);
        }
        Some((found?, false))
    }
}

// Keep the write separate from probing. A failed write can never mean "try paste".
trait Editor {
    fn field(&self, discover: bool) -> Option<Field>;
    fn insert(&self, node: &Node, at: i32, text: &str, length: i32) -> bool;
    fn set_caret(&self, node: &Node, at: i32) -> bool;
}

impl Editor for Dbus<'_> {
    fn field(&self, discover: bool) -> Option<Field> {
        let until = Instant::now() + TIMEOUT * 3;
        let (app, window) = self.active_window(until)?;
        let (node, collection) = self.focused(&window, until, discover)?;
        if !real(&node) || node.0 != window.0 || Instant::now() >= until {
            return None;
        }
        let role = self.role(&node).ok()?;
        let attrs = self.on(&node, ACC).ok()?.call("GetAttributes", &()).ok()?;
        let state = self.states(&node).ok()?;
        if !writable(state, &role) || protected(&attrs) {
            return None;
        }
        let interfaces = self.interfaces(&node).ok()?;
        let mut field = Field {
            window, node, collection, multiline: state & MULTI_LINE != 0, direct: None, position: None,
        };
        if interfaces.iter().any(|s| s == EDITABLE_TEXT) {
            field.direct = Some(self.toolkit(&app)?);
            field.position = Some(self.position(&field.node)?);
        } else if interfaces.iter().any(|s| s == TEXT) {
            field.position = self.position(&field.node);
        } else if !interfaces.iter().any(|s| s == ACC) {
            return None;
        }
        // Focus can move while a toolkit is answering the property requests.
        if self.states(&field.window).ok()? & (ACTIVE_WINDOW | STALE | DEFUNCT) != ACTIVE_WINDOW
            || !writable(self.states(&field.node).ok()?, &role)
            || Instant::now() >= until {
            return None;
        }
        Some(field)
    }

    fn insert(&self, node: &Node, at: i32, text: &str, length: i32) -> bool {
        self.on(node, EDITABLE_TEXT).and_then(|p| p.call("InsertText", &(at, text, length))).unwrap_or(false)
    }

    fn set_caret(&self, node: &Node, at: i32) -> bool {
        self.on(node, TEXT).and_then(|p| p.call("SetCaretOffset", &(at,))).unwrap_or(false)
    }
}

impl Dbus<'_> {
    fn keyboard_focus(&self, until: Instant) -> Option<Focus> {
        let (_, window) = self.active_window(until)?;
        let (node, _) = self.focused(&window, until, false)?;
        (real(&node) && node.0 == window.0 && self.states(&node).ok()? & (REQUIRED | STALE | DEFUNCT) == REQUIRED
            && self.states(&window).ok()? & (ACTIVE_WINDOW | STALE | DEFUNCT) == ACTIVE_WINDOW
            && Instant::now() < until).then_some(Focus { window, node })
    }

    fn toolkit(&self, app: &Node) -> Option<Toolkit> {
        let application = self.on(app, "org.a11y.atspi.Application").ok()?;
        let name: String = application.get_property("ToolkitName").ok()?;
        Some(match name.to_ascii_lowercase().as_str() {
            "qt" => Toolkit::Qt,
            "gtk" if application.get_property::<String>("Version").ok()?.starts_with("4.") => Toolkit::Gtk4,
            _ => Toolkit::Other,
        })
    }

    fn position(&self, node: &Node) -> Option<(i32, i32)> {
        let info = self.on(node, TEXT).ok()?;
        let caret: i32 = info.get_property("CaretOffset").ok()?;
        let count: i32 = info.get_property("CharacterCount").ok()?;
        let selections: i32 = info.call("GetNSelections", &()).ok()?;
        (selections == 0 && (0..=count).contains(&caret)).then_some((caret, count))
    }
}

impl Access {
    // Release the Access mutex before polling or sending input. Paste itself asks Access about terminals.
    fn with_text_bus<T>(&self, f: impl FnOnce(&Dbus<'_>) -> Result<T>) -> Result<T> {
        let conn = self.with_bus(|bus| Some(bus.0.clone())).ok_or_else(changed)?;
        f(&Dbus(&conn, WINDOW))
    }

    // A click only needs to establish focus. It may legitimately leave a selection in the field.
    pub(crate) fn confirm_focus(&self, target: &Node) -> Result<()> {
        let until = Instant::now() + TIMEOUT * 3;
        self.with_text_bus(|bus| wait_for_focus(target, until, || Some(bus.keyboard_focus(until)?.node)))
    }

    pub(crate) fn before_tab(&self, window: &str, target: Option<&Node>) -> Result<Focus> {
        let focus = self.with_text_bus(|bus| bus.keyboard_focus(Instant::now() + TIMEOUT * 3).ok_or_else(changed))?;
        check_target(window, target, &focus.window, &focus.node)?;
        Ok(focus)
    }

    pub(crate) fn after_tab(&self, from: Focus) -> Result<Node> {
        let until = Instant::now() + TIMEOUT * 3;
        self.with_text_bus(|bus| tab_destination(from, until, || bus.keyboard_focus(until)))
    }

    pub(crate) fn return_before_unicode(
        &self, window: &str, target: Option<&Node>, tap: impl FnOnce() -> Result<()>,
    ) -> Result<Node> {
        self.with_text_bus(|bus| line_break(bus, window, target, tap))
    }

    pub(crate) fn ascii_before_unicode(
        &self, window: &str, target: Option<&Node>, length: usize, send: impl FnOnce() -> Result<()>,
    ) -> Result<Node> {
        self.with_text_bus(|bus| ascii_prefix(bus, window, target, length, send))
    }

    pub(crate) fn insert_unicode(
        &self, window: &str, target: Option<&Node>, text: &str, more: bool, check: impl Fn() -> Result<()>,
        paste: impl FnOnce(&dyn Fn() -> Result<()>) -> Result<()>,
    ) -> Result<()> {
        self.with_text_bus(|bus| insert(bus, window, target, text, more, check, paste))
    }
}

fn wait_for_focus(target: &Node, until: Instant, mut focused: impl FnMut() -> Option<Node>) -> Result<()> {
    while Instant::now() < until {
        if focused().as_ref() == Some(target) {
            return Ok(());
        }
        sleep(Duration::from_millis(10));
    }
    // A stale ref would cause a second click by coordinates. The first click may already have taken effect.
    Err(changed())
}

fn check_target(window: &str, target: Option<&Node>, top: &Node, node: &Node) -> Result<()> {
    if (!window.is_empty() && window != format!("{}{}", top.0, top.1)) || target.is_some_and(|n| n != node) {
        return Err(changed());
    }
    Ok(())
}

fn checked_field(bus: &impl Editor, window: &str, target: Option<&Node>) -> Result<Field> {
    let field = bus.field(true).ok_or_else(changed)?;
    check_target(window, target, &field.window, &field.node)?;
    Ok(field)
}

fn tab_destination(from: Focus, until: Instant, mut focused: impl FnMut() -> Option<Focus>) -> Result<Node> {
    while Instant::now() < until {
        if let Some(now) = focused() {
            if now.window != from.window {
                break;
            }
            if now.node != from.node {
                return Ok(now.node);
            }
        }
        sleep(Duration::from_millis(10));
    }
    Err(Error::Unable(UNCONFIRMED.into()))
}

// A multiline editor can process a run of portal key events in several batches. Account for
// the whole printable ASCII run before taking the baseline for Return, never just the first key.
fn ascii_prefix(
    bus: &impl Editor, window: &str, target: Option<&Node>, length: usize, send: impl FnOnce() -> Result<()>,
) -> Result<Node> {
    let before = checked_field(bus, window, target)?;
    if !before.multiline {
        send()?;
        return Ok(before.node);
    }
    let (caret, count) = before.position.ok_or_else(changed)?;
    let added = i32::try_from(length).map_err(|_| changed())?;
    let after = count.checked_add(added).ok_or_else(changed)?;
    let end = caret + added;
    let unconfirmed = || Error::Unable(UNCONFIRMED.into());
    send().map_err(|_| unconfirmed())?;
    let until = Instant::now() + TIMEOUT * 3;
    while Instant::now() < until {
        let mut now = bus.field(false).ok_or_else(unconfirmed)?;
        let (at, size) = now.position.ok_or_else(unconfirmed)?;
        now.position = before.position;
        if now != before || !(caret..=end).contains(&at) || !(count..=after).contains(&size) {
            break;
        }
        if (at, size) == (end, after) {
            return Ok(before.node);
        }
        sleep(Duration::from_millis(10));
    }
    Err(unconfirmed())
}

// Return can leave focus in a multiline editor. Wait for the line break there or a new field.
fn line_break(bus: &impl Editor, window: &str, target: Option<&Node>, tap: impl FnOnce() -> Result<()>) -> Result<Node> {
    let before = checked_field(bus, window, target)?;
    tap()?;
    let deadline = Instant::now() + TIMEOUT * 3;
    loop {
        // Neither field may report focus during the handoff.
        if let Some(now) = bus.field(false) {
            if now.window != before.window {
                return Err(Error::Unable(UNCONFIRMED.into()));
            }
            // Some bridges report the new character count before moving the caret past the newline.
            if now.node != before.node || (before.multiline &&
                matches!((before.position, now.position), (Some((i, a)), Some((j, b))) if j > i && b > a)) {
                return Ok(now.node);
            }
        }
        if Instant::now() >= deadline {
            return Err(Error::Unable(UNCONFIRMED.into()));
        }
        sleep(Duration::from_millis(10));
    }
}

fn insert(
    bus: &impl Editor, window: &str, target: Option<&Node>, text: &str, more: bool, check: impl Fn() -> Result<()>,
    paste: impl FnOnce(&dyn Fn() -> Result<()>) -> Result<()>,
) -> Result<()> {
    check()?;
    let Some(found) = bus.field(true) else {
        // the field with the keys cannot be told apart (a hidden tab's looks the same) and nothing is written yet:
        // the keyboard pastes it where the focus is
        return if target.is_none() { paste(&check) } else { Err(changed()) };
    };
    check_target(window, target, &found.window, &found.node)?;
    let mut field = found;
    let verify = || {
        if bus.field(false).as_ref() != Some(&field) {
            return Err(changed());
        }
        check()
    };
    let unconfirmed = || Error::Unable(UNCONFIRMED.into());
    // Observe the first change without reading the text or repeating the write.
    let changed_field = || {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            check().map_err(|_| unconfirmed())?;
            let current = bus.field(false).ok_or_else(unconfirmed)?;
            if current != field || Instant::now() >= deadline {
                return Ok(current);
            }
            sleep(Duration::from_millis(10));
        }
    };
    let Some(toolkit) = field.direct else {
        verify()?;
        paste(&verify)?;
        // A clipboard transfer can precede the edit. Its growth must not acknowledge a later Return.
        if more && field.multiline && field.position.is_some() {
            let current = changed_field()?;
            if !matches!((field.position, current.position), (Some((_, a)), Some((_, b))) if b > a) {
                return Err(unconfirmed());
            }
            field.position = current.position;
            if field != current {
                return Err(unconfirmed());
            }
        }
        return Ok(());
    };
    let (caret, count) = field.position.ok_or_else(changed)?;
    // AT-SPI takes a UTF-8 byte length. Qt's bridge resizes a QString, in UTF-16 code units.
    let qt = toolkit == Toolkit::Qt;
    let length = if qt { text.encode_utf16().count() } else { text.len() };
    let length = i32::try_from(length).map_err(|_| changed())?;
    let added = if qt { length } else { i32::try_from(text.chars().count()).map_err(|_| changed())? };
    let after = count.checked_add(added).ok_or_else(changed)?;
    let end = caret + added;
    verify()?;
    if !bus.insert(&field.node, caret, text, length) {
        return Err(unconfirmed());
    }
    let current = changed_field()?;
    field.position = Some((end, after));
    if current != field {
        // GTK 4 can leave the caret at the start of the insertion. Qt can put it at the end of the field.
        // Correct just these cases, after confirming the exact growth and the same, unselected field.
        let left = match toolkit {
            Toolkit::Gtk4 => caret,
            Toolkit::Qt => after,
            Toolkit::Other => return Err(unconfirmed()),
        };
        field.position = Some((left, after));
        if field != current || check().is_err() || !bus.set_caret(&field.node, end) {
            return Err(unconfirmed());
        }
        field.position = Some((end, after));
        if bus.field(false).as_ref() != Some(&field) {
            return Err(unconfirmed());
        }
    }
    check().map_err(|_| unconfirmed())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    fn field() -> Field {
        let node = |path: &str| (":1.3".into(), path.to_string().try_into().unwrap());
        Field { window: node("/window"), node: node("/input"), collection: true, multiline: false,
                direct: Some(Toolkit::Other), position: Some((2, 5)) }
    }

    // Supply successive snapshots independently of the write's reply. A bridge can report failure after
    // applying the edit or acknowledge a request the application ignored.
    struct Mock {
        readings: RefCell<VecDeque<Option<Field>>>,
        reply: bool,
        writes: RefCell<Vec<(i32, String, i32)>>,
        moves: RefCell<Vec<i32>>,
    }

    impl Mock {
        fn new(readings: impl IntoIterator<Item = Option<Field>>) -> Self {
            Self { readings: RefCell::new(readings.into_iter().collect()), reply: true,
                   writes: RefCell::default(), moves: RefCell::default() }
        }

        fn type_text(&self) -> Result<()> {
            insert(self, ":1.3/window", Some(&field().node), "中文🙂", false, || Ok(()), |_| panic!("unexpected paste"))
        }
    }

    impl Editor for Mock {
        fn field(&self, _: bool) -> Option<Field> {
            self.readings.borrow_mut().pop_front().expect("unexpected probe")
        }

        fn insert(&self, node: &Node, at: i32, text: &str, length: i32) -> bool {
            assert_eq!(node, &field().node);
            self.writes.borrow_mut().push((at, text.into(), length));
            self.reply
        }

        fn set_caret(&self, node: &Node, at: i32) -> bool {
            assert_eq!(node, &field().node);
            self.moves.borrow_mut().push(at);
            true
        }
    }

    #[test]
    fn hidden_protected_and_read_only_controls_cannot_authorize_text() {
        let ready = REQUIRED | EDITABLE;
        assert!(writable(ready, "entry"));
        assert!(writable(REQUIRED, "terminal"));
        for state in [REQUIRED, ready | READ_ONLY, ready | DEFUNCT, ready | STALE, ready & !FOCUSED,
                      ready & !SENSITIVE, ready & !SHOWING, ready & !VISIBLE] {
            assert!(!writable(state, "entry"));
        }
        assert!(!writable(ready, "password text"));
        assert!(protected(&HashMap::from([("input-purpose".into(), "PIN".into())])));
        assert!(protected(&HashMap::from([("text-input-type".into(), "password".into())])));
    }

    #[test]
    fn a_ref_click_waits_for_its_field_and_pins_the_following_untargeted_type() {
        let mut old = field();
        old.node.1 = "/old".try_into().unwrap();
        let target = field().node;
        let mut focus = [Some(old.node.clone()), None, Some(target.clone())].into_iter();
        wait_for_focus(&target, Instant::now() + TIMEOUT * 3, || focus.next().unwrap()).unwrap();
        assert_eq!(focus.len(), 0);
        // The window is unchanged, but focus moved again between the two actions.
        let bus = Mock::new([Some(old)]);
        assert!(insert(&bus, "", Some(&target), "汉", false, || Ok(()), |_| panic!("unexpected paste")).is_err());
        assert!(bus.writes.borrow().is_empty());
        assert!(matches!(wait_for_focus(&target, Instant::now(), || None), Err(Error::Unable(_))));
    }

    #[test]
    fn consecutive_keys_each_wait_for_their_own_focus_change_before_inserting() {
        use crate::wayland::typing_steps;
        use kalino_agent_core::keys::Typed;

        for text in ["\t\t中文🙂", "\n\n中文🙂", "\r\n\t中文🙂"] {
            let mut a = field();
            a.node.1 = "/first".try_into().unwrap();
            let mut b = field();
            b.node.1 = "/middle".try_into().unwrap();
            let c = field();
            let after = Field { position: Some((5, 8)), ..c.clone() };
            let bus = Mock::new([
                Some(a.clone()), Some(a), None, Some(b.clone()), // first key, delayed A -> B
                Some(b.clone()), Some(b), None, Some(c.clone()), // second key, delayed B -> C
                Some(c.clone()), Some(c.clone()), Some(after),
            ]);
            let mut target = None;
            let mut taps = 0;
            for (part, before_unicode) in typing_steps(text) {
                match part {
                    Typed::Key(k) => {
                        assert!(before_unicode);
                        target = Some(if k == "tab" {
                            // Intermediate controls need only an identity. No Text or EditableText probes.
                            let focused = || bus.readings.borrow_mut().pop_front().unwrap()
                                .map(|f| Focus { window: f.window, node: f.node });
                            let from = focused().unwrap();
                            check_target("", target.as_ref(), &from.window, &from.node).unwrap();
                            tab_destination(from, Instant::now() + TIMEOUT * 3, focused).unwrap()
                        } else {
                            line_break(&bus, "", target.as_ref(), || Ok(())).unwrap()
                        });
                        taps += 1;
                    }
                    Typed::Text(t) => {
                        assert_eq!(target.as_ref(), Some(&c.node));
                        insert(&bus, "", target.as_ref(), &t, false, || Ok(()), |_| panic!("unexpected paste")).unwrap();
                    }
                }
            }
            assert_eq!(taps, 2);
            assert_eq!(bus.writes.borrow().len(), 1);
        }
        assert!(typing_steps("a\tb\n").all(|(_, wait)| !wait));
        assert!(typing_steps("中文\t\n").all(|(_, wait)| !wait));
    }

    #[test]
    fn tab_can_cross_a_checkbox_but_cannot_authorize_a_write_there_or_in_another_window() {
        let focus = |path: &str| Focus { window: field().window, node: (":1.3".into(), path.try_into().unwrap()) };
        let next = |from, to: Focus| tab_destination(from, Instant::now() + TIMEOUT, || Some(to.clone()));
        let checkbox = next(focus("/name"), focus("/checkbox")).unwrap();
        let bus = Mock::new([None]);
        assert!(insert(&bus, "", Some(&checkbox), "汉", false, || Ok(()), |_| panic!("paste")).is_err());
        let destination = next(focus("/checkbox"), focus("/input")).unwrap();
        assert_eq!(destination, field().node);
        assert!(next(focus("/input"), Focus { window: focus("/other").node, ..focus("/name") }).is_err());
    }

    #[test]
    fn navigation_waits_for_the_next_field_or_multiline_growth() {
        let mut next = field();
        next.node.1 = "/next".try_into().unwrap();
        let bus = Mock::new([Some(field()), Some(field()), None, Some(next.clone())]);
        assert_eq!(line_break(&bus, "", None, || Ok(())).unwrap(), next.node);
        let before = Field { multiline: true, ..field() };
        let after = Field { position: Some((3, 6)), ..before.clone() };
        let bus = Mock::new([Some(before), Some(after)]);
        assert_eq!(line_break(&bus, "", None, || Ok(())).unwrap(), field().node);
        let mut other = field();
        other.window.1 = "/other_window".try_into().unwrap();
        let bus = Mock::new([Some(field()), Some(other)]);
        assert!(line_break(&bus, "", None, || Ok(())).is_err());
    }

    #[test]
    fn inserts_at_the_caret_and_checks_toolkit_offsets() {
        for (toolkit, length, offset, size, reported) in [
            (Toolkit::Other, 10, 5, 8, 5),
            (Toolkit::Gtk4, 10, 5, 8, 2),
            (Toolkit::Qt, 4, 6, 9, 9),
        ] {
            let before = Field { direct: Some(toolkit), ..field() };
            let written = Field { position: Some((reported, size)), ..before.clone() };
            let after = Field { position: Some((offset, size)), ..before.clone() };
            let bus = Mock::new([Some(before.clone()), Some(before), Some(written), Some(after)]);
            bus.type_text().unwrap();
            assert_eq!(*bus.writes.borrow(), [(2, "中文🙂".into(), length)]);
            assert_eq!(*bus.moves.borrow(), if reported == offset { vec![] } else { vec![offset] });
        }
    }

    #[test]
    fn focus_window_ref_or_caret_mismatch_cannot_write_or_paste() {
        let mut other = field();
        other.node.1 = "/other".try_into().unwrap();
        for changed in [None, Some(other.clone()), Some(Field { position: Some((1, 5)), ..field() }),
                        Some(Field { collection: false, ..field() })] {
            let bus = Mock::new([Some(field()), changed]);
            assert!(bus.type_text().is_err());
            assert!(bus.writes.borrow().is_empty());
        }
        for (window, target) in [(":1.4/window", None), ("", Some(&other.node))] {
            let bus = Mock::new([Some(field())]);
            assert!(insert(&bus, window, target, "汉", false, || Ok(()), |_| panic!("unexpected paste")).is_err());
            assert!(bus.writes.borrow().is_empty());
        }
    }

    #[test]
    fn delayed_ascii_and_return_must_each_finish_before_chinese_is_inserted() {
        let at = |n| Some(Field { multiline: true, position: Some((2 + n, 5 + n)), ..field() });
        let line_without_caret = Some(Field { multiline: true, position: Some((7, 11)), ..field() });
        let bus = Mock::new([
            at(0), at(0), at(2), at(5), // Hello arrives as He and llo
            at(5), at(5), // Return, with the caret lagging behind the count for several probes
            line_without_caret.clone(), line_without_caret.clone(), line_without_caret, at(6),
            at(6), at(6), at(8),        // 你好
        ]);
        let here = ascii_prefix(&bus, "", None, "Hello".len(), || Ok(())).unwrap();
        let next = line_break(&bus, "", Some(&here), || {
            assert_eq!(bus.readings.borrow().len(), 8);
            Ok(())
        }).unwrap();
        insert(&bus, "", Some(&next), "你好", false, || Ok(()), |_| panic!("unexpected paste")).unwrap();
        assert_eq!(*bus.writes.borrow(), [(8, "你好".into(), 6)]);
    }

    #[test]
    fn an_incomplete_ascii_prefix_cannot_be_confirmed_by_another_field() {
        let start = Field { multiline: true, ..field() };
        let partial = Field { position: Some((4, 7)), ..start.clone() };
        let mut other = Field { position: Some((7, 10)), ..start.clone() };
        other.node.1 = "/other".try_into().unwrap();
        for last in [None, Some(other)] {
            let bus = Mock::new([Some(start.clone()), Some(partial.clone()), last]);
            let result = ascii_prefix(&bus, "", None, 5, || Ok(()));
            assert!(matches!(result, Err(Error::Unable(why)) if why == UNCONFIRMED));
            assert!(bus.writes.borrow().is_empty());
        }
    }

    #[test]
    fn multiline_paste_waits_for_the_paste_and_return_separately() {
        let at = |n| Some(Field { multiline: true, direct: None, position: Some((2 + n, 5 + n)), ..field() });
        let bus = Mock::new([
            at(0), at(0), at(0), at(3), // the clipboard transfer precedes the first edit
            at(3), at(3), at(4),        // Return takes effect in the same Text-only control
            at(4), at(4),
        ]);
        let mut pasted = String::new();
        insert(&bus, "", None, "第一行", true, || Ok(()), |_| { pasted.push_str("第一行"); Ok(()) }).unwrap();
        let next = line_break(&bus, "", None, || { pasted.push('\n'); Ok(()) }).unwrap();
        insert(&bus, "", Some(&next), "第二行", false, || Ok(()), |_| { pasted.push_str("第二行"); Ok(()) }).unwrap();
        assert_eq!(pasted, "第一行\n第二行");
        assert!(bus.writes.borrow().is_empty());
        assert!(bus.readings.borrow().is_empty());
    }

    #[test]
    fn missing_position_does_not_authorize_a_paste_on_an_editable_field() {
        let bus = Mock::new([Some(Field { position: None, ..field() })]);
        assert!(bus.type_text().is_err());
        assert!(bus.writes.borrow().is_empty());
    }

    #[test]
    fn only_an_unsupported_field_can_paste_and_it_must_stay_focused() {
        for keep in [true, false] {
            let unsupported = Field { direct: None, position: None, ..field() };
            let bus = Mock::new([Some(unsupported.clone()), Some(unsupported.clone()), Some(unsupported.clone()),
                                 keep.then_some(unsupported)]);
            let pasted = Cell::new(0);
            let result = insert(&bus, "", None, "汉", false, || Ok(()), |verify| {
                verify()?;
                verify()?;
                pasted.set(pasted.get() + 1);
                Ok(())
            });
            assert_eq!(result.is_ok(), keep);
            assert_eq!(pasted.get(), i32::from(keep));
            assert!(bus.writes.borrow().is_empty());
        }
    }

    #[test]
    fn a_focus_that_cannot_be_told_pastes_before_any_write_unless_a_field_was_named() {
        for named in [false, true] {
            let bus = Mock::new([None]);                     // two focused fields alike, as in two tabs
            let pasted = Cell::new(false);
            let target = named.then(|| field().node);
            let result = insert(&bus, "", target.as_ref(), "汉", false, || Ok(()), |_| {
                pasted.set(true);
                Ok(())
            });
            assert_eq!((result.is_ok(), pasted.get()), (!named, !named));
            assert!(bus.writes.borrow().is_empty());
        }
    }

    #[test]
    fn never_pastes_after_an_attempt_even_if_the_reply_or_focus_is_lost() {
        let mut other = Field { position: Some((5, 8)), ..field() };
        other.node.1 = "/other".try_into().unwrap();
        for (reply, after) in [
            (false, None),
            (true, None),
            (true, Some(other)),
            (true, Some(Field { position: Some((3, 6)), ..field() })),
            (true, Some(Field { position: Some((4, 8)), ..field() })),
            (true, Some(Field { position: None, ..field() })),
        ] {
            let mut bus = Mock::new([Some(field()), Some(field()), after]);
            bus.reply = reply;
            assert!(matches!(bus.type_text(), Err(Error::Unable(why)) if why == UNCONFIRMED));
            assert_eq!(bus.writes.borrow().len(), 1);
            assert!(bus.moves.borrow().is_empty());
        }
    }
}
