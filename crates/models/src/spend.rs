//! What a priced API costs, and a ledger that stops paid calls at the sum approved for them.
//!
//! A call is priced from the usage its reply reports, at the model's prices below. The ledger keeps the sum spent in a
//! file that every process naming it shares (a run of many tasks is many processes, Python's and this core's alike:
//! the file is the same to the byte), and refuses a call once the sum reaches the cap. The cap is 0 unless one is
//! given: a paid call needs a sum approved for it. A model with no prices here is counted at the prices of the nearest
//! model here (stand_in), so the cap holds for it too and stops near where it would; every call is refused while the
//! file cannot be read or written.
//!
//! What a call may cost is set aside in the file before it is made, and corrected once it is over (counted). So calls
//! under way at once, in one process or several, cannot pass the cap together, and one whose end is never heard (the
//! process killed, the reply cut off) has been counted.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kalino_base::lang::tr;
use kalino_base::{json, locks, places};
use serde_json::{Map, Number, Value};

/// US dollars per million tokens.
#[derive(Clone, Debug, PartialEq)]
pub struct Prices {
    pub input: f64,
    pub output: f64,
    pub cache_write: f64,                   // writes to the 5-minute prompt cache
    pub cache_read: f64,
    pub over: i64,                          // a request whose prompt is over this many tokens pays `long` (0: never)
    pub long: Option<Box<Prices>>,
}

const fn flat(input: f64, output: f64, cache_write: f64, cache_read: f64) -> (f64, f64, f64, f64) {
    (input, output, cache_write, cache_read)
}

impl Prices {
    pub fn new(input: f64, output: f64, cache_write: f64, cache_read: f64) -> Prices {
        Prices { input, output, cache_write, cache_read, over: 0, long: None }
    }
}

