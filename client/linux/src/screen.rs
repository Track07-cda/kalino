//! Capture a display of the root in physical pixels: each RandR monitor is a display (the whole root is one where the
//! server has none), at the root's own coordinates. EWMH windows are stacked back to front.
use kalino_agent_core::{
    display::Display,
    frame::{shrink, Frame, Region},
    rest::Redraws,
    wire::{unable, Error},
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use x11rb::{
    connection::Connection,
    protocol::{
        composite::ConnectionExt as _,
        damage::{self, ConnectionExt as _},
        randr::ConnectionExt as _,
        shape::{self, ConnectionExt as _},
        xfixes::ConnectionExt as _,
        xproto::*,
        Event,
    },
    rust_connection::RustConnection,
};

pub fn err(e: impl std::fmt::Display) -> Error {
    Error::Unable(e.to_string())
}
x11rb::atom_manager! {pub Atoms: AtomCookies {
    _NET_ACTIVE_WINDOW, _NET_CLIENT_LIST_STACKING, _NET_FRAME_EXTENTS, _NET_WM_NAME, _NET_WM_PID, _XROOTPMAP_ID,
}}
/// The agent's own windows on the screen, which a picture of it does not show and a click of the agent's goes through:
/// its windows (the page's and what that opens, a tooltip or a menu, as the screen has them, frames and all:
/// Screen::own) and the mark of its click (Ring).
#[derive(Default, Clone)]
pub struct Overlays {
    pub windows: Vec<(Window, Rectangle)>,
    pub ring: Option<(Window, Rectangle)>,
}
impl Overlays {
    fn contains(&self, id: Window) -> bool {
        self.windows.iter().any(|p| p.0 == id) || self.ring.is_some_and(|p| p.0 == id)
    }
}
pub struct Screen {
    conn: RustConnection,
    pub root: Window,
    atoms: Atoms,
    pub redraws: Option<Arc<Redraws>>,
    cursor: bool,
    monitors: bool,
    pub overlay: Mutex<Overlays>,
    /// the box of the root the last picture was of, which the redraws are told in
    pictured: Arc<Mutex<Option<Rectangle>>>,
}

impl Screen {
    pub fn open() -> Result<Self, Error> {
        let (conn, i) = x11rb::connect(None).map_err(err)?;
        let setup = conn.setup();
        let s = &setup.roots[i];
        if setup.image_byte_order != ImageOrder::LSB_FIRST
            || s.root_depth != 24
            || !setup
                .pixmap_formats
                .iter()
                .any(|p| p.depth == 24 && p.bits_per_pixel == 32)
        {
            return unable("expected a 24-bit TrueColor X11 desktop");
        }
        let root = s.root;
        let atoms = Atoms::new(&conn).map_err(err)?.reply().map_err(err)?;
        let cursor = conn
            .xfixes_query_version(4, 0)
            .ok()
            .and_then(|q| q.reply().ok())
            .is_some();
        let monitors = conn
            .randr_query_version(1, 5)
            .ok()
            .and_then(|q| q.reply().ok())
            .is_some_and(|v| (v.major_version, v.minor_version) >= (1, 5));
        let pictured = Arc::new(Mutex::new(None));
        Ok(Self {
            conn,
            root,
            atoms,
            cursor,
            monitors,
            overlay: Mutex::default(),
            redraws: damage(root, pictured.clone()).ok(),
            pictured,
        })
    }
    /// The displays: RandR's monitors, the primary one main (the first where none is); the whole root where the server
    /// lists none.
    pub fn displays(&self) -> Vec<Display> {
        let listed = self
            .monitors
            .then(|| self.conn.randr_get_monitors(self.root, true).ok()?.reply().ok())
            .flatten()
            .map(|m| m.monitors)
            .unwrap_or_default();
        let mut out: Vec<Display> = listed
            .iter()
            .filter(|m| m.width > 0 && m.height > 0)
            .map(|m| {
                let name = self
                    .conn
                    .get_atom_name(m.name)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|n| String::from_utf8_lossy(&n.name).into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("{}x{}+{}+{}", m.width, m.height, m.x, m.y));
                Display::plain(&name, m.x.into(), m.y.into(), m.width.into(), m.height.into(), m.primary)
            })
            .collect();
        if out.is_empty() {
            if let Ok((w, h)) = self.size() {
                out.push(Display::plain("screen", 0.0, 0.0, w.into(), h.into(), true));
            }
        }
        if !out.iter().any(|d| d.main) {
            if let Some(first) = out.first_mut() {
                first.main = true;
            }
        }
        out
    }
    /// Where the pointer is on the root.
    pub fn pointer(&self) -> Option<(f64, f64)> {
        let p = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        p.same_screen.then(|| (p.root_x.into(), p.root_y.into()))
    }
    /// The box of a window on the root, its frame left out.
    pub fn place(&self, w: Window) -> Option<[f64; 4]> {
        let g = self.conn.get_geometry(w).ok()?.reply().ok()?;
        let at = self.conn.translate_coordinates(w, self.root, 0, 0).ok()?.reply().ok()?;
        Some([at.dst_x.into(), at.dst_y.into(), g.width.into(), g.height.into()])
    }
    /// Whether a window is one of the agent's own: this process's (whose), a window inside one of its windows too.
    pub fn mine(&self, w: Window) -> bool {
        self.whose(&[w])[0] == Some(std::process::id())
    }
    pub fn size(&self) -> Result<(u16, u16), Error> {
        let g = self
            .conn
            .get_geometry(self.root)
            .map_err(err)?
            .reply()
            .map_err(err)?;
        Ok((g.width, g.height))
    }
    /// A display's part of the root, in its pixels.
    pub fn grab(&self, on: &Display) -> Result<Frame, Error> {
        let (rw, rh) = self.size()?;
        let (x0, y0) = (on.x.max(0.0) as i32, on.y.max(0.0) as i32);
        let w = (on.w as i32).min(i32::from(rw) - x0);
        let h = (on.h as i32).min(i32::from(rh) - y0);
        if w <= 0 || h <= 0 {
            return unable(format!("display {} lies off the X screen", on.id));
        }
        let (w, h) = (w as u16, h as u16);
        let own = self.own();
        let mut overlay = self.overlay.lock().unwrap();
        overlay.windows = own;
        let shot = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, self.root, x0 as i16, y0 as i16, w, h, u32::MAX)
            .map_err(err)?
            .reply()
            .map_err(err)?;
        if shot.data.len() != usize::from(w) * usize::from(h) * 4 {
            return unable("unexpected X image stride");
        }
        *self.pictured.lock().unwrap() = Some(Rectangle { x: x0 as i16, y: y0 as i16, width: w, height: h });
        let mut frame = Frame::new(w as usize, h as usize, shot.data).map_err(Error::Unable)?;
        let excluded = overlay.clone();
        for (_, rect) in excluded.windows.iter().chain(excluded.ring.iter()) {
            self.behind(&mut frame, (x0, y0), &excluded, *rect)?;
        }
        Ok(frame)
    }

    // Read live backing pixmaps under the floating window. Never unmap it to take a
    // picture: that would flash and cause another round of DAMAGE notifications.
    // The frame is of the root from `origin`; boxes are the root's.
    fn behind(&self, frame: &mut Frame, origin: (i32, i32), excluded: &Overlays, rect: Rectangle) -> Result<(), Error> {
        let c = &self.conn;
        let (ox, oy) = origin;
        let left = i32::from(rect.x).max(ox);
        let top = i32::from(rect.y).max(oy);
        let right = (i32::from(rect.x) + i32::from(rect.width)).min(ox + frame.width as i32);
        let bottom = (i32::from(rect.y) + i32::from(rect.height)).min(oy + frame.height as i32);
        if left >= right || top >= bottom {
            return Ok(());
        }
        // Empty areas against a solid root have no backing pixmap.
        for y in top..bottom {
            let row = (y - oy) as usize * frame.width;
            frame.pixels[(row + (left - ox) as usize) * 4..(row + (right - ox) as usize) * 4].fill(0);
        }
        let mut layer = |pixmap, x: i32, y: i32, w: i32, h: i32| {
            let (l, t) = (left.max(x), top.max(y));
            let (r, b) = (right.min(x + w), bottom.min(y + h));
            if l >= r || t >= b {
                return;
            }
            let (width, height) = ((r - l) as u16, (b - t) as u16);
            let Ok(image) = c
                .get_image(
                    ImageFormat::Z_PIXMAP,
                    pixmap,
                    (l - x) as i16,
                    (t - y) as i16,
                    width,
                    height,
                    u32::MAX,
                )
                .map_err(err)
                .and_then(|cookie| cookie.reply().map_err(err))
            else {
                return;
            };
            let stride = width as usize * 4;
            if image.data.len() != stride * height as usize {
                return;
            }
            for (j, src) in image.data.chunks_exact(stride).enumerate() {
                let offset = (((t - oy) as usize + j) * frame.width + (l - ox) as usize) * 4;
                let dst = &mut frame.pixels[offset..offset + stride];
                if image.depth == 32 {
                    for (s, d) in src
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(dst.as_chunks_mut::<4>().0)
                    {
                        for i in 0..3 {
                            d[i] = s[i]
                                .saturating_add((d[i] as u16 * (255 - s[3] as u16) / 255) as u8);
                        }
                    }
                } else {
                    dst.copy_from_slice(src)
                }
            }
        };
        if let Some(bg) = self.number(self.root, self.atoms._XROOTPMAP_ID) {
            layer(bg, 0, 0, right, bottom);
        }
        let children = c
            .query_tree(self.root)
            .map_err(err)?
            .reply()
            .map_err(err)?
            .children;
        let geom: Vec<_> = children
            .into_iter()
            .filter(|&id| !excluded.contains(id))
            .filter_map(|id| {
                Some((
                    id,
                    c.get_geometry(id).ok()?,
                    c.get_window_attributes(id).ok()?,
                ))
            })
            .collect();
        for (id, g, attrs) in geom {
            let (Ok(g), Ok(a)) = (g.reply(), attrs.reply()) else {
                continue;
            };
            if a.map_state != MapState::VIEWABLE || !matches!(g.depth, 24 | 32) {
                continue;
            }
            let (x, y) = (i32::from(g.x), i32::from(g.y));
            let border = 2 * i32::from(g.border_width);
            let (w, h) = (i32::from(g.width) + border, i32::from(g.height) + border);
            if x >= right || y >= bottom || x + w <= left || y + h <= top {
                continue;
            }
            let pix = c.generate_id().map_err(err)?;
            if c.composite_name_window_pixmap(id, pix)
                .map_err(err)?
                .check()
                .is_ok()
            {
                layer(pix, x, y, w, h);
                c.free_pixmap(pix).map_err(err)?;
            }
        }
        Ok(())
    }

    pub fn through<T>(&self, action: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        let own = self.own();
        let mut overlay = self.overlay.lock().unwrap();
        overlay.windows = own;
        for &(id, _) in &overlay.windows {
            self.conn
                .shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, id, 0, 0, &[])
                .map_err(err)?
                .check()
                .map_err(err)?;
        }
        let result = action();
        for &(id, _) in &overlay.windows {
            self.conn
                .shape_mask(shape::SO::SET, shape::SK::INPUT, id, 0, 0, x11rb::NONE)
                .map_err(err)?
                .check()
                .map_err(err)?;
        }
        result
    }
    /// A picture of a display with the pointer drawn in where it is.
    pub fn compose(&self, f: &Frame, on: &Display, width: usize) -> Frame {
        let mut out = f.clone();
        let (ox, oy) = (on.x.max(0.0) as i32, on.y.max(0.0) as i32);
        if let Some(c) = self
            .cursor
            .then(|| self.conn.xfixes_get_cursor_image().ok()?.reply().ok())
            .flatten()
        {
            for (i, pixel) in c.cursor_image.iter().enumerate() {
                let x = i as i32 % c.width as i32 + c.x as i32 - c.xhot as i32 - ox;
                let y = i as i32 / c.width as i32 + c.y as i32 - c.yhot as i32 - oy;
                if x < 0 || y < 0 || x as usize >= out.width || y as usize >= out.height {
                    continue;
                }
                let j = (y as usize * out.width + x as usize) * 4;
                let [b, g, r, a] = pixel.to_le_bytes();
                for (d, v) in out.pixels[j..j + 3].iter_mut().zip([b, g, r]) {
                    *d = v.saturating_add(((*d as u16) * (255 - a as u16) / 255) as u8);
                }
            }
        }
        if width > 0 && width < f.width {
            shrink(&out, width)
        } else {
            out
        }
    }
    /// The agent's own windows where they show, bottom to top: each of the screen's windows that is this process's
    /// (whose), the frame a window manager put round one and all; and where each lies.
    pub fn own(&self) -> Vec<(Window, Rectangle)> {
        let Some(tops) = self.conn.query_tree(self.root).ok().and_then(|c| c.reply().ok()) else { return Vec::new() };
        let asked: Vec<_> = tops.children.iter().map(|&w| (w, self.conn.get_window_attributes(w).ok())).collect();
        let shown: Vec<Window> = asked.into_iter()
            .filter_map(|(w, a)| (a?.reply().ok()?.map_state == MapState::VIEWABLE).then_some(w))
            .collect();
        let me = Some(std::process::id());
        let mine: Vec<Window> = shown.iter().zip(self.whose(&shown)).filter(|(_, p)| *p == me).map(|(&w, _)| w).collect();
        mine.into_iter().filter_map(|w| {
            let g = self.conn.get_geometry(w).ok()?.reply().ok()?;
            let border = 2 * g.border_width;
            Some((w, Rectangle { x: g.x, y: g.y, width: g.width + border, height: g.height + border }))
        }).collect()
    }
    fn prop(&self, w: Window, a: impl Into<Atom>) -> Option<GetPropertyReply> {
        self.conn
            .get_property(false, w, a.into(), AtomEnum::ANY, 0, 4096)
            .ok()?
            .reply()
            .ok()
    }
    fn number(&self, w: Window, a: Atom) -> Option<u32> {
        self.prop(w, a)?.value32()?.next()
    }
    fn text(&self, w: Window, a: impl Into<Atom>) -> String {
        self.prop(w, a)
            .map(|p| {
                String::from_utf8_lossy(&p.value)
                    .trim_end_matches('\0')
                    .to_string()
            })
            .unwrap_or_default()
    }
    fn app(&self, w: Window) -> String {
        self.text(w, AtomEnum::WM_CLASS)
            .rsplit('\0')
            .next()
            .unwrap_or("")
            .into()
    }
    pub fn active(&self) -> Window {
        self.number(self.root, self.atoms._NET_ACTIVE_WINDOW)
            .filter(|&w| w > 1)
            .or_else(|| {
                self.conn
                    .get_input_focus()
                    .ok()?
                    .reply()
                    .ok()
                    .map(|r| r.focus)
            })
            .unwrap_or(0)
    }
    /// Whose each of these windows is (whose), asked on the screen's connection.
    pub fn whose(&self, windows: &[Window]) -> Vec<Option<u32>> {
        whose(&self.conn, self.atoms._NET_WM_PID, windows)
    }
    /// The window with the keyboard and its app; none where that is one of the agent's own (mine), as while the user
    /// types to Kalino in its window.
    pub fn focus(&self) -> (String, String) {
        let w = self.active();
        if w <= 1 || w == self.root || self.mine(w) {
            return Default::default();
        }
        (format!("0x{w:08x}"), self.app(w))
    }
    /// The windows front to back, as the window manager stacks the windows it frames (or as the X server stacks
    /// them, without one), each with the process it is of (whose): never one of the agent's own, nor the mark of
    /// its click.
    pub fn windows(&self) -> Vec<Value> {
        let ring = self.overlay.lock().unwrap().ring.map(|(id, _)| id);
        let ids: Vec<u32> = self
            .prop(self.root, self.atoms._NET_CLIENT_LIST_STACKING)
            .and_then(|p| Some(p.value32()?.collect()))
            .or_else(|| Some(self.conn.query_tree(self.root).ok()?.reply().ok()?.children))
            .unwrap_or_default();
        let shown: Vec<(u32, Value)> = ids
            .into_iter()
            .rev()
            .filter(|&w| Some(w) != ring)
            .filter_map(|w| Some((w, self.window(w)?)))
            .collect();
        let owners = self.whose(&shown.iter().map(|(w, _)| *w).collect::<Vec<_>>());
        let me = std::process::id();
        shown
            .into_iter()
            .zip(owners)
            .filter(|(_, pid)| *pid != Some(me))
            .map(|((_, mut v), pid)| {
                v["pid"] = json!(pid.unwrap_or(0));
                v
            })
            .collect()
    }
    /// A window where it shows: its own box with the frame its window manager draws round it (extents), as a Mac's
    /// and Windows' windows are given, so that a click on its title bar is in it (the engine's window_at, which moves
    /// a batch's keys to the window its click lands in). On 12-28 the box without the frame put a viewer's title bar
    /// in no window, and alt+f4 after a click there was held back as window_changed.
    fn window(&self, w: u32) -> Option<Value> {
        let attrs = self.conn.get_window_attributes(w).ok()?.reply().ok()?;
        if attrs.map_state != MapState::VIEWABLE || attrs.class != WindowClass::INPUT_OUTPUT {
            return None;
        }
        let g = self.conn.get_geometry(w).ok()?.reply().ok()?;
        let at = self
            .conn
            .translate_coordinates(w, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        let mut title = self.text(w, self.atoms._NET_WM_NAME);
        if title.is_empty() {
            title = self.text(w, AtomEnum::WM_NAME);
        }
        let [left, right, top, bottom] = self.extents(w);
        Some(
            json!({"id":format!("0x{w:08x}"),"app":self.app(w),"title":title,
                "x":i64::from(at.dst_x) - left,"y":i64::from(at.dst_y) - top,
                "w":i64::from(g.width) + left + right,"h":i64::from(g.height) + top + bottom}),
        )
    }
    /// What a window manager's frame adds round a window on each side, left, right, top and bottom: its borders and
    /// its title bar, as the window manager says them (_NET_FRAME_EXTENTS); nothing where it says none.
    fn extents(&self, w: u32) -> [i64; 4] {
        let said: Vec<u32> = self
            .prop(w, self.atoms._NET_FRAME_EXTENTS)
            .and_then(|p| Some(p.value32()?.collect()))
            .unwrap_or_default();
        match said[..] {
            [left, right, top, bottom] => [left, right, top, bottom].map(i64::from),
            _ => [0; 4],
        }
    }
    pub fn activate(&self, target: &str) -> Result<(), Error> {
        let list = self.windows();
        let item = list
            .iter()
            .find(|w| {
                ["app", "title", "id"].iter().any(|k| {
                    w[*k]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case(target))
                })
            })
            .ok_or_else(|| err("application window not found"))?;
        let id = u32::from_str_radix(item["id"].as_str().unwrap().trim_start_matches("0x"), 16)
            .map_err(err)?;
        if self
            .prop(self.root, self.atoms._NET_CLIENT_LIST_STACKING)
            .is_some_and(|p| p.format != 0)
        {
            let event = ClientMessageEvent::new(
                32,
                id,
                self.atoms._NET_ACTIVE_WINDOW,
                [2, 0, self.active(), 0, 0],
            );
            self.conn
                .send_event(
                    false,
                    self.root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    event,
                )
                .map_err(err)?
                .check()
                .map_err(err)
        } else {
            self.conn
                .set_input_focus(InputFocus::PARENT, id, x11rb::CURRENT_TIME)
                .map_err(err)?
                .check()
                .map_err(err)
        }
    }
}

