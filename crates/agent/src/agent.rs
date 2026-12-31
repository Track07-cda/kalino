//! The agent's HTTP API, the same as the Mac agent's (client/mac/Sources/KalinoCore/Agent.swift), so the core's client
//! (crates/desktop/src/agent.rs) drives either:
//!
//! ```text
//!     POST /run      {"action": {...}, "settle": true}  -> {"ok": true, "waited": s, "changed": bool, "grabs": n}
//!                    (with "shown": true, only until the action has shown: rest::Rest::shown;
//!                    "show": {...} puts the overlay up as the action starts, as POST /show does; "scrolled": n
//!                    in the answer where a scroll went n notches, less far than asked: action::MOST_NOTCHES)
//!                    {"watch": 2.0}                     a wait that ends as soon as the screen changes and rests
//!                    {"action": {...}, "look": true}     answers once the action has taken effect, with "look": the
//!                                                       screen as /observe gives it (with the list of controls where
//!                                                       the body has "elements": true)
//!                    an action whose target is a ref of the list that the last readings did not give answers
//!                    {"ok": false, "stale": true, "error"} (wire::stale)
//!     GET  /settled                                     -> {"moved": bool, ...} once the screen has come to rest
//!                                                          after the last look
//!     GET  /observe[?format=jpeg][&width=N][&elements=1] -> {"image", "format", "screen": [w, h], "scale",
//!                                                          "focused", "frontmost", "windows", "clock", "tz",
//!                                                          "display", "displays", "front_display"}
//!                                                       (with "elements" and "elements_partial" as /elements has
//!                                                       them): the display in use, its size and scale (display.rs)
//!     GET  /elements                                    -> {"elements": [...], "focused", "frontmost"
//!                                                          [, "elements_partial": true]}: the front window's controls,
//!                                                          each with a ref held across readings (controls::Refs),
//!                                                          where the desktop reads them (Desktop::reads_elements)
//!     GET  /observe?tiles=1&base=F[&check=1]            the picture as the squares that changed since picture F
//!                                                       (all of them when the agent no longer has F): the JSON, a
//!                                                       newline, then the squares as one PNG
//!     GET  /watch[?width=N][&check=1]                   the pictures pushed as they change (push.rs)
//!     GET  /mic[?played=1]                              the microphone, 16 kHz 16-bit little-endian samples; with
//!                                                       played, where /health has "played", stereo: left the
//!                                                       microphone, right what the computer plays (duplex.rs)
//!     GET  /inbox?after=N                               -> {"seq", "events"}: what the user did in the menu
//!     POST /signin   {"url", "port", "path"}            the page opened in the browser, its answer caught on
//!                                                       127.0.0.1:port and handed on through the inbox
//!     GET  /near?x=X&y=Y&reach=R[&budget=MS]           -> {"near": [{"role", "label", "frame"}], "ms"[, "partial"]}
//!                                                       what bears a name within R of (X, Y), read for no longer
//!                                                       than MS (controls::BUDGET, controls::PARTIAL); a reach whose
//!                                                       square covers the screen reads the focused window whole
//!                                                       (controls::covers), from (-1, -1) too (controls::NO_POINT)
//!     GET  /focus, /user?after=N, /esc?after=N, /health, /listen, /state; POST /listen, /show
//! ```
//!
//! Every point and box of the API is on one display, in its logical units from its top left, as its picture has them:
//! the display a request names ("display": its id, display::DISPLAY), else the one of the last reading. The agent maps
//! them to the desktop's and back here, for every desktop alike. Each reading shows the display in use (choose).

use crate::action::{Action, SCROLLED};
use crate::bridge;
use crate::controls::{budget_of, covers, BUDGET, ELEMENTS_PARTIAL};
use crate::desktop::Desktop;
use crate::display::{self, Display, DISPLAY, DISPLAYS, FOLLOW, FRONT_DISPLAY, ISLAND, SWITCH};
use crate::duplex;
use crate::frame::{changed_tiles, rgb_sum, strip, tile_grid, written, Frame, Region};
use crate::hand::{obj, Ear, Hand, MenuState, Update};
use crate::http::{Request, Response, Writer};
use crate::inbox::Inbox;
use crate::lang;
use crate::loudness::Loudness;
use crate::picture::{format_of, Format};
use crate::push::Viewer;
use crate::rest::{self, Eyes, Rest};
use crate::route;
use crate::sign_in::SignInCatch;
use crate::wire::{self, bad, base64, millis, monotonic, unable, Error, Json, PICTURES, SQUARES, STALE};
use serde_json::{json, Value};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const VERSION: &str = "0.1";

/// How long GET /user, /esc and /inbox hold a question for something to happen before they answer with nothing new,
/// in seconds.
pub const HELD: f64 = 20.0;

/// The routes every desktop serves, listed in /health: the core asks only the routes listed there (one it needs and
/// finds missing, it does without).
pub const ROUTES: [&str; 15] = [route::RUN, route::OBSERVE, route::WATCH, route::SETTLED, route::FOCUS, route::USER,
                                route::ESC, route::HEALTH, route::MIC, route::STATE, route::HEARS, route::LISTEN,
                                route::INBOX, route::SIGN_IN, route::SHOW];
/// Those a desktop that reads its controls (Desktop::reads_controls) serves besides.
pub const CONTROL_ROUTES: [&str; 2] = [route::ELEMENT, route::NEAR];

