//! Planner on the models of the user's ChatGPT plan, through the Responses API (Sign in with ChatGPT), and on any model
//! behind a chat API (models' chat speaks the same items).
//!
//! The plan's route does not offer OpenAI's computer-use tool, so the computer is a handful of plain functions (click,
//! drag, draw, move, scroll, type, key, wait, and zoom, a closer look answered before any action runs) whose points are
//! pixels of the latest screenshot as sent. Several calls in one reply run in order as one action. With Settings.act the
//! screen's actions go as one function, act, whose list of 1 to ACT_MOST actions runs in order the same way, and a reply
//! reads as if each of them were a call of its own (tool_calls); its answer says what became of each. Store is off, so
//! every request carries the whole conversation: the screenshot and the user's words first, then each reply's items as
//! they came, each call answered with what became of it, and the screenshot after the action in a user message of its
//! own. A reply with no call is the model's last word to the user. The rest is every hosted planner's (hosted).

use crate::brief::{closer, control_of, draw, folded, identity, shortcuts_said, int_of, number, open_app, open_app_tool,
                   move_island, move_island_tool, own_tools, point_at, stay_quiet_tool, switch_display,
                   switch_display_tool, typed_into, waited,
                   Failed, Labels, Machine, Tool, ALONGSIDE_TEXT, BATCH_TEXT, COLLAPSED, CONTROL_TEXT, LOOK_FIRST,
                   ROLE_TEXT, SPEECH_TEXT, TYPE_CONTROL_TEXT, UNTIL_TEXT, WATCH_TEXT};
use crate::brief::as_action;
use crate::hosted::{decided, Context, Exchange, Format, ReadsActs, Settings, ToolCall};
use kalino_base::protocol::{named_as, Decision, Json, Observation, Step, ACT_KINDS, CONTROL, EFFECT, ROLE, UNTIL};
use kalino_base::{keys, py};
use kalino_models::reply::{Asked, Client, Error, Piece, Reply, LEAST};
use kalino_wire::action::MOST_NOTCHES;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;

fn int() -> Value {
    json!({"type": "integer"})
}

/// A function as the Responses API takes it: strict, every argument needed.
pub fn function(name: &str, description: &str, props: Value) -> Value {
    let required: Vec<String> = props.as_object().map(|p| p.keys().cloned().collect()).unwrap_or_default();
    json!({"type": "function", "name": name, "description": description, "strict": true,
           "parameters": {"type": "object", "properties": props, "required": required, "additionalProperties": false}})
}

/// What a click does, as its function and act's line on it say: 0.2.0's words, with the name part of every click
/// (act_asks).
pub const CLICK_TEXT: &str = "Click at a point.";
/// What a click's name is: 0.2.0's words, and what the engine does with it (judge's aim and other_than).
pub const NAME_TEXT: &str = "the text or label of what is clicked, as the screen shows it, which the click is checked \
    against; \"\" when it has none";
/// What a click's x and y are in its own function, where every field is given and they may be null (found_by_name).
/// act's line asks for them after the name (act_asks); an act click that names what it clicks and leaves them out runs
/// all the same (lacking).
pub const BY_NAME_TEXT: &str = "null when what is clicked is known only by its name";
/// What an action's effect field says: the kind of act it does that the user is asked about before it runs (judge's
/// ACT_KINDS), "" for none.
pub const ACT_MARK_TEXT: &str = "\"send\" when this very action sends or posts something for other people (the \
    click or key that sends a message, a post, a reply), \"delete\" when it deletes something, \"pay\" when it pays or \
    buys; \"\" for anything else, such as opening a menu, a dialog or a date picker on the way. The user is asked \
    before a marked action runs, and only then";

fn act_mark() -> Value {
    let kinds: Vec<&str> = std::iter::once("").chain(ACT_KINDS.iter().copied()).collect();
    json!({"type": "string", "enum": kinds, "description": ACT_MARK_TEXT})
}

/// What a scroll does, as its function and act's line on it say: its amount counts notches of the mouse wheel, at most
/// the agents' MOST_NOTCHES of them.
pub fn scroll_text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| format!("Scroll at a point. amount is in notches of the mouse wheel, at most {MOST_NOTCHES}."))
}

/// Whether a field of a screen action may be left out where the action names what it clicks: a click's point, the
/// control being found by its name as the screen is when the click runs (the engine's resolve), or by its number in the
/// list beside the screenshot; that number itself, where there is a list. In the click's own function, where every
/// field is given, it may be null.
fn found_by_name(tool: &str, field: &str) -> bool {
    tool == "click" && (field == "x" || field == "y") || field == CONTROL
}

/// What a call, or one of act's actions, lacks of `need`: a field it does not give, or gives as null where it could be
/// left out (found_by_name). A click that names what it clicks (named_as) lacks no point, and one that names a control
/// by its number neither a point nor a name.
fn lacking(tool: &str, a: &Json, need: Vec<String>) -> Vec<String> {
    let named = tool == "click" && (named_as(a).is_some() || control_of(a).is_some());
    let numbered = tool == "click" && control_of(a).is_some();
    need.into_iter().filter(|k| {
        let optional = found_by_name(tool, k);
        !(optional && named) && !(numbered && k == "name")
            && !a.get(k.as_str()).is_some_and(|v| !(optional && v.is_null()))
    }).collect()
}

/// The screen's actions: each one's name, what it does and its fields, as a function of its own has them (functions)
/// and as one of act's actions (act_function). Where the agent reads the front window's controls (`controls`), a click
/// and a typing may name one by its number in the list beside the screenshot, and a wait may end at one.
pub fn screen_actions(controls: bool) -> Vec<Tool> {
    let mut out = screen_actions_alone();
    if controls {
        for t in &mut out {
            let more = match t.name {
                "click" => json!({CONTROL: {"type": "integer", "description": CONTROL_TEXT}}),
                "type" => json!({CONTROL: {"type": "integer", "description": TYPE_CONTROL_TEXT}}),
                "wait" => json!({UNTIL: {"type": "string", "description": UNTIL_TEXT},
                                 ROLE: {"type": "string", "description": ROLE_TEXT}}),
                _ => continue,
            };
            if let (Some(args), Some(more)) = (t.args.as_object_mut(), more.as_object()) {
                args.extend(more.clone());
            }
        }
    }
    out
}

