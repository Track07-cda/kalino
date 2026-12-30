//! XI2 raw events remain visible during grabs. Match our XTEST requests by serial, not a blind time window.
use crate::keymap::{Lent, KEPT};
use crate::screen::{err, whose};
use kalino_agent_core::{
    agent::Agent,
    wire::{monotonic, unable, Error},
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        xinput::{self, ConnectionExt as _, XIEventMask as Mask},
        xproto::*,
        xtest::ConnectionExt as _,
        Event,
    },
    rust_connection::RustConnection,
};

#[derive(Default)]
struct State {
    expected: Vec<(u16, u8, u8)>,
    held: Vec<(u8, u8)>,
}

/// Requests of ours the server may run before an event we faked, whose serial it then carries.
const OWN_SERIALS: u16 = 64;

pub struct Control {
    pub x: RustConnection,
    root: u32,
    state: Mutex<State>,
    pub action: Mutex<Lent>, // held for the length of an action: one at a time, and none under way as the agent ends
    pub generation: AtomicU64,
    pub observed: AtomicU64,
    escape: u8,
    window: AtomicU32,       // the agent's own window as the screen has it (its frame), while it shows
    over: AtomicBool,        // the user's pointer is over it
    pid: u32,                // the atom a window's process is told by (_NET_WM_PID)
    own: Mutex<Option<(Instant, Vec<Window>)>>,  // the agent's own windows on the screen (the island's among them)
}

/// How long a reading of the agent's own windows stands.
const OWN_FRESH: Duration = Duration::from_secs(1);