/// The screen still coming to rest after a look: once it has, the answer.
struct Resting {
    answer: Mutex<Option<Json>>,
    cond: Condvar,
}

impl Resting {
    fn finish(&self, a: Json) {
        *self.answer.lock().unwrap() = Some(a);
        self.cond.notify_all();
    }

    fn wait(&self, timeout: f64) -> Option<Json> {
        let g = self.answer.lock().unwrap();
        let (g, _) = self.cond.wait_timeout_while(g, Duration::from_secs_f64(timeout), |a| a.is_none()).unwrap();
        g.clone()
    }
}

/// What one action or reading at a time holds: the picture last sent in squares, and the next picture's number.
pub struct Work {
    sent: Option<(i64, Arc<Frame>)>,
    next_picture: i64,
}

#[derive(Default)]
struct State {
    resting: Option<Arc<Resting>>,
    seen: Option<(Arc<Frame>, usize)>,     // the screen as the last reading showed it, and the redraws it shows
    viewer: Option<Arc<Viewer>>,
}

/// How the host wants a picture: JPEG or PNG, shrunk to a width, or as the squares that changed since picture
/// `base`, with a sum to check them by, or pushed on the /watch stream.
#[derive(Default, Clone, Copy)]
pub struct PictureAsk {
    pub jpeg: bool,
    pub width: usize,
    pub tiles: bool,
    pub base: i64,
    pub check: bool,
    pub push: bool,
}

impl PictureAsk {
    pub fn from_query(r: &Request) -> PictureAsk {
        let n = |k: &str| r.q(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let f = |k: &str| r.q(k).map_or(false, wire::text_flag);
        PictureAsk { jpeg: r.q("format") == Some("jpeg"), width: n("width").max(0) as usize, tiles: f("tiles"),
                     base: n("base"), check: f("check"), push: f("push") }
    }

    pub fn from_body(b: &Json) -> PictureAsk {
        let n = |k: &str| wire::number(b.get(k)).unwrap_or(0.0) as i64;
        PictureAsk { jpeg: b.get("format").and_then(Value::as_str) == Some("jpeg"), width: n("width").max(0) as usize,
                     tiles: wire::flag(b.get("tiles")), base: n("base"), check: wire::flag(b.get("check")),
                     push: wire::flag(b.get("push")) }
    }
}

type Answer = (Json, Option<Vec<u8>>);

pub struct Agent {
    desktop: Arc<dyn Desktop>,
    pub hand: Hand,
    pub ear: Ear,
    /// How loud the microphone is, for Kalino's mark to move with.
    pub loudness: Loudness,
    /// What the user does in the menu, for the core (GET /inbox).
    pub inbox: Arc<Inbox>,
    catcher: SignInCatch,
    /// Called when what the tray icon shows may have changed (menu_state()), on the changer's thread.
    pub on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    shown: Mutex<(String, String, i64)>,  // the core's last status line (/show), its state id, the open /mic streams
    update: Mutex<Update>,                // the item that updates Kalino, as the core names it (/show's providers)
    eyes: Arc<Eyes>,                      // how the waits after an action see the screen
    work: Mutex<Work>,                    // one action or reading at a time, in the order they come
    state: Mutex<State>,
    /// the display of the last reading: what the waits watch, and what a request's points are on when it names none
    in_use: Mutex<Option<Display>>,
    /// the display the waits watch: the last reading's, or that of the action they follow
    watched: Arc<Mutex<Option<Display>>>,
    /// the display the host chose (switch_display), by its id: "" for the front window's
    chosen: Mutex<String>,
}

/// The displays as a reading finds them: all of them (ordered), the one it shows, and the front window's box.
struct Choice {
    list: Vec<Display>,
    shown: Display,
    front: Option<[f64; 4]>,
}

/// The main display of a desktop, or its first.
fn main_display(desktop: &dyn Desktop) -> Result<Display, Error> {
    let list = display::ordered(desktop.displays());
    list.iter().find(|d| d.main).or(list.first()).cloned().ok_or_else(|| Error::Unable("no display to show".into()))
}

/// An action's points (its own x and y, and each step's) moved from the display onto the desktop.
fn on_desktop(a: &Action, d: &Display) -> Action {
    let point = |args: &mut Json| {
        if let (Some(x), Some(y)) = (wire::number(args.get("x")), wire::number(args.get("y"))) {
            let (u, v) = d.on_desktop(x, y);
            args.insert("x".into(), json!(u));
            args.insert("y".into(), json!(v));
        }
    };
    let mut out = a.clone();
    point(&mut out.args);
    if let Some(Value::Array(steps)) = out.args.get_mut("steps") {
        for step in steps {
            if let Some(Value::Object(args)) = step.get_mut("args") {
                point(args);
            }
        }
    }
    out
}

/// The overlay's ring and box moved from the display onto the desktop.
fn shown_on_desktop(what: &Json, d: &Display) -> Json {
    let mut out = what.clone();
    if let Some(Value::Array(ring)) = out.get_mut("ring") {
        if let (Some(x), Some(y)) = (ring.first().and_then(Value::as_f64), ring.get(1).and_then(Value::as_f64)) {
            let (u, v) = d.on_desktop(x, y);
            *ring = vec![json!(u), json!(v)];
        }
    }
    if let Some(Value::Array(b)) = out.get_mut("box") {
        let n: Vec<f64> = b.iter().filter_map(Value::as_f64).collect();
        if n.len() == 4 {
            let (u, v) = d.on_desktop(n[0], n[1]);
            *b = vec![json!(u), json!(v), json!(n[2] * d.unit), json!(n[3] * d.unit)];
        }
    }
    out
}

/// The frames of a list of controls, or of what is near a point, as the display has them.
fn frames_on_display(list: &mut [Value], d: &Display) {
    for item in list {
        if let Some(Value::Object(f)) = item.get_mut("frame") {
            d.box_on_display(f);
        }
    }
}

/// Whether an action does nothing but switch the display shown or move Kalino's own island: no screen to wait for.
fn switching(a: Option<&Action>) -> bool {
    a.is_some_and(|a| a.steps().iter().all(|s| s.kind == SWITCH || s.kind == ISLAND))
}

fn not_found() -> Response {
    Response::Json(json!({"ok": false, "error": "not found"}), 404)
}

impl Agent {
    pub fn new(desktop: Arc<dyn Desktop>) -> Arc<Agent> {
        let start = (wire::epoch() * 1e6) as i64 ^ (std::process::id() as i64) << 20;
        let (screen, redraws) = (desktop.clone(), desktop.redraws());
        let watched: Arc<Mutex<Option<Display>>> = Arc::new(Mutex::new(None));
        let on_screen = watched.clone();
        let grab = move || {
            let on = on_screen.lock().unwrap().clone();
            screen.grab(&match on {
                Some(d) => d,
                None => main_display(screen.as_ref())?,
            })
        };
        let a = Arc::new(Agent {
            desktop,
            eyes: Arc::new(Eyes::new(Arc::new(grab), redraws)),
            hand: Hand::new(),
            ear: Ear::new(true, Box::new(monotonic)),
            loudness: Loudness::default(),
            inbox: Arc::new(Inbox::new()),
            catcher: SignInCatch::new(),
            on_change: Mutex::new(None),
            shown: Mutex::new((String::new(), String::new(), 0)),
            update: Mutex::default(),
            work: Mutex::new(Work { sent: None, next_picture: start.rem_euclid(1 << 30) + 1 }),
            state: Mutex::new(State::default()),
            in_use: Mutex::new(None),
            watched,
            chosen: Mutex::new(String::new()),
        });
        let weak = Arc::downgrade(&a);
        *a.ear.changed.lock().unwrap() = Some(Box::new(move || {
            if let Some(a) = weak.upgrade() {
                a.changed();
            }
        }));
        a
    }

