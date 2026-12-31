//! The menu on the agent's side (the Mac's menu bar, the tray on Windows and Linux, the settings in the agent's
//! window), as the core sees it: the providers and their settings (providers) put into it, what the user picks and
//! types there read from its inbox and kept as kalino login keeps it, the ChatGPT sign-in done through it, and the run
//! handed a new planner when another model is picked, there or by kalino login in another terminal. A secret never goes
//! back to the menu: it shows only whether one is set. The menu updates Kalino too, as kalino update does (update):
//! picked, a newer version is put in place and the session starts again with it; and once a day, at the first start
//! that day, it looks at the releases by itself (update's daily, while the setting check_updates is on), a later
//! version it saw named in its item. The agent's window, whose events come by the same inbox, has the run take what
//! the user types there as a line typed in its terminal ("say"), and begins a new conversation ("new"). Kalino's other
//! settings (config) go to the window and the agent as they stand (the config message) and are set there ("configure"),
//! or by kalino config in another terminal, which the menu follows: the run thinks as deep and as fast as they say
//! from its next request on.

use crate::choose::{self, plan_models};
use crate::update::{self, Updated};
use crate::providers::{all_settings, capped, catalog, defined, gaps, hearing_of, is_speech, keep, layered, listed, name,
                       offered, read_secret, saved, priced_by_user, signed_in, use_of, value, wrong, Cfg,
                       Provider,
                       SettingsError, GROUPS, LOCAL, PAID, PRICES, SPEECH};
use kalino_base::exceptions::Exception;
use kalino_base::lang::tr;
use kalino_base::lexicon::{model_now_line, sign_in_failed_line};
use kalino_base::places;
use kalino_desktop::drive::Desktop;
use kalino_models::chatgpt::{self, SignIn};
use kalino_models::spend::{cap_of, keep_prices, unpriced_line, Ledger};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// What the window shows of something that went wrong.
fn wrong_line(error: &str) -> String {
    tr("An error occurred: {error}", &[("error", error)])
}

/// Providers whose models the menu lists to pick from.
pub const LISTS: [&str; 2] = ["chatgpt", "openai"];
/// Seconds between two looks at the settings file, for what another terminal puts in use.
pub const FOLLOWS: f64 = 1.0;
/// Seconds before the inbox is read again when the agent did not answer (it restarts, say).
pub const INBOX_AGAIN: f64 = 1.0;

/// What makes a planner on a provider with its settings; why it could not.
pub type Make<P> = Box<dyn Fn(&str, &Cfg) -> Result<P, String> + Send>;
/// What hands the run a planner, with the model's name.
pub type Hand<P> = Box<dyn FnMut(P, &str) + Send>;
/// What asks a provider for its models: them, and whether the first is to be the one it uses (see Providers); None
/// when they could not be listed (the menu keeps the ones it had).
pub type List = Box<dyn Fn(&str, &Cfg) -> Option<(Vec<String>, bool)> + Send>;
/// Where a line said goes.
pub type Say = Box<dyn Fn(&str) + Send>;
/// What takes the words the user typed in the agent's window: the run's, as a line typed in its terminal.
pub type Typing = Box<dyn Fn(&str) + Send>;
/// The way of hearing the user picked last: a load behind keeps this computer's only while that is still the pick.
static HEARING_PICKED: Mutex<String> = Mutex::new(String::new());
/// What fetches the voice models again (the turns' alone where told so), as the window asks once their download
/// failed ("retry") or this computer's recognition is picked, the download shown as it goes; why they did not come.
pub type Retry = Arc<dyn Fn(bool) -> Result<(), String> + Send + Sync>;
/// What tries a way of hearing with what the settings file keeps for it (try_hearing): why not where it does not work.
pub type Tried = Arc<dyn Fn(&str, &Path) -> Result<(), String> + Send + Sync>;

/// What asks the releases for the newest version for this system (update::newest_here; a test's own stands in); why
/// not.
pub type Ask = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;

/// What the run is told of a setting it plans by, changed while it runs (effort, fast, steps): its name and new value;
/// the planners made from then on are made with it. Whether the planner it plans with now took it as it is, its
/// conversation kept (Planner::tune); where it did not, one made anew with it is handed to the run.
pub type Tune = Box<dyn Fn(&str, &Value) -> bool + Send>;

/// The run a menu makes planners for and hands them to.
struct Run<P> {
    make: Make<P>,
    hand: Hand<P>,
}

/// A browser sign-in under way: the page to open, the port on the agent's machine its answer comes back to, and the
/// grant (kept) from that answer; why not.
pub trait Pending: Send {
    fn url(&self) -> String;
    fn port(&self) -> u16;
    fn finish(&self, query: &Cfg) -> Result<Cfg, String>;
}