/// The built-in prices, in the table's order: (model, its prices, past how many prompt tokens the long ones count,
/// the long ones).
type Row = (&'static str, (f64, f64, f64, f64), i64, Option<(f64, f64, f64, f64)>);

// Read 2026-12-27, each maker's own page. platform.claude.com/docs/en/about-claude/pricing: the 5-minute cache write
// and the cache hit; a Claude Haiku 5.5 request's prompt counts all its input tokens, cache reads and writes included,
// and one over 100,000 pays the higher prices throughout; the others one price across the whole 1M context.
// api-docs.deepseek.com/quick_start/pricing: the peak-hour prices (off-peak is half), counted high; the retired
// deepseek-v4-flash names are billed as deepseek-flash. developers.openai.com/api/docs/pricing, standard tier: cached
// input is the cache read, writing costs nothing extra, a request over 272,000 input tokens pays the long prices; a
// model with no cached price counts its cache reads at the input price. aistudio.google.com/docs/pricing, paid tier:
// the context-caching price is the cache read; Gemini 3.8 and 3.6 Flash at the list prices that take over from the
// half-price introductory ones on 2027-01-01, and Gemini 4's cache writes at the 1.25 times the input they cost from
// 2027-01-12, both counted high rather than low.
const ROWS: &[Row] = &[
    ("claude-fable-5-2", flat(8.00, 40.00, 10.00, 0.20), 0, None),
    ("claude-fable-5-1", flat(10.00, 50.00, 12.50, 0.25), 0, None),
    ("claude-fable-5", flat(10.00, 50.00, 12.50, 1.00), 0, None),
    ("claude-opus-5-6", flat(4.00, 20.00, 5.00, 0.20), 0, None),
    ("claude-opus-5-5", flat(4.00, 20.00, 5.00, 0.20), 0, None),
    ("claude-opus-5", flat(5.00, 25.00, 6.25, 0.50), 0, None),
    ("claude-sonnet-5-6", flat(2.00, 10.00, 2.50, 0.10), 0, None),
    ("claude-sonnet-5-5", flat(2.00, 10.00, 2.50, 0.10), 0, None),
    ("claude-sonnet-5", flat(2.00, 10.00, 2.50, 0.20), 0, None),
    ("claude-haiku-5-5", flat(0.10, 0.50, 0.125, 0.01), 100_000, Some(flat(0.50, 2.50, 0.625, 0.05))),
    ("deepseek-flash", flat(0.30, 1.20, 0.0, 0.006), 0, None),
    ("deepseek-v4-flash", flat(0.30, 1.20, 0.0, 0.006), 0, None),
    ("deepseek-v4-flash-vision-exp", flat(0.30, 1.20, 0.0, 0.006), 0, None),
    ("deepseek-v4-pro", flat(1.32, 3.96, 0.0, 0.044), 0, None),
    ("gemini-4-carbon", flat(4.00, 20.00, 5.00, 0.20), 0, None),
    ("gemini-4-neon", flat(3.00, 15.00, 3.75, 0.15), 0, None),
    ("gemini-4-hydrogen", flat(1.50, 7.50, 1.875, 0.075), 0, None),
    ("gemini-helium", flat(1.50, 7.50, 0.0, 0.075), 0, None),
    ("gemini-3.8-flash", flat(1.50, 7.50, 0.0, 0.15), 0, None),
    ("gemini-3.6-flash", flat(1.50, 7.50, 0.0, 0.15), 0, None),
    ("gemini-3.5-flash-lite", flat(0.30, 2.50, 0.0, 0.03), 0, None),
    ("gemini-3.1-pro-preview", flat(2.00, 12.00, 0.0, 0.20), 200_000, Some(flat(4.00, 18.00, 0.0, 0.40))),
    ("gemini-3.1-flash-lite", flat(0.25, 1.50, 0.0, 0.025), 0, None),
    ("gemini-3-flash-preview", flat(0.50, 3.00, 0.0, 0.05), 0, None),
    ("gemini-2.5-flash-lite", flat(0.10, 0.40, 0.0, 0.01), 0, None),
    ("gpt-6.3-astra", flat(8.00, 40.00, 0.0, 0.40), 272_000, Some(flat(16.00, 60.00, 0.0, 0.80))),
    ("gpt-6.2-astra", flat(8.00, 40.00, 0.0, 0.40), 272_000, Some(flat(16.00, 60.00, 0.0, 0.80))),
    ("gpt-6-astra", flat(10.00, 50.00, 0.0, 1.00), 272_000, Some(flat(20.00, 75.00, 0.0, 2.00))),
    ("gpt-6.2-sol", flat(2.00, 10.00, 0.0, 0.10), 272_000, Some(flat(4.00, 15.00, 0.0, 0.20))),
    ("gpt-6.1-sol", flat(2.00, 10.00, 0.0, 0.10), 272_000, Some(flat(4.00, 15.00, 0.0, 0.20))),
    ("gpt-6-sol", flat(2.00, 10.00, 0.0, 0.20), 272_000, Some(flat(4.00, 15.00, 0.0, 0.40))),
    ("gpt-6.1-terra", flat(1.00, 5.00, 0.0, 0.05), 272_000, Some(flat(2.00, 7.50, 0.0, 0.10))),
    ("gpt-6-luna", flat(0.10, 0.50, 0.0, 0.01), 272_000, Some(flat(0.20, 0.75, 0.0, 0.02))),
    ("gpt-5.6-sol", flat(5.00, 30.00, 0.0, 0.50), 272_000, Some(flat(10.00, 45.00, 0.0, 1.00))),
    ("gpt-5.6-terra", flat(2.00, 12.00, 0.0, 0.20), 272_000, Some(flat(4.00, 18.00, 0.0, 0.40))),
    ("gpt-5.6-luna", flat(0.20, 1.20, 0.0, 0.02), 272_000, Some(flat(0.40, 1.80, 0.0, 0.04))),
    ("gpt-5.5", flat(5.00, 30.00, 0.0, 0.50), 272_000, Some(flat(10.00, 45.00, 0.0, 1.00))),
    ("gpt-5.5-pro", flat(30.00, 180.00, 0.0, 30.00), 272_000, Some(flat(60.00, 270.00, 0.0, 60.00))),
    ("gpt-5.4", flat(2.50, 15.00, 0.0, 0.25), 272_000, Some(flat(5.00, 22.50, 0.0, 0.50))),
    ("gpt-5.4-pro", flat(30.00, 180.00, 0.0, 30.00), 272_000, Some(flat(60.00, 270.00, 0.0, 60.00))),
    ("gpt-5.4-mini", flat(0.75, 4.50, 0.0, 0.075), 0, None),
    ("gpt-5.4-nano", flat(0.20, 1.25, 0.0, 0.02), 0, None),
    ("gpt-5.2", flat(1.75, 14.00, 0.0, 0.175), 0, None),
    ("gpt-5.2-pro", flat(21.00, 168.00, 0.0, 21.00), 0, None),
    ("gpt-5.1", flat(1.25, 10.00, 0.0, 0.125), 0, None),
    ("gpt-4.1", flat(2.00, 8.00, 0.0, 0.50), 0, None),
    ("gpt-4.1-mini", flat(0.40, 1.60, 0.0, 0.10), 0, None),
    ("gpt-4o", flat(2.50, 10.00, 0.0, 1.25), 0, None),
    ("gpt-4o-mini", flat(0.15, 0.60, 0.0, 0.075), 0, None),
];

/// The built-in prices, in the table's order.
pub fn built_in() -> Vec<(String, Prices)> {
    let of = |(i, o, w, r): (f64, f64, f64, f64)| Prices::new(i, o, w, r);
    ROWS.iter().map(|(m, p, over, long)| {
        (m.to_string(), Prices { over: *over, long: long.map(|l| Box::new(of(l))), ..of(*p) })
    }).collect()
}

/// The prices the user wrote in places' prices file ({model: {"input": 1.25, "output": 10.0, "cache_read": 0.125,
/// "cache_write": 1.25}}, US dollars per million tokens), and a line for each thing wrong in it. The file is read each
/// time (it is tiny), so a price added while Kalino runs counts from the next request. `input` and `output` are
/// needed; a cache price left out counts at the input price (high rather than low). An entry that is wrong is left
/// out, so that model stays unpriced.
/// Why a file of prices is not read.
fn unreadable(file: &str, error: &str) -> String {
    tr("Cannot read {file}: {error}", &[("file", file), ("error", error)])
}

/// Why a file of prices that holds something else is not taken.
pub fn not_prices_line(file: &str) -> String {
    tr("{file} should hold an object of model names with their prices", &[("file", file)])
}

pub fn user_prices() -> (Vec<(String, Prices)>, Vec<String>) {
    let path = places::prices_file();
    let file = path.display().to_string();
    let text = match fs::read(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (vec![], vec![]),
        Err(e) => return (vec![], vec![unreadable(&file, &e.to_string())]),
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(t) => t,
            Err(e) => return (vec![], vec![unreadable(&file, &e.to_string())]),
        },
    };
    let data: Value = match serde_json::from_str(&python_numbers(&text)) {
        Ok(d) => d,
        Err(e) => return (vec![], vec![tr("{file} is not JSON: {error}", &[("file", &file), ("error", &e.to_string())])]),
    };
    let Value::Object(data) = data else {
        return (vec![], vec![not_prices_line(&file)]);
    };
    let (mut found, mut problems) = (Vec::new(), Vec::new());
    for (model, entry) in &data {
        match prices_from(entry) {
            Ok(p) => found.push((model.clone(), p)),
            Err(why) => problems.push(tr("{file}: the prices of {model}: {why}", &[("file", &file), ("model", model), ("why", &why)])),
        }
    }
    (found, problems)
}

