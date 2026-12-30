//! Checks on a proposed step before anything is shown or sent.
//!
//! Sending, deleting and paying cannot be taken back, so Kalino does them only as a step the user was asked about and
//! said yes to, the model then taking that very step (see same_act, same_step); --dangerously-skip-approvals leaves
//! some or all of them out (ACT_KINDS). For presses and clicks the check reads the control's own label
//! and value; the model's label for the step counts only where nothing reads the control it acts on. Selecting or
//! opening a file is never blocked for what the file is called.
//!
//! This crate's own, which Python's does not do: a batch names each act once (refuse), and a number pad's key that
//! deletes a digit typed is not asked about (edits_entry, which the runtime asks with the controls around the click).

use fancy_regex::Regex;
use kalino_base::lang::{self, tr};
use kalino_base::protocol::{step_parts, Element, Json, Step, CONTROL, REF};
use kalino_base::{keys, py};
use serde_json::Value;
use std::sync::OnceLock;

/// Words of the screen in quotes, as a question about them gives them.
fn quoted(text: &str) -> String {
    tr("“{text}”", &[("text", text)])
}

pub const CONTROL_ROLES: &[&str] = &["AXButton", "AXMenuItem", "AXMenuButton", "AXPopUpButton", "AXLink",
    "AXMenuBarItem",
    // the same controls as AT-SPI names them on Linux
    "push button", "toggle button", "menu item", "check menu item", "radio menu item", "link", "menu"];

/// Links among CONTROL_ROLES: one opens a page or a box to write in, and sends nothing (X's Post in its side bar).
pub const LINK_ROLES: &[&str] = &["AXLink", "link"];

/// The kinds of act a step is asked about before it runs (kalino start --dangerously-skip-approvals leaves some or
/// all out, the core's asks), each found by its words in every language: English counts whole, in its forms and with
/// "re" in front (Resend, repay; "Eraser tool", "payload", "sender" and "Deleted Items" name no such act); Chinese
/// wherever it is. A step that carries the model's mark (EFFECT) is asked about for the act marked and for nothing else.
pub use kalino_base::protocol::{ACT_KINDS, EFFECT};

/// The kind of act the model marked a step with, if it is one asked about.
fn marked<'a>(args: &Json, asks: &[&'a str]) -> Option<&'a str> {
    let mark = args.get(EFFECT).and_then(Value::as_str)?;
    asks.iter().copied().find(|k| *k == mark)
}

/// How a step the model marked is put to the user: by the name of what it clicks, its keys, or the kind of act.
fn marked_why(kind: &str, args: &Json, act: &str) -> String {
    let name = args.get("name").filter(|v| py::truthy(v)).map_or(String::new(), py::str_of);
    let combo = keys::combo(&args.get("combo").map_or(String::new(), py::str_of));
    if !name.is_empty() {
        quoted(&name)
    } else if kind == "keys" && !combo.is_empty() {
        tr("the keys {combo}", &[("combo", &combo)])
    } else {
        kind_name(act)
    }
}

fn found(kind: &str) -> &'static Regex {
    static KINDS: OnceLock<Vec<Regex>> = OnceLock::new();
    let all = KINDS.get_or_init(|| ACT_KINDS.iter().map(|k| lang::pattern(k, &[])).collect());
    let i = ACT_KINDS.iter().position(|k| *k == kind).unwrap_or_else(|| panic!("no kind of act {kind:?}"));
    &all[i]
}

/// What a kind of act is called in the user's language.
pub fn kind_name(kind: &str) -> String {
    match kind {
        "send" => tr("sending", &[]),
        "delete" => tr("deleting", &[]),
        "pay" => tr("paying", &[]),
        _ => panic!("no kind of act {kind:?}"),
    }
}

/// A command that takes files or a disk away for good, typed where a shell would run it: at the start of a line, or
/// after sudo, a pipe or another command ("npm run build && rm -rf dist"; "a farm" and "--rm" name none). Python's
/// pattern, written without its verbose layout.
fn erases() -> &'static Regex {
    static ERASES: OnceLock<Regex> = OnceLock::new();
    ERASES.get_or_init(|| {
        let commands = [
            r"(?:rm|rmdir|shred|unlink)[ \t]+[^\s;&|]+(?:[ \t]+[^\s;&|]+)*",
            r"git[ \t]+(?:clean[ \t]+-\w*f|reset[ \t]+--hard)[^\n;&|]*",
            r"find[ \t][^\n;|]*-delete",
            r"dd[ \t][^\n;|]*\bof=\S+",
            r"mkfs\S*[^\n;&|]*",
            r"diskutil[ \t]+erase\w*[^\n;&|]*",
            r"(?:del|erase|rd)[ \t]+[^\n;&|]*",
            r"format[ \t]+[a-z]:",
            r"(?:Remove-Item|ri)[ \t][^\n;|]*",
        ];
        Regex::new(&format!(r"(?mi)(?:^|[;&|(`]|\bsudo\b)[ \t$>#%]*({})", commands.join("|"))).expect("the pattern")
    })
}