impl Pending for SignIn {
    fn url(&self) -> String {
        self.url.clone()
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn finish(&self, query: &Cfg) -> Result<Cfg, String> {
        SignIn::finish(self, query).map_err(|e| e.to_string())
    }
}

/// What begins a browser sign-in for the plan kept at a path.
pub type Begin = Box<dyn Fn(&Path) -> Result<Box<dyn Pending>, String> + Send>;
/// What lists the models of the plan signed in at a path.
pub type PlanModels = Box<dyn Fn(&Path) -> Result<Vec<String>, String> + Send>;

/// The ChatGPT plan's side of the menu: a browser sign-in begun for the plan kept at a path, and the models the plan
/// signed in there lists. OpenAI's (the default); a test stands in for them, as Python's test does.
pub struct Plan {
    pub begin: Begin,
    pub models: PlanModels,
}

impl Default for Plan {
    fn default() -> Plan {
        Plan {
            begin: Box::new(|store| {
                SignIn::new(store, &chatgpt::host_file(), chatgpt::PORT)
                    .map(|s| Box::new(s) as Box<dyn Pending>).map_err(|e| e.to_string())
            }),
            models: Box::new(|store| plan_models(store).map_err(|e| e.to_string())),
        }
    }
}

/// The settings, what the menu shows, and the switch. `make(kind, settings)` makes a planner, `hand(planner, name)`
/// hands it to the run; `list(kind, settings)` asks a provider for its models, and says whether the first is to be the
/// one it uses when the one it is set to is none of them (the user's own server: the model is the server's to say).
/// The run's own provider (from its command line) is `first`: its settings count for this run, over the kept ones,
/// and are not kept. On a desktop (on), what is said goes to its chat and the menu as it stands to its menu; with
/// `following` the run also goes over to what another terminal puts in use: kalino login's model there, or after kalino
/// logout the planner given, which has none. Read before its run begins (early: an app's window, read from the start),
/// a model picked there is kept in use for the run to begin with, and what is typed there kept for it (attach).
pub struct Providers<P> {
    pub store: PathBuf,
    pub plan_store: PathBuf,
    pub settings: Cfg,
    pub given: Map<String, Value>,
    pub choices: Map<String, Value>,
    pub email: String,
    pub note: String,
    pub tone: String,
    /// the provider in use, as the settings file had it last
    pub known: (String, Cfg),
    /// a later version than this one, once the daily look saw one or an update found one it could not put in place
    /// (empty before), and whether Kalino is being updated
    pub newer: String,
    pub updating: bool,
    /// what the last check or update from the menu said (under way, done, why not) and its tone, for the update row
    pub update_said: (String, String),
    /// what asks the releases for the newest version, the file the daily look keeps what it saw in, whether it is
    /// looking now, and whether check_updates was turned on since it last looked
    ask: Ask,
    pub looked_file: PathBuf,
    looking: bool,
    look_again: bool,
    signin: Option<Box<dyn Pending>>,
    plan: Plan,
    desk: Option<Arc<dyn Desktop>>,
    none: Option<P>,
    left_model: bool,                            // the model in use signed out of here, for catch_up to go over
    heard_as: String,                            // the way of hearing in the settings file as the menu last showed it
    tried: Tried,
    run: Option<Run<P>>,
    list: List,
    say: Say,
    typing: Option<Typing>,
    /// what the window typed before there was a run to take it
    typed: Vec<String>,
    /// the presses of Esc as its window began to be read (read), before anything typed there was kept: one more by the
    /// time its run takes it over (attach) is a stop the user made before the run began, which cancels what was typed
    escapes: Option<i64>,
    retry: Option<Retry>,
    retrying: bool,
    /// its inbox is read already (read)
    reading: bool,
    /// the settings file besides the providers' (config's), what it held when last read, the system its listen_key is
    /// kept by (config::os_of), and how the run is told of one it plans by
    pub config_file: PathBuf,
    config_seen: Map<String, Value>,
    os: &'static str,
    tune: Option<Tune>,
}

/// The models a provider serves for the menu (List): of a paid API, those it offers (offered: the ones Kalino has
/// prices for first); of the user's own server, the best first, its best to be the one it uses unless picked.
pub fn served(store: &Path, say: Say) -> List {
    let store = store.to_path_buf();
    Box::new(move |kind: &str, cfg: &Cfg| {
        use kalino_models::server::{local_models, ranked};
        if kind == "server" {
            let found: Vec<String> = local_models(&[value(cfg, "url").as_str()], 5.0, &value(cfg, "key")).into_iter()
                .map(|(_, m, _)| m).collect();
            return Some((ranked(&found), true));
        }
        let got = listed(kind, cfg, &store).unwrap_or_else(|e| crate::providers::Listed { why: e.0, ..Default::default() });
        if !got.why.is_empty() {
            let title = crate::providers::provider(kind, &store).ok().flatten().map(|b| b.title).unwrap_or_default();
            say(&format!("{title}'s models were not listed: {}", got.why));
            return None;
        }
        Some((if PAID.contains(&kind) { offered(got.models) } else { got.models }, false))
    })
}

fn object(v: Option<&Value>) -> Cfg {
    v.and_then(Value::as_object).cloned().unwrap_or_default()
}

impl<P> Providers<P> {
    pub fn new(make: Make<P>, hand: Hand<P>, list: List, first: (&str, &Cfg), store: &Path, plan_store: &Path, say: Say)
        -> Result<Providers<P>, SettingsError> {
        let mut menu = Providers::early(list, store, plan_store, say)?;
        menu.run = Some(Run { make, hand });
        menu.begin_with(first);
        Ok(menu)
    }

    /// The menu before its run begins (an app's start, its window read meanwhile), the model in use the settings
    /// file's.
    pub fn early(list: List, store: &Path, plan_store: &Path, say: Say) -> Result<Providers<P>, SettingsError> {
        let mut menu = Providers { store: store.into(), plan_store: plan_store.into(), settings: all_settings(store)?,
                                   given: Map::new(), choices: Map::new(), email: String::new(), note: String::new(),
                                   tone: String::new(), known: (String::new(), Cfg::new()), newer: String::new(),
                                   updating: false, update_said: (String::new(), String::new()), signin: None, plan: Plan::default(), desk: None, none: None,
                                   left_model: false, heard_as: hearing_of(store).unwrap_or_default(),
                                   tried: Arc::new(|kind: &str, store: &Path| {
                                       crate::hearing::recognizer_of(kind, store, crate::hearing::TRIED_WAITS)
                                           .and_then(|r| kalino_models::speech::tried(&r))
                                   }), run: None, list,
                                   say, typing: None, typed: Vec::new(), escapes: None,
                                   retry: None, retrying: false, reading: false,
                                   config_file: crate::config::config_file(), config_seen: Map::new(),
                                   os: std::env::consts::OS, tune: None, ask: Arc::new(update::newest_here),
                                   looked_file: update::looked_file(), looking: false, look_again: false };
        menu.config_seen = crate::config::kept_in(&menu.config_file);
        crate::config::hear_as(&menu.config_seen, menu.os);
        menu.known = menu.kept();
        Ok(menu)
    }

    /// The run's own provider, `first`, is the one in use for this run: its settings count over the kept ones.
    fn begin_with(&mut self, first: (&str, &Cfg)) {
        let (kind, cfg) = first;
        self.given = Map::new();
        if !kind.is_empty() {
            let own: Cfg = cfg.iter().filter(|(_, v)| !v.is_null() && v.as_str() != Some(""))
                .map(|(k, v)| (k.clone(), json!(kalino_base::py::str_of(v)))).collect();
            self.given.insert(kind.into(), Value::Object(own));
        }
        self.settings.insert("use".into(), json!(kind));
        self.tell_unpriced(kind);
    }

    /// Where `kind` is a paid API whose model Kalino has no prices for, the user is told whose prices its spending is
    /// counted at (spend's stand_in), which the prices they give in its fields take over from.
    fn tell_unpriced(&mut self, kind: &str) {
        let model = self.value(kind, "model").unwrap_or_default();
        if !priced_by_user(kind, &model).is_empty() {
            self.post(&unpriced_line(&model), "tip");
        }
    }

    /// The run begins, and takes over the menu read since the start (early): planners are made for it and handed to it
    /// from now on, its own provider is `first` (as new has it), what is said goes to `say`, and what the window typed
    /// meanwhile goes to `typing` first, in the order it came. Unless the user stopped since the window began to be
    /// read (Esc, or the window's stop, which the agent counts as one): then nothing typed before the run is sent, and
    /// the user is told so; where the agent cannot say how many there were, nothing is sent either. What is typed and
    /// a stop come by two ways (the inbox, the agent's count), so a stop cancels all that came before the run. Gives
    /// the presses of Esc as the run takes over, which the run counts on from: a stop before them was one of these.
    pub fn attach(&mut self, make: Make<P>, hand: Hand<P>, say: Say, typing: Typing, first: (&str, &Cfg))
        -> Option<(i64, i64)> {
        self.run = Some(Run { make, hand });
        self.say = say;
        self.begin_with(first);
        let now = self.desk.as_ref().filter(|desk| desk.serves("user_escapes")).map(|desk| desk.user_escapes(-1));
        let stopped = match (&now, self.escapes) {
            (Some(Ok(seen)), Some(then)) => seen.map_or(0, |(n, _)| n) > then,
            (Some(Err(_)), Some(_)) => true,      // not known whether the user stopped: nothing typed goes
            _ => false,                           // nothing counts a stop here
        };
        let typed = std::mem::take(&mut self.typed);
        if stopped && !typed.is_empty() {
            self.post(&tr("Stopped; not sent", &[]), "tip");
        } else {
            for line in typed {
                typing(&line);
            }
        }
        self.typing = Some(typing);
        now.and_then(Result::ok).flatten()
    }

