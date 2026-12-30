//! Command line: `kalino` (start) listens and acts on this computer; `kalino login` and `kalino logout` pick the model
//! and forget it; `kalino stop` quits the Kalino running; `kalino config` shows and changes the settings the window's
//! settings show; `kalino update` puts the newest version in place; `kalino live` does a task on a real screen with a real model, with every switch there is.
//! This
//! parses and hands on: what a session is set to when a switch is left out is told by session's Options and start's
//! Asked.

use crate::args::{Exit, Kind, Namespace, Nargs, Parser, Refused, Value, FLOAT, INT, SUPPRESS};
use kalino_judge::safety::ACT_KINDS;
use kalino_models::chatgpt;
use kalino_models::spend::cap_of;
use crate::prompt::{ask, say};
use crate::choose;
use crate::providers::{built_in_apis, capped, catalog, defined, gaps, keep_in_use, left_out_line, log_out, name,
                       no_provider_line, provider, providers_file, signed_in, value, wrong, SettingsError};
use crate::screen;
use crate::session::{Engine, Options};
use crate::start::{self, running, runs, start_session, Asked, KEEP_DAYS};
use std::path::Path;
use kalino_base::lang::{self, tr};
use kalino_base::places;

pub const COMMANDS: [&str; 8] = ["start", "login", "logout", "stop", "config", "update", "live", "hear"];
pub use crate::update::VERSION;

/// --dangerously-skip-approvals: all, or some of the kinds of act (ACT_KINDS), comma-separated.
pub const SKIPPED: Kind = ("skipped", |value| {
    let mut named: Vec<String> = Vec::new();
    for k in value.split(',').map(str::trim).filter(|k| !k.is_empty()) {
        if !named.iter().any(|n| n == k) {
            named.push(k.to_string());
        }
    }
    let kinds: Vec<String> = if named == ["all"] { ACT_KINDS.iter().map(|k| k.to_string()).collect() } else { named };
    if kinds.is_empty() || kinds.iter().any(|k| !ACT_KINDS.contains(&k.as_str())) {
        return Err(Refused::Said(format!("all, or some of {}: not {}", ACT_KINDS.join(","), kalino_base::py::repr_str(value))));
    }
    Ok(Value::List(kinds.into_iter().map(Value::Str).collect()))
});

/// --hotwords: the words, comma-separated.
const WORDS: Kind = ("<lambda>", |words| {
    Ok(Value::List(words.split(',').map(str::trim).filter(|w| !w.is_empty()).map(|w| Value::Str(w.into())).collect()))
});

/// --spend-cap: a sum in US dollars.
const CAP: Kind = ("cap_of", |given| cap_of(given).map(Value::Float).map_err(|_| Refused::Invalid));

/// The options that go with any command, or with none.
pub fn everywhere() -> Parser {
    let mut p = Parser::bare("kalino");
    p.allow_abbrev = false;
    p.version(&format!("kalino {VERSION}"));
    let names = lang::languages().join(", ");
    p.arg(&[lang::OPTION]).metavar("LANG")
        .help(&format!("the language Kalino speaks, from now on ({names}); it understands them all"));
    p
}

/// kalino live's switches that Python's kalino never had: how a reply's steps go (its fields are not among
/// Options::fields, which are Python's).
pub const OWN: [&str; 3] = ["--stream-acts", "--blind", "--act-most"];

/// kalino start's own, which turn off what OWN's first two turn on where kalino start has them on (start_session:
/// --blind is on, --stream-acts off unless given).
pub const START_OFF: [&str; 2] = ["--no-stream-acts", "--no-blind"];

/// An agent running already, and the file of its token: kalino live's the VM's resident agent; kalino start's this
/// desktop's kalino-agent, an app's that started kalino (the Mac app starts it so), which is used and none started.
pub const AGENT: [&str; 2] = ["--agent", "--agent-token-file"];

/// AGENT on a command's parser, each with its help (SUPPRESS: named neither in the usage nor the help).
fn agent_switches(p: &mut Parser, help: [&str; 2]) {
    for (switch, help) in AGENT.into_iter().zip(help) {
        p.arg(&[switch]).help(help);
    }
}

/// --echo on|off, kalino start's and live's: what the computer plays taken out of the microphone where the agent gives
/// it (on, the default), or the microphone alone (off), for a test machine whose test voice is played through the
/// computer too. Named neither in the usage nor the help (SUPPRESS), and not in the window's settings.
fn echo_switch(p: &mut Parser) {
    p.arg(&["--echo"]).choices(&["on", "off"]).help(SUPPRESS);
}

/// What --echo says (echo_switch): on unless off.
fn echo(ns: &Namespace) -> bool {
    text(ns, "echo", "on") != "off"
}

pub fn build_parser() -> Parser {
    build_parser_for(&places::kalino())
}