/// What starts a string that stands for one of the numbers below.
const NUMBER: char = '\u{0}';

/// JSON text with the numbers Python's json reads and serde_json does not (NaN, Infinity, -Infinity, and numbers past
/// the largest float, which Python reads as an infinity or as an integer of any length) written as strings that say
/// so, for serde_json to read: a price written so is that entry's mistake, not the file's. And -0, an integer in
/// Python, so 0 where serde_json reads the float -0.0.
fn python_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut inside, mut escaped) = (false, false);
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        if inside {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                inside = false;
            }
            i += c.len_utf8();
            continue;
        }
        if let Some(word) = ["-Infinity", "Infinity", "NaN"].into_iter().find(|w| text[i..].starts_with(w)) {
            out.push_str(&format!("\"\\u0000{word}\""));
            i += word.len();
            continue;
        }
        if c == '-' || c.is_ascii_digit() {
            let n = text[i..].find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c))).unwrap_or(text.len() - i);
            let number = &text[i..i + n];
            if json_number(number) && number.parse::<f64>().is_ok_and(f64::is_infinite) {
                out.push_str(&format!("\"\\u0000{number}\""));
            } else {
                out.push_str(if number == "-0" { "0" } else { number });
            }
            i += n;
            continue;
        }
        inside = c == '"';
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Whether `t` is a number as JSON writes one: -?(0|[1-9][0-9]*)(.[0-9]+)?([eE][+-]?[0-9]+)?
fn json_number(t: &str) -> bool {
    let b = t.strip_prefix('-').unwrap_or(t).as_bytes();
    let digits = |from: usize| b.get(from..).map_or(0, |r| r.iter().take_while(|c| c.is_ascii_digit()).count());
    let mut i = digits(0);
    if i == 0 || (b[0] == b'0' && i > 1) {
        return false;
    }
    if b.get(i) == Some(&b'.') {
        match digits(i + 1) {
            0 => return false,
            n => i += 1 + n,
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1 + usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        match digits(i) {
            0 => return false,
            n => i += n,
        }
    }
    i == b.len()
}

/// Prices as the user writes them, in the price file or for an API of their own in the settings file: {"input":
/// 1.25, "output": 10.0, "cache_read": 0.125, "cache_write": 1.5}, US dollars per million tokens. `input` and
/// `output` are needed; a cache price left out counts at the input price (high rather than low). What is wrong, in
/// words, for anything else.
pub fn prices_from(entry: &Value) -> Result<Prices, String> {
    let Value::Object(entry) = entry else { return Err(tr("it should be an object with input and output", &[])) };
    let mut got = [None; 4];
    for (i, key) in ["input", "output", "cache_read", "cache_write"].into_iter().enumerate() {
        if i >= 2 && !entry.contains_key(key) {
            continue;
        }
        let value = match entry.get(key) {
            Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
            Some(Value::String(s)) if s.starts_with(NUMBER) => f64::NAN,       // NaN or an infinity: no price either
            _ => return Err(tr("{key} is missing or not a number", &[("key", key)])),
        };
        if !value.is_finite() || value < 0.0 {
            return Err(tr("{key} should be a number of 0 or more", &[("key", key)]));
        }
        got[i] = Some(value);
    }
    let input = got[0].unwrap_or(0.0);
    Ok(Prices::new(input, got[1].unwrap_or(0.0), got[3].unwrap_or(input), got[2].unwrap_or(input)))
}

/// Every model with prices: the built-in ones, added to and overridden by the user's file.
pub fn price_table() -> Vec<(String, Prices)> {
    let mut table = built_in();
    for (model, p) in user_prices().0 {
        match table.iter_mut().find(|(m, _)| *m == model) {
            Some(row) => row.1 = p,
            None => table.push((model, p)),
        }
    }
    table
}

fn prices_of(model: &str) -> Option<Prices> {
    price_table().into_iter().find(|(m, _)| m == model).map(|(_, p)| p)
}

pub fn priced(model: &str) -> bool {
    prices_of(model).is_some()
}

/// Who makes a model, as its name says: the part before its first dash (claude, deepseek, gemini, gpt).
pub fn maker(model: &str) -> &str {
    model.split('-').next().unwrap_or("")
}

/// The words of a model's name after its maker's that say which of its models it is (opus, astra, flash, mini, v4),
/// with a letter in them: a version alone (6.3, 5) says nothing of what the model costs.
fn name_words(model: &str) -> Vec<&str> {
    model.split('-').skip(1).filter(|w| w.chars().any(char::is_alphabetic)).collect()
}

/// The model `model`, which has no prices here, is counted as (stand_in): of its maker's models in price_table (all
/// models where none is its maker's), the one whose name shares the most words with its own (gpt-6.4-astra the
/// astras, claude-opus-6 the Opus, deepseek-v5-flash the flash ones), the dearest of those that share as many, the
/// first in the table of those as dear; None where none shares a word.
pub fn nearest(model: &str) -> Option<String> {
    let table = price_table();
    let theirs = table.iter().any(|(m, _)| maker(m) == maker(model));
    let own = name_words(model);
    let shared = |m: &str| { let w = name_words(m); own.iter().filter(|o| w.contains(o)).count() };
    let mut best: Option<(usize, f64, f64, &String)> = None;
    for (m, p) in table.iter().filter(|(m, _)| !theirs || maker(m) == maker(model)) {
        let n = shared(m);
        if n > 0 && best.is_none_or(|b| (n, p.output, p.input) > (b.0, b.1, b.2)) {
            best = Some((n, p.output, p.input, m));
        }
    }
    best.map(|b| b.3.clone())
}

/// What `model`, which has no prices here, is counted at: its nearest model's prices (nearest), long ones and all, so
/// its spending is counted near what it most likely costs; with no model near it, the highest of each standard price
/// among its maker's models (among all the models when none is its maker's), so that the cap holds. Until 12-28 it was
/// the highest of every price, long-context ones too: an unpriced GPT counted at gpt-5.5-pro's long prices, $60 and
/// $270 a million tokens, and a capped run stopped ten times before its cap.
pub fn stand_in(model: &str) -> Prices {
    let table = price_table();
    if let Some(near) = nearest(model) {
        return table.into_iter().find(|(m, _)| *m == near).map(|(_, p)| p).expect("a model of the table");
    }
    let theirs = table.iter().any(|(m, _)| maker(m) == maker(model));
    let mut top = Prices::new(0.0, 0.0, 0.0, 0.0);
    for (_, p) in table.iter().filter(|(m, _)| !theirs || maker(m) == maker(model)) {
        top.input = top.input.max(p.input);
        top.output = top.output.max(p.output);
        top.cache_write = top.cache_write.max(p.cache_write);
        top.cache_read = top.cache_read.max(p.cache_read);
    }
    top
}

/// What the user hears of a paid model Kalino has no prices for: whose prices its spending is counted at (stand_in).
pub fn unpriced_line(model: &str) -> String {
    match nearest(model) {
        Some(like) => tr("Kalino has no prices for {model}, so its spending is counted at the prices of {like}",
                         &[("model", model), ("like", &like)]),
        None => tr("Kalino has no prices for {model}; spending is counted at the highest known prices, so actual costs \
                    are likely lower", &[("model", model)]),
    }
}

/// US dollars for one request, from the usage its reply reports, at `prices` (the model's in price_table when not
/// given, its stand-in's when it has none there).
pub fn cost(model: &str, input_tokens: i64, output_tokens: i64, cache_write: i64, cache_read: i64,
            prices: Option<&Prices>) -> f64 {
    let mut p = prices.cloned().or_else(|| prices_of(model)).unwrap_or_else(|| stand_in(model));
    if p.over != 0 && input_tokens + cache_write + cache_read > p.over {
        if let Some(long) = p.long.take() {
            p = *long;
        }
    }
    (input_tokens as f64 * p.input + output_tokens as f64 * p.output + cache_write as f64 * p.cache_write
        + cache_read as f64 * p.cache_read) / 1e6
}

/// Keeps a model's input and output prices (US dollars per million tokens) in the price file, its other entries as
/// they are, so the model is counted at them from its next request on; why not, in words. A file that is not JSON is
/// not written over.
pub fn keep_prices(model: &str, input: f64, output: f64) -> Result<(), String> {
    let path = places::prices_file();
    let mut have = match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(e.to_string()),
    };
    let Some(entries) = have.as_object_mut() else {
        return Err(not_prices_line(&path.display().to_string()));
    };
    let number = |v: f64| Number::from_f64(v).map_or(Value::Null, Value::Number);
    entries.insert(model.to_string(), Value::Object(Map::from_iter([("input".to_string(), number(input)),
                                                                    ("output".to_string(), number(output))])));
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let text = json::dumps(&have, json::Style { indent: Some(2), ascii: true }) + "\n";
    fs::write(&path, text).map_err(|e| e.to_string())
}