    /// On this desktop: what is said goes to its chat, the menu to its menu, and its inbox is read (beside).
    pub fn on(mut self, desk: Arc<dyn Desktop>) -> Providers<P> {
        self.desk = Some(desk);
        self
    }

    /// With the ChatGPT plan's side stood in for.
    pub fn with_plan(mut self, plan: Plan) -> Providers<P> {
        self.plan = plan;
        self
    }

    /// What the user types in the agent's window going to `typing`.
    pub fn typing(mut self, typing: Typing) -> Providers<P> {
        self.typing = Some(typing);
        self
    }

    /// The releases asked for the newest version by `ask`, in place of the installer.
    pub fn asking(mut self, ask: Ask) -> Providers<P> {
        self.ask = ask;
        self
    }

    /// The voice models fetched again by `retry`, when the window asks once their download failed.
    /// Ways of hearing tried with `tried` in place of their own servers.
    pub fn tries(mut self, tried: Tried) -> Providers<P> {
        self.tried = tried;
        self
    }

    pub fn retry(mut self, retry: Retry) -> Providers<P> {
        self.retry = Some(retry);
        self
    }

    /// Going over to what another terminal puts in use; `none` (the planner while there is no model) after kalino
    /// logout there.
    pub fn following(mut self, none: P) -> Providers<P> {
        self.follows(none);
        self
    }

    /// following, for a menu read already.
    pub fn follows(&mut self, none: P) {
        self.none = Some(none);
    }

    fn catalog(&self) -> Result<Vec<(String, Provider)>, SettingsError> {
        catalog(&self.store)
    }

    fn using(&self) -> String {
        value(&self.settings, "use")
    }

    /// A provider's settings for this run: this run's own, over the kept ones (layered).
    pub fn config(&self, kind: &str) -> Result<Cfg, SettingsError> {
        let mut out = layered(kind, &object(self.settings.get(kind)), &self.store)?;
        out.extend(object(self.given.get(kind)));
        Ok(out)
    }

    pub fn value(&self, kind: &str, field: &str) -> Result<String, SettingsError> {
        Ok(value(&self.config(kind)?, field))
    }

    pub fn missing(&self, kind: &str) -> Result<Vec<String>, SettingsError> {
        gaps(kind, &self.config(kind)?, &self.plan_store, &self.store)
    }