/// The parser, its help naming `data` as where the records go.
pub fn build_parser_for(data: &Path) -> Parser {
    let mut ap = Parser::new("kalino");
    for a in everywhere().args {
        ap.args.push(a);
    }
    ap.description("Kalino: operate the computer by speaking (or typing). With no command it starts; anything else \
                    than a command is what to do first: kalino \"open the calculator\"");
    ap.commands("cmd");
    let apis = built_in_apis().join(", ");
    let kinds = ACT_KINDS.join(",");

    let so = ap.command("start", "everything in one command, and what plain kalino does: this desktop, its \
                                  microphone, speech recognition on this computer and a model; speak and it is done, \
                                  Ctrl-C to quit. With no model set up yet, it asks which one");
    so.arg(&["text"]).nargs(Nargs::Any).help("a first thing to do, typed (or leave it out and speak)");
    so.arg(&["--api"]).metavar("API").help(&format!(
        "this time, use this API ({apis}, or one you defined) with your key: the one kept (kalino login), else its \
         environment variable (ANTHROPIC_API_KEY, DEEPSEEK_API_KEY, GEMINI_API_KEY, OPENAI_API_KEY), else asked for here"));
    so.arg(&["--model"]).help("this time, use this model: chatgpt:<model> (after kalino login chatgpt), claude-*, \
                               deepseek:<model>, gemini:<model>, openai:<model>, <an API you defined>:<model>, or a \
                               model on --server; with --api, that API's model; the one in use if left out");
    so.arg(&["--server", "--model-url"]).dest("model_url")
        .help("this time, use your own model server (an OpenAI-compatible endpoint, such as a local vLLM's \
               http://127.0.0.1:8000/v1); the Qwen model it serves unless --model names one");
    so.arg(&["--key-file"]).help("the --server's API key: this JSON's key field");
    so.arg(&["--no-mic"]).store_true().help("no microphone: only what is typed here");
    so.arg(&["--think"]).choices(&["on", "off", "auto"]).help("as kalino live --think");
    so.arg(&["--early"]).choices(&["lull", "prefill", "model", "probe"]).help("as kalino live --early");
    so.arg(&["--ahead"]).kind(INT).help("as kalino live --ahead");
    so.arg(&["--hold"]).kind(FLOAT).help("as kalino live --hold");
    so.arg(&["--effort"]).choices(&crate::config::EFFORTS).help("as kalino live --effort");
    so.arg(&["--fast"]).store_true()
        .help("this time, on a ChatGPT plan: replies come sooner and use more of the plan (Codex's fast mode); \
               kalino config fast on keeps it on");
    so.arg(&["--dangerously-skip-approvals"]).metavar("KINDS").kind(SKIPPED)
        .help(&format!("do these without asking first: all, or some of {kinds} (comma-separated)"));
    so.arg(&["--check-done"]).kind(INT).help("as kalino live --check-done");
    so.arg(&["--think-cap"]).kind(INT).help("as kalino live --think-cap");
    for switch in OWN {                           // as kalino live's, named nowhere in the help either
        let arg = so.arg(&[switch]);
        if switch == "--act-most" { arg.kind(INT) } else { arg.store_true() }.help(SUPPRESS);
    }
    for switch in START_OFF {
        so.arg(&[switch]).store_true().help(SUPPRESS);
    }
    agent_switches(so, [SUPPRESS, SUPPRESS]);       // for the app that starts kalino, named nowhere in the help
    echo_switch(so);
    so.arg(&["--threads"]).kind(INT).help("CPU threads for speech recognition");
    so.arg(&["--port"]).kind(INT).help("the agent's port (a free one by default)");
    so.arg(&["--timeout"]).kind(FLOAT).help("the most seconds to run");
    so.arg(&["--out"]).help(&format!("the record's folder, {} by default", data.join(places::RUNS).join("<time>").display()));

    let gp = ap.command("login", "pick the model and give what it needs: your ChatGPT plan (Plus or Pro, signed in \
                                  in the browser), an API with your key, or your own server; kalino starts with it");
    gp.arg(&["which"]).nargs(Nargs::Maybe).default(Value::Str(String::new())).metavar("PROVIDER")
        .help(&format!("skip the first question: chatgpt, {apis} or one you defined (its key asked for, or read from \
                        standard input), or server"));
    gp.arg(&["--model"]).help("the model (the last one, or the API's default, if left out)");
    gp.arg(&["--cap"]).help("for a paid API: the most it may spend in all (USD; the last one if left out, 5 the \
                             first time)");
    gp.arg(&["--port"]).kind(INT).default(Value::Int(chatgpt::PORT as i64))
        .help("chatgpt: the browser comes back to http://127.0.0.1:<port> after signing in; on a remote machine \
               forward this port to your own");
    gp.arg(&["--no-browser"]).store_true().help("chatgpt: print the sign-in address without opening a browser");

    let op = ap.command("logout", "log out: the ChatGPT sign-in and the keys kept go (asked first), and kalino asks \
                                   which model next time; with a provider, its sign-in or key alone");
    op.arg(&["which"]).nargs(Nargs::Maybe).default(Value::Str(String::new())).metavar("PROVIDER")
        .help("chatgpt, or an API such as deepseek: its sign-in or key alone goes, nothing else");
    op.arg(&["--yes", "-y"]).store_true().help("log out of everything without being asked");
    op.arg(&["--store"]).default(Value::Str(chatgpt::store().display().to_string()))
        .help("where the sign-in is kept");

    ap.command("stop", "quit the Kalino that is running, its window and menu too");

    let cp = ap.command("config", "show Kalino's settings, the ones its window's settings show, or change one");
    cp.arg(&["name"]).nargs(Nargs::Maybe).default(Value::Str(String::new())).metavar("NAME")
        .help("the setting to show or change (all of them if left out)");
    cp.arg(&["value"]).nargs(Nargs::Maybe).default(Value::Str(String::new())).metavar("VALUE")
        .help("its new value: a folder, on or off, or one of its choices");
    cp.arg(&["--reset"]).store_true().help("put the setting back to its default");

    ap.command("update", "put the newest version of Kalino in place, the way this one was installed");

    let lp = ap.command("live", "do one thing on a real screen with a real model: every switch there is");
    live_switches(lp, &kinds, data);

    let hp = ap.command("hear", "serve speech recognition (Qwen3-ASR-0.6B) on this CPU, for kalino live --qvoice");
    hp.arg(&["--host"]).help("127.0.0.1 if left out");
    hp.arg(&["--port"]).help("8895 if left out");
    hp.arg(&["--threads"]).help("CPU threads for recognition (4 if left out)");
    ap
}