impl Control {
    pub fn open() -> Result<Arc<Self>, Error> {
        let (x, i) = x11rb::connect(None).map_err(err)?;
        let root = x.setup().roots[i].root;
        x.xtest_get_version(2, 2)
            .map_err(err)?
            .reply()
            .map_err(err)?;
        x.xinput_xi_query_version(2, 1)
            .map_err(err)?
            .reply()
            .map_err(err)?;
        let mask = Mask::RAW_KEY_PRESS | Mask::RAW_BUTTON_PRESS | Mask::RAW_MOTION;
        x.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: xinput::Device::ALL_MASTER.into(),
                mask: vec![mask],
            }],
        )
        .map_err(err)?
        .check()
        .map_err(err)?;
        let lo = x.setup().min_keycode;
        let map = x
            .get_keyboard_mapping(lo, x.setup().max_keycode - lo + 1)
            .map_err(err)?
            .reply()
            .map_err(err)?;
        let escape = map
            .keysyms
            .chunks(map.keysyms_per_keycode as usize)
            .position(|row| row[0] == xkeysym::key::Escape)
            .ok_or_else(|| err("no Escape key"))? as u8
            + lo;
        let pid = x.intern_atom(false, b"_NET_WM_PID").map_err(err)?.reply().map_err(err)?.atom;
        Ok(Arc::new(Self {
            x,
            root,
            state: Mutex::default(),
            action: Mutex::default(),
            generation: AtomicU64::new(0),
            observed: AtomicU64::new(0),
            escape,
            window: AtomicU32::new(x11rb::NONE),
            over: AtomicBool::new(false),
            pid,
            own: Mutex::new(None),
        }))
    }
    pub fn check(&self) -> Result<(), Error> {
        if self.generation.load(SeqCst) != self.observed.load(SeqCst) {
            return unable("user took over; observe again");
        }
        Ok(())
    }
    pub fn send(&self, kind: u8, key: u8, x: i16, y: i16) -> Result<(), Error> {
        let mut s = self.state.lock().unwrap();
        self.check()?;
        let request = self
            .x
            .xtest_fake_input(kind, key, 0, self.root, x, y, 0)
            .map_err(err)?;
        if matches!(
            kind,
            KEY_PRESS_EVENT | BUTTON_PRESS_EVENT | MOTION_NOTIFY_EVENT
        ) {
            if s.expected.len() > 128 {
                s.expected.remove(0);
            }
            s.expected
                .push((request.sequence_number() as u16, kind, key));
        }
        request.check().map_err(err)?;
        match kind {
            KEY_PRESS_EVENT | BUTTON_PRESS_EVENT => {
                if !s.held.contains(&(kind, key)) {
                    s.held.push((kind, key))
                }
            }
            KEY_RELEASE_EVENT | BUTTON_RELEASE_EVENT => s.held.retain(|v| *v != (kind - 1, key)),
            _ => (),
        }
        Ok(())
    }
    fn release(&self, s: &mut State) {
        for (kind, key) in s.held.drain(..).rev() {
            let _ = self
                .x
                .xtest_fake_input(kind + 1, key, 0, self.root, 0, 0, 0);
        }
        let _ = self.x.flush();
    }
    pub fn release_all(&self) {
        self.release(&mut self.state.lock().unwrap());
    }
    pub fn give_keys_back_later(self: &Arc<Self>) {
        let control = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(KEPT);
            control.action.lock().unwrap().give_back(&control.x, KEPT);
        });
    }
    /// Whether the keyboard is the agent's own window's: the window with the input focus is this process's
    /// (screen::whose). A focus that follows the pointer (PointerRoot) is no window's.
    fn typed_in(&self) -> bool {
        let Some(focus) = self.x.get_input_focus().ok().and_then(|c| c.reply().ok()) else { return false };
        let (w, pointer_root) = (focus.focus, 1);
        w != x11rb::NONE && w != pointer_root && w != self.root
            && whose(&self.x, self.pid, &[w])[0] == Some(std::process::id())
    }
    /// The agent's own windows on the screen, its window and its island: the root's children of this process.
    fn own_windows(&self) -> Vec<Window> {
        let mut kept = self.own.lock().unwrap();
        if let Some((_, own)) = kept.as_ref().filter(|(at, _)| at.elapsed() < OWN_FRESH) {
            return own.clone();
        }
        let tops = self.x.query_tree(self.root).ok().and_then(|c| c.reply().ok()).map(|t| t.children).unwrap_or_default();
        let me = Some(std::process::id());
        let own: Vec<Window> = tops.iter().zip(whose(&self.x, self.pid, &tops)).filter(|(_, p)| *p == me)
            .map(|(&w, _)| w).collect();
        *kept = Some((Instant::now(), own.clone()));
        own
    }
    /// Whether the pointer is over one of the agent's own windows now, `but` aside (the one its crossings tell of).
    fn on_own(&self, but: Window) -> bool {
        let under = self.x.query_pointer(self.root).ok().and_then(|c| c.reply().ok()).map(|p| p.child);
        under.is_some_and(|w| w != x11rb::NONE && w != but && self.own_windows().contains(&w))
    }
    // Select crossings of the agent's own window (its frame, Screen::own) on the raw input connection: the user's
    // pointer there takes nothing over. The server orders them with button presses and respects the temporary
    // click-through shape.
    pub fn watch_window(&self, id: Window) -> Result<(), x11rb::errors::ReplyError> {
        if self.window.swap(id, SeqCst) == id {
            return Ok(());
        }
        self.x
            .change_window_attributes(
                id,
                &ChangeWindowAttributesAux::new().event_mask(
                    EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW | EventMask::STRUCTURE_NOTIFY,
                ),
            )?
            .check()?;
        // a window that came up under the pointer: no crossing tells of it
        let under = self.x.query_pointer(self.root)?.reply()?;
        self.over.store(under.child == id, SeqCst);
        Ok(())
    }
    pub fn watch(self: Arc<Self>, agent: Arc<Agent>) {
        use signal_hook::{
            consts::{SIGHUP, SIGINT, SIGTERM},
            iterator::Signals,
        };
        let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP])
            .unwrap_or_else(|e| kalino_agent_core::launch::fail(&e.to_string()));
        let control = self.clone();
        std::thread::spawn(move || {
            if signals.forever().next().is_some() {
                control.generation.fetch_add(1, SeqCst);
                let mut lent = control.action.lock().unwrap();
                control.release_all();
                lent.give_back(&control.x, Duration::ZERO);
                std::process::exit(0);
            }
        });
        agent.hand.hearing();
        std::thread::spawn(move || {
            while let Ok(event) = self.x.wait_for_event() {
                let window = self.window.load(SeqCst);
                let (serial, kind, key) = match event {
                    Event::MapNotify(e) if e.response_type == MAP_NOTIFY_EVENT => {
                        self.window.store(e.window, SeqCst);
                        continue;
                    }
                    Event::EnterNotify(e)
                        if e.response_type == ENTER_NOTIFY_EVENT && e.event == window =>
                    {
                        self.over.store(true, SeqCst);
                        continue;
                    }
                    Event::UnmapNotify(_) | Event::DestroyNotify(_) => {
                        self.window.store(x11rb::NONE, SeqCst);
                        self.over.store(false, SeqCst);
                        continue;
                    }
                    Event::LeaveNotify(_) => {
                        self.over.store(false, SeqCst);
                        continue;
                    }
                    Event::XinputRawKeyPress(e) => (e.sequence, KEY_PRESS_EVENT, e.detail as u8),
                    Event::XinputRawButtonPress(e) => {
                        (e.sequence, BUTTON_PRESS_EVENT, e.detail as u8)
                    }
                    Event::XinputRawMotion(e) => (e.sequence, MOTION_NOTIFY_EVENT, 0),
                    _ => continue,
                };
                let mut s = self.state.lock().unwrap();
                // the server may run the faked event after more requests of ours: its serial a few past the request's
                let ours = |v: &(u16, u8, u8)| (v.1, v.2) == (kind, key) && serial.wrapping_sub(v.0) < OWN_SERIALS;
                if let Some(i) = s.expected.iter().position(ours) {
                    s.expected.remove(i);
                    continue;
                }
                // Words typed into the agent's own window are the user talking to Kalino, not their hand on its
                // work; Esc there stops it all the same, as anywhere
                if kind == KEY_PRESS_EVENT && key != self.escape && s.held.is_empty() && self.typed_in() {
                    continue;
                }
                if s.held.is_empty() {
                    // Raw motion precedes Enter/Leave. Check its destination, so the first move into the
                    // agent's window does not void an observation and the first move out still counts. For presses
                    // use the ordered crossings of the window: the pointer may have moved again since the click;
                    // the island, which has none watched, where the pointer is now.
                    let on_window = match kind {
                        MOTION_NOTIFY_EVENT => self.on_own(x11rb::NONE),
                        BUTTON_PRESS_EVENT => (window != x11rb::NONE && self.over.load(SeqCst)) || self.on_own(window),
                        _ => false,
                    };
                    if on_window {
                        continue;
                    }
                }
                // The pointer moved while we hold nothing takes nothing over: the core lets it come to rest first.
                if kind != MOTION_NOTIFY_EVENT || !s.held.is_empty() {
                    self.generation.fetch_add(1, SeqCst);
                    self.release(&mut s);
                }
                drop(s);
                if kind == KEY_PRESS_EVENT && key == self.escape {
                    agent.hand.escaped(monotonic())
                } else {
                    agent.hand.moved(kind != MOTION_NOTIFY_EVENT)
                }
            }
            // Never keep taking input after loss of the takeover monitor.
            std::process::exit(1);
        });
    }
}