/// The screen's actions with no list of controls.
fn screen_actions_alone() -> Vec<Tool> {
    vec![
        Tool { name: "click", text: CLICK_TEXT, args: json!({
            "x": int(), "y": int(), "button": {"type": "string", "enum": BUTTONS},
            "count": {"type": "integer", "enum": [1, 2, 3]},
            "hold": {"type": "string", "description": "keys held down during the click, e.g. \"ctrl\"; \"\" for none"},
            "name": {"type": "string", "description": NAME_TEXT}, EFFECT: act_mark()}) },
        Tool { name: "drag", text: "Press the left button at one point, move to another and release it.",
               args: json!({"x1": int(), "y1": int(), "x2": int(), "y2": int()}) },
        Tool { name: "draw", text: "Press the left button at the first point, move through the others in order and release \
                                    it at the last: a curve, a signature, a pattern to unlock.",
               args: json!({"points": {"type": "array", "items": {"type": "object", "properties": {"x": int(), "y": int()},
                                                                  "required": ["x", "y"], "additionalProperties": false}}}) },
        Tool { name: "move", text: "Move the pointer to a point.", args: json!({"x": int(), "y": int()}) },
        Tool { name: "scroll", text: scroll_text(), args: json!({
            "x": int(), "y": int(), "direction": {"type": "string", "enum": ["up", "down", "left", "right"]}, "amount": int()}) },
        Tool { name: "type", text: "Type text with the keyboard.",
               args: json!({"text": {"type": "string"}, EFFECT: act_mark()}) },
        Tool { name: "key", text: "Press a key or a combination of keys, e.g. \"enter\", \"ctrl+s\".",
               args: json!({"keys": {"type": "string"}, EFFECT: act_mark()}) },
        Tool { name: "wait", text: "Wait some seconds.", args: json!({"seconds": {"type": "number"}}) },
    ]
}

/// A closer look, its own function whether or not the screen's actions go as act.
fn zoom() -> Value {
    function("zoom", "Look closer at an area of the latest screenshot, given by its top-left and bottom-right corners: \
                      it comes back enlarged, from the screen at full resolution. Nothing on the screen changes.",
             json!({"x0": int(), "y0": int(), "x1": int(), "y1": int()}))
}

/// The screen's actions each a function of its own (a control named by its number where the agent reads them:
/// `controls`), and the closer look. A field that may be left out (found_by_name) may be null there, as a strict
/// function gives every field, and its description says when (BY_NAME_TEXT, a number's own).
pub fn functions(controls: bool) -> Vec<Value> {
    let mut out: Vec<Value> = screen_actions(controls).into_iter().map(|t| {
        let mut args = t.args;
        for (k, v) in args.as_object_mut().into_iter().flatten() {
            if found_by_name(t.name, k) {
                v["type"] = json!([v["type"], "null"]);
                if k != CONTROL {
                    v["description"] = json!(BY_NAME_TEXT);
                }
            }
        }
        function(t.name, t.text, args)
    }).collect();
    out.push(zoom());
    out
}

/// The function the screen's actions go as, several to a call, with Settings.act.
pub const ACT: &str = "act";
/// The most actions one act call takes: its list is 1 to this many long.
pub const ACT_MOST: usize = 6;
/// What the system prompt says of act, in BATCH_TEXT's place.
pub const ACT_TEXT: &str = "act carries out its actions in order, and the next screenshot shows the screen after the \
    last of them.";
/// act as its function describes it.
pub const ACT_ABOUT: &str = "Carry out actions on the computer.";

/// The actions act takes on `machine`: the screen's, and opening an app where its agent opens apps by name.
fn act_actions(machine: &Machine) -> Vec<Tool> {
    let mut out = screen_actions(machine.controls);
    out.extend(own_tools(machine, false, 0).into_iter().filter(|t| t.name == open_app_tool().name));
    out
}

/// What one of act's actions cannot run without: what its function needs and, for a click with `names`, the name of
/// what it clicks (act's line asks for it: act_asks). `names` holds until the model has been told once that a click
/// lacks its name (told_unnamed): once told, DeepSeek names its clicks (159 of 166, by turns on 12-25), and never told,
/// it names few (46 of 182 run with a word on how such a click goes, UNNAMED; 6 of 89 with the name first in act's
/// line; 1 of 488 with nothing said). Told on every such click (0.2.0 until 12-25), a user's run of 12-25 had two long
/// replies come to nothing, 26 s; once told, a click that leaves its name out runs as one that names nothing and the
/// model hears how such a click goes (UNNAMED, ran_with).
fn act_needs(name: &str, names: bool) -> Vec<String> {
    let mut need = needs(name).unwrap_or_default();
    if names && name == "click" {
        need.push("name".into());
    }
    need
}

/// What act's line asks of an action before what it may have: what it needs with names asked (act_needs), a click's
/// name ("" for a thing that has none) after its point, as 0.2.0's line asked. Asked first, the name was left out no
/// less (6 of 89 clicks named, 12-25).
fn act_asks(name: &str) -> Vec<String> {
    act_needs(name, true)
}

/// Whether `conversation` holds the answer that an act click lacked its name (act_item's words for it): the model was
/// told, and a click that names nothing runs from then on (act_needs). A summary that takes that answer away from the
/// conversation has it told again, once.
fn told_unnamed(conversation: &[Value]) -> bool {
    conversation.iter().filter(|i| i["type"] == "function_call_output").filter_map(|i| i["output"].as_str())
        .any(|said| said.split(&lacks("click")).skip(1)
            .any(|rest| rest.split(';').next().unwrap_or("").split(", ").any(|field| field == "name")))
}

/// How an action of act that lacks what it needs is said to, before the fields it lacks (act_item).
fn lacks(name: &str) -> String {
    format!("({name}) lacks ")
}