    fn changed(&self) {
        let f = self.on_change.lock().unwrap().clone();
        if let Some(f) = f {
            f();
        }
    }

    /// What the tray icon shows (GET /state answers it too).
    pub fn menu_state(&self) -> MenuState {
        let (line, state, streams) = self.shown.lock().unwrap().clone();
        let mut s = MenuState::new(self.ear.listening(), self.ear.always(), streams > 0, &line, &state);
        s.update = self.update.lock().unwrap().clone();
        s
    }

    /// The core's status line from an overlay message, when it carries one (a subtitle or a conversation line does
    /// not); the item that updates Kalino from a providers message.
    fn remember(&self, what: &Json) {
        if let Some(update) = bridge::update(what) {
            let other = std::mem::replace(&mut *self.update.lock().unwrap(), update.clone()) != update;
            if other {
                self.changed();
            }
            return;
        }
        if !(what.contains_key("status") || what.contains_key("label") || what.is_empty()) {
            return;
        }
        let line: Vec<&str> = ["status", "label"].iter().filter_map(|k| what.get(*k).and_then(Value::as_str))
            .filter(|s| !s.is_empty()).collect();
        let state = what.get("state").and_then(Value::as_str).unwrap_or("").to_string();
        {
            let mut shown = self.shown.lock().unwrap();
            (shown.0, shown.1) = (lang::joined(&line), state);
        }
        self.changed();
    }

    fn streaming(&self, d: i64) {
        self.shown.lock().unwrap().2 += d;
        self.changed();
    }

    /// The displays now, and the one to show: the host's choice while it is connected, else the display of the front
    /// window, of the pointer, or the main one (display::choose); remembered as the display of the last reading. With
    /// one display, that one, the front window not looked for.
    fn choose(&self) -> Result<Choice, Error> {
        let list = display::ordered(self.desktop.displays());
        let front = if list.len() > 1 { self.desktop.front() } else { None };
        let chosen = self.chosen.lock().unwrap().clone();
        let shown = display::choose(&list, &chosen, front, self.desktop.pointer()).cloned()
            .ok_or_else(|| Error::Unable("no display to show".into()))?;
        *self.in_use.lock().unwrap() = Some(shown.clone());
        Ok(Choice { list, shown, front })
    }

    /// The display a request's points are on: the one it names by its id, as it is now; else the one of the last
    /// reading (the one to show, before any).
    fn display_named(&self, id: &str) -> Result<Display, Error> {
        if !id.is_empty() {
            return self.desktop.displays().into_iter().find(|d| d.id == id)
                .ok_or_else(|| Error::Unable(format!("display {id} is not connected now")));
        }
        let last = self.in_use.lock().unwrap().clone();
        match last {
            // as it is now: its place or size may have changed; gone, the points read on it go nowhere
            Some(d) => self.desktop.displays().into_iter().find(|now| now.id == d.id)
                .ok_or_else(|| Error::Unable("the display of the last look is not connected now; observe again".into())),
            None => Ok(self.choose()?.shown),
        }
    }