fn live_switches(lp: &mut Parser, kinds: &str, data: &std::path::Path) {
    lp.arg(&["text"]).nargs(Nargs::Maybe).help("what to do (typed); leave out with --voice");
    lp.arg(&["--voice"]).append()
        .help("say it instead: a recording (runs/live/voice/<voice>/<line>.wav) fed to the recognizer in real time; \
               give it again for each next line");
    lp.arg(&["--then"]).append().help("the next line typed once the last is done; may be given again");
    lp.arg(&["--gap"]).kind(FLOAT).help("seconds between the last line done and the next said");
    lp.arg(&["--qvoice"]).help("the QVoice streaming recognition gateway");
    lp.arg(&["--context"]).help("the context the recognizer is given");
    lp.arg(&["--hotwords"]).metavar("WORDS").kind(WORDS)
        .help("words the user may say (comma-separated), named to kalino's own recognizer where no --context is given");
    lp.arg(&["--open-mic"]).store_true().help("open mic: no key; the listener judges when the words are done");
    lp.arg(&["--mic"]).metavar("URL")
        .help("a real microphone: listen to the /mic of a kalino-agent (--computer's address again) all along, the user \
               speaking whenever, one recognition session an utterance; the token is the agent's. Words while \
               something is under way add to it or correct it; words after are a new request");
    lp.arg(&["--mic-clips"]).nargs(Nargs::Some).metavar("WAV")
        .help("a fake microphone: 16 kHz recordings played one after another at their own pace (--gap seconds before \
               each), heard as a real microphone, to test the whole chain");
    lp.arg(&["--turns"]).choices(&["local", "jev"])
        .help("the open mic's listener: local is Silero VAD (MIT) and Smart Turn v3.2 (BSD-2) on this CPU (in the \
               --qvoice gateway when it is kalino hear, else in a process of its own), jev is Jev-Tiny on Flide \
               (CC BY-NC-SA 4.0, not for commercial use)");
    lp.arg(&["--jev"]).help("--turns jev: Jev-Tiny's System One service (Flide)");
    lp.arg(&["--jev-key-file"]).help("its API key");
    lp.arg(&["--wait-final"]).store_true().help("act once said: plan only after the final transcript (the baseline)");
    lp.arg(&["--early"]).choices(&["lull", "prefill", "model", "probe"])
        .help("what may come of the words being spoken, before the final: lull asks the model as soon as the user \
               falls silent and acts once they are done; prefill asks it once they are done, and at each silence reads \
               the request the words would make into the model server's cache, nothing asked of it; model asks it from \
               every change of the words, tells it the user is still speaking, and runs the step it chooses; probe (the \
               default) asks it the same, and runs a step of a kind cheap to undo (bringing an app forward, pressing, \
               selecting, opening a file) at once");
    lp.arg(&["--ahead"]).kind(INT)
        .help("--early model: while the user speaks, a question in flight whose words have changed is cancelled and \
               asked again at once on the same picture (0: it comes back first, then is asked again)");
    lp.arg(&["--hold"]).kind(FLOAT)
        .help("--early model or probe: seconds the words being spoken hold still before the model is asked from them \
               (0: at every change); a final is asked at once. Left out, 0.5 while the microphone hears the user all \
               the time, 0 while it hears them because they asked (a tap of the talk key)");
    // --pause-is-done on|off, --early probe with a hold: words that held still are asked about as finished (on, the
    // default) or as still being said (off, Python's way), for a bench's arm. Named neither in the usage nor the help
    // (SUPPRESS), as Python's kalino has no such switch.
    lp.arg(&["--pause-is-done"]).choices(&["on", "off"]).help(SUPPRESS);
    lp.arg(&["--no-warm"]).store_true()
        .help("do not warm the cache with the whole utterance put back at the start when the words hold still");
    lp.arg(&["--regroup"]).choices(&["end", "beat"])
        .help("--early model or probe: put the user's words back at the start of the request as one line: end when \
               said, beat on every beat while speaking (each change costs a little more)");
    lp.arg(&["--check-done"]).kind(INT)
        .help("before the model's word that the task is done goes to the user, a second look at the screen against \
               the user's words; when it finds something against them the model goes on, at most this many times, \
               and after that the request ends saying what was found (0: no second look)");
    // Switches named neither in the usage nor the help (SUPPRESS); kalino start has --blind on and --stream-acts off
    // unless given (start_session):
    // --stream-acts reads the model's reply as it is written and runs each of its actions as soon as it is read whole,
    // one at a time and in order (the chat APIs and servers; by default the reply is read whole first). --blind, within
    // one reply's actions, goes on without waiting for the screen to come to rest before a key, a text typed or a click
    // on a control found by its name (it still comes to rest before a click that names nothing and after the last
    // action). --act-most N: the most actions one act call of the chat APIs and the ChatGPT plan takes (6 by default).
    for switch in OWN {
        let arg = lp.arg(&[switch]);
        if switch == "--act-most" { arg.kind(INT) } else { arg.store_true() }.help(SUPPRESS);
    }
    lp.arg(&["--resend-images"]).store_true()
        .help("send every screenshot in the conversation with each request; by default vLLM gets each once and a uuid \
               after, from its cache (llama.cpp and Ollama do not know uuids: recognized, they get all)");
    lp.arg(&["--desktop"]).help("the OSWorld service in the VM");
    agent_switches(lp, ["the VM's resident agent (client/linux/agent.py); without it Python starts for each step",
                        "the file the agent was started with --token-file"]);
    lp.arg(&["--computer"]).metavar("URL")
        .help("operate a computer through its kalino-agent (client/mac/, client/win/, client/linux/), such as \
               http://127.0.0.1:18765 through a tunnel; with it --desktop and --agent are not used, and it always \
               waits for the screen to settle");
    lp.arg(&["--computer-token-file"])
        .help("kalino-agent's token file (written on that computer when it first starts; copy it here)");
    // --controls on|off: the list of the front window's controls beside each screenshot, which the model can click by
    // number and wait for (on, the default, where the agent at --computer reads it), or none: off takes the agent for
    // one that reads no list (the bench's arm without it). Named neither in the usage nor the help (SUPPRESS), as
    // Python's kalino has no such switch.
    lp.arg(&["--controls"]).choices(&["on", "off"]).help(SUPPRESS);
    echo_switch(lp);
    lp.arg(&["--model-url"]).help("an OpenAI-compatible model endpoint");
    lp.arg(&["--model"]).help("the model: a name on the server (the model field of --key-file if left out), \
                               chatgpt:<model>, claude-*, deepseek:<model>, gemini:<model> or openai:<model>");
    lp.arg(&["--key"]).help("the endpoint's API key");
    lp.arg(&["--key-file"]).help("the --model-url API key: this JSON's key field, its model field the default model");
    lp.arg(&["--no-thinking"]).store_true().help("no thinking, straight to the action (as --think off)");
    lp.arg(&["--think"]).choices(&["on", "off", "auto"])
        .help("whether the model thinks: on every step (the model's default), off never, auto once the words are \
               done or it is stuck");
    lp.arg(&["--dialect"]).choices(&["qwen3", "qwen4"])
        .help("the conversation's form: qwen3 (Qwen-CUA's, the tools in the system prompt) or qwen4 (tools in the \
               tools field, actions as structured calls, screenshots in tool messages); by the model's name if left out");
    lp.arg(&["--batch"]).store_true()
        .help("the system prompt lets one reply give several calls (when later steps need not see what earlier ones \
               bring up), run in order before the next picture");
    lp.arg(&["--terse"]).store_true().help("the system prompt asks for a few words only before a call");
    lp.arg(&["--quiet"]).store_true()
        .help("the system prompt asks for calls alone on interface steps (the overlay names the action itself); the \
               closing line as usual");
    lp.arg(&["--bare"]).store_true()
        .help("further than --quiet: on a step without thinking the request starts the call (<tool_call> to \
               <parameter=action>) and the model goes on from the action's name, with no room for words; the system \
               prompt as --quiet; a thinking step as usual. Qwen4's encoder does not continue a message, so there the \
               conversation sent back keeps each reply's calls and drops the words before them (the model writes as \
               its earlier replies did)");
    lp.arg(&["--server-continues"]).store_true()
        .help("with --bare and qwen4: the server can continue the last message (vLLM with the continuing Qwen4 \
               renderer), so a step without thinking starts the call too and the model goes on from the action's name \
               (saving the call's 15 opening tokens)");
    lp.arg(&["--final-think"]).choices(&["always", "changed"])
        .help("with --think auto, once the user is done: always thinks as usual; changed thinks only when the words said \
               differ from those it last acted on while the user spoke (something new at the end, a correction), else it \
               is an ordinary step");
    lp.arg(&["--think-switch"]).choices(&["template", "budget"])
        .help("how qwen4 switches thinking per request: template renders by it (the encoder's first line names the \
               level, so the requests differ from the start, each switch computes it all again and nothing is \
               warmed); budget renders all as thinking and gives the one without a thinking budget of 0 (the server \
               ends it at once), all requests sharing one prefix, warming included");
    lp.arg(&["--think-cap"]).kind(INT)
        .help("a thinking step thinks at most this many tokens: qwen4's server then ends it (thinking_token_budget), \
               and DeepSeek's reply is cut off there and asked for again without thinking; 0 for no limit");
    lp.arg(&["--recheck"]).store_true()
        .help("with --think auto: when the model would end or ask the user without having thought, ask again with \
               thinking and go by that");
    lp.arg(&["--effort"]).choices(&crate::config::EFFORTS)
        .help("how deep to think: low by default (the demo's setting); Qwen's template defaults to xhigh, Claude's API \
               to medium");
    lp.arg(&["--api-key-file"])
        .help("for --model claude-*, deepseek:<model>, gemini:<model> or openai:<model>: that API's key in this JSON's \
               key field, and a gateway in its url field (optional); the one kept by kalino login if left out, else \
               its environment variable's (ANTHROPIC_API_KEY for Claude)");
    lp.arg(&["--chatgpt-store"])
        .help("for --model chatgpt:<model>: the ChatGPT sign-in kalino login kept here (readable by you alone)");
    lp.arg(&["--pick-model"]).store_true()
        .help("with --computer: no model yet; the one picked in its menu plans (--model is not read)");
    lp.arg(&["--spend-cap"]).kind(CAP).metavar("USD")
        .help("the most a paid API may spend in all (USD), counted in --spend-ledger, stopping there; 0 by default, \
               so no paid call without it");
    lp.arg(&["--spend-ledger"])
        .help(&format!("where the spending is counted (shared by all runs); {} by default",
                       places::spend_in(data, "<api>").display()));
    lp.arg(&["--max-calls"]).kind(INT)
        .help("Claude, the ChatGPT plan, an API: steps on one thing asked before asking whether to go on");
    lp.arg(&["--after"]).kind(FLOAT).help("seconds to wait for the screen after each action");
    lp.arg(&["--jpeg"]).store_true()
        .help("send screenshots as JPEG (quality 95, no chroma subsampling) in place of PNG: about 6 ms a frame in the \
               VM in place of about 70 ms, and quicker to send and decode (needs the resident agent)");
    lp.arg(&["--picture-width"]).kind(INT).metavar("N")
        .help("shrink screenshots to N pixels wide in the VM before the model sees them (1280: 1920×1080 to 1280×720, \
               about 895 image tokens in place of 2055); clicks are still mapped to the real screen (needs the \
               resident agent)");
    lp.arg(&["--keep-pictures"]).kind(INT).metavar("N")
        .help("keep at most the latest N screenshots in the conversation, folding older ones into a line of text (20 \
               by default, as Qwen's own scaffold; 1 sees only the current screen)");
    lp.arg(&["--fold"]).kind(INT).metavar("N")
        .help("past --keep-pictures, fold N screenshots at once, so the cached prefix holds between folds (10 by \
               default; 1 when keeping 1 to 3)");
    lp.arg(&["--delta"]).kind(FLOAT).metavar("F")
        .help("when only part of the screen changed, send the model just the changed parts (each with its place on \
               the screen); past fraction F of the screen (such as 0.5), the whole screen");
    lp.arg(&["--delta-whole"]).kind(INT).metavar("W")
        .help("with --delta: the changed parts followed by the whole screen shrunk to W pixels wide, for the model to \
               read points on");
    lp.arg(&["--settle"]).store_true()
        .help("wait for the screen to change and come to rest (needs the resident agent) in place of a fixed --after");
    lp.arg(&["--watch"]).metavar("URL")
        .help("watch: after each step ask this System One service (such as OneJev from a local flide serve) whether \
               the steps go round, get anywhere, or are done; in the trace only, never stepping in");
    lp.arg(&["--look"]).store_true()
        .help("think while acting (with --settle): once an action takes effect, plan from the screen before it \
               settles; if it changes again on settling, that plan is dropped and it looks again");
    lp.arg(&["--timeout"]).kind(FLOAT);
    lp.arg(&["--out"]).help("the record's folder, runs/live/<time> by default");
    lp.arg(&["--dangerously-skip-approvals"]).metavar("KINDS").kind(SKIPPED)
        .help(&format!("do these without asking first: all, or some of {kinds} (comma-separated)"));
}