/// A spending cap as the user wrote it ("5", "$2.50"): US dollars, a finite sum of 0 or more; what is wrong, for
/// anything else (a cap of nan or inf would never stop a call).
pub fn cap_of(given: &str) -> Result<f64, String> {
    let text = given.trim();
    let text = text.strip_prefix('$').unwrap_or(text).trim();
    match text.parse::<f64>() {
        Ok(cap) if cap.is_finite() && cap >= 0.0 => Ok(cap),
        _ => Err(format!("not a sum in US dollars: {}", kalino_base::py::repr_str(given))),
    }
}

/// Why a paid call is not made: the sum approved is spent (Cap), or the ledger's file cannot be read or written
/// (Uncounted).
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    Cap(String),
    Uncounted { path: PathBuf, why: String },
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Cap(said) => f.write_str(said),
            Refused::Uncounted { path, why } => write!(f, "the spending cannot be counted in {}: {why}", path.display()),
        }
    }
}

impl std::error::Error for Refused {}

pub const HEADROOM: f64 = 1.5;   // a call may cost this many times the dearest of its model so far (Ledger::check)

/// What is set aside in the ledger's file for one call, under this id, until the call is over.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub id: String,
    pub model: String,
    pub dollars: f64,
}

/// A number in the file, kept an int or a float as it is, and added to as Python adds.
#[derive(Clone, Copy, Debug)]
enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    fn of(v: Option<&Value>) -> Result<Num, String> {
        match v {
            Some(Value::Number(n)) => Ok(n.as_i64().map(Num::Int).unwrap_or_else(|| Num::Float(n.as_f64().unwrap_or(f64::NAN)))),
            Some(Value::Bool(b)) => Ok(Num::Int(*b as i64)),
            other => Err(format!("{} is no number", other.map_or("nothing".into(), |v| json::dumps(v, json::WIRE)))),
        }
    }

    fn f(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(x) => x,
        }
    }

    fn plus(self, other: Num) -> Num {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a.checked_add(b).map_or(Num::Float(a as f64 + b as f64), Num::Int),
            (a, b) => Num::Float(a.f() + b.f()),
        }
    }

    fn value(self) -> Value {
        match self {
            Num::Int(i) => Value::from(i),
            Num::Float(x) => Number::from_f64(x).map_or(Value::Null, Value::Number),
        }
    }
}