    /// What to show and the display it goes on: the one its points are on (display_named); that one gone, the one to
    /// show now, with no point of the display gone drawn on it (its ring or box), so words and states still show.
    fn shown_on(&self, what: Json) -> Result<(Json, Display), Error> {
        match self.display_named(what.get(DISPLAY).and_then(Value::as_str).unwrap_or("")) {
            Ok(on) => Ok((what, on)),
            Err(Error::Unable(_)) => {
                let mut what = what;
                what.remove("ring");
                what.remove("box");
                Ok((what, self.choose()?.shown))
            }
            Err(e) => Err(e),
        }
    }

    /// The display shown from the next reading on: the one numbered `n` (from 1, as a reading lists them), or with
    /// display::FOLLOW the front window's.
    fn switch(&self, step: &Action) -> Result<(), Error> {
        let n = step.int(DISPLAY).unwrap_or(-1);
        let list = display::ordered(self.desktop.displays());
        let id = match n {
            FOLLOW => String::new(),
            n if n >= 1 && n as usize <= list.len() => list[n as usize - 1].id.clone(),
            n => return unable(format!("there is no display {n}: the computer has {} (from 1)", list.len())),
        };
        *self.chosen.lock().unwrap() = id;
        Ok(())
    }

    pub fn handle(self: &Arc<Self>, req: Request) -> Response {
        match self.route(req) {
            Ok(r) => r,
            Err(Error::Bad(why)) => Response::Json(json!({"ok": false, "error": why}), 400),
            Err(Error::Unable(why)) => Response::ok(json!({"ok": false, "error": why})),
            Err(Error::Stale(why)) => Response::ok(json!({"ok": false, STALE: true, "error": why})),
        }
    }

    /// The routes served here, as "METHOD /path".
    fn routes(&self) -> Vec<&'static str> {
        let controls: &[&str] = if self.desktop.reads_controls() { &CONTROL_ROUTES } else { &[] };
        let list: &[&str] = if self.desktop.reads_elements() { &[route::ELEMENTS] } else { &[] };
        ROUTES.iter().chain(controls).chain(list).copied().collect()
    }