// ---------------------------------------------------------------------------------------------- what the line is read as

/// What a value read is, as the field it fills: a string (empty when it was not given), a switch, a number.
fn text(ns: &Namespace, dest: &str, or: &str) -> String {
    match ns.get(dest) {
        Some(Value::Str(s)) => s.clone(),
        _ => or.to_string(),
    }
}

fn number(ns: &Namespace, dest: &str, or: i64) -> i64 {
    match ns.get(dest) {
        Some(Value::Int(n)) => *n,
        _ => or,
    }
}

fn real(ns: &Namespace, dest: &str, or: f64) -> f64 {
    match ns.get(dest) {
        Some(Value::Float(x)) => *x,
        _ => or,
    }
}

/// Whether a number was given for this switch (real's, not its default).
fn given(ns: &Namespace, dest: &str) -> bool {
    matches!(ns.get(dest), Some(Value::Float(_)))
}

fn list(ns: &Namespace, dest: &str, or: &[String]) -> Vec<String> {
    match ns.get(dest) {
        Some(v @ Value::List(_)) => v.strings(),
        _ => or.to_vec(),
    }
}

/// kalino live's command line as a session's Options: each switch given over its value when left out.
pub fn options(ns: &Namespace) -> Options {
    let d = Options::default();
    Options {
        text: text(ns, "text", &d.text), voice: list(ns, "voice", &d.voice), then: list(ns, "then", &d.then),
        gap: real(ns, "gap", d.gap), qvoice: text(ns, "qvoice", &d.qvoice), context: text(ns, "context", &d.context),
        hotwords: list(ns, "hotwords", &d.hotwords), open_mic: ns.get("open_mic").is_some_and(Value::flag),
        mic: text(ns, "mic", &d.mic), mic_clips: list(ns, "mic_clips", &d.mic_clips), turns: text(ns, "turns", &d.turns),
        jev: text(ns, "jev", &d.jev), jev_key_file: text(ns, "jev_key_file", &d.jev_key_file),
        wait_final: ns.get("wait_final").is_some_and(Value::flag), early: text(ns, "early", &d.early),
        ahead: number(ns, "ahead", d.ahead), hold: real(ns, "hold", d.hold), hold_by_ear: !given(ns, "hold"),
        pause_is_done: text(ns, "pause_is_done", "on") != "off", desktop: text(ns, "desktop", &d.desktop),
        agent: text(ns, "agent", &d.agent), agent_token_file: text(ns, "agent_token_file", &d.agent_token_file),
        computer: text(ns, "computer", &d.computer),
        computer_token_file: text(ns, "computer_token_file", &d.computer_token_file), here: d.here,
        controls: text(ns, "controls", &d.controls), echo: echo(ns),
        after: real(ns, "after", d.after), settle: ns.get("settle").is_some_and(Value::flag),
        look: ns.get("look").is_some_and(Value::flag), jpeg: ns.get("jpeg").is_some_and(Value::flag),
        picture_width: number(ns, "picture_width", d.picture_width), model: text(ns, "model", &d.model),
        model_url: text(ns, "model_url", &d.model_url), key: text(ns, "key", &d.key),
        key_file: text(ns, "key_file", &d.key_file), api_key_file: text(ns, "api_key_file", &d.api_key_file),
        chatgpt_store: text(ns, "chatgpt_store", &d.chatgpt_store),
        pick_model: ns.get("pick_model").is_some_and(Value::flag), follow: d.follow,
        spend_cap: real(ns, "spend_cap", d.spend_cap), spend_ledger: text(ns, "spend_ledger", &d.spend_ledger),
        max_calls: number(ns, "max_calls", d.max_calls), no_thinking: ns.get("no_thinking").is_some_and(Value::flag),
        think: text(ns, "think", &d.think), effort: text(ns, "effort", &d.effort),
        think_switch: text(ns, "think_switch", &d.think_switch), think_cap: number(ns, "think_cap", d.think_cap),
        api_think_cap: number(ns, "think_cap", d.api_think_cap),
        recheck: ns.get("recheck").is_some_and(Value::flag), final_think: text(ns, "final_think", &d.final_think),
        dialect: text(ns, "dialect", &d.dialect),
        batch: ns.get("batch").is_some_and(Value::flag), terse: ns.get("terse").is_some_and(Value::flag),
        quiet: ns.get("quiet").is_some_and(Value::flag), bare: ns.get("bare").is_some_and(Value::flag),
        server_continues: ns.get("server_continues").is_some_and(Value::flag), regroup: text(ns, "regroup", &d.regroup),
        no_warm: ns.get("no_warm").is_some_and(Value::flag),
        resend_images: ns.get("resend_images").is_some_and(Value::flag),
        keep_pictures: number(ns, "keep_pictures", d.keep_pictures), fold: number(ns, "fold", d.fold),
        delta: real(ns, "delta", d.delta), delta_whole: number(ns, "delta_whole", d.delta_whole),
        stream_acts: ns.get("stream_acts").is_some_and(Value::flag), blind: ns.get("blind").is_some_and(Value::flag),
        act_most: number(ns, "act_most", d.act_most).max(1),
        dangerously_skip_approvals: list(ns, "dangerously_skip_approvals", &d.dangerously_skip_approvals),
        check_done: number(ns, "check_done", d.check_done), watch: text(ns, "watch", &d.watch),
        conversation: d.conversation, window: d.window, timeout: real(ns, "timeout", d.timeout),
        out: text(ns, "out", &d.out), fast: d.fast,
    }
}