/// sum() of these, from 0, as Python 3.12 adds them: ints exactly while they last, then floats with Neumaier's
/// compensation.
fn sum(xs: &[Num]) -> Num {
    let mut i = 0i64;
    let mut k = 0;
    while k < xs.len() {
        match xs[k] {
            Num::Int(n) => i += n,
            Num::Float(_) => break,
        }
        k += 1;
    }
    if k == xs.len() {
        return Num::Int(i);
    }
    let (mut f, mut c) = (i as f64 + xs[k].f(), 0.0f64);
    for x in &xs[k + 1..] {
        match *x {
            Num::Float(x) => {
                let t = f + x;
                c += if f.abs() >= x.abs() { (f - t) + x } else { (x - t) + f };
                f = t;
            }
            Num::Int(n) => f += n as f64,
        }
    }
    if c != 0.0 && c.is_finite() {
        f += c;
    }
    Num::Float(f)
}

/// The ledger's file, as JSON: its object, a field of it that must be an object.
fn field<'a>(d: &'a mut Map<String, Value>, key: &str) -> Result<&'a mut Map<String, Value>, String> {
    d.get_mut(key).and_then(Value::as_object_mut).ok_or_else(|| format!("its {key} is not an object"))
}

/// The sum spent, each call under way at what was set aside for it.
fn total(d: &mut Map<String, Value>) -> Result<Num, String> {
    let spent = Num::of(d.get("spent"))?;
    let held: Result<Vec<Num>, String> = field(d, "held")?.values().map(|v| match v.as_array().map(Vec::as_slice) {
        Some([_, dollars]) => Num::of(Some(dollars)),
        _ => Err("a held entry is not [model, dollars]".into()),
    }).collect();
    Ok(spent.plus(sum(&held?)))
}