/// An act click that would be turned away for lacking its name (`names`, act_needs: no name field, nor a control by
/// its number) is named after the control under its point in the screenshot (Labels::at): it goes as one that names
/// what it clicks, checked against the screen. Turned away, it cost a request of its own, shown to the user as a wait:
/// in the replies kept of 40 runs on the user's Mac (12-21 to 12-26) and one on Linux (12-28), 49 of the 52 waits of no
/// seconds were a reply turned away for such a click, none a wait the model asked for; 22 of the 49 clicks were on a
/// browser's address bar or tabs. A click at a point no such control holds is turned away as before; once the model
/// has been told, a click that names nothing goes as one. True where it was named.
fn name_click(a: &mut Json, names: bool, labels: &Labels) -> bool {
    if !names || a.get("action").and_then(Value::as_str) != Some("click")
        || lacking("click", a, vec!["name".into()]).is_empty() {
        return false;
    }
    let Some(label) = labels.at(a.get("x"), a.get("y")).map(str::to_string) else { return false };
    a.insert("name".into(), json!(label));
    true
}

/// A reply with each act click that names nothing named after the control under its point (name_click, `names`), the
/// arguments of its call written again where one was: the next request answers the click as it ran (OK). A chat API's
/// own message of the reply goes back as the model wrote it.
pub fn name_clicks(reply: &mut [Value], names: bool, labels: &Labels) {
    for item in reply.iter_mut().filter(|i| i["type"] == "function_call" && i["name"] == ACT) {
        let Some(Ok(Value::Object(mut args))) = item.get("arguments").and_then(Value::as_str).map(serde_json::from_str)
        else { continue };
        let Some(Value::Array(actions)) = args.get_mut("actions") else { continue };
        let named = actions.iter_mut().filter_map(Value::as_object_mut)
            .fold(false, |n, a| name_click(a, names, labels) || n);
        if named {
            item["arguments"] = json!(Value::Object(args).to_string());
        }
    }
}

/// What the model hears with an act click that names nothing, once it ran: how such a click goes, beside one that
/// names what it clicks.
pub const UNNAMED: &str = "A click that names what it clicks is checked against the screen and goes at once after the \
    action before it; one that names nothing goes to its point unchecked, once the screen has come to rest.";

/// act, as the Responses API takes a function (models' chat_tools makes a chat API's of it): one argument, actions, a
/// list of 1 to ACT_MOST, each an action by name with the fields its function has. The name's description gives each
/// action's line: the fields it asks for (act_asks) and those it may have, and what it does. A field two actions
/// describe apart says what it is to each. Not strict: an action has its own fields alone.
pub fn act_function(machine: &Machine) -> Value {
    act_function_of(machine, ACT_MOST)
}

/// act_function with a list of 1 to `most` actions (ChatGPT's most).
pub fn act_function_of(machine: &Machine, most: usize) -> Value {
    let all = act_actions(machine);
    let mut fields: Vec<(String, Vec<(&str, Value)>)> = Vec::new();
    for t in &all {
        for (k, v) in t.args.as_object().into_iter().flatten() {
            match fields.iter_mut().find(|(name, _)| name == k) {
                Some((_, seen)) => seen.push((t.name, v.clone())),
                None => fields.push((k.clone(), vec![(t.name, v.clone())])),
            }
        }
    }
    let line = |t: &Tool| {
        let need = act_asks(t.name);
        let rest: Vec<&str> = t.args.as_object().into_iter().flatten().map(|(k, _)| k.as_str())
            .filter(|k| !need.iter().any(|n| n == k)).collect();
        let fields = match (need.is_empty(), rest.is_empty()) {
            (_, true) => need.join(", "),
            (true, false) => format!("optionally {}", rest.join(", ")),
            (false, false) => format!("{}, and optionally {}", need.join(", "), rest.join(", ")),
        };
        format!("{} ({fields}): {}", t.name, t.text)
    };
    let mut properties = Map::new();
    properties.insert("action".into(), json!({"type": "string", "enum": all.iter().map(|t| t.name).collect::<Vec<_>>(),
                                              "description": all.iter().map(line).collect::<Vec<_>>().join("\n")}));
    for (k, seen) in fields {
        let mut field = seen[0].1.clone();
        if seen.iter().any(|(_, v)| *v != seen[0].1) {
            let each: Vec<String> = seen.iter()
                .filter_map(|(a, v)| v.get("description").and_then(Value::as_str).map(|d| format!("{a}: {d}"))).collect();
            field["description"] = json!(each.join("\n"));
        }
        properties.insert(k, field);
    }
    let item = json!({"type": "object", "properties": properties, "required": ["action"], "additionalProperties": false});
    json!({"type": "function", "name": ACT, "description": ACT_ABOUT, "strict": false,
           "parameters": {"type": "object",
                          "properties": {"actions": {"type": "array", "items": item, "minItems": 1, "maxItems": most}},
                          "required": ["actions"], "additionalProperties": false}})
}

/// The buttons a click takes; any other is the left one.
const BUTTONS: [&str; 3] = ["left", "right", "middle"];

/// What each function, and each of act's actions, cannot run without; the rest has defaults. A provider that does not
/// hold the model to the schema lets it leave these out, or call a function it was not given (None).
fn needs(name: &str) -> Option<Vec<String>> {
    let these: &[&str] = match name {
        "click" | "move" => &["x", "y"],
        "drag" => &["x1", "y1", "x2", "y2"],
        "draw" => &["points"],
        "scroll" | "wait" => &[],
        "type" => &["text"],
        "key" => &["keys"],
        "zoom" => ZOOM,
        ACT => &["actions"],
        _ => {
            let own = [open_app_tool(), stay_quiet_tool(), switch_display_tool(), move_island_tool()].into_iter()
                .find(|t| t.name == name)?;
            return Some(own.args.as_object().map(|a| a.keys().cloned().collect()).unwrap_or_default());
        }
    };
    Some(these.iter().map(|s| s.to_string()).collect())
}

/// A closer look's corners, in the order brief.closer takes them.
const ZOOM: &[&str] = &["x0", "y0", "x1", "y1"];