/// A switch of kalino start that is on by `default` and turned off with its no- one (START_OFF), or on with itself.
fn on(ns: &Namespace, dest: &str, default: bool) -> bool {
    let set = |d: &str| ns.get(d).is_some_and(Value::flag);
    (default || set(dest)) && !set(&format!("no_{dest}"))
}

/// kalino start's command line as start takes it: what is its own, and the rest over the session it makes.
pub fn asked(ns: &Namespace) -> Asked {
    let (d, s) = (Asked::default(), start_session());
    let session = Options {
        text: list(ns, "text", &[]).join(" "), think: text(ns, "think", &s.think), early: text(ns, "early", &s.early),
        ahead: number(ns, "ahead", s.ahead), hold: real(ns, "hold", s.hold), hold_by_ear: !given(ns, "hold"),
        effort: text(ns, "effort", &s.effort), fast: ns.get("fast").is_some_and(Value::flag) || s.fast,
        dangerously_skip_approvals: list(ns, "dangerously_skip_approvals", &s.dangerously_skip_approvals),
        check_done: number(ns, "check_done", s.check_done), think_cap: number(ns, "think_cap", s.think_cap),
        api_think_cap: number(ns, "think_cap", s.api_think_cap),
        timeout: real(ns, "timeout", s.timeout), stream_acts: on(ns, "stream_acts", s.stream_acts),
        blind: on(ns, "blind", s.blind), act_most: number(ns, "act_most", s.act_most).max(1), echo: echo(ns),
        ..s
    };
    Asked { api: text(ns, "api", &d.api), model: text(ns, "model", &d.model), model_url: text(ns, "model_url", &d.model_url),
            key_file: text(ns, "key_file", &d.key_file), no_mic: ns.get("no_mic").is_some_and(Value::flag),
            threads: number(ns, "threads", d.threads), port: number(ns, "port", d.port), out: text(ns, "out", &d.out),
            agent: text(ns, "agent", &d.agent), agent_token_file: text(ns, "agent_token_file", &d.agent_token_file),
            settled: false, session }
}