    fn choices_of(&self, kind: &str) -> Vec<String> {
        self.choices.get(kind).and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// The menu as it should look: the model in use, the last word on what happened, every provider by group with its
    /// fields (a secret as whether it is set), and its item that updates Kalino (with the newer version an update found,
    /// and whether one is under way).
    pub fn status(&self) -> Result<Value, SettingsError> {
        let (using, cat) = (self.using(), self.catalog()?);
        let mut groups = Vec::new();
        for g in GROUPS {
            let listed = cat.iter().filter(|(_, b)| b.group == g).map(|(kind, b)| self.entry(kind, b))
                .collect::<Result<Vec<_>, _>>()?;
            groups.push(json!({"title": tr(g, &[]), "providers": listed}));
        }
        let speech = cat.iter().filter(|(_, b)| b.group == SPEECH).map(|(kind, b)| self.entry(kind, b))
            .collect::<Result<Vec<_>, _>>()?;
        let said = if cat.iter().any(|(k, _)| *k == using) { name(&using, &self.config(&using)?, &self.store)? }
                   else { tr("not selected", &[]) };
        let account = json!({"signed_in": signed_in(&self.plan_store), "email": self.email,
                             "waiting": self.signin.is_some()});
        Ok(json!({"use": using, "name": said, "note": self.note, "tone": self.tone, "account": account,
                  "models": self.models(&using)?, "groups": groups,
                  "speech": {"use": hearing_of(&self.store)?, "providers": speech},
                  "update": {"version": self.newer, "busy": self.updating, "current": update::VERSION,
                             "note": self.update_said.0, "tone": self.update_said.1, "title": self.update_title(),
                             "pick": self.update_picks()}}))
    }

    /// What the item that updates Kalino says, in the window, the menu bar and the tray alike: an update under way (what
    /// it said so far), the later version it would put in place, that this is the newest once a look found so, else a
    /// look for one.
    fn update_title(&self) -> String {
        if self.updating {
            return if self.update_said.0.is_empty() { tr("Updating…", &[]) } else { self.update_said.0.clone() };
        }
        if !self.newer.is_empty() {
            return tr("Update to {version}", &[("version", &self.newer)]);
        }
        tr(if self.update_said.1 == "ok" { "Up to date" } else { "Check for updates" }, &[])
    }

    /// Whether picking the item does anything: not while an update is under way, nor once a look found this the newest.
    fn update_picks(&self) -> bool {
        !self.updating && (!self.newer.is_empty() || self.update_said.1 != "ok")
    }

    /// A provider as the menu shows it, a model's or a way of hearing: its name, what it still needs (or its sign-in, or
    /// what it spent), and its fields, a secret only as whether it is set.
    fn entry(&self, kind: &str, b: &Provider) -> Result<Value, SettingsError> {
        let missing = self.missing(kind)?;
        let model = self.value(kind, "model")?;
        let mut fields = Vec::new();
        for f in b.fields.iter().chain(priced_by_user(kind, &model)) {
            let mut d = Map::from_iter([("name".to_string(), json!(f.name)), ("title".to_string(), json!(tr(f.title, &[]))),
                                        ("missing".to_string(), json!(missing.iter().any(|m| m == f.name)))]);
            if f.secret {
                d.insert("secret".into(), json!(true));
                d.insert("set".into(), json!(!self.value(kind, f.name)?.is_empty()));
            } else {
                d.insert("value".into(), json!(self.value(kind, f.name)?));
                let choices = self.choices_of(kind);
                if f.name == "model" && !choices.is_empty() {
                    d.insert("choices".into(), json!(choices));
                }
            }
            fields.push(Value::Object(d));
        }
        let detail = if kind == "chatgpt" && !self.email.is_empty() {
            choose::signed_in_line(&self.email)
        } else if missing.iter().any(|m| m == "login") {
            tr("Not signed in", &[])
        } else if !missing.is_empty() {
            let said: Vec<String> = [choose::beside(kind), self.needs(kind, &missing)?].into_iter()
                .filter(|s| !s.is_empty()).collect();
            kalino_base::lang::listed(&said)
        } else if !choose::beside(kind).is_empty() {
            choose::beside(kind)
        } else if capped(kind, &self.store)? {
            self.spent(kind)?
        } else {
            String::new()
        };
        let mut one = Map::from_iter([("id".to_string(), json!(kind)), ("title".to_string(), json!(tr(&b.title, &[]))),
                                      ("detail".to_string(), json!(detail)), ("ready".to_string(), json!(missing.is_empty())),
                                      ("needs".to_string(), json!(missing))]);
        if !b.login.is_empty() {
            one.insert("login".into(), json!(tr(b.login, &[])));
        }
        if is_speech(kind) && kind != LOCAL {
            one.insert("checks".into(), json!(true));      // tried with what it keeps (try_hearing)
        }
        one.insert("fields".into(), Value::Array(fields));
        Ok(Value::Object(one))
    }

    /// What the menu offers to pick a model from: the models of the provider in use (its list, or the one it is set
    /// to), then those of each provider with a list, then the one each other provider with all it needs is set to, the
    /// one in use ticked.
    fn models(&self, using: &str) -> Result<Vec<Value>, SettingsError> {
        let cat = self.catalog()?;
        let mut order: Vec<String> = Vec::new();
        for kind in std::iter::once(using.to_string()).chain(LISTS.iter().map(|s| s.to_string())).chain(cat.iter().map(|(k, _)| k.clone())) {
            if !order.contains(&kind) {
                order.push(kind);
            }
        }
        let mut out = Vec::new();
        for kind in order {
            let Some((_, b)) = cat.iter().find(|(k, _)| *k == kind) else { continue };
            let now = self.value(&kind, "model")?;
            let mut names = self.choices_of(&kind);
            if names.is_empty() && !now.is_empty() && (kind == using || self.missing(&kind)?.is_empty()) {
                names = vec![now.clone()];
            }
            for m in names {
                out.push(json!({"provider": kind, "title": tr(&b.title, &[]), "model": m, "on": kind == using && m == now}));
            }
        }
        Ok(out)
    }

    /// What a paid provider has spent so far against its cap, for the menu; empty before its first call.
    fn spent(&self, kind: &str) -> Result<String, SettingsError> {
        let path = places::spend_in(&places::kalino(), kind);
        if !path.exists() {
            return Ok(String::new());
        }
        let prices = crate::providers::provider(kind, &self.store)?.and_then(|b| b.prices);
        let spent = Ledger::new(path, 0.0, prices).spent().unwrap_or(0.0);
        let cap = cap_of(&self.value(kind, "cap")?).unwrap_or(0.0);
        Ok(tr("${spent} / ${cap}", &[("spent", &format!("{spent:.2}")), ("cap", &format!("{cap:.2}"))]))
    }

    /// What a provider still needs, named for the menu.
    fn needs(&self, kind: &str, missing: &[String]) -> Result<String, SettingsError> {
        let cat = self.catalog()?;
        let b = &cat.iter().find(|(k, _)| k == kind).expect("a provider of the catalog").1;
        let titles: Vec<String> = missing.iter().filter(|m| *m != "login")
            .filter_map(|m| b.fields.iter().find(|f| f.name == m)).map(|f| tr(f.title, &[])).collect();
        Ok(tr("{fields} not set", &[("fields", &kalino_base::lang::listed(&titles))]))
    }

    /// What a check or update from the menu says: in the update row, and as any note is said.
    fn said_on_update(&mut self, note: &str, tone: &str) {
        self.update_said = (note.to_string(), tone.to_string());
        self.post(note, tone);
    }

    /// The last word on what happened, in its tone ("ok", "wait", "error" or none): said in the run's lines and in the
    /// desktop's chat too; then the menu, as it stands now, to the desktop's.
    fn post(&mut self, note: &str, tone: &str) {
        self.note = note.to_string();
        self.tone = if note.is_empty() { String::new() } else { tone.to_string() };
        if !note.is_empty() {
            (self.say)(note);
            if let Some(desk) = self.desk.as_ref().filter(|d| d.serves("chat")) {
                desk.chat("note", note, "", "", tone);
            }
        }
        self.show();
    }

    /// The menu as it stands now, to the desktop's, and the settings with it (which of them count goes by the provider
    /// in use); one update missed is no harm: the next one carries all of it.
    pub fn show(&self) {
        let Some(desk) = self.desk.as_ref().filter(|d| d.serves("providers")) else { return };
        let shown = self.status().map_err(|e| e.0).and_then(|status| desk.providers(&status).map_err(|e| e.to_string()));
        if let Err(why) = shown {
            (self.say)(&format!("the menu missed an update: {why}"));
        }
        self.show_config(None);
    }

    /// What the user did in the menu: a setting set ("set"), a provider used ("use"), the ChatGPT sign-in begun
    /// ("login") and its answer come back ("signin"); and in the window: words typed to Kalino ("say", which go to
    /// typing), a new conversation begun ("new").
    pub fn handle(&mut self, e: &Value) -> Result<(), SettingsError> {
        let kind = e.get("provider").and_then(Value::as_str).unwrap_or("").to_string();
        let what = e.get("kind").and_then(Value::as_str).unwrap_or("");
        match what {
            "signin" => return self.signed(&object(e.get("query"))),
            "say" => {
                let text = e.get("text").and_then(Value::as_str).unwrap_or("");
                match &self.typing {
                    Some(typing) => typing(text),
                    None => self.typed.push(text.to_string()),       // for the run to take as it begins
                }
                return Ok(());
            }
            "new" => return self.anew(),
            "configure" => return self.configure(e),
            _ => {}
        }
        if !self.catalog()?.iter().any(|(k, _)| *k == kind) {
            return Ok(());
        }
        if what == "login" {
            self.login();
        } else if what == "check" {
            self.try_hearing(&kind, false)?;
        } else if what == "logout" {
            self.sign_out()?;
        } else if matches!(what, "set" | "use") {
            // the way of hearing in use, changed: what it had is put back where the change does not work
            let before = if is_speech(&kind) && kind != LOCAL && kind == hearing_of(&self.store)? {
                Some(saved(&kind, &self.store)?)
            } else {
                None
            };
            let refused = self.set(&kind, &object(e.get("set")))?;
            let use_it = what == "use" || e.get("use").is_some_and(kalino_base::py::truthy);
            if !refused.is_empty() {
                self.post(&refused, "error");
            } else if is_speech(&kind) {
                if use_it || kind == hearing_of(&self.store)? {
                    if !self.hear_with(&kind)? {        // a speech API tried first (try_hearing)
                        if let Some(before) = before {
                            self.put_back(&kind, &before)?;
                        }
                    }
                } else {
                    if !object(e.get("set")).is_empty() && self.missing(&kind)?.is_empty() {
                        self.try_hearing(&kind, false)?;   // a key or address kept, nothing wanting: tried
                        return Ok(());
                    }
                    self.post("", "");
                }
            } else if use_it || kind == self.using() {
                self.use_provider(&kind, "")?;
            } else {
                self.post("", "");
            }
        }
        Ok(())
    }

    /// The run is told of a setting it plans by when one changes (tune), and the agent's listen_key is kept by the
    /// system the agent runs on (its /health platform).
    pub fn tuning(&mut self, tune: Tune, platform: &str) {
        self.tune = Some(tune);
        self.os = crate::config::os_of(platform);
    }

    /// Kalino's settings as they stand, to the desktop's window and agent; `refused`, a setting's name and why the
    /// value just given it was not taken, in that one's note.
    /// Kalino's settings as the file has them now; as they were last read while it cannot be read (written by hand,
    /// wrongly; another user's), for the window and the agents to be told nothing new then: the defaults sent in their
    /// place would open a microphone the user turned off.
    fn settings_now(&self) -> Map<String, Value> {
        crate::config::read_in(&self.config_file).unwrap_or_else(|| self.config_seen.clone())
    }

    pub fn show_config(&self, refused: Option<(&str, &str)>) {
        let Some(desk) = self.desk.as_ref().filter(|d| d.serves("providers")) else { return };
        let using = self.using();
        let model = self.value(&using, "model").unwrap_or_default();
        let one_call = crate::providers::acts_in_one_call(&using, &model, &self.store).unwrap_or(true);
        let billed = crate::providers::billed_hearing(&hearing_of(&self.store).unwrap_or_default()).is_some();
        let items = crate::config::items(&self.settings_now(), self.os, &using, one_call, billed, refused);
        if let Err(why) = desk.config(&items, kalino_base::lang::current()) {
            (self.say)(&format!("the settings missed an update: {why}"));
        }
    }

    /// A setting set in the window or the menu ("configure": its name and value, or reset): kept, as kalino config
    /// keeps it, and taken as config_changed takes it; one not taken is said in its note.
    fn configure(&mut self, e: &Value) -> Result<(), SettingsError> {
        let name = e.get("name").and_then(Value::as_str).unwrap_or("");
        let given = if e.get("reset").is_some_and(kalino_base::py::truthy) { None } else { e.get("value") };
        match crate::config::set_in(&self.config_file, name, given, self.os) {
            Ok(_) => self.config_changed(),
            Err(why) => {
                self.show_config(Some((name, &why)));
                Ok(())
            }
        }
    }

    /// The settings file as it is now: the voice heard as it says (hear_as); what the run plans by (effort, fast, steps)
    /// and has changed goes to the run, whose
    /// planner takes it as it is, its conversation kept; one that cannot is made anew and plans from the run's next
    /// request on (until 12-28 every change made a new planner, and the conversation was lost). Another language is
    /// spoken from now on, the menu said in it again; with check_updates turned off, the later version the daily look
    /// saw is named no more (turned on, the look is made again: look_again); then the settings go to the window and
    /// the agent.
    pub fn config_changed(&mut self) -> Result<(), SettingsError> {
        let now = self.settings_now();
        crate::config::hear_as(&now, self.os);
        let lang = crate::config::item("lang").expect("a setting of config's ITEMS");
        let spoken = crate::config::value_in(&self.config_seen, lang, self.os) != crate::config::value_in(&now, lang, self.os);
        if spoken {
            kalino_base::lang::pick_again();
        }
        let (looked, looks) = (crate::config::checks_updates(&self.config_seen, self.os),
                               crate::config::checks_updates(&now, self.os));
        let unlooked = looked && !looks && !self.updating;
        if unlooked {
            self.newer.clear();                // updates only when asked: the version the look saw named no more
        }
        self.look_again |= looks && !looked;
        let mut remake = false;
        for name in ["effort", "fast", "steps"] {
            let item = crate::config::item(name).expect("a setting of config's ITEMS");
            let (then, value) = (crate::config::value_in(&self.config_seen, item, self.os),
                                 crate::config::value_in(&now, item, self.os));
            if value != then {
                if let Some(tune) = &self.tune {
                    remake |= !tune(name, &value);
                }
            }
        }
        self.config_seen = now;
        let kind = self.using();
        if remake && self.run.is_some() && self.catalog()?.iter().any(|(k, _)| *k == kind) {
            if let Some(planner) = self.made(&kind)? {
                let said = name(&kind, &self.config(&kind)?, &self.store)?;
                if let Some(run) = self.run.as_mut() {
                    (run.hand)(planner, &said);
                }
            }
        }
        if spoken || unlooked {
            self.show();                       // the menu in the language now, and the settings with it
        } else {
            self.show_config(None);
        }
        Ok(())
    }

    /// Whether the releases are looked at once a day by themselves, as the settings stand (check_updates).
    fn looks(&self) -> bool {
        crate::config::checks_updates(&self.settings_now(), self.os)
    }

    /// An event from the menu's inbox as its reader takes it: what goes wrong in it is said in the menu too (Python
    /// names the error's kind: a settings file that cannot be read is a SettingsError).
    pub fn take(&mut self, e: &Value) {
        if let Err(why) = self.handle(e) {
            (self.say)(&why.0);
            self.post(&wrong_line(&format!("{}: {}", Exception::SettingsError, why.0)), "error");
        }
        if !std::mem::take(&mut self.left_model) {
            self.known = self.kept();            // its own doing: nothing to go over to
        }
    }

    /// Keep what the user typed; what was refused, in words (empty when nothing was).
    fn set(&mut self, kind: &str, values: &Cfg) -> Result<String, SettingsError> {
        let cat = self.catalog()?;
        let b = &cat.iter().find(|(k, _)| k == kind).expect("a provider of the catalog").1;
        let typed = |name: &str| values.get(name).map(|v| kalino_base::py::str_of(v).trim().to_string()).unwrap_or_default();
        let model = Some(typed("model")).filter(|m| !m.is_empty()).map_or_else(|| self.value(kind, "model"), Ok)?;
        let priced_here = priced_by_user(kind, &model);
        let mut given: Cfg = values.iter().filter(|(k, _)| b.fields.iter().chain(priced_here).any(|f| f.name == k.as_str()))
            .map(|(k, v)| (k.clone(), json!(kalino_base::py::str_of(v).trim()))).collect();
        let refused = given.iter().map(|(k, v)| (k, v.as_str().unwrap_or("")))
            .map(|(k, v)| [wrong(k, v), crate::providers::address_wrong(kind, k, v)].concat()).find(|w| !w.is_empty());
        if let Some(refused) = refused {
            return Ok(refused);
        }
        let prices: Vec<String> = PRICES.iter().map(|f| given.remove(f.name).map(|v| kalino_base::py::str_of(&v)))
            .map(Option::unwrap_or_default).collect();
        if prices.iter().any(|p| !p.is_empty()) {   // the model's prices, kept by its name in the price file
            let (Ok(input), Ok(output)) = (cap_of(&prices[0]), cap_of(&prices[1])) else {
                return Ok(tr("Enter both prices", &[]));
            };
            if let Err(error) = keep_prices(&model, input, output) {
                let file = places::prices_file().display().to_string();
                return Ok(tr("Cannot keep the prices in {file}: {error}", &[("file", &file), ("error", &error)]));
            }
        }
        if given.is_empty() {
            return Ok(String::new());
        }
        if let Some(Value::Object(own)) = self.given.get_mut(kind) {
            for k in given.keys() {               // what the user types now counts over what the run was started with
                own.remove(k);
            }
        }
        let using = self.using();
        // a key kept is shown as set in the menus; nothing is said of it
        self.settings = keep(kind, &given, false, &self.store, &|_| {})?;
        self.settings.insert("use".into(), json!(using));
        let lists = LISTS.contains(&kind) || defined(&self.store)?.0.iter().any(|(k, _)| k == kind);
        if (lists && given.contains_key("key")) || (kind == "server" && (given.contains_key("url") || given.contains_key("key"))) {
            self.list_models(kind)?;             // the models it serves, now that it can be asked
        }
        Ok(String::new())
    }

    /// The models a provider serves, for the menu; of the user's own server, its best kept as its model unless picked.
    fn list_models(&mut self, kind: &str) -> Result<(), SettingsError> {
        let Some((found, best_first)) = (self.list)(kind, &self.config(kind)?) else { return Ok(()) };
        self.choices.insert(kind.into(), json!(found));
        if best_first && !found.is_empty() && !found.contains(&self.value(kind, "model")?) {
            let using = self.using();
            self.settings = keep(kind, &Map::from_iter([("model".to_string(), json!(found[0]))]), false, &self.store,
                                 &|_| {})?;
            self.settings.insert("use".into(), json!(using));
        }
        Ok(())
    }

    /// Whether `kind` has all it needs, with its settings for this run; what it lacks said as an error when not.
    fn ready(&mut self, kind: &str) -> Result<bool, SettingsError> {
        let missing = self.missing(kind)?;
        if missing.is_empty() {
            return Ok(true);
        }
        let title = tr(&crate::providers::provider(kind, &self.store)?.map(|b| b.title).unwrap_or_default(), &[]);
        let line = if missing.iter().any(|m| m == "login") { tr("{provider}: not signed in", &[("provider", &title)]) }
                   else { tr("{provider}: {needs}", &[("provider", &title), ("needs", &self.needs(kind, &missing)?)]) };
        self.post(&line, "error");
        Ok(false)
    }

    /// A planner on `kind` with its settings for this run; None when it lacks what it needs, or could not be made
    /// (said, as an error), or there is no run yet.
    fn made(&mut self, kind: &str) -> Result<Option<P>, SettingsError> {
        if !self.ready(kind)? {
            return Ok(None);
        }
        let Some(run) = &self.run else { return Ok(None) };
        match (run.make)(kind, &self.config(kind)?) {
            Ok(p) => Ok(Some(p)),
            Err(why) => {
                self.post(&wrong_line(&why), "error");
                Ok(None)
            }
        }
    }

    /// Hand the run a planner on `kind`; `signed`, the account just signed in as, goes in the same note. With no run
    /// yet, `kind` is only kept in use: the run begins with it.
    fn use_provider(&mut self, kind: &str, signed: &str) -> Result<(), SettingsError> {
        let planner = if self.run.is_some() {
            let Some(planner) = self.made(kind)? else { return Ok(()) };
            Some(planner)
        } else if self.ready(kind)? {
            None
        } else {
            return Ok(());
        };
        self.settings = keep(kind, &Map::new(), true, &self.store, &|_| {})?;
        let said = name(kind, &self.config(kind)?, &self.store)?;
        if let (Some(planner), Some(run)) = (planner, self.run.as_mut()) {
            (run.hand)(planner, &said);
        }
        let note = if signed.is_empty() {
            model_now_line(&said)
        } else {
            tr("Signed in as {email}",
               &[("email", signed), ("name", &said)])
        };
        self.post(&note, "ok");
        self.tell_unpriced(kind);
        Ok(())
    }

    /// Signed out of the ChatGPT plan in the window (providers' sign_out). Where it was the model in use, the run goes
    /// on with none until another is picked, as after kalino logout in another terminal: catch_up sees it.
    fn sign_out(&mut self) -> Result<(), SettingsError> {
        let in_use = self.using() == "chatgpt";
        let left = crate::providers::sign_out(&self.store, &self.plan_store)?;
        self.email = String::new();
        if !left.is_empty() {
            self.post(&left, "error");
        } else if in_use && self.none.is_some() {
            self.left_model = true;              // catch_up goes on with no model, and says so
        } else {
            self.post(&tr("Signed out", &[]), "ok");
        }
        Ok(())
    }

    /// The way the user is heard, picked in the window (or kept anew with its fields changed): the next thing said is
    /// heard so (crate::hearing's by_choice reads it then); speech recognition on this computer has its models fetched
    /// meanwhile, where they are not here yet. One that still needs a field is not used: its fields are what is shown.
    fn hear_with(&mut self, kind: &str) -> Result<bool, SettingsError> {
        if !self.missing(kind)?.is_empty() {
            self.post("", "");
            return Ok(false);
        }
        let title = self.catalog()?.into_iter().find(|(k, _)| k == kind).map(|(_, b)| tr(&b.title, &[])).unwrap_or_default();
        let ready = tr("Speech recognition: {name}", &[("name", &title)]);
        *HEARING_PICKED.lock().unwrap_or_else(|e| e.into_inner()) = kind.to_string();
        if kind == LOCAL {
            let desk = self.desk.clone();
            let (said, store) = (ready.clone(), self.store.clone());
            // the way heard until now goes on while the models load; this computer's hears once they are here
            let told = Box::new(move |went: Result<(), String>| {
                if *HEARING_PICKED.lock().unwrap_or_else(|e| e.into_inner()) != LOCAL {
                    return;                                 // another way was picked meanwhile
                }
                let (note, tone) = match went.and_then(|()| keep(LOCAL, &Map::new(), true, &store, &|_| {}).map_err(|e| e.0)) {
                    Ok(_) => (said, "ok"),
                    Err(why) => (why, "error"),             // said as the download or the loading says it
                };
                if let Some(desk) = desk.filter(|d| d.serves("chat")) {
                    desk.chat("note", &note, "", "", tone);
                }
            });
            if crate::hearing::warm_local(self.retry.clone(), told) || crate::hearing::warming() {
                self.post(&tr("Speech recognition is loading; speech is recognized once it is ready.", &[]), "wait");
                return Ok(true);
            }
        }
        if kind != LOCAL {                                  // used once it is tried and works; else the way before
            return self.try_hearing(kind, true);
        }
        keep(kind, &Map::new(), true, &self.store, &|_| {})?;
        self.post(&ready, "ok");
        Ok(true)
    }

    /// A way of hearing's fields put back as `before` had them (a change to the one in use that did not work).
    fn put_back(&mut self, kind: &str, before: &Cfg) -> Result<(), SettingsError> {
        let cat = self.catalog()?;
        let Some((_, b)) = cat.iter().find(|(k, _)| k == kind) else { return Ok(()) };
        // a field it did not have is emptied again (an App ID added to a key that went alone)
        let had: Cfg = b.fields.iter().map(|f| (f.name.to_string(), before.get(f.name).cloned().unwrap_or(json!(""))))
            .collect();
        let using = self.using();
        self.settings = keep(kind, &had, false, &self.store, &|_| {})?;
        self.settings.insert("use".into(), json!(using));
        self.show();
        Ok(())
    }

    /// A speech API (or a server of the user's own) tried with what it keeps, the menu saying so meanwhile; then said
    /// whether it works; with `then_use`, it is the way of hearing from then on where it works. Whether it works.
    fn try_hearing(&mut self, kind: &str, then_use: bool) -> Result<bool, SettingsError> {
        if !is_speech(kind) || kind == LOCAL {
            return Ok(true);
        }
        let title = self.catalog()?.into_iter().find(|(k, _)| k == kind).map(|(_, b)| tr(&b.title, &[]))
            .unwrap_or_else(|| kind.to_string());
        self.post(&tr("Checking {name}", &[("name", &title)]), "wait");    // shown while it is tried
        let went = (self.tried)(kind, &self.store).and_then(|()| match then_use {
            true => keep(kind, &Map::new(), true, &self.store, &|_| {}).map(|_| ()).map_err(|e| e.0),
            false => Ok(()),
        });
        let works = went.is_ok();
        match went {
            Ok(()) if then_use => self.post(&tr("Speech recognition: {name}", &[("name", &title)]), "ok"),
            Ok(()) => self.post(&tr("{name} works", &[("name", &title)]), "ok"),
            Err(why) => self.post(&why, "error"),
        }
        Ok(works)
    }

    /// A new conversation, begun in the window: the run is handed a planner made anew on the provider in use, as it is
    /// set for this run, which knows nothing of what was said before (a model switched to with nothing said to it
    /// yet), from the next request on; what was typed before the run began goes with the old one, never sent. Said in
    /// the run's lines alone: the window clears its own conversation, and a line in its chat would be the new one's
    /// first. With no model in use there is no conversation to leave.
    fn anew(&mut self) -> Result<(), SettingsError> {
        self.typed.clear();
        let kind = self.using();
        if self.run.is_some() && self.catalog()?.iter().any(|(k, _)| *k == kind) {
            let Some(planner) = self.made(&kind)? else { return Ok(()) };
            if let Some(run) = self.run.as_mut() {
                (run.hand)(planner, "");
            }
        }
        (self.say)(&tr("New conversation", &[]));
        Ok(())
    }

    // ------------------------------------------------------------------ signing in

    /// The ChatGPT sign-in, begun from the menu: the page opens in the browser on the desktop's machine, whose agent
    /// catches the answer and hands it on through the inbox ("signin").
    fn login(&mut self) {
        let Some(desk) = self.desk.clone() else { return };
        let begun = (self.plan.begin)(&self.plan_store)
            .and_then(|s| desk.sign_in(&s.url(), s.port(), chatgpt::CALLBACK).map(|_| s).map_err(|e| e.to_string()));
        match begun {
            Ok(s) => {
                self.signin = Some(s);
                self.post(&tr("Sign in with ChatGPT", &[]), "wait");
            }
            Err(why) => {                        // the agent could not listen for the answer, or open the page
                self.signin = None;
                let why = if why.contains("in use") { format!("{why}; {}", chatgpt::PORT_HELD) } else { why };
                self.post(&sign_in_failed_line(&why), "error");
            }
        }
    }

    /// The sign-in's answer: the plan's models listed, the one kept (or the plan's first) used.
    fn signed(&mut self, query: &Cfg) -> Result<(), SettingsError> {
        let Some(s) = self.signin.take() else { return Ok(()) };
        let grant = match s.finish(query) {
            Ok(g) => g,
            Err(why) => {
                self.post(&sign_in_failed_line(&why), "error");
                return Ok(());
            }
        };
        if !choose::plan_granted(&grant) {
            // an account with no plan is kept no more: the window shows no Sign out for it, and another account signs in
            crate::providers::sign_out(&self.store, &self.plan_store)?;
            self.email = String::new();
            self.post(&choose::no_plan_line(), "error");
            return Ok(());
        }
        self.list_plan();
        let listed = self.choices_of("chatgpt");
        if self.value("chatgpt", "model")?.is_empty() && !listed.is_empty() {   // the plan's first, as it orders them
            let using = self.using();
            self.settings = keep("chatgpt", &Map::from_iter([("model".to_string(), json!(listed[0]))]), false, &self.store,
                                 &|_| {})?;
            self.settings.insert("use".into(), json!(using));
        }
        if self.value("chatgpt", "model")?.is_empty() {
            self.post(&tr("No models on this plan", &[]), "error");
            return Ok(());
        }
        let who = if self.email.is_empty() { tr("ChatGPT account", &[]) } else { self.email.clone() };
        self.use_provider("chatgpt", &who)
    }

    /// The signed-in plan's account and models, for the menu.
    fn list_plan(&mut self) {
        if !signed_in(&self.plan_store) {
            return;
        }
        self.email = read_secret(&self.plan_store).get("email").map(kalino_base::py::str_of).unwrap_or_default();
        match (self.plan.models)(&self.plan_store) {
            Ok(models) => {
                self.choices.insert("chatgpt".into(), json!(models));
            }
            Err(e) => (self.say)(&format!("the plan's models were not listed: {e}")),
        }
    }

    // ------------------------------------------------------------------ another terminal

    /// The provider in use by the settings file, with its settings; none when there is none. As it was known, while
    /// the file cannot be read (written by hand, half done).
    fn kept(&self) -> (String, Cfg) {
        let read = || -> Result<(String, Cfg), SettingsError> {
            let kind = use_of(&self.store)?;
            Ok(if catalog(&self.store)?.iter().any(|(k, _)| *k == kind) { (kind.clone(), saved(&kind, &self.store)?) }
               else { (String::new(), Cfg::new()) })
        };
        read().unwrap_or_else(|_| self.known.clone())
    }
}

impl<P: Clone> Providers<P> {
    /// Goes over to the provider in use by the settings file, when that is another one than it was, or has other
    /// settings now.
    pub fn catch_up(&mut self) -> Result<(), SettingsError> {
        let heard_as = hearing_of(&self.store).unwrap_or_else(|_| self.heard_as.clone());
        let heard_anew = heard_as != std::mem::replace(&mut self.heard_as, heard_as.clone());
        let now = self.kept();
        if now == self.known {
            if heard_anew {
                self.show();                     // a way of hearing kept behind (warm_local): the window shows it
            }
            return Ok(());
        }
        self.known = now.clone();
        let using = self.using();
        self.settings = all_settings(&self.store)?;
        self.settings.insert("use".into(), json!(using));
        let (kind, _) = now;
        if !kind.is_empty() {
            self.given.remove(&kind);            // what the user has just set counts over what this run started with
            return self.use_provider(&kind, "");
        }
        self.without_model();
        Ok(())
    }