/// The system prompt: the model told it is Kalino (based on the model it runs on, `runs_on`, when the planner knows
/// that) and the computer it drives; with `act`, the screen's actions go as act.
#[allow(clippy::too_many_arguments)]
pub fn chatgpt_system(today: &str, width: u32, height: u32, spoken: bool, machine: &Machine, alongside: bool,
                      runs_on: &str, act: bool) -> String {
    let batch = if act { ACT_TEXT } else { BATCH_TEXT };
    let mut s = format!("You are {}, and you operate {} for the user. What they say is a request to carry out on it: do \
                         it yourself with the computer functions. Points are pixel coordinates in the latest screenshot, \
                         which is {width}x{height}.\nThe current date is {today}.\nEarlier screenshots may appear as \
                         text: {COLLAPSED}\n{WATCH_TEXT}\n{batch}\nWhen the task is done, or cannot be done, reply \
                         in one short sentence without calling a function.", identity(runs_on), machine.called());
    let said = shortcuts_said(machine);
    if !said.is_empty() {
        s += &format!("\n{said}");
    }
    if spoken {
        s += &format!("\n\n{SPEECH_TEXT}");
        if alongside {
            s += &format!("\n\n{ALONGSIDE_TEXT}");
        }
    }
    s
}

/// Whether an action can be one of act's: the screen's, or opening an app.
fn is_action(name: &str) -> bool {
    screen_actions(false).iter().chain(&[open_app_tool()]).any(|t| t.name == name)
}

/// An act call's actions, each as a call of its own that answers to the act call (`call`, as it came); or why the call
/// cannot run (no list of actions, an action that cannot be read or lacks what it needs: act_needs, with `names`), when
/// nothing in it runs. How many of a reply's actions run is calls_of's.
fn act_calls(call: &Json, args: &Json, names: bool) -> Result<Vec<ToolCall>, String> {
    let nothing = "nothing was done for this call.";
    let Some(list) = args.get("actions").and_then(Value::as_array) else {
        return Err(format!("The actions of this call are not a JSON array; {nothing}"));
    };
    if list.is_empty() {
        return Err(format!("This call has no actions; {nothing}"));
    }
    let mut out = Vec::new();
    for (k, item) in list.iter().enumerate() {
        let (name, own) = act_item(k + 1, item, names).map_err(|why| format!("{why}; {nothing}"))?;
        out.push(ToolCall { name, args: own, raw: call.clone(), fault: String::new() });
    }
    Ok(out)
}

/// Action `n` (from 1) of an act call: its name and its own fields; or why it cannot run, said of it (a click lacks its
/// name with `names`: act_needs).
fn act_item(n: usize, item: &Value, names: bool) -> Result<(String, Json), String> {
    let Some(a) = item.as_object() else {
        return Err(format!("Action {n} of this call is not a JSON object"));
    };
    let Some(named) = a.get("action") else {
        return Err(format!("Action {n} of this call lacks action"));
    };
    let Some(name) = named.as_str().filter(|name| is_action(name)) else {
        return Err(format!("Action {n} of this call: there is no action named {}", py::repr(named)));
    };
    let missing = lacking(name, a, act_needs(name, names));
    if !missing.is_empty() {
        return Err(format!("Action {n} of this call {}{}", lacks(name), missing.join(", ")));
    }
    let mut own = a.clone();
    own.shift_remove("action");
    Ok((name.to_string(), own))
}

/// A reply's calls, each with why it cannot run when it cannot; an act call's actions each a call of their own (but
/// for an act call that cannot run: then it stays one, and says why). A click's name is needed (act_needs), as before
/// the model was told.
pub fn tool_calls(items: &[Value]) -> Vec<ToolCall> {
    calls_of(items, ACT_MOST, true)
}

/// What an action of act past the most a reply carries out hears (calls_of).
pub fn past_most(most: usize) -> String {
    format!("A reply carries out at most {most} actions; nothing was done for this one.")
}

/// tool_calls, a reply's act calls carrying out `most` actions in all (ChatGPT's most), counted across them: the first
/// `most` run, and each after them is not done (past_most), as when the reply's actions run as they are read
/// (ActReader). The 12-24 review, P1-1: the most was each call's, so two calls of 7 ran 14, and a call of 13 ran none of them
/// whole while its first 12 ran as it was read.
pub fn calls_of(items: &[Value], most: usize, names: bool) -> Vec<ToolCall> {
    let mut left = most;
    items.iter().filter(|i| i["type"] == "function_call").flat_map(|i| {
        let named = i.get("name").cloned().unwrap_or(json!(""));
        let name = py::str_of(&named);
        let text = i.get("arguments").filter(|a| py::truthy(a)).map_or("{}".to_string(), py::str_of);
        let parsed: Option<Value> = serde_json::from_str(&text).ok();
        let object = parsed.as_ref().and_then(Value::as_object);
        let mut fault = match (needs(&name), object) {
            (None, _) => format!("There is no function named {}; nothing was done for this call.", py::repr(&named)),
            (Some(_), None) => "The arguments of this call are not a JSON object; nothing was done for this call.".into(),
            (Some(need), Some(a)) => {
                let missing = lacking(&name, a, need);
                if missing.is_empty() { String::new() } else {
                    format!("This call lacks {}; nothing was done for this call.", missing.join(", ")) }
            }
        };
        let (args, raw) = (object.cloned().unwrap_or_default(), i.as_object().cloned().unwrap_or_default());
        if name == ACT && fault.is_empty() {
            match act_calls(&raw, &args, names) {
                Ok(each) => return each.into_iter().map(|mut c| {
                    match left.checked_sub(1) {
                        Some(less) => left = less,
                        None => c.fault = past_most(most),
                    }
                    c
                }).collect(),
                Err(why) => fault = why,
            }
        }
        vec![ToolCall { name, args, raw, fault }]
    }).collect()
}

/// Whether a call is one of an act call's actions: it answers to that call.
fn of_act(c: &ToolCall) -> bool {
    c.name != ACT && c.raw.get("name").and_then(Value::as_str) == Some(ACT)
}