    fn route(self: &Arc<Self>, req: Request) -> Result<Response, Error> {
        let after = |r: &Request| r.q("after").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let asked = format!("{} {}", req.method, req.path);
        Ok(match asked.as_str() {
            route::RUN => answer(self.run(wire::decode(&req.body)?)?),
            route::OBSERVE => {
                let mut work = self.work.lock().unwrap();
                let elements = req.q("elements").map_or(false, wire::text_flag);
                let generation = self.desktop.generation();
                let result = self.reading(&mut work, None, PictureAsk::from_query(&req), elements)?;
                self.desktop.observed(generation);
                answer(result)
            }
            route::ELEMENTS if !self.desktop.reads_elements() => not_found(),
            route::ELEMENTS => {
                let _work = self.work.lock().unwrap();
                let on = self.display_named("")?;
                let mut out = Json::new();
                let (mut list, cut) = self.desktop.elements();
                frames_on_display(&mut list, &on);
                put_list(&mut out, (list, cut));
                let (window, app) = self.desktop.focus();
                out.insert("focused".into(), json!(window));
                out.insert("frontmost".into(), json!(app));
                Response::ok(Value::Object(out))
            }
            route::NEAR | route::ELEMENT if !self.desktop.reads_controls() => not_found(),
            route::NEAR => {
                let number = |k, least| req.q(k).and_then(|s| s.parse::<i32>().ok()).filter(|n| *n >= least)
                    .ok_or_else(|| Error::Bad("expected whole numbers x and y, and a nonnegative reach".into()));
                let (x, y, reach) = (number("x", i32::MIN)?, number("y", i32::MIN)?, number("reach", 0)?);
                let on = self.display_named(req.q(DISPLAY).unwrap_or(""))?;
                let (w, h) = on.size();
                let whole = covers(x.into(), y.into(), reach.into(), w, h);
                let (u, v) = on.on_desktop(x.into(), y.into());
                let far = (f64::from(reach) * on.unit).round() as i32;
                match self.desktop.near(u.round() as i32, v.round() as i32, far, budget_of(req.q(BUDGET)), whole) {
                    Some(mut found) => {
                        if let Some(Value::Array(list)) = found.get_mut("near") {
                            frames_on_display(list, &on);
                        }
                        Response::ok(found)
                    }
                    None => not_found(),
                }
            }
            route::ELEMENT => {
                let coord = |k| req.q(k).and_then(|s| s.parse::<i32>().ok())
                    .ok_or_else(|| Error::Bad("expected x and y".into()));
                let (x, y) = (coord("x")?, coord("y")?);
                let (u, v) = self.display_named(req.q(DISPLAY).unwrap_or(""))?.on_desktop(x.into(), y.into());
                match self.desktop.element_at(u.round() as i32, v.round() as i32) {
                    Some(v) => Response::ok(v),
                    None => not_found(),
                }
            }
            route::WATCH => self.watch(&req)?,
            route::SETTLED => Response::ok(Value::Object(self.rested())),
            route::FOCUS => {
                let (window, app) = {
                    let _work = self.work.lock().unwrap();
                    self.desktop.focus()
                };
                Response::ok(json!({"window": window, "app": app}))
            }
            route::USER => Response::ok(Value::Object(self.hand.wait(after(&req), HELD))),
            route::ESC => Response::ok(Value::Object(self.hand.wait_escapes(after(&req), HELD))),
            route::HEALTH => {
                let mut h = obj(json!({"ok": true, "version": VERSION, "redraws": self.desktop.redraws().is_some(),
                                        "mic": self.desktop.has_microphone(), "played": self.desktop.has_playing(),
                                        "routes": self.routes(),
                                        DISPLAYS: display::ordered(self.desktop.displays()).iter().map(Display::json)
                                            .collect::<Vec<_>>()}));
                h.extend(self.desktop.health());
                Response::ok(Value::Object(h))
            }
            route::MIC => {
                if !self.desktop.has_microphone() {
                    return Ok(Response::Json(json!({"ok": false, "error": "no microphone"}), 404));
                }
                let me = self.clone();
                let both = req.q("played").map_or(false, wire::text_flag) && self.desktop.has_playing();
                let kind = if both { "audio/L16; rate=16000; channels=2" } else { "audio/L16; rate=16000; channels=1" };
                Response::Stream(kind, Box::new(move |write: Writer| {
                    me.streaming(1);
                    let mut take = |piece: &[u8]| {
                        me.loudness.put(piece, if both { 2 } else { 1 });
                        write(&me.ear.pass(piece))
                    };
                    let _ = if both { duplex::stream(&me.desktop, &mut take) } else { me.desktop.microphone(&mut take) };
                    me.loudness.end();
                    me.streaming(-1);
                }))
            }
            route::STATE => Response::ok(Value::Object(self.menu_state().dict())),
            route::HEARS => Response::ok(Value::Object(self.ear.state())),
            route::LISTEN => {
                let body = wire::decode(&req.body)?;
                let on = wire::flag(body.get("on"));
                match wire::number(body.get("unless_within")) {
                    Some(within) if !on => self.ear.stop_unless_asked_within(within),
                    _ => self.ear.set_listening(on),
                }
                Response::ok(Value::Object(self.ear.state()))
            }
            route::INBOX => {
                let after = req.q("after").and_then(|v| v.parse::<i64>().ok()).unwrap_or(-1);
                Response::ok(Value::Object(self.inbox.wait(after, HELD)))
            }
            route::SIGN_IN => {
                let body = wire::decode(&req.body)?;
                let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let (url, path) = (text("url"), text("path"));
                let port = wire::number(body.get("port")).unwrap_or(0.0);
                if !url.starts_with("https://") || !(1024.0..=65535.0).contains(&port) || !path.starts_with('/') {
                    return bad("a sign-in needs an https url, a port from 1024 up and a path");
                }
                self.catcher.listen(port as u16, &path, self.inbox.clone())?;
                if !self.desktop.open(&url) {
                    return wire::unable("cannot open the sign-in page");
                }
                Response::ok(json!({"ok": true}))
            }
            route::SHOW => {
                let what = wire::decode(&req.body)?;
                if let Some(voice) = what.get("voice") {
                    self.loudness.heed(wire::flag(Some(voice)));
                } else {
                    self.remember(&what);
                    let (what, on) = self.shown_on(what)?;
                    self.desktop.show(&shown_on_desktop(&what, &on), &on);
                }
                Response::ok(json!({"ok": true}))
            }
            _ => not_found(),
        })
    }

    fn watch(self: &Arc<Self>, req: &Request) -> Result<Response, Error> {
        let width = req.q("width").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        let v = Arc::new(Viewer::new(width, req.q("check").map_or(false, wire::text_flag)));
        {
            let mut work = self.work.lock().unwrap();
            self.push(&mut work, &v, true)?;       // the whole picture first, so the host starts from it
        }
        {
            let mut s = self.state.lock().unwrap();
            if let Some(old) = s.viewer.replace(v.clone()) {
                old.close();
            }
        }
        let (me, pv) = (self.clone(), v.clone());
        std::thread::spawn(move || me.pushing(pv));
        let me = self.clone();
        Ok(Response::Stream(PICTURES, Box::new(move |write: Writer| {
            while v.open() {
                if let Some(m) = v.take(5.0) {
                    let ok = write(&m);
                    v.done();
                    if !ok {
                        break;
                    }
                } else if !write(&[0, 0, 0, 0]) {     // a heartbeat: finds a host that has gone away
                    break;
                }
            }
            v.close();
            let mut s = me.state.lock().unwrap();
            if s.viewer.as_ref().map_or(false, |x| Arc::ptr_eq(x, &v)) {
                s.viewer = None;
            }
        })))
    }

    fn redraw_count(&self) -> usize {
        self.desktop.redraws().map_or(0, |r| r.now().0)
    }

    /// The box of a display busy on its own (a video playing), just before an action.
    fn busy(&self, on: &Display) -> Result<Option<Region>, Error> {
        self.eyes.set_quiet(self.desktop.quiet(on));
        self.eyes.busy()
    }