    /// The model in use is gone: the run goes on with none until another is picked, and the menu says so.
    fn without_model(&mut self) {
        self.settings.insert("use".into(), json!(""));
        self.given = Map::new();
        let Some(none) = self.none.clone() else { return };
        if let Some(run) = self.run.as_mut() {
            (run.hand)(none, "");
        }
        self.post(&tr("Signed out", &[]), "wait");
    }
}

fn hold<P>(menu: &Mutex<Providers<P>>) -> MutexGuard<'_, Providers<P>> {
    menu.lock().unwrap_or_else(|e| e.into_inner())
}

/// The menu beside a run, until `over`: its inbox read (read), unless it is read already, and when it is following, the
/// settings file looked at on a thread of its own.
pub fn beside<P: Clone + Send + 'static>(menu: Arc<Mutex<Providers<P>>>, over: Arc<AtomicBool>) {
    read(menu.clone(), over.clone());
    if hold(&menu).none.is_some() {
        let _ = std::thread::Builder::new().name("menu-follows".into()).spawn(move || follow(&menu, &over));
    }
}

/// The menu's inbox read on a thread of its own, from now on until `over`, one change at a time (the menu's, or
/// another terminal's), by one reader however often this is asked: an app's window is read so from the start of
/// kalino, before its run begins (Providers::early), and its run takes it over. Nothing where the desktop has no menu
/// to read.
pub fn read<P: Clone + Send + 'static>(menu: Arc<Mutex<Providers<P>>>, over: Arc<AtomicBool>) {
    if std::mem::replace(&mut hold(&menu).reading, true) {
        return;
    }
    let _ = std::thread::Builder::new().name("menu".into()).spawn(move || read_inbox(&menu, &over));
}