fn count(d: &mut Map<String, Value>, model: &str, dollars: f64, held: Option<&Held>) -> Result<(), String> {
    if let Some(h) = held {
        field(d, "held")?.shift_remove(&h.id);
    }
    let spent = Num::of(d.get("spent"))?.plus(Num::Float(dollars));
    d.insert("spent".into(), spent.value());
    let calls = Num::of(d.get("calls"))?.plus(Num::Int(1));
    d.insert("calls".into(), calls.value());
    let models = field(d, "models")?;
    let was = match models.get(model) {
        Some(v) => Num::of(Some(v))?,
        None => Num::Float(0.0),
    };
    models.insert(model.into(), was.plus(Num::Float(dollars)).value());
    Ok(())
}

/// What goes wrong inside the file: not its shape, or a call it refuses.
enum Inside {
    Shape(String),
    Refused(Refused),
}

impl From<String> for Inside {
    fn from(s: String) -> Inside {
        Inside::Shape(s)
    }
}

/// The file: {"spent": dollars, "calls": n, "models": {model: dollars}, "dearest": {model: the dearest call's
/// dollars}, "held": {id: [model, dollars] of each call whose end has not been heard}}.
#[derive(Clone, Debug)]
pub struct Ledger {
    pub path: PathBuf,
    pub cap: f64,                        // US dollars approved; 0 refuses every paid call
    pub prices: Option<Prices>,          // one price for every model (an API whose prices the user wrote down)
}