/// What reading the line ended in: values to run with, or what to print and the exit code.
pub enum Read {
    Run(String, Namespace),
    Ended(Exit),
}

/// The line as kalino takes it: the language and the version first (from anywhere on it), then a command, its
/// options, or the first thing to do (anything that is no command is start's). Says what --lang changes.
pub fn read(argv: &[String]) -> Read {
    read_for(argv, &places::kalino())
}

/// read, its help naming `data` as where the records go.
pub fn read_for(argv: &[String], data: &Path) -> Read {
    let (given, mut argv) = match everywhere().parse_known(argv, Namespace::default()) {
        Ok(done) => done,
        Err(e) => return Read::Ended(e),
    };
    if let Some(Value::Str(named)) = given.get("lang") {
        let code = lang::code_of(named);
        let known = lang::languages();
        if !known.contains(&code.as_str()) {
            say(&tr("Unsupported language {given}: choose one of {names}", &[("given", named), ("names", &known.join(", "))]));
            return Read::Ended(Exit { code: 2, out: String::new(), err: String::new() });
        }
        let over = match lang::remember(&code) {
            Ok(over) => {
                say(&tr("Language set to English (for Chinese: kalino --lang zh)", &[]));
                over
            }
            Err(e) => {
                say(&crate::config::unreadable(&lang::settings(), &e));
                String::new()
            }
        };
        if !over.is_empty() {
            say(&tr("KALINO_LANG={over} is set in this environment and takes precedence; unset it",
                    &[("over", &over)]));
        }
    }
    if argv.first().is_some_and(|a| a == "help") {
        argv = vec!["--help".into()];
    }
    if argv.first().is_none_or(|a| !COMMANDS.contains(&a.as_str()) && a != "-h" && a != "--help") {
        argv.insert(0, "start".into());     // plain kalino, its options, or the first thing to do
    }
    match build_parser_for(data).parse(&argv) {
        Ok(mut ns) => {
            ns.take("lang");
            let cmd = ns.take("cmd").map(|v| v.str().to_string()).unwrap_or_default();
            Read::Run(cmd, ns)
        }
        Err(e) => Read::Ended(e),
    }
}

