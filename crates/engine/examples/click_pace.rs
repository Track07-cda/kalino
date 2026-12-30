//! A run of clicks timed through the real core and a real agent, with no model: the planner answers the first request
//! with one batch of clicks (each naming what it clicks, as models do) and the next with a sentence. The core goes
//! through every check it makes in a run (the controls under each click, the gate, the agent's waits), so the seconds
//! from the batch's dispatch to its end are a model's run of clicks less the model.
//!
//! From crates/: cargo run --release --example click_pace -- PORT TOKEN_FILE OUT STEPS [--no-blind]
//! STEPS: JSON, a list of [name, x, y]. Prints one JSON line: the seconds from dispatch to done, and the status.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use kalino_base::protocol::{Decision, Plan, Step};
use kalino_desktop::agent::{AgentDesktop, Options};
use kalino_desktop::drive::Desktop;
use kalino_engine::live::{live_core, Live, Setup, LIVE_SESSION};
use kalino_engine::machine::{Core, CoreConfig};
use kalino_planner::brief::{Call, Failed, Planner};
use serde_json::{json, Value};

struct Batch {
    steps: Vec<Value>,
    label: String,
    asked: AtomicUsize,
}

impl Planner for Batch {
    fn plan(&self, _req: &Plan) -> Result<Decision, Failed> {
        if self.asked.fetch_add(1, Ordering::SeqCst) > 0 {
            return Ok(Decision { kind: "say".into(), text: "Done.".into(), ..Decision::default() });
        }
        let args = json!({"steps": self.steps}).as_object().cloned().unwrap_or_default();
        Ok(Decision { kind: "act".into(), step: Some(Step { kind: "seq".into(), args, label: self.label.clone(),
                                                            ..Step::default() }), ..Decision::default() })
    }

    fn calls(&self) -> Vec<Call> {
        Vec::new()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 {
        eprintln!("click_pace PORT TOKEN_FILE OUT STEPS [--no-blind]");
        std::process::exit(2);
    }
    let token = std::fs::read_to_string(&args[1]).expect("token").trim().to_string();
    let out = std::path::PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).expect("out");
    let given: Vec<(String, i64, i64)> = serde_json::from_str(&args[3]).expect("steps");
    let blind = !args.iter().any(|a| a == "--no-blind");
    let steps: Vec<Value> = given.iter().map(|(name, x, y)| {
        json!({"kind": "click", "args": {"x": x, "y": y, "button": "left", "count": 1, "name": name}})
    }).collect();
    let label = given.iter().map(|(name, _, _)| format!("Click \u{201c}{name}\u{201d}")).collect::<Vec<_>>().join(", ");
    let o = Options { token, jpeg: true, here: true, ..Options::default() };
    let desk = AgentDesktop::new(&format!("http://127.0.0.1:{}", args[0]), &out.join("shots"), o).expect("agent");
    let desk: Arc<dyn Desktop> = Arc::new(desk);
    let planner = Arc::new(Batch { steps, label, asked: AtomicUsize::new(0) });
    let config = CoreConfig { reads_controls: desk.serves("elements_at"), ..live_core() };
    let trace = out.join("trace.jsonl");
    let mut live = Live::new(desk, planner, Box::new(Core::new(LIVE_SESSION, config, None)), &trace,
                             Setup { look: true, blind, ..Setup::default() }).expect("live");
    let result = live.run("Work it out by clicking the buttons", 60.0, &[], 1.5, None);
    let (mut sent, mut done, mut status) = (None, None, String::new());
    for line in std::fs::read_to_string(&trace).unwrap_or_default().lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let what = e["what"].as_str().or_else(|| e["text"].as_str()).unwrap_or("");
        let t = e["t"].as_f64();
        if what.starts_with("dispatch ") && what.contains(" seq ") {
            sent = t;
        } else if sent.is_some() && done.is_none() && what.contains(" done") && e["who"] == "executor" {
            done = t;
        } else if sent.is_some() && done.is_none() && e["who"] == "executor" {
            status = what.to_string();
        }
    }
    let took = match (sent, done) {
        (Some(a), Some(b)) => json!(b - a),
        _ => Value::Null,
    };
    println!("{}", json!({"seconds": took, "status": result.status, "executor": status, "says": result.says}));
}