/// Whose each window is, the process that made it, as the windows say it (_NET_WM_PID, the `said` atom): a window's
/// own, else that of the nearest window it is in that says one (a part of a window, as the one a GTK window takes the
/// keyboard in); where none does, that of a window it holds (the frame a window manager puts round a window says
/// nothing of its own). The agent's own windows are those whose process is this one.
pub fn whose(c: &RustConnection, said: Atom, windows: &[Window]) -> Vec<Option<u32>> {
    let ask = |of: &[Window]| -> Vec<Option<u32>> {
        let asked: Vec<_> = of.iter().map(|&w| c.get_property(false, w, said, AtomEnum::CARDINAL, 0, 1).ok()).collect();
        asked.into_iter().map(|p| p?.reply().ok()?.value32()?.next()).collect()
    };
    let tree = |w: Window| c.query_tree(w).ok()?.reply().ok();
    let mut found = ask(windows);
    for (i, &w) in windows.iter().enumerate() {
        if found[i].is_some() {
            continue;
        }
        let Some(t) = tree(w) else { continue };
        let mut up = t.parent;
        while found[i].is_none() && up != t.root && up != x11rb::NONE {
            found[i] = ask(&[up])[0];
            up = tree(up).map_or(x11rb::NONE, |u| u.parent);
        }
        if found[i].is_none() {
            found[i] = ask(&t.children).into_iter().flatten().next();
        }
    }
    found
}