/// The command a text would erase with, as the pattern finds it.
pub fn erasing(text: &str) -> Option<String> {
    let caps = erases().captures(text).ok().flatten()?;
    caps.get(1).map(|m| m.as_str().to_string())
}

/// Screen units: a click this close to the one asked about clicks the same thing, as the model writes a step again
/// (same_step). Where the controls are read, a yes goes only with a click on the control it was said to (lands_on).
pub const NEAR: f64 = 24.0;

/// Screen units: where no control is read under a click the user said yes to, nothing tells two controls a few units
/// apart (two rows of one list) from one another, and a yes goes only with a click this close to that click.
pub const SAME_POINT: f64 = 4.0;

/// Whether two clicks do the same at their points: the same button, as many times, with the same keys held (a yes to
/// a click is no yes to a double click, nor to one with a key held).
pub fn same_doing(a: &Json, b: &Json) -> bool {
    let button = |x: &Json| x.get("button").and_then(Value::as_str).filter(|b| !b.is_empty()).unwrap_or("left").to_string();
    let count = |x: &Json| x.get("count").and_then(Value::as_f64).unwrap_or(1.0);
    let held = |x: &Json| keys::combo(&x.get("hold").map_or(String::new(), py::str_of));
    button(a) == button(b) && count(a) == count(b) && held(a) == held(b)
}

/// The kind of act a shortcut does ("" for none): cmd, which models call super as well, with a delete key deletes in
/// Finder and many apps, and with shift and D sends in Mail; cmd or ctrl with Enter sends in mail and chat apps. Shift
/// with the forward delete key deletes for good in the file managers of Windows and Linux, and does nothing a text
/// needs (the review of 12-25). The forward delete key alone is a text's as much as a file's, and is not asked about.
pub fn act_of(combo: &str) -> &'static str {
    let parts: Vec<&str> = combo.split('+').collect();
    let (key, held) = parts.split_last().map_or(("", &[][..]), |(k, h)| (*k, h));
    let cmd = held.iter().any(|h| *h == "cmd" || *h == "super");
    if key == "enter" && (cmd || held.contains(&"ctrl")) || key == "d" && cmd && held.contains(&"shift") {
        return "send";
    }
    if (key == "backspace" || key == "delete") && cmd || key == "delete" && held.contains(&"shift") {
        "delete"
    } else {
        ""
    }
}

/// Whether a refusal is for the act the user answered about: the answer lets that act through, once.
pub fn same_act(why: &str, yes: &str) -> bool {
    !why.is_empty() && py::casefold(why) == py::casefold(yes)
}

/// A number as Python's math.dist takes it: an int, a float or a bool.
fn coordinate(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as i64 as f64),
        other => other.as_f64(),
    }
}

/// Whether two steps do the same: the same kinds on the same target with the same keys and text, each click within
/// NEAR of the other's (a model asked again aims at the same control a few points off, by a number of a later reading).
pub fn same_step(a: &Step, b: &Step) -> bool {
    let (pa, pb) = (step_parts(&a.kind, &a.args), step_parts(&b.kind, &b.args));
    if a.kind != b.kind || a.target != b.target || pa.len() != pb.len() {
        return false;
    }
    let rest = |x: &Json| Value::Object(x.iter().filter(|(k, _)| !["x", "y", CONTROL, REF, EFFECT].contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone())).collect());
    for ((ka, xa), (kb, xb)) in pa.iter().zip(&pb) {
        if ka != kb || !py::same(&rest(xa), &rest(xb)) || xa.contains_key("x") != xb.contains_key("x") {
            return false;
        }
        if let (Some(x1), Some(x2)) = (xa.get("x"), xb.get("x")) {
            let zero = Value::from(0);
            let point = |x: &Value, p: &Json| Some((coordinate(x)?, coordinate(p.get("y").unwrap_or(&zero))?));
            let (Some((ax, ay)), Some((bx, by))) = (point(x1, xa), point(x2, xb)) else { return false };
            if (ax - bx).hypot(ay - by) > NEAR {
                return false;
            }
        }
    }
    true
}