impl Ledger {
    pub fn new(path: impl Into<PathBuf>, cap: f64, prices: Option<Prices>) -> Ledger {
        Ledger { path: path.into(), cap, prices }
    }

    /// The sum spent, each call under way (or never heard of again) at what was set aside for it.
    pub fn spent(&self) -> Result<f64, Refused> {
        self.file(|d| Ok(total(d)?.f()), false)
    }

    /// What one request cost, at this ledger's prices.
    pub fn cost(&self, model: &str, input_tokens: i64, output_tokens: i64, cache_write: i64, cache_read: i64) -> f64 {
        cost(model, input_tokens, output_tokens, cache_write, cache_read, self.prices.as_ref())
    }

    /// Before a call: refuse it when the cap is reached, or when what is spent and what this one may cost would pass
    /// it; else set that aside. A call may cost half as much again as the model's
    /// dearest so far (a conversation grows a little each step), a twentieth of the cap before its first. Give what
    /// it returns to add, keep or release once the call is over.
    pub fn check(&self, model: &str) -> Result<Held, Refused> {
        let cap = self.cap;
        self.file(|d| {
            let spent = total(d)?.f();
            let dearest = field(d, "dearest")?;
            let may = match dearest.get(model) {
                Some(v) => HEADROOM * Num::of(Some(v))?.f(),
                None => cap / 20.0,
            };
            if !(spent < cap) {                     // a cap that is no number refuses too
                return Err(Inside::Refused(Refused::Cap(format!("spent ${spent:.4} of the ${cap:.2} approved"))));
            }
            if spent + may > cap {
                return Err(Inside::Refused(Refused::Cap(format!(
                    "spent ${spent:.4} of the ${cap:.2} approved, and the next call may cost ${may:.4}"))));
            }
            let held = Held { id: token(), model: model.into(), dollars: may };
            let entry = Value::Array(vec![Value::String(model.into()), Num::Float(may).value()]);
            field(d, "held")?.insert(held.id.clone(), entry);
            Ok(held)
        }, true)
    }

    /// After a call: count what it cost, in place of what check set aside for it.
    pub fn add(&self, model: &str, dollars: f64, held: Option<&Held>) -> Result<(), Refused> {
        self.file(|d| {
            count(d, model, dollars, held)?;
            let dearest = field(d, "dearest")?;
            let was = match dearest.get(model) {
                Some(v) => Num::of(Some(v))?,
                None => Num::Float(0.0),
            };
            let most = if dollars > was.f() { Num::Float(dollars) } else { was };
            dearest.insert(model.into(), most.value());
            Ok(())
        }, true)
    }

    /// A call that never said what it cost is counted at what was set aside for it.
    pub fn keep(&self, held: &Held) -> Result<(), Refused> {
        self.file(|d| Ok(count(d, &held.model, held.dollars, Some(held))?), true)
    }

    /// A call that cost nothing: what was set aside for it is free again.
    pub fn release(&self, held: &Held) -> Result<(), Refused> {
        self.file(|d| {
            field(d, "held")?.shift_remove(&held.id);
            Ok(())
        }, true)
    }