/// The calls' outputs, each with what became of it; an act call's one output says what became of each of its actions,
/// a numbered line each.
fn outputs<'a>(answers: impl IntoIterator<Item = (&'a ToolCall, &'a str)>) -> Vec<Value> {
    let (mut out, mut lines): (Vec<Value>, Vec<String>) = (Vec::new(), Vec::new());
    let mut act: Option<&ToolCall> = None;
    for (c, said) in answers {
        if !(of_act(c) && act.is_some_and(|a| a.raw == c.raw)) {
            if let Some(a) = act.take() {
                out.push(output(a, &lines.join("\n")));
                lines.clear();
            }
            if !of_act(c) {
                out.push(output(c, said));
                continue;
            }
            act = Some(c);
        }
        lines.push(format!("{}. {}: {said}", lines.len() + 1, c.name));
    }
    if let Some(a) = act {
        out.push(output(a, &lines.join("\n")));
    }
    out
}

fn words_of(message: &Value) -> Vec<String> {
    message.get("content").and_then(Value::as_array).into_iter().flatten().filter(|c| c["type"] == "output_text")
        .map(|c| c.get("text").map_or(String::new(), py::str_of)).collect()
}

/// The core's decision for one reply, points scaled from the screenshot to the screen by (sx, sy); a click's name
/// needed (tool_calls).
pub fn chatgpt_decision(items: &[Value], sx: f64, sy: f64, width: f64, height: f64) -> Result<Decision, Failed> {
    decision_of(items, ACT_MOST, true, sx, sy, width, height)
}

/// chatgpt_decision, an act call taking 1 to `most` actions, a click's name needed with `names` (act_needs).
fn decision_of(items: &[Value], most: usize, names: bool, sx: f64, sy: f64, width: f64, height: f64)
               -> Result<Decision, Failed> {
    let words: Vec<String> = items.iter().filter(|i| i["type"] == "message").flat_map(words_of).collect();
    decided("the model", words.join("\n").trim(), &calls_of(items, most, names),
            |c| steps(&c.name, &c.args, sx, sy, width, height))
}

fn step(kind: &str, args: Json) -> Step {
    Step { kind: kind.into(), args, ..Step::default() }
}

/// One call as the steps it runs; none for one that changes nothing on the screen (zoom). Each click, key and typing
/// carries the act the model marked the call with, "" for none: the mark alone says whether it waits for the user's yes
/// (judge's refuse), whatever its words.
fn steps(name: &str, a: &Json, sx: f64, sy: f64, width: f64, height: f64) -> Result<Vec<Step>, Failed> {
    let mut out = unmarked_steps(name, a, sx, sy, width, height)?;
    let act = a.get(EFFECT).and_then(Value::as_str).filter(|k| ACT_KINDS.contains(k)).unwrap_or("");
    for s in &mut out {
        if MARKED.contains(&s.kind.as_str()) {
            s.args.insert(EFFECT.into(), json!(act));
        }
    }
    Ok(out)
}

/// The steps that carry the model's mark.
const MARKED: [&str; 3] = ["click", "keys", "type"];

fn unmarked_steps(name: &str, a: &Json, sx: f64, sy: f64, width: f64, height: f64) -> Result<Vec<Step>, Failed> {
    let point = |kx: &str, ky: &str| -> Result<Json, Failed> {
        if !a.contains_key(kx) || !a.contains_key(ky) {
            return Ok(Json::new());
        }
        point_at(a.get(kx), a.get(ky), sx, sy, width, height)
    };
    Ok(match name {
        "click" => {
            let hold = keys::combo(&a.get("hold").map_or(String::new(), py::str_of));
            let button = a.get("button").and_then(Value::as_str).filter(|b| BUTTONS.contains(b)).unwrap_or("left");
            let count = int_of(number(a.get("count"), 1.0))?.clamp(1, 3);
            let label = named_as(a).unwrap_or_default();
            let given = ["x", "y"].iter().all(|k| a.get(*k).is_some_and(|v| !v.is_null())) && control_of(a).is_none();
            let mut args = if given { point("x", "y")? } else { Json::new() };
            if let Some(n) = control_of(a) {
                args.insert(CONTROL.into(), json!(n));
            }
            args.insert("button".into(), json!(button));
            args.insert("count".into(), json!(count));
            if !hold.is_empty() {
                args.insert("hold".into(), json!(hold));
            }
            if !label.is_empty() {
                args.insert("name".into(), json!(label));
            }
            vec![step("click", args)]
        }
        "drag" => vec![step("move", point("x1", "y1")?), step("drag", point("x2", "y2")?)],
        "draw" => {
            let points: Vec<Json> = a.get("points").and_then(Value::as_array).into_iter().flatten()
                .filter(|p| p.get("x").is_some() && p.get("y").is_some())
                .map(|p| point_at(p.get("x"), p.get("y"), sx, sy, width, height)).collect::<Result<_, _>>()?;
            draw(&points)
        }
        "move" => vec![step("move", point("x", "y")?)],
        "scroll" => {
            let way = a.get("direction").map_or("down".to_string(), py::str_of).to_lowercase();
            let n = int_of(number(a.get("amount"), 3.0))?.max(1);
            let mut args = Json::new();
            args.insert("amount".into(), json!(if way == "up" || way == "right" { n } else { -n }));
            args.insert("axis".into(), json!(if way == "left" || way == "right" { "h" } else { "v" }));
            args.extend(point("x", "y")?);
            vec![step("scroll", args)]
        }
        "type" => typed_into(&a.get("text").map_or(String::new(), py::str_of), control_of(a)),
        "key" => vec![step("keys", Json::from_iter([("combo".to_string(),
                                                      json!(keys::combo(&a.get("keys").map_or(String::new(), py::str_of))))]))],
        "wait" => vec![step("wait", waited(a.get("seconds"), a.get(UNTIL), a.get(ROLE)))],
        _ if name == open_app_tool().name => open_app(a).into_iter().collect(),
        _ if name == switch_display_tool().name => switch_display(a).into_iter().collect(),
        _ if name == move_island_tool().name => move_island(a).into_iter().collect(),
        _ => vec![],
    })
}

fn text(t: &str) -> Value {
    json!({"type": "input_text", "text": t})
}