/// Whether a point lies in a control's frame (none: it lies in no known one).
fn holds(control: &Element, x: f64, y: f64) -> bool {
    control.frame.is_some_and(|f| f.x.f() <= x && x < f.x.f() + f.w.f() && f.y.f() <= y && y < f.y.f() + f.h.f())
}

/// The control `under` is, read at (x, y) where its frame is not read (a control under a point), among `near` (read
/// with their frames): the one of its role and label whose frame holds the point, the smallest where several do. A yes
/// to a click is a yes to that control (lands_on).
pub fn framed(x: f64, y: f64, under: &Element, near: &[Element]) -> Option<Element> {
    near.iter().filter(|e| e.role == under.role && e.label == under.label && holds(e, x, y))
        .min_by(|a, b| {
            let area = |e: &Element| e.frame.map_or(f64::INFINITY, |f| f.w.f() * f.h.f());
            area(a).total_cmp(&area(b))
        }).cloned()
}

/// How many places among `near` hold a control of this name (case aside): a control inside a bigger one of the same
/// name (a menu item's text in the item) is in that one's place, and so is one of the same frame read twice.
pub fn places_named(label: &str, near: &[Element]) -> usize {
    let same: Vec<&Element> = near.iter().filter(|e| py::casefold(&e.label) == py::casefold(label)).collect();
    let area = |e: &Element| e.frame.map_or(0.0, |f| f.w.f() * f.h.f());
    let middle = |e: &Element| e.frame.map(|f| (f.x.f() + f.w.f() / 2.0, f.y.f() + f.h.f() / 2.0));
    same.iter().enumerate().filter(|(i, e)| {
        !same.iter().enumerate().any(|(j, o)| {
            j != *i && middle(e).is_some_and(|(x, y)| holds(o, x, y)) && (area(o) > area(e) || (area(o) == area(e) && j < *i))
        })
    }).count()
}

/// Whether a click at (x, y), `under` it the control that makes it a step the user is asked about, lands on `control`,
/// one the user said yes to a click on (framed): the same role and label, and the point in its frame. However the click
/// is written (with the control's name or another, or none), it does what the click the user said yes to did.
pub fn lands_on(x: f64, y: f64, under: &Element, control: &Element) -> bool {
    under.role == control.role && under.label == control.label && holds(control, x, y)
}

/// The roles of a key, on a Mac and as AT-SPI names it on Linux.
pub const KEY_ROLES: &[&str] = &["AXButton", "push button"];

/// How far around a click the keys of a number pad are looked for, as a share of the screen's width (edits_entry): as
/// far as a pad's farthest digit from its backspace (a Mac's Calculator, 160 points down to its 0 on a screen 1470 wide).
pub const KEYPAD_REACH: f64 = 0.2;

/// How many keys of one digit each, all different, a number pad has: all ten (a list's page numbers, a calendar's days
/// or numbered rows have no 0, or not each on a key).
pub const KEYPAD_KEYS: usize = 10;

/// How many rows, and how many columns, the digit keys of a number pad lie in at least (page numbers lie in one row,
/// numbered records in one column).
pub const KEYPAD_LINES: usize = 3;

/// Whether a text names deleting and nothing else: one word of deleting, in any language, with no letter or digit
/// beside it ("Delete", "⌫ Delete"; "Delete Account" and "Delete message" say what they delete).
fn only_deleting(text: &str) -> bool {
    let words: Vec<_> = found("delete").find_iter(text).filter_map(Result::ok).collect();
    let [word] = words.as_slice() else { return false };
    !text[..word.start()].chars().chain(text[word.end()..].chars()).any(char::is_alphanumeric)
}

/// The digit a key is labelled with alone ("7", a full-width one too), with the middle of the key and its size; None
/// for anything else, and for a key whose frame is not read (it cannot be placed on a pad).
fn digit_key(e: &Element) -> Option<(char, (f64, f64), (f64, f64))> {
    let mut chars = e.label.trim().chars();
    let f = e.frame?;
    match (chars.next(), chars.next()) {
        (Some(c), None) if KEY_ROLES.contains(&e.role.as_str()) && c.is_numeric() => {
            Some((c, f.center(), (f.w.f(), f.h.f())))
        }
        _ => None,
    }
}