    /// The screen for the host: the picture of the display in use, its size, the windows, the focus and the clock, and
    /// the displays. `shot`: a picture already taken, of the display it names, which is shown when that is still the
    /// one in use. Called holding `work`.
    fn reading(&self, work: &mut Work, shot: Option<(Arc<Frame>, usize, Display)>, ask: PictureAsk, elements: bool)
        -> Result<Answer, Error> {
        let t0 = monotonic();
        let choice = self.choose()?;
        let (frame, shows, on) = match shot {
            Some((f, n, d)) if d.id == choice.shown.id => (f, n, d),
            _ => {
                let count = self.redraw_count();
                (Arc::new(self.desktop.grab(&choice.shown)?), count, choice.shown.clone())
            }
        };
        *self.in_use.lock().unwrap() = Some(on.clone());
        *self.watched.lock().unwrap() = Some(on.clone());
        // the list read while the picture is made: the answer waits for the longer of the two
        let listing = elements.then(|| {
            let desktop = self.desktop.clone();
            std::thread::spawn(move || desktop.elements())
        });
        let pictured = (|| -> Result<(Json, Option<Vec<u8>>), Error> {
            self.state.lock().unwrap().seen = Some((frame.clone(), shows));
            let picture = Arc::new(self.desktop.composed(&frame, &on, ask.width)?);
            let viewer = if ask.tiles && ask.push { self.watching(ask.width) } else { None };
            Ok(if let Some(v) = viewer {
                let base = work.sent.as_ref().map_or(0, |s| s.0);
                let (head, bytes) = self.squares(work, &picture, base, v.check)?;
                v.send(&head, &bytes);
                (obj(json!({"pushed": true, "frame": head["frame"]})), None)
            } else if ask.tiles {
                let (head, bytes) = self.squares(work, &picture, ask.base, ask.check)?;
                (head, Some(bytes))
            } else {
                (self.whole(&picture, ask.jpeg)?, None)
            })
        })();
        // the list read to its end however the picture went: no other reading of the controls meanwhile
        let listed = listing.map(|h| h.join().unwrap_or_default());
        let (mut out, strip) = pictured?;
        let t1 = monotonic();
        let (w, h) = on.size();
        let (focused, frontmost) = self.desktop.focus();
        let mut windows = self.desktop.windows();
        for w in windows.iter_mut() {
            if let Value::Object(b) = w {
                on.box_on_display(b);
            }
        }
        let front = match choice.list.as_slice() {
            [one] => one.id.clone(),
            all => choice.front.and_then(|f| display::holding(all, f)).map_or(String::new(), |d| d.id.clone()),
        };
        let more = json!({"screen": [w, h], "scale": on.scale, "focused": focused, "frontmost": frontmost,
                          "windows": windows, "picture_ms": millis(t1 - t0),
                          "clock": wire::wall_clock(), "tz": wire::time_zone(), DISPLAY: on.id,
                          DISPLAYS: choice.list.iter().map(Display::json).collect::<Vec<_>>(), FRONT_DISPLAY: front});
        for (k, v) in obj(more) {
            out.entry(k).or_insert(v);
        }
        if let Some((mut list, cut)) = listed {
            frames_on_display(&mut list, &on);
            put_list(&mut out, (list, cut));
        }
        out.insert("ms".into(), json!(millis(monotonic() - t0)));
        Ok((out, strip))
    }


    /// The whole picture as JPEG or PNG, base64 in the JSON.
    fn whole(&self, picture: &Frame, jpeg: bool) -> Result<Json, Error> {
        let image = self.desktop.encode(picture, if jpeg { Format::Jpeg } else { Format::Png })?;
        Ok(obj(json!({"image": base64(&image), "format": format_of(&image)})))
    }

    /// The squares of the picture that changed since picture `base` (all of them when that is not the one last
    /// sent, or is of another size), written in bands on several cores at once, with each band's length in
    /// "parts". None changed: the picture is the one sent, under its number. Called holding `work`.
    fn squares(&self, work: &mut Work, picture: &Arc<Frame>, base: i64, check: bool) -> Result<(Json, Vec<u8>), Error> {
        let size = json!([picture.width, picture.height]);
        let mut tiles = None;
        if let Some((id, sent)) = &work.sent {
            if *id == base && sent.width == picture.width && sent.height == picture.height {
                let t = changed_tiles(sent, picture, picture.whole());
                if t.is_empty() {
                    let mut head = obj(json!({"frame": base, "base": base, "format": "png", "tiles": [], "size": size}));
                    if check {
                        head.insert("sum".into(), json!(rgb_sum(picture)));
                    }
                    return Ok((head, Vec::new()));
                }
                tiles = Some(t);
            }
        }
        let (columns, rows) = tile_grid(picture.width, picture.height);
        let these = tiles.clone().unwrap_or_else(|| (0..columns * rows).collect());
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let desktop = &self.desktop;
        let (bytes, parts) = written(&strip(picture, &these), cores, &|b: &Frame| desktop.encode(b, Format::Png))?;
        let id = work.next_picture;
        work.next_picture += 1;
        work.sent = Some((id, picture.clone()));
        let mut head = obj(json!({"frame": id, "base": if tiles.is_none() { 0 } else { base }, "format": format_of(&bytes),
                                  "parts": parts, "size": size}));
        head.insert("tiles".into(), tiles.map_or(json!("all"), |t| json!(t)));
        if check {
            head.insert("sum".into(), json!(rgb_sum(picture)));
        }
        Ok((head, bytes))
    }