fn image(url: &str) -> Value {
    json!({"type": "input_image", "image_url": url, "detail": "high"})
}

fn user(content: Vec<Value>) -> Value {
    json!({"role": "user", "content": content})
}

fn output(call: &ToolCall, said: &str) -> Value {
    json!({"type": "function_call_output", "call_id": call.raw.get("call_id").cloned().unwrap_or(json!("")), "output": said})
}

/// A step's input items with its screenshots as COLLAPSED text.
fn collapsed(items: &[Value]) -> Vec<Value> {
    items.iter().map(|i| match i.get("content").and_then(Value::as_array) {
        Some(content) => {
            let mut out = i.clone();
            out["content"] = Value::Array(content.iter().map(|c| if c["type"] == "input_image" { text(COLLAPSED) } else {
                c.clone() }).collect());
            out
        }
        None => i.clone(),
    }).collect()
}

/// The ChatGPT plan's Responses API, and any chat API: with Settings.act, an act call takes 1 to `most` actions. A
/// plan's replies are read with an act click's name needed (`names`) until the conversation it asks with holds the
/// answer that one lacked it (told_unnamed, before_asking): from then on in that conversation, such a click runs; one
/// started over is told again, once. A reply is answered as it was read, before the next plan; the actions since the
/// model last spoke (hosted's run) read the earlier replies again as the latest is read.
pub struct ChatGPT {
    most: AtomicUsize,
    names: AtomicBool,
}

/// The format as it is made unless the most actions an act call takes is set: ACT_MOST. Each use is a new one, names
/// needed.
#[allow(non_upper_case_globals, clippy::declare_interior_mutable_const)]
pub const ChatGPT: ChatGPT = ChatGPT::new(ACT_MOST);

impl ChatGPT {
    /// The format with act calls of 1 to `most` actions, a click's name needed until the model is told it lacked one.
    pub const fn new(most: usize) -> ChatGPT {
        ChatGPT { most: AtomicUsize::new(most), names: AtomicBool::new(true) }
    }

    /// The most actions an act call takes (the setting steps), as it is now (set_most).
    pub fn most(&self) -> usize {
        self.most.load(Ordering::SeqCst)
    }

    /// Whether the reply asked for last is read with a click's name needed (act_needs).
    fn names(&self) -> bool {
        self.names.load(Ordering::SeqCst)
    }

    /// The functions a request gives: the screen's actions each a function of its own, or with Settings.act all in act
    /// (opening an app one of them); the closer look, and our own calls.
    fn listed(&self, s: &Settings, displays: usize) -> Vec<Value> {
        let mut out = if s.act { vec![act_function_of(&s.machine, self.most()), zoom()] }
            else { functions(s.machine.controls) };
        out.extend(own_tools(&s.machine, s.spoken, displays).iter().filter(|t| !s.act || t.name != open_app_tool().name)
            .map(|t| function(t.name, t.text, t.args.clone())));
        out
    }
}

impl Format for ChatGPT {
    fn set_most(&self, most: usize) {
        self.most.store(most, Ordering::SeqCst);
    }

    /// A plan's replies are read with an act click's name needed until its conversation holds the answer that one
    /// lacked it (told_unnamed).
    fn before_asking(&self, conversation: &[Value]) {
        self.names.store(!told_unnamed(conversation), Ordering::SeqCst);
    }