    /// `f` on what the file holds, by one process at a time; with `write`, what it leaves there is kept. Uncounted
    /// when the file cannot be read (not a ledger at all, too) or written.
    fn file<T>(&self, f: impl FnOnce(&mut Map<String, Value>) -> Result<T, Inside>, write: bool) -> Result<T, Refused> {
        let uncounted = |why: String| Refused::Uncounted { path: self.path.clone(), why };
        let at = |e: io::Error| uncounted(e.to_string());
        if let Some(folder) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(folder).map_err(at)?;
        }
        let _lock = locks::held(&beside(&self.path, ".lock"), true).map_err(at)?;
        let mut d = Map::new();
        d.insert("spent".into(), Num::Float(0.0).value());
        d.insert("calls".into(), Value::from(0));
        for k in ["models", "dearest", "held"] {
            d.insert(k.into(), Value::Object(Map::new()));
        }
        if self.path.exists() {
            let text = String::from_utf8(fs::read(&self.path).map_err(at)?).map_err(|e| uncounted(e.to_string()))?;
            let kept: Value = serde_json::from_str(&text).map_err(|e| uncounted(e.to_string()))?;
            let Value::Object(kept) = kept else { return Err(uncounted("it holds no sum spent".into())) };
            if !matches!(kept.get("spent"), Some(Value::Number(_) | Value::Bool(_))) {
                return Err(uncounted("it holds no sum spent".into()));
            }
            for (k, v) in kept {
                d.insert(k, v);
            }
        }
        let out = match f(&mut d) {
            Ok(out) => out,
            Err(Inside::Shape(why)) => return Err(uncounted(why)),
            Err(Inside::Refused(r)) => return Err(r),
        };
        if write {
            d.insert("updated".into(), Value::String(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()));
            let text = json::dumps(&Value::Object(d), json::FILE).replace('\n', places::LINE_END);   // as Python writes text
            let tmp = beside(&self.path, ".tmp");
            fs::write(&tmp, text).map_err(at)?;
            fs::rename(&tmp, &self.path).map_err(at)?;
        }
        Ok(out)
    }
}

/// The file beside `path` whose name is its name and `suffix`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{name}{suffix}"))
}

/// Eight hex digits from the system's randomness: a held call's id.
fn token() -> String {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// What one call has told of its cost so far.
pub struct Tally<'a> {
    pub ledger: Option<&'a Ledger>,
    pub model: String,
    pub cost: f64,                       // US dollars; once the call is over, what it was counted at
    pub told: bool,
}

impl Tally<'_> {
    /// The usage the reply reports, in all so far; a usage with no token in it says nothing.
    pub fn used(&mut self, input_tokens: i64, output_tokens: i64, cache_write: i64, cache_read: i64) {
        if let Some(ledger) = self.ledger {
            if input_tokens + output_tokens + cache_write + cache_read > 0 {
                self.cost = ledger.cost(&self.model, input_tokens, output_tokens, cache_write, cache_read);
                self.told = true;
            }
        }
    }
}

/// An error a paid call may end in, and whether the API turned it down or never had it (nothing to pay).
pub trait Refusal: From<Refused> {
    fn refused(&self) -> bool;
}

/// One paid call, made in `call`, counted however it ends: what it may cost is set aside first (Ledger::check, which
/// refuses it at the cap), and once it is over it is counted at
/// - what its usage comes to (Tally::used), or what was set aside when the reply told none;
/// - nothing when the API turned it down or was never reached, but for usage it had told by then;
/// - what was set aside when no reply came or it was cut off, for it may be billed all the same; or the usage told by
///   then, when that is more.
///
/// With no ledger (a free server) nothing is counted. The call's result, and what it was counted at.
pub fn counted<T, E: Refusal>(ledger: Option<&Ledger>, model: &str, call: impl FnOnce(&mut Tally) -> Result<T, E>)
                              -> Result<(T, f64), E> {
    let mut tally = Tally { ledger, model: model.into(), cost: 0.0, told: false };
    let Some(ledger) = ledger else {
        let out = call(&mut tally)?;
        return Ok((out, tally.cost));
    };
    let held = ledger.check(model)?;
    let out = call(&mut tally);
    let refused = matches!(&out, Err(e) if e.refused());
    if out.is_err() && !refused {
        tally.told = tally.told && tally.cost > held.dollars;
    }
    // The file cannot be written now: what was set aside stays counted in it.
    let _ = if tally.told {
        ledger.add(model, tally.cost, Some(&held))
    } else if refused {
        ledger.release(&held)
    } else {
        tally.cost = held.dollars;
        ledger.keep(&held)
    };
    out.map(|o| (o, tally.cost))
}