/// Prints what reading the line ended in, and gives its exit code.
pub fn ended(e: Exit) -> i32 {
    if !e.out.is_empty() {
        crate::screen::write(&e.out);
    }
    if !e.err.is_empty() {
        eprint!("{}", e.err);
    }
    e.code
}

/// Pick the model and give what it needs, as the first kalino does: the ChatGPT plan (signed in in the browser), an API
/// with your key (one you defined too), or your own server; `which` skips the first question. Kept as the one in use:
/// kalino starts with it, the menu shows it, and one that is running goes over to it.
pub fn login(ns: &Namespace) -> Result<i32, SettingsError> {
    let store = providers_file();
    for said in defined(&store)?.1 {
        say(&left_out_line(&store, &said));
    }
    let (which, terminal) = (text(ns, "which", ""), crate::screen::input_tty());
    let (model, cap) = (text(ns, "model", ""), text(ns, "cap", ""));
    let known = choose::known(&store)?;
    if !which.is_empty() && !known.contains(&which) {
        say(&no_provider_line(&which, &known));
        return Ok(2);
    }
    let refused = if which.is_empty() { String::new() } else {
        wrong("cap", &cap)
    };
    if !refused.is_empty() {
        say(&refused);
        return Ok(2);
    }
    let chosen = if which.is_empty() {
        if !terminal {
            say(&tr("kalino login needs a terminal; or name the provider, such as kalino login deepseek (its key on \
                     standard input)", &[]));
            return Ok(2);
        }
        choose::setup()?
    } else if which == "chatgpt" {
        let port = number(ns, "port", chatgpt::PORT as i64) as u16;
        choose::plan(&which, &model, port, !ns.get("no_browser").is_some_and(Value::flag), terminal)?
    } else if which == "server" {
        if !terminal {
            say(&tr("kalino login server needs a terminal; or name the server: kalino --server http://…/v1", &[]));
            None
        } else {
            choose::server()?
        }
    } else {
        choose::api(&which, &model, terminal, true)?
    };
    let Some((kind, mut cfg)) = chosen else { return Ok(2) };
    let paid = capped(&kind, &store)?;
    if !cap.is_empty() && !paid {
        let title = tr(&provider(&kind, &store)?.map(|b| b.title).unwrap_or_default(), &[]);
        say(&tr("{provider} has no prices set, so no cap applies: it bills you directly", &[("provider", &title)]));
    }
    if !cap.is_empty() && paid {
        cfg.insert("cap".into(), serde_json::json!(cap));
    }
    let need = gaps(&kind, &cfg, &chatgpt::store(), &store)?;
    if !need.is_empty() {
        say(&choose::needs(&kind, &cfg, &need)?);
        return Ok(2);
    }
    keep_in_use(&kind, &cfg, &store, &|line| crate::screen::print(line))?;     // printed as it is, as Python's keep
    let cap = if paid {
        let given = value(&cfg, "cap");
        tr("; spending cap {cap} USD (change it with kalino login {kind} --cap)",
           &[("cap", if given.is_empty() { "0" } else { &given }), ("kind", &kind)])
    } else {
        String::new()
    };
    say(&tr("Ready: {name}{cap}. kalino will start with it", &[("name", &name(&kind, &cfg, &store)?), ("cap", &cap)]));
    Ok(0)
}

/// Log out of one provider alone, `which` (kalino logout chatgpt, kalino logout deepseek): the ChatGPT sign-in, or an
/// API's key, the rest kept.
fn logout_of(which: &str, store: &Path) -> Result<i32, SettingsError> {
    let providers = providers_file();
    if which == "chatgpt" {
        let left = crate::providers::sign_out(&providers, store)?;
        say(&if left.is_empty() { tr("Signed out of ChatGPT; the keys kept here stay", &[]) } else { left });
        return Ok(0);
    }
    let Some(b) = provider(which, &providers)? else {
        let names: Vec<String> = catalog(&providers)?.into_iter().map(|(k, _)| k).collect();
        say(&no_provider_line(which, &names));
        return Ok(2);
    };
    let title = tr(&b.title, &[]);
    say(&if crate::providers::forget_keys(which, &providers)? {
        tr("The key kept for {provider} is gone; the rest stays", &[("provider", &title)])
    } else {
        tr("No key is kept for {provider}", &[("provider", &title)])
    });
    Ok(0)
}