fn read_inbox<P: Clone + Send + 'static>(menu: &Arc<Mutex<Providers<P>>>, over: &AtomicBool) {
    let Some(desk) = hold(menu).desk.clone().filter(|d| d.serves("inbox")) else { return };
    // counted before the first event is read: a stop after this one is after all that is typed (attach); one that
    // cannot be counted now counts as none, so that any counted later cancels what was typed
    if desk.serves("user_escapes") {
        hold(menu).escapes = Some(desk.user_escapes(-1).ok().flatten().map_or(0, |(n, _)| n));
    }
    let mut seq = match desk.inbox(-1) {
        Ok(Some((seq, _))) => seq,
        Ok(None) => return,                      // an agent without a menu to read
        Err(_) if over.load(Ordering::SeqCst) => return,    // over before it was read at all
        Err(e) => {
            (hold(menu).say)(&format!("cannot read the menu: {e}"));
            return;
        }
    };
    looking(menu);                               // beside: the start waits for nothing of it
    {
        let mut m = hold(menu);
        m.show_config(None);    // the settings at once (listening all the time or not), before what the network lists
        m.list_plan();
        let listed = match m.value("server", "url") {
            Ok(url) if !url.is_empty() => m.list_models("server"),     // its models, to pick from in the menu
            _ => Ok(()),
        };
        if let Err(e) = listed {
            (m.say)(&e.0);
        }
        m.show();
    }
    while !over.load(Ordering::SeqCst) {
        let (next, events) = match desk.inbox(seq) {
            Ok(Some(got)) => got,
            Ok(None) => return,
            Err(_) => {                          // the agent went away for a moment (a restart): read on
                std::thread::sleep(Duration::from_secs_f64(INBOX_AGAIN));
                continue;
            }
        };
        seq = next;
        for e in events {
            match e.get("kind").and_then(Value::as_str) {
                Some("update") => updating(menu),
                Some("retry") => retrying(menu),
                Some("configure") => {
                    let again = {
                        let mut m = hold(menu);
                        m.take(&e);
                        std::mem::take(&mut m.look_again)
                    };
                    if again {
                        looking(menu);           // check_updates turned on: the look of the day, if not made yet
                    }
                }
                _ => hold(menu).take(&e),
            }
        }
    }
}