    /// An act click that left out its name, act's line having asked for it: how such a click goes (UNNAMED). The click
    /// function's own call is not told it.
    fn ran_with(&self, call: &ToolCall) -> &'static str {
        let in_act = call.raw.get("name").and_then(Value::as_str) == Some(ACT);
        if in_act && call.name == "click" && !call.args.contains_key("name") { UNNAMED } else { "" }
    }

    fn request(&self, c: &Context, conversation: Vec<Value>) -> Asked {
        let mut a = Asked::new();
        a.insert("instructions".into(), json!(chatgpt_system(c.today, c.size.0, c.size.1, c.s.spoken, &c.s.machine,
                                                             c.s.alongside, &c.s.runs_on, c.s.act)));
        a.insert("items".into(), Value::Array(conversation));
        a.insert("tools".into(), Value::Array(self.listed(c.s, c.displays)));
        a.insert("effort".into(), json!(if c.s.think == "off" { LEAST } else { c.effort }));
        a
    }

    fn conversation_key(&self) -> &'static str {
        "items"
    }

    /// act's actions type text too: its type actions' text is what it types.
    fn types(&self, tool: &str) -> bool {
        tool == "type" || tool == ACT
    }

    fn calls(&self, reply: &[Value]) -> Vec<ToolCall> {
        calls_of(reply, self.most(), self.names())
    }

    fn decide(&self, reply: &[Value], sx: f64, sy: f64, width: f64, height: f64) -> Result<Decision, Failed> {
        decision_of(reply, self.most(), self.names(), sx, sy, width, height)
    }

    fn parts(&self, c: &ToolCall) -> usize {
        steps(&c.name, &c.args, 1.0, 1.0, f64::MAX, f64::MAX).map_or(1, |s| s.len())
    }

    /// An act call's actions are answered in one output, a line each (outputs).
    fn next(&self, url: &str, answers: &[(ToolCall, String, bool)], note: &str, words: &str, list: &str) -> Vec<Value> {
        let mut out = outputs(answers.iter().map(|(c, said, _)| (c, said.as_str())));
        let mut content = vec![image(url)];
        content.extend([list, note, words].iter().filter(|t| !t.is_empty()).map(|t| text(t)));
        out.push(user(content));
        out
    }

    /// The enlarged areas go in a user message after the answers; an act call is answered once.
    fn closer(&self, reply: &[Value], obs: &Observation, sent: (u32, u32), width: usize) -> Result<Vec<Value>, Failed> {
        let (mut out, mut seen) = (Vec::new(), Vec::new());
        let mut answered: Option<Json> = None;
        for c in calls_of(reply, self.most(), self.names()) {
            if of_act(&c) {
                if answered.as_ref() == Some(&c.raw) {
                    continue;
                }
                answered = Some(c.raw.clone());
            }
            let (url, said) = if c.name != "zoom" {
                (String::new(), LOOK_FIRST.to_string())
            } else if !c.fault.is_empty() {
                (String::new(), c.fault.clone())
            } else {
                let corners: Vec<Value> = ZOOM.iter().map(|k| c.args.get(*k).cloned().unwrap_or(Value::Null)).collect();
                closer(obs, &corners, sent, width).map_err(Failed::Picture)?
            };
            out.push(output(&c, &said));
            if !url.is_empty() {
                seen.push(image(&url));
            }
        }
        if !seen.is_empty() {
            out.push(user(seen));
        }
        Ok(out)
    }

    fn said(&self, reply: &[Value]) -> Vec<Value> {
        reply.to_vec()
    }

    fn shown(&self, reply: &[Value]) -> Vec<String> {
        let mut parts = Vec::new();
        for i in reply {
            match i["type"].as_str() {
                Some("reasoning") => {
                    let said: Vec<String> = i.get("summary").and_then(Value::as_array).into_iter().flatten()
                        .map(|s| s.get("text").map_or(String::new(), py::str_of)).collect();
                    let said = said.join(" ");
                    if !said.is_empty() {
                        parts.push(format!("<think>\n{said}\n</think>"));
                    }
                }
                Some("message") => parts.extend(words_of(i)),
                Some("function_call") => parts.push(format!("{} {}", i.get("name").map_or("None".into(), py::str_of),
                                                            i.get("arguments").map_or("None".into(), py::str_of))),
                _ => {}
            }
        }
        parts
    }

    /// The functions go along: a chat API may refuse an empty list.
    fn question(&self, client: &dyn Client, c: &Context, said: &str, url: &str) -> Result<Reply, Error> {
        let mut content = if url.is_empty() { vec![] } else { vec![image(url)] };
        content.push(text(said));
        let mut a = Asked::new();
        a.insert("instructions".into(), json!("Answer the question."));
        a.insert("effort".into(), json!(LEAST));
        a.insert("tools".into(), Value::Array(self.listed(c.s, c.displays)));
        a.insert("items".into(), json!([user(content)]));
        client.send(&a, None, None)
    }

    /// With act, each of its actions as soon as it is whole (ActReader).
    fn act_reader(&self, s: &Settings, labels: &Labels) -> Option<Box<dyn ReadsActs>> {
        s.act.then(|| Box::new(ActReader::new(self.most(), self.names(), labels.scale()).naming(labels.clone()))
                       as Box<dyn ReadsActs>)
    }

    fn name_clicks(&self, reply: &mut [Value], labels: &Labels) {
        name_clicks(reply, self.names(), labels);
    }

    /// For good, as folding only grows: the screenshots go out of memory too.
    fn collapse(&self, s: &Settings, turns: &mut [Exchange]) {
        let gone = turns.iter().filter(|t| t.collapsed).count();
        let upto = folded(&vec![1; turns.len() + 1], gone, s.image_max, s.fold, 0);
        let end = upto.min(turns.len());
        for t in turns[gone.min(end)..end].iter_mut() {
            t.user = collapsed(&t.user);
            t.between = collapsed(&t.between);
            t.collapsed = true;
        }
    }
}

/// Reads a reply's act calls as they are written (hosted's telling hears the pieces): each action as soon as its JSON
/// value is whole and every call before its own is whole, so in the reply's order across its calls however their
/// pieces come mixed (a call's pieces wait until the calls before it are whole); checked as act_item checks it and made
/// the core's step as the whole reply's would be (its words so far its label, as_action). An action that makes no step
/// (a draw of one point) goes by. The reply's actions are counted across its act calls: once `most` are read, no more is
/// read (calls_of has the rest not done). One that cannot be read, or arguments that go on after their end, is told as
/// why, and nothing after it is read. A closer look before any action is told reads no more of the reply (its actions
/// wait for what the look shows), and a call it cannot name (an API that does not say the tool) is not read, nor any
/// call after it. Each piece is scanned once, where it lies.
pub struct ActReader {
    most: usize,
    /// a click's name needed (act_needs)
    names: bool,
    scale: (f64, f64, f64, f64),
    /// what a click at a point that names nothing is named after (name_click)
    labels: Labels,
    words: String,
    /// each call by its place: its name once told, its arguments as they came, and how far they are scanned
    calls: Vec<Called>,
    /// the call being read: every call before it is whole and read
    at: usize,
    /// actions of the reply read (across its act calls), actions told, and nothing more is read
    n: usize,
    told: usize,
    done: bool,
}

/// A call of the reply as the reader has it.
#[derive(Default)]
struct Called {
    name: Option<String>,
    args: String,
    scan: Scan,
}

/// How far a call's arguments are scanned, and the scanner's state there.
#[derive(Default)]
struct Scan {
    at: usize,
    depth: usize,
    string: bool,
    escaped: bool,
    /// where the last string at the top of the arguments began, and that string once closed: a key, before ':'
    began: usize,
    last: String,
    /// within the actions list; where the action being written began
    list: bool,
    item: Option<usize>,
    /// the arguments' outermost value has closed: the call is whole
    whole: bool,
    /// actions of the call read
    items: usize,
}

/// What scanning a call's arguments found: the actions whole by now (their JSON), or that they went on after their end.
enum Scanned {
    Actions(Vec<(usize, usize)>),
    Overrun,
}

