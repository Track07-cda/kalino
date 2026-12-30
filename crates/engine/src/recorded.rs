//! Sessions the Python core was recorded in, to be replayed through this one: each is the
//! session's id, its CoreConfig, what its fast path answered, and every event with the effects Python's core gave back.
//! A core given the same events must give the same effects, each written the same to the byte; the first that is not
//! is the difference reported.

use crate::machine::{self, CoreConfig};
use kalino_base::json;
use kalino_base::protocol::{Effect, Event};
use serde_json::Value;
use std::fmt;

/// How Python's core put a step that waits for the user's yes to them (its line in the languages file); this one asks
/// it as machine::ASK says (asked_now).
const ASKED_THEN: &str =
    "This step needs your yes: {why}. Say yes and I will do it, or do it yourself and tell me what is next.";
/// The same in English as the record reads after tests/rust/renamed.rs.
const ASKED_THEN_RENAMED: &str = "This step needs confirmation: {why}. Say yes to run it, or do it yourself and say what is next.";

/// A line of Python's with each question about a yes asked as this core asks it, in the language in use.
pub fn asked_now(text: &str) -> String {
    let mut out = text.to_string();
    let mut said: Vec<String> = kalino_base::lang::languages().iter()
        .map(|code| kalino_wire::lang::tr_in(code, ASKED_THEN, &[])).collect();
    said.push(ASKED_THEN_RENAMED.into());
    for line in &said {
        let Some((start, end)) = line.split_once("{why}") else { continue };
        while let Some(i) = out.find(start) {
            let Some(j) = out[i..].find(end).map(|j| i + j) else { break };
            let why = out[i + start.len()..j].to_string();
            out.replace_range(i..j + end.len(), &kalino_base::lang::tr(machine::ASK, &[("why", &why)]));
        }
    }
    out
}

/// One event, and the effects Python's core gave back for it, each as Python's wire writes it.
#[derive(Clone, Debug)]
pub struct Exchange {
    pub event: Event,
    pub line: String,
    pub effects: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub name: String,
    /// The language the core ran in: its lines are in it.
    pub lang: String,
    pub session: String,
    pub config: CoreConfig,
    /// The config as it was recorded, to write back.
    pub config_line: String,
    /// What the fast path answered, in the order asked, when the core had one: the words, and the app or none.
    pub fast_path: Option<Vec<(String, Option<String>)>>,
    pub steps: Vec<Exchange>,
}

/// A recorded session from its line.
pub fn read(line: &str) -> Result<Session, String> {
    let v: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let name = v["name"].as_str().unwrap_or_default().to_string();
    let at = |what: &str, e: String| format!("{name}: {what}: {e}");
    let config = serde_json::from_value(v["config"].clone()).map_err(|e| at("config", e.to_string()))?;
    let fast_path = match &v["fast_path"] {
        Value::Array(asked) => Some(asked.iter().map(|a| {
            (a[0].as_str().unwrap_or_default().to_string(), a[1].as_str().map(str::to_string))
        }).collect()),
        _ => None,
    };
    let mut steps = Vec::new();
    for (i, s) in v["steps"].as_array().into_iter().flatten().enumerate() {
        let event = Event::from_wire(&s[0]).map_err(|e| at(&format!("event {i}"), e))?;
        let effects = s[1].as_array().into_iter().flatten().map(|e| json::dumps(e, json::WIRE)).collect();
        steps.push(Exchange { event, line: json::dumps(&s[0], json::WIRE), effects });
    }
    Ok(Session { lang: v["lang"].as_str().unwrap_or("en").to_string(), session: v["session"].as_str().unwrap_or_default().to_string(), config,
                 config_line: json::dumps(&v["config"], json::WIRE), fast_path, steps, name })
}

/// What a core does with each event, as a replay drives it.
pub trait Core {
    fn handle(&mut self, event: &Event) -> Vec<Effect>;
}

impl Core for machine::Core {
    fn handle(&mut self, event: &Event) -> Vec<Effect> {
        machine::Core::handle(self, event)
    }
}

/// The core a session was recorded with: its id and config, and a fast path that answers as the recorded one did, in
/// the order asked (words asked in another order are a difference the effects show).
pub fn core_of(s: &Session) -> machine::Core {
    let fast_path: Option<machine::FastPath> = s.fast_path.clone().map(|asked| {
        let mut asked = asked.into_iter();
        Box::new(move |words: &str| match asked.next() {
            Some((w, app)) if w == words => app,
            _ => None,
        }) as machine::FastPath
    });
    machine::Core::new(&s.session, s.config.clone(), fast_path)
}

/// Where a core first gave other effects than Python's: the session, the event's place and line, and the effects each
/// gave.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    pub session: String,
    pub step: usize,
    pub event: String,
    pub want: Vec<String>,
    pub got: Vec<String>,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "{}, event {}: {}", self.session, self.step, self.event)?;
        let first = self.want.iter().zip(&self.got).position(|(w, g)| w != g).unwrap_or(self.want.len().min(self.got.len()));
        writeln!(f, "  the same up to effect {first} of {} (Python) and {} (here)", self.want.len(), self.got.len())?;
        writeln!(f, "  Python: {}", self.want.get(first).map_or("(none)", String::as_str))?;
        write!(f, "  here:   {}", self.got.get(first).map_or("(none)", String::as_str))
    }
}

/// The session's events through a core, each one's effects compared with Python's (its questions about a yes asked as
/// this core asks them: asked_now): how many events went alike, or the first difference.
pub fn replay(s: &Session, core: &mut impl Core) -> Result<usize, Difference> {
    for (i, x) in s.steps.iter().enumerate() {
        let got: Vec<String> = core.handle(&x.event).iter().map(Effect::encode).collect();
        let want: Vec<String> = x.effects.iter().map(|e| asked_now(e)).collect();
        if got != want {
            return Err(Difference { session: s.name.clone(), step: i, event: x.line.clone(), want, got });
        }
    }
    Ok(s.steps.len())
}

/// Whether the session's events, effects and config, read here, are written back as Python wrote them: the protocol
/// on real sessions. The first that is not, as a difference (want: Python's, got: this one's).
pub fn written_back(s: &Session) -> Result<(), Difference> {
    let config = json::dumps(&serde_json::to_value(&s.config).unwrap_or_default(), json::WIRE);
    if config != s.config_line {
        return Err(Difference { session: s.name.clone(), step: 0, event: "the config".into(), want: vec![s.config_line.clone()],
                                got: vec![config] });
    }
    for (i, x) in s.steps.iter().enumerate() {
        let mut got = vec![x.event.encode()];
        let mut want = vec![x.line.clone()];
        for e in &x.effects {
            want.push(e.clone());
            got.push(serde_json::from_str(e).map_err(|e| e.to_string()).and_then(|v| Effect::from_wire(&v))
                .map_or_else(|why| format!("unread: {why}"), |e| e.encode()));
        }
        if got != want {
            return Err(Difference { session: s.name.clone(), step: i, event: x.line.clone(), want, got });
        }
    }
    Ok(())
}