    /// The host watching, when it takes pictures of this width.
    fn watching(&self, width: usize) -> Option<Arc<Viewer>> {
        let s = self.state.lock().unwrap();
        s.viewer.as_ref().filter(|v| v.open() && v.width == width).cloned()
    }

    /// The screen now, pushed to a watching host as the squares that changed (every square with `all`); nothing
    /// when none did. Called holding `work`.
    fn push(&self, work: &mut Work, v: &Viewer, all: bool) -> Result<(), Error> {
        let on = self.display_named("")?;
        let picture = Arc::new(self.desktop.composed(&self.desktop.grab(&on)?, &on, v.width)?);
        let base = if all { 0 } else { work.sent.as_ref().map_or(0, |s| s.0) };
        let (head, bytes) = self.squares(work, &picture, base, v.check)?;
        if all || head["tiles"].as_array().map_or(false, |t| !t.is_empty()) {
            v.send(&head, &bytes);
        }
        Ok(())
    }

    /// While a host watches: each time the screen is redrawn and then holds still for rest::LOOK_REST (or has gone
    /// on being redrawn for rest::PUSH_EVERY), the squares that changed go to it, once the last picture is through.
    /// Without redraws the screen is looked at every rest::PUSH_EVERY.
    fn pushing(self: Arc<Self>, v: Arc<Viewer>) {
        let mut count = self.redraw_count();
        while v.open() {
            if let Some(redraws) = self.desktop.redraws() {
                if redraws.now().0 == count {
                    redraws.wait(count, 1.0);
                    continue;
                }
                let first = monotonic();
                while v.open() {
                    let (c, at) = redraws.now();
                    let t = monotonic();
                    if t - at >= rest::LOOK_REST || t - first >= rest::PUSH_EVERY {
                        count = c;
                        break;
                    }
                    redraws.wait(c, (at + rest::LOOK_REST).min(first + rest::PUSH_EVERY) - t);
                }
            } else {
                std::thread::sleep(Duration::from_secs_f64(rest::PUSH_EVERY));
            }
            v.drained(5.0);
            if !v.open() || !self.watching(v.width).map_or(false, |w| Arc::ptr_eq(&w, &v)) {
                return;
            }
            let mut work = self.work.lock().unwrap();
            let _ = self.push(&mut work, &v, false);
        }
    }