/// The voice models fetched again once their download failed, as the window asks, on a thread of its own and one
/// fetch at a time: the menu's retry, which shows the download in the window as it goes. Once they are all here the
/// session starts again with them, as it does after an update, where this process can be replaced (elsewhere they are
/// heard from the next start); else why not is said.
fn retrying<P: Send + 'static>(menu: &Arc<Mutex<Providers<P>>>) {
    let retry = {
        let mut m = hold(menu);
        let Some(retry) = m.retry.clone() else { return };
        if m.retrying {
            return;
        }
        m.retrying = true;
        retry
    };
    let menu = menu.clone();
    let _ = std::thread::Builder::new().name("retry".into()).spawn(move || {
        let fetched = retry(crate::hearing::START_LOADS.load(std::sync::atomic::Ordering::SeqCst) == crate::hearing::TURNS);
        let mut m = hold(&menu);
        m.retrying = false;
        match fetched {
            Ok(()) if update::IN_PLACE => {
                (m.say)(&tr("Voice ready; restarting", &[]));
                update::start_again(update::program());
            }
            Ok(()) => (m.say)(&tr("Voice ready; restart Kalino to use it", &[])),
            Err(why) => (m.say)(&why),
        }
    });
}

/// Kalino updated from the menu as kalino update does it (update_now), on a thread of its own: the menu says what is
/// under way, then that this is the newest, or that the newer version is in place and the session starts again with
/// it (where this process can be replaced; elsewhere how to start it), or how the user updates it, or why not.
fn updating<P: Send + 'static>(menu: &Arc<Mutex<Providers<P>>>) {
    {
        let mut m = hold(menu);
        if m.updating {
            return;
        }
        m.updating = true;
        m.said_on_update(&update::asking_line(), "wait");
    }
    let menu = menu.clone();
    let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
        let done = update::update_now(&update::program(), &mut |line| hold(&menu).said_on_update(line, "wait"));
        let mut m = hold(&menu);
        m.updating = false;
        match done {
            Ok(Updated::Newest) => {
                m.newer.clear();
                m.said_on_update(&update::newest_line(), "ok");
            }
            Ok(Updated::Placed(version, next)) if update::IN_PLACE => {
                m.newer.clear();
                m.said_on_update(&tr("Updated to {version}; restarting", &[("version", &version)]), "ok");
                update::start_again(next);
            }
            Ok(Updated::Placed(version, _)) => {
                m.newer.clear();
                m.said_on_update(&tr("Kalino {version} is installed: quit Kalino, then run kalino in a new terminal",
                                     &[("version", &version)]), "ok");
            }
            Ok(Updated::Yours(version, _)) => {          // in a terminal, kalino update finds the tool, or names it
                m.newer = version;
                m.said_on_update(&tr("To update it, quit Kalino and run: {command}", &[("command", "kalino update")]),
                                 "error");
            }
            Err(why) => m.said_on_update(&update::not_updated_line(&why), "error"),
        }
    });
}