/// The redraws of the root, as they show in the box of it the last picture was of (`pictured`): one elsewhere is none
/// of the picture's.
fn damage(root: Window, pictured: Arc<Mutex<Option<Rectangle>>>) -> Result<Arc<Redraws>, Error> {
    let (x, _) = x11rb::connect(None).map_err(err)?;
    x.damage_query_version(1, 1)
        .map_err(err)?
        .reply()
        .map_err(err)?;
    let id = x.generate_id().map_err(err)?;
    x.damage_create(id, root, damage::ReportLevel::RAW_RECTANGLES)
        .map_err(err)?
        .check()
        .map_err(err)?;
    let r = Arc::new(Redraws::new());
    let signal = r.clone();
    std::thread::spawn(move || {
        while let Ok(first) = x.wait_for_event() {
            // One update of the screen comes as a run of rectangles: together they are one redraw.
            let mut areas = Vec::new();
            let mut next = Some(first);
            let seen = *pictured.lock().unwrap();
            while let Some(event) = next {
                if let Event::DamageNotify(e) = event {
                    let a = e.area;
                    areas.extend(within(a, seen));
                }
                next = x.poll_for_event().ok().flatten();
            }
            if !areas.is_empty() {
                signal.note(&areas)
            }
        }
    });
    Ok(r)
}

/// A box of the root as the picture of `seen` has it (its pixels from its top left), the part of it there; the root's
/// own where no picture has been taken.
fn within(a: Rectangle, seen: Option<Rectangle>) -> Option<Region> {
    let Some(s) = seen else {
        return Region::at(a.x.into(), a.y.into(), a.width.into(), a.height.into());
    };
    let (x0, y0) = (i64::from(a.x).max(s.x.into()), i64::from(a.y).max(s.y.into()));
    let x1 = (i64::from(a.x) + i64::from(a.width)).min(i64::from(s.x) + i64::from(s.width));
    let y1 = (i64::from(a.y) + i64::from(a.height)).min(i64::from(s.y) + i64::from(s.height));
    (x1 > x0 && y1 > y0).then(|| Region::at(x0 - i64::from(s.x), y0 - i64::from(s.y), x1 - x0, y1 - y0)).flatten()
}