    /// Run an action's steps in order, its points on the display `on`: a wait inside a seq is a pause, and a switch of
    /// display has the readings after it show another. The user's hand or keys stop them (check_input), and an action
    /// whose keys are for a window (Action.window) runs only with that window in front: else nothing more of it runs
    /// (window_changed; a window that came up between the host's look and the keys, the review of 12-25).
    fn perform(&self, a: &Action, on: &Display, generation: u64) -> Result<(), Error> {
        for step in on_desktop(a, on).steps() {
            self.desktop.check_input(generation)?;
            if !a.window.is_empty() {
                let (front, _) = self.desktop.focus();
                if front != a.window {
                    return Err(Error::Unable(format!("window_changed: the keys are for {}, and {front} is in front",
                                                     a.window)));
                }
            }
            if step.kind == "wait" {
                let seconds = step.number("seconds").filter(|n| n.is_finite()).unwrap_or(0.0);
                let end = std::time::Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 60.0));
                while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
                    std::thread::sleep(left.min(Duration::from_millis(20)));
                    self.desktop.check_input(generation)?;
                }
            } else if step.kind == SWITCH {
                self.switch(&step)?;
            } else {
                self.desktop.perform(&step)?;
            }
        }
        Ok(())
    }

    fn run(self: &Arc<Self>, req: Json) -> Result<Answer, Error> {
        if req.contains_key("code") {
            return bad("send a structured action");
        }
        let generation = self.desktop.generation();
        let watch = wire::number(req.get("watch")).unwrap_or(0.0);
        if !watch.is_finite() || watch < 0.0 || watch > 3600.0 {
            return bad("invalid watch duration");
        }
        let action = match req.get("action") {
            Some(v) if !v.is_null() => Some(Action::from_json(v)?),
            _ => None,
        };
        if action.as_ref().map_or(false, |a| a.kind == "wait") {
            return bad(r#"a wait is {"watch": seconds}"#);
        }
        let on = self.display_named(action.as_ref().map_or("", |a| a.display.as_str()))?;
        if let Some(Value::Object(show)) = req.get("show") {   // the overlay goes up as the action starts, in one call
            self.desktop.show(&shown_on_desktop(show, &on), &on);
        }
        let mut work = self.work.lock().unwrap();
        self.rested();                                        // a screen still coming to rest after a look ends first
        *self.watched.lock().unwrap() = Some(on.clone());     // what the waits after it watch
        if wire::flag(req.get("look")) && watch == 0.0 {
            let elements = wire::flag(req.get("elements"));
            let ask = PictureAsk::from_body(&req);
            return self.act_and_look(&mut work, action.as_ref(), &on, ask, elements, generation);
        }
        if switching(action.as_ref()) {                       // the screen stays as it is: the next reading shows it
            self.perform(action.as_ref().unwrap(), &on, generation)?;
            return Ok((obj(json!({"ok": true, "waited": 0.0, "changed": true})), None));
        }
        let settle = wire::flag(req.get("settle"));
        let shown = wire::flag(req.get("shown"));
        let last = self.state.lock().unwrap().seen.clone();
        let busy = if settle || watch > 0.0 { self.busy(&on)? } else { None };
        let before = match last {
            Some(seen) if watch > 0.0 => Some(seen),          // a wait runs from the picture the model decided on
            _ if settle || watch > 0.0 => {
                let count = self.redraw_count();
                Some((Arc::new(self.desktop.grab(&on)?), count))
            }
            _ => None,
        };
        if let Some(a) = &action {
            self.perform(a, &on, generation)?;
        }
        let mut out = obj(json!({"ok": true, "waited": 0.0, "changed": false}));
        if let Some(went) = action.as_ref().and_then(Action::cut_short) {
            out.insert(SCROLLED.into(), json!(went));
        }
        if let Some((frame, count)) = before {
            let mut r = Rest::new(frame, count, busy, self.eyes.clone());
            let waited = if watch > 0.0 {
                r.until(rest::REST, watch, watch + rest::LONGEST)?
            } else if shown {
                r.shown()?
            } else {
                r.until(rest::REST, rest::NO_CHANGE, rest::LONGEST)?
            };
            out.insert("waited".into(), json!(waited));
            out.insert("changed".into(), json!(r.changed));
            out.insert("grabs".into(), json!(r.grabs));
        }
        Ok((out, None))
    }

    /// Run an action and look at the screen as soon as it has taken effect: once it has changed and held still for
    /// rest::LOOK_REST, or not changed for rest::LOOK_NO_CHANGE. A thread goes on watching until the screen comes
    /// to rest, and /settled says whether it moved on from the look. Called holding `work`.
    fn act_and_look(self: &Arc<Self>, work: &mut Work, action: Option<&Action>, on: &Display, ask: PictureAsk,
                    elements: bool, generation: u64) -> Result<Answer, Error> {
        let t0 = monotonic();
        if switching(action) {                                // nothing to wait for: the reading shows the display
            self.perform(action.unwrap(), on, generation)?;
            let resting = Arc::new(Resting { answer: Mutex::new(None), cond: Condvar::new() });
            resting.finish(obj(json!({"moved": false, "waited": 0.0, "changed": false})));
            self.state.lock().unwrap().resting = Some(resting);
            let (reading, strip) = self.reading(work, None, ask, elements)?;
            let out = obj(json!({"ok": true, "waited": 0.0, "changed": true, "grabs": 1, "look": reading,
                                 "phases": {"before": 0.0, "act": millis(monotonic() - t0)}}));
            return Ok((out, strip));
        }
        let busy = self.busy(on)?;
        let count = self.redraw_count();
        let before = Arc::new(self.desktop.grab(on)?);
        let t1 = monotonic();
        if let Some(a) = action {
            self.perform(a, on, generation)?;
        }
        let t2 = monotonic();
        let mut r = Rest::new(before, count, busy, self.eyes.clone());
        let waited = r.until(rest::LOOK_REST, rest::LOOK_NO_CHANGE, rest::LONGEST)?;
        let look = r.latest.clone();                          // small changes too: a ticked box, a digit typed
        let (grabs, was_changed) = (r.grabs, r.changed);
        let (reading, strip) = self.reading(work, Some((look.clone(), r.seen, on.clone())), ask, elements)?;
        let resting = Arc::new(Resting { answer: Mutex::new(None), cond: Condvar::new() });
        self.state.lock().unwrap().resting = Some(resting.clone());
        std::thread::spawn(move || {
            let answer = match r.until(rest::REST, rest::AFTER_LOOK_NO_CHANGE, rest::LONGEST) {
                Ok(more) => json!({"moved": r.moved_from(&look), "waited": more,
                                   "changed": r.changed, "grabs": r.grabs}),
                Err(_) => json!({"moved": true, "waited": 0.0, "changed": true}),
            };
            resting.finish(obj(answer));
        });
        let mut out = obj(json!({"ok": true, "waited": waited, "changed": was_changed, "grabs": grabs, "look": reading,
                                 "phases": {"before": millis(t1 - t0), "act": millis(t2 - t1)}}));
        if let Some(went) = action.and_then(Action::cut_short) {
            out.insert(SCROLLED.into(), json!(went));
        }
        Ok((out, strip))
    }

    /// The answer for the last look, once its screen has come to rest (at once when there is none).
    fn rested(&self) -> Json {
        let r = self.state.lock().unwrap().resting.clone();
        r.and_then(|r| r.wait(10.0)).unwrap_or_else(|| obj(json!({"moved": false, "waited": 0.0, "changed": false})))
    }
}

/// An answer carrying squares goes as its JSON, a newline and the squares' bytes as they are, with no base64; any
/// other as JSON.
fn answer((d, strip): Answer) -> Response {
    match strip {
        Some(bytes) => {
            let mut body = wire::encode(&Value::Object(d));
            body.push(b'\n');
            body.extend(bytes);
            Response::Bytes(SQUARES, body)
        }
        None => Response::ok(Value::Object(d)),
    }
}

/// The list of the front window's controls (Desktop::elements) put in an answer: "elements", and "elements_partial"
/// where it was cut short.
fn put_list(out: &mut Json, (list, cut): (Vec<Value>, bool)) {
    out.insert("elements".into(), Value::Array(list));
    if cut {
        out.insert(ELEMENTS_PARTIAL.into(), json!(true));
    }
}