/// Log out (providers' log_out): the next kalino asks which model to use. Everything goes, so what goes is said first
/// and asked (`yes` given, not); off a terminal it is not done unless given. What is not gone, and what stays on this
/// machine, is said. With a provider named, its sign-in or key alone (logout_of).
pub fn logout(store: &Path, which: &str, yes: bool) -> Result<i32, SettingsError> {
    if !which.is_empty() {
        return logout_of(which, store);
    }
    let providers = providers_file();
    let mut going: Vec<String> = Vec::new();
    if signed_in(store) {
        going.push(tr("ChatGPT plan", &[]));
    }
    for kind in crate::providers::with_keys(&providers)? {
        if let Some(b) = provider(&kind, &providers)? {
            going.push(tr(&b.title, &[]));
        }
    }
    if !yes && !going.is_empty() {
        say(&tr("This signs out of everything: {what}. To sign out of one alone: kalino logout chatgpt, or kalino \
                 logout deepseek", &[("what", &kalino_base::lang::listed(&going))]));
        if !screen::input_tty() {
            say(&tr("Nothing changed; to go on without being asked: kalino logout --yes", &[]));
            return Ok(2);
        }
        let answer = ask(&tr("Sign out of all of it? (y/N) ", &[]), "").to_lowercase();
        if !matches!(answer.as_str(), "y" | "yes") {
            say(&tr("Nothing given; nothing changed", &[]));
            return Ok(1);
        }
    }
    let out = log_out(&providers, store)?;
    if out.left.is_empty() {
        say(&tr("Logged out: the ChatGPT sign-in and the keys saved on this machine were removed; kalino will ask for \
                 a model next time", &[]));
    } else {
        say(&out.left);                 // a file that could not be removed, in the system's words
    }
    for variable in &out.env {
        say(&tr("{env} still provides a key from this environment; unset it to stop using it", &[("env", variable)]));
    }
    let folder = runs();
    if std::fs::read_dir(&folder).is_ok_and(|mut d| d.next().is_some()) {
        say(&tr("Speech, typed text and screenshots are kept in {folder} for {days} days per session. Delete that \
                 folder to remove them now.",
                &[("folder", &folder.display().to_string()), ("days", &KEEP_DAYS.to_string())]));
    }
    Ok(if out.left.is_empty() { 0 } else { 1 })
}

/// kalino stop: the Kalino running quit (start's stop_running), and said.
fn stop() -> i32 {
    match start::stop_running() {
        Ok(true) => {
            say(&tr("Kalino stopped", &[]));
            0
        }
        Ok(false) => {
            say(&tr("Kalino is not running", &[]));
            0
        }
        Err(why) => {
            say(&why);
            1
        }
    }
}

/// kalino config: every setting with its value and default, the one named, or that one set to the value given (or
/// back to its default, --reset) as the window sets it. The shortcut is pressed in the menu bar or the tray, so here it
/// is only shown, or put back. A Kalino running takes a change as it comes (menu's follow).
fn config(ns: &Namespace) -> i32 {
    use crate::config::{kept, lines, set};
    let (name, given, reset) = (text(ns, "name", ""), text(ns, "value", ""), ns.get("reset").is_some_and(Value::flag));
    if reset || !given.is_empty() {
        if name.is_empty() {
            say(&tr("Usage: kalino config NAME VALUE", &[]));
            return 2;
        }
        if name == "listen_key" && !reset && crate::config::item_on(&name, std::env::consts::OS).is_ok() {
            say(&tr("The shortcut is changed in the menu bar or the tray; kalino config --reset listen_key puts the \
                     default back", &[]));
            return 2;
        }
        let value = (!reset).then(|| serde_json::json!(given));
        if let Err(why) = set(&name, value.as_ref(), std::env::consts::OS) {
            say(&why);
            return 1;
        }
    }
    match lines(&kept(), (!name.is_empty()).then_some(name.as_str())) {
        Ok(shown) => {
            for line in shown {
                println!("{line}");
            }
            0
        }
        Err(why) => {
            say(&why);
            1
        }
    }
}

/// kalino update: the newest version put in place the way this one was installed, when it is later than this one.
fn update() -> i32 {
    use crate::update::{program, update_now, Updated};
    say(&crate::update::asking_line());
    match update_now(&program(), &mut |line| say(line)) {
        Ok(Updated::Newest) => {
            say(&crate::update::newest_line());
            0
        }
        Ok(Updated::Placed(version, _)) => {
            say(&tr("Kalino {version} is installed: run kalino to start it", &[("version", &version)]));
            if running() {
                say(&tr("The running Kalino keeps its version until you quit it and run kalino again", &[]));
            }
            0
        }
        Ok(Updated::Yours(_, command)) => {
            say(&tr("To update it, run: {command}", &[("command", command)]));
            1
        }
        Err(why) => {
            say(&crate::update::not_updated_line(&why));
            1
        }
    }
}

/// A command run with what its line was read as; its exit code. A settings file that cannot be read is said, and
/// nothing is written over it.
pub fn run(cmd: &str, ns: Namespace) -> i32 {
    let engine = crate::live::Runtime;
    let done = match cmd {
        "start" => start::start(&asked(&ns), &engine),
        "live" => Ok(engine.live(options(&ns))),
        "logout" => logout(Path::new(&text(&ns, "store", "")), &text(&ns, "which", ""),
                           ns.get("yes").is_some_and(Value::flag)),
        "config" => Ok(config(&ns)),
        "stop" => Ok(stop()),
        "update" => Ok(update()),
        "login" => login(&ns).and_then(|code| {
            if code != 0 {
                Ok(code)
            } else if running() {
                say(&tr("The running Kalino also switches to it from your next request", &[]));
                Ok(0)
            } else if crate::screen::input_tty() {          // in a terminal it goes on to start
                start::start(&Asked { settled: true, ..Asked::default() }, &engine)
            } else {
                Ok(0)
            }
        }),
        _ => Ok(crate::hearing::hear(&text(&ns, "host", ""), &text(&ns, "port", ""), &text(&ns, "threads", ""))),   // hear
    };
    done.unwrap_or_else(|e| {
        say(&e.0);
        2
    })
}