impl Scan {
    /// The bytes of `args` not yet scanned: where each action whole by now lies (`acts`: the call is act's, whose actions
    /// list is read; else only where the arguments end is).
    fn scan(&mut self, args: &str, acts: bool) -> Scanned {
        let bytes = args.as_bytes();
        let mut out = Vec::new();
        while self.at < bytes.len() {
            let (i, c) = (self.at, bytes[self.at]);
            self.at += 1;
            if self.whole {
                if !c.is_ascii_whitespace() {
                    return Scanned::Overrun;
                }
                continue;
            }
            if self.string {
                if self.escaped {
                    self.escaped = false;
                } else if c == b'\\' {
                    self.escaped = true;
                } else if c == b'"' {
                    self.string = false;
                    if self.depth == 1 {
                        self.last = args[self.began..i].to_string();
                    }
                }
                continue;
            }
            match c {
                b'"' => {
                    self.string = true;
                    self.began = i + 1;
                    if self.list && self.depth == 2 && self.item.is_none() {
                        self.item = Some(i);
                    }
                }
                b'{' | b'[' => {
                    if acts && self.depth == 1 && c == b'[' && self.last == "actions" {
                        self.list = true;
                    } else if self.list && self.depth == 2 && self.item.is_none() {
                        self.item = Some(i);
                    }
                    self.depth += 1;
                }
                b'}' | b']' => {
                    self.depth = self.depth.saturating_sub(1);
                    if self.list && self.depth == 2 {
                        out.extend(self.item.take().map(|s| (s, i + 1)));
                    } else if self.list && self.depth == 1 {
                        out.extend(self.item.take().map(|s| (s, i)));   // a value that is no object, last in the list
                        self.list = false;
                    }
                    self.whole = self.depth == 0;
                }
                b',' if self.list && self.depth == 2 => out.extend(self.item.take().map(|s| (s, i))),
                b' ' | b'\t' | b'\n' | b'\r' | b',' | b':' => {}
                _ => {
                    if self.list && self.depth == 2 && self.item.is_none() {
                        self.item = Some(i);
                    }
                }
            }
        }
        Scanned::Actions(out)
    }
}

impl ActReader {
    pub fn new(most: usize, names: bool, scale: (f64, f64, f64, f64)) -> ActReader {
        ActReader { most, names, scale, labels: Labels::default(), words: String::new(), calls: Vec::new(), at: 0, n: 0,
                    told: 0, done: false }
    }

    /// The reader with a click at a point that names nothing named after the control under it (name_click), as the
    /// whole reply's is.
    pub fn naming(self, labels: Labels) -> ActReader {
        ActReader { labels, ..self }
    }

    fn call(&mut self, at: usize) -> &mut Called {
        while self.calls.len() <= at {
            self.calls.push(Called::default());
        }
        &mut self.calls[at]
    }

    /// Action `text` (the JSON of the reply's next one), the `k`th of its call: its step, none for one that makes no
    /// step, or why not.
    fn action(&mut self, k: usize, text: &str) -> Option<Result<Step, String>> {
        let mut item: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(_) => return Some(Err(format!("Action {k} of this call is not a JSON object"))),
        };
        if let Some(a) = item.as_object_mut() {
            name_click(a, self.names, &self.labels);
        }
        let (name, args) = match act_item(k, &item, self.names) {
            Ok(got) => got,
            Err(why) => return Some(Err(why)),
        };
        let (sx, sy, width, height) = self.scale;
        let got = match steps(&name, &args, sx, sy, width, height) {
            Ok(got) => got,
            Err(e) => return Some(Err(format!("Action {k} of this call: {e}"))),
        };
        if got.is_empty() {
            return None;
        }
        let words = self.words.trim().to_string();
        as_action(got, &words).step.map(Ok)
    }

    /// The calls from the one being read on, as far as they have come: the actions whole by now, in order, each as
    /// written.
    fn read(&mut self) -> Vec<(String, Result<Step, String>)> {
        let mut out = Vec::new();
        while !self.done && self.at < self.calls.len() {
            let at = self.at;
            let Some(name) = self.calls[at].name.clone() else { break };
            if name == "zoom" && self.told == 0 {
                self.done = true;
                break;
            }
            let acts = name == ACT;
            let c = &mut self.calls[at];
            let found = match c.scan.scan(&c.args, acts) {
                Scanned::Overrun => {
                    out.push((String::new(), Err("The arguments of this call go on after their end".to_string())));
                    self.done = true;
                    break;
                }
                Scanned::Actions(found) => found,
            };
            let texts: Vec<String> = found.into_iter().map(|(from, to)| c.args[from..to].to_string()).collect();
            for text in texts {
                if self.n == self.most {
                    self.done = true;                 // the rest are not done (calls_of)
                    break;
                }
                self.n += 1;
                let k = self.calls[at].scan_items();
                if let Some(got) = self.action(k, &text) {
                    self.done = got.is_err();
                    self.told += got.is_ok() as usize;
                    out.push((text, got));
                }
                if self.done {
                    break;
                }
            }
            if self.done || !self.calls[at].scan.whole {
                break;
            }
            self.at += 1;
        }
        out
    }
}

impl Called {
    /// The number of this call's action just read, from 1.
    fn scan_items(&mut self) -> usize {
        self.scan.items += 1;
        self.scan.items
    }
}

impl ReadsActs for ActReader {
    fn heard(&mut self, piece: Piece) -> Vec<(String, Result<Step, String>)> {
        if self.done {
            return Vec::new();
        }
        match piece {
            Piece::Text(p) => {
                self.words.push_str(p);
                return Vec::new();
            }
            Piece::Tool(at, name) => {
                let c = self.call(at);
                if c.name.is_none() {
                    c.name = Some(name.to_string());
                }
            }
            Piece::Call(at, p) => self.call(at).args.push_str(p),
        }
        self.read()
    }
}

/// Whether a reply asked for without the newest screenshot names clearly what each of its clicks acts on: by its name,
/// or at a point whose two numbers its thinking so far (`draft`) states. Its other actions need no screenshot to be
/// clear (models' chat, Reask::Bare).
pub fn clear_target(reply: &[Value], draft: &str) -> bool {
    let stated: Vec<i64> = draft.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let clear = |a: &Json| {
        let named = a.get("name").is_some_and(|n| !py::str_of(n).trim().is_empty());
        let at = |k: &str| a.get(k).and_then(Value::as_f64).map(|v| v.round() as i64);
        named || matches!((at("x"), at("y")), (Some(x), Some(y)) if stated.contains(&x) && stated.contains(&y))
    };
    tool_calls(reply).iter().all(|c| {
        if c.name == ACT {
            c.args.get("actions").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object)
                .filter(|a| a.get("action").and_then(Value::as_str) == Some("click")).all(clear)
        } else {
            c.name != "click" || clear(&c.args)
        }
    })
}