/// The daily look at the releases (update::daily) on a thread of its own, where the setting check_updates is on and no
/// look is under way: a later version than this one that it saw becomes the menu's newer one, which the window's
/// settings and the agent's menu name, unless an update under way has the last word. Nothing is said, whatever it
/// finds.
fn looking<P: Send + 'static>(menu: &Arc<Mutex<Providers<P>>>) {
    let (ask, file) = {
        let mut m = hold(menu);
        if m.looking || !m.looks() {
            return;
        }
        m.looking = true;
        (m.ask.clone(), m.looked_file.clone())
    };
    let looked = menu.clone();
    let begun = std::thread::Builder::new().name("update-look".into()).spawn(move || {
        let found = update::daily(&file, &update::today(), update::VERSION, &*ask);
        let mut m = hold(&looked);
        m.looking = false;
        match found {
            Some(version) if !m.updating && m.newer != version && m.looks() => {
                m.newer = version;
                m.show();
            }
            _ => {}
        }
    });
    if begun.is_err() {
        hold(menu).looking = false;
    }
}

/// The settings files looked at until `over`: the providers' (catch_up) and the others' (config_changed, then the
/// daily look where check_updates was turned on there), each taken when it changed.
fn follow<P: Clone + Send + 'static>(menu: &Arc<Mutex<Providers<P>>>, over: &AtomicBool) {
    let modified = |file: &Path| std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let mut seen = None;
    let mut config_seen = modified(&hold(menu).config_file);        // as the menu read it when it was made
    while !over.load(Ordering::SeqCst) {
        let (store, config_file) = {
            let m = hold(menu);
            (m.store.clone(), m.config_file.clone())
        };
        let now = modified(&store);
        if now != seen {
            seen = now;
            let mut m = hold(menu);
            if let Err(why) = m.catch_up() {
                (m.say)(&why.0);
            }
        }
        let now = modified(&config_file);
        if now != config_seen {
            config_seen = now;
            let mut m = hold(menu);
            if let Err(why) = m.config_changed() {
                (m.say)(&why.0);
            }
            let again = std::mem::take(&mut m.look_again);
            drop(m);
            if again {
                looking(menu);
            }
        }
        std::thread::sleep(Duration::from_secs_f64(FOLLOWS));
    }
}