/// How many lines points lie in, along one axis: those closer than half of `gap` (a key's size) to the one before them
/// lie in its line.
fn lines(mut at: Vec<f64>, gap: f64) -> usize {
    at.sort_by(f64::total_cmp);
    at.windows(2).filter(|w| w[1] - w[0] >= gap / 2.0).count() + usize::from(!at.is_empty())
}

/// Whether a control is a key whose words name deleting and nothing else (edits_entry, before what is around it).
pub fn delete_key(control: &Element) -> bool {
    let words: Vec<&str> = [control.label.as_str(), control.value.as_str()].into_iter().filter(|t| !t.trim().is_empty())
        .collect();
    KEY_ROLES.contains(&control.role.as_str()) && !words.is_empty() && words.iter().all(|t| only_deleting(t))
}

/// Whether the controls around a click (`near`, read within KEYPAD_REACH of it) are a number pad's: KEYPAD_KEYS keys of
/// one digit each, all different, laid out in KEYPAD_LINES rows and columns or more.
pub fn keypad(near: &[Element]) -> bool {
    let mut keys: Vec<(char, (f64, f64), (f64, f64))> = Vec::new();
    for k in near.iter().filter_map(digit_key) {
        if !keys.iter().any(|(c, _, _)| *c == k.0) {
            keys.push(k);
        }
    }
    let median = |mut v: Vec<f64>| -> f64 {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let (w, h) = (median(keys.iter().map(|k| k.2 .0).collect()), median(keys.iter().map(|k| k.2 .1).collect()));
    keys.len() >= KEYPAD_KEYS
        && lines(keys.iter().map(|k| k.1 .1).collect(), h) >= KEYPAD_LINES
        && lines(keys.iter().map(|k| k.1 .0).collect(), w) >= KEYPAD_LINES
}

/// Whether a click on `control`, asked about for deleting, deletes only what is being entered: a key whose words name
/// deleting and nothing else (delete_key), on a number pad (keypad: `near`, the controls around the click). A
/// calculator's backspace (a Mac's says “Delete”, in the user's language), a phone's or a PIN pad's Delete: it takes
/// back a digit typed, and is not asked about. A toolbar's or a dialog's Delete, a file's or a message's, has no digit
/// keys around it and is.
pub fn edits_entry(control: &Element, near: &[Element]) -> bool {
    delete_key(control) && keypad(near)
}

/// Whether deleting is the only act a click on `el` is asked about for (refuse, its words and the control's).
pub fn for_deleting_alone(click: &Step, el: &Element, asks: &[&str]) -> bool {
    let others: Vec<&str> = asks.iter().copied().filter(|k| *k != "delete").collect();
    asks.contains(&"delete") && !refuse(click, Some(el), true, asks).is_empty() && refuse(click, Some(el), true, &others).is_empty()
}

/// Why this step waits for the user's yes (the acts it names), or "" if it may run at once. Steps run together are
/// refused if any is, each act named once. `words`:
/// whether the model's own words for the step count (its label, the name it gives what it clicks), as they must where
/// nothing reads the control under a click. Where the desktop reads it, the control decides: a click that selects a
/// chart to delete it next ("Let me first delete the old chart by clicking on it") deletes nothing, and the button or
/// menu item that deletes is checked when it is clicked. `asks`: the kinds of act asked about (ACT_KINDS).
pub fn refuse(step: &Step, element: Option<&Element>, words: bool, asks: &[&str]) -> String {
    let mut whys: Vec<String> = Vec::new();
    for (_, why) in asked_for(step, element, words, asks) {
        if !whys.contains(&why) {
            whys.push(why);
        }
    }
    lang::listed(&whys)
}

/// The kinds of act a step waits for the user's yes for (refuse's), each once.
pub fn act_kinds<'a>(step: &Step, element: Option<&Element>, words: bool, asks: &[&'a str]) -> Vec<&'a str> {
    let mut kinds: Vec<&'a str> = Vec::new();
    for (kind, _) in asked_for(step, element, words, asks) {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

/// Whether a click's control (or, where nothing is read under it, the model's name for it) is named by the word `why`
/// quotes and nothing more, but for a shortcut in brackets after it and the marks that set a text's direction.
fn named_alone(click: &Step, element: Option<&Element>, words: bool, why: &str) -> bool {
    let word = why.trim_matches(|c| c == '“' || c == '”');
    let bare = |text: &str| {
        let text: String = text.chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}')).collect();
        text.split(['(', '\u{ff08}']).next().unwrap_or("").trim().to_string()   // a bracket, or a wide one
    };
    let mut names: Vec<String> = Vec::new();
    if let Some(e) = element.filter(|e| CONTROL_ROLES.contains(&e.role.as_str())) {
        names.extend([e.label.clone(), e.value.clone()]);
    }
    if words {
        names.push(click.args.get("name").filter(|v| py::truthy(v)).map_or(String::new(), py::str_of));
    }
    names.iter().any(|n| bare(n).eq_ignore_ascii_case(word))
}

/// How many payments a step holds (a batch's each), as refuse asks about them.
pub fn payments(step: &Step, element: Option<&Element>, words: bool, asks: &[&str]) -> usize {
    asked_for(step, element, words, asks).iter().filter(|(kind, _)| *kind == "pay").count()
}

/// A click the model left unmarked on a control whose name carries an act's word among others ("Pay now", "Schedule
/// send"): it runs unasked (asked_for), and is told apart here to be counted; why it would have been asked about.
pub fn unasked_act(step: &Step, element: Option<&Element>, words: bool, asks: &[&str]) -> Option<String> {
    if !matches!(step.kind.as_str(), "click" | "press") || !step.args.contains_key(EFFECT)
        || marked(&step.args, asks).is_some() {
        return None;
    }
    let mut bare = step.clone();
    bare.args.remove(EFFECT);
    let asked = asked_for(step, element, words, asks);
    asked_for(&bare, element, words, asks).into_iter().find(|w| !asked.contains(w)).map(|(_, why)| why)
}

/// Each act a step waits for the user's yes for: its kind (one of `asks`) and why, as refuse says it.
fn asked_for<'a>(step: &Step, element: Option<&Element>, words: bool, asks: &[&'a str]) -> Vec<(&'a str, String)> {
    if step.kind != "seq" && step.args.contains_key(EFFECT) {
        if let Some(act) = marked(&step.args, asks) {
            return vec![(act, marked_why(&step.kind, &step.args, act))];
        }
        // unmarked by a model that marks: keys that send or delete and a command that erases ask all the same, and so
        // does a control whose name is an act's word alone (a mark left out); a longer name (More send options,
        // Schedule send) opens something on the way and asks nothing
        let mut bare = step.clone();
        bare.args.remove(EFFECT);
        return match step.kind.as_str() {
            "keys" | "type" => asked_for(&bare, element, words, asks),
            "press" | "click" => asked_for(&bare, element, words, asks).into_iter()
                .filter(|(_, why)| named_alone(&bare, element, words, why)).collect(),
            _ => vec![],
        };
    }
    match step.kind.as_str() {
        "seq" => {                      // each act in it is named, once: a yes to the batch is a yes to them all
            step_parts(&step.kind, &step.args).into_iter()
                .flat_map(|(kind, args)| asked_for(&Step { kind, args, label: step.label.clone(), ..Step::default() },
                                                   element, words, asks))
                .collect()
        }
        "keys" => {
            let combo = keys::combo(&step.args.get("combo").map_or(String::new(), py::str_of));
            let act = act_of(&combo);
            asks.iter().copied().find(|k| *k == act).map(|k| (k, tr("the keys {combo}", &[("combo", &combo)])))
                .into_iter().collect()
        }
        "type" => {
            let text = step.args.get("text").map_or(String::new(), py::str_of);
            let delete = asks.iter().copied().find(|k| *k == "delete");
            delete.and_then(|k| erasing(&text).map(|m| (k, quoted(m.trim())))).into_iter().collect()
        }
        "press" | "click" => {
            let mut texts = Vec::new();
            if words {
                texts.push((step.label.clone(), false));
                texts.push((step.args.get("name").filter(|v| py::truthy(v)).map_or(String::new(), py::str_of), false));
            }
            if let Some(e) = element.filter(|e| CONTROL_ROLES.contains(&e.role.as_str())) {
                let link = LINK_ROLES.contains(&e.role.as_str());
                texts.push((e.label.clone(), link));
                texts.push((e.value.clone(), link));
            }
            for (text, link) in &texts {
                for kind in asks {
                    if *link && *kind == "send" {
                        continue;
                    }
                    if let Ok(Some(m)) = found(kind).find(text) {
                        return vec![(*kind, quoted(m.as_str()))];
                    }
                }
            }
            vec![]
        }
        _ => vec![],
    }
}
