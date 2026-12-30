//! Kalino's own windows on the screen, the shell's (client/tauri), found by their class (window::CLASS) among this
//! process's windows, and kept out of the agent's way: the shell leaves them out of the agent's pictures, and while the
//! agent works the pointer where one of them is (it sees what is under it), that window lets the agent's clicks and
//! readings through to what is under it (aside), with the styles that needs added and only those taken away again
//! once the last such work is done, whether or not the user's pointer has moved since. The user's pointer on them,
//! and their typing in them, are not their hand on the agent's work.

use crate::window::CLASS;
use std::sync::Mutex;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The points the agent works at, by aside; and the windows letting clicks through for them, with the styles added.
struct Through {
    next: u64,
    held: Vec<(u64, Vec<(i32, i32)>)>,
    made: Vec<(isize, isize)>,
}

static THROUGH: Mutex<Through> = Mutex::new(Through { next: 0, held: Vec::new(), made: Vec::new() });

/// This process's windows of the shell's class that show.
fn shown() -> Vec<HWND> {
    let (class, me) = (HSTRING::from(CLASS), std::process::id());
    let mut found = Vec::new();
    let mut after = None;
    while let Ok(h) = unsafe { FindWindowExW(None, after, &class, None) } {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid == me && unsafe { IsWindowVisible(h) }.as_bool() {
            found.push(h);
        }
        after = Some(h);
    }
    found
}

/// The window that shows and takes the keyboard (not the island), for a box of the system's to sit over.
pub fn window() -> Option<HWND> {
    shown().into_iter().find(|&h| unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE.0 == 0)
}

/// A window's box in pixels.
fn rect(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.is_ok().then_some(r)
}

fn on(r: &RECT, (x, y): (i32, i32)) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

impl Through {
    /// Kalino's windows under a held point let clicks through; the others lose the styles added to them, no others.
    fn make(&mut self) {
        let both = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize;
        let points: Vec<(i32, i32)> = self.held.iter().flat_map(|(_, p)| p.iter().copied()).collect();
        let under: Vec<HWND> = if points.is_empty() { Vec::new() } else {
            shown().into_iter().filter(|&h| rect(h).is_some_and(|r| points.iter().any(|&p| on(&r, p)))).collect()
        };
        for (w, added) in std::mem::take(&mut self.made) {
            let h = HWND(w as *mut _);
            if under.contains(&h) {
                self.made.push((w, added));
                continue;
            }
            unsafe {
                let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
                SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !added);
            }
        }
        for h in under {
            let w = h.0 as isize;
            if self.made.iter().any(|m| m.0 == w) {
                continue;
            }
            let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
            let added = both & !ex;
            if added == 0 {
                continue;
            }
            unsafe {
                SetWindowLongPtrW(h, GWL_EXSTYLE, ex | added);
                if added & WS_EX_LAYERED.0 as isize != 0 {
                    let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
                }
            }
            self.made.push((w, added));
        }
    }
}

/// Kalino's windows out of the way while the agent works the pointer at any of `points` (pixels) that is on one of
/// them; as they were once the last aside goes. From any thread.
#[must_use]
pub fn aside(points: &[(f64, f64)]) -> Aside {
    let at: Vec<(i32, i32)> = points.iter().map(|&(x, y)| (x.round() as i32, y.round() as i32))
        .filter(|&(x, y)| contains(x, y)).collect();
    if at.is_empty() {
        return Aside(None);
    }
    let mut through = THROUGH.lock().unwrap_or_else(|e| e.into_inner());
    through.next += 1;
    let id = through.next;
    through.held.push((id, at));
    through.make();
    Aside(Some(id))
}

/// While it is held, the agent's clicks at its points go through Kalino's windows (aside).
pub struct Aside(Option<u64>);

impl Drop for Aside {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            let mut through = THROUGH.lock().unwrap_or_else(|e| e.into_inner());
            through.held.retain(|(i, _)| *i != id);
            through.make();
        }
    }
}

/// Whether a point in screen pixels is on Kalino's window as it shows.
pub fn contains(x: i32, y: i32) -> bool {
    shown().into_iter().any(|h| rect(h).is_some_and(|r| on(&r, (x, y))))
}

/// Whether the window the user types in is one of this process's (Kalino's window).
pub fn in_front() -> bool {
    let front = unsafe { GetForegroundWindow() };
    let mut pid = 0u32;
    !front.is_invalid() && unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) } != 0 && pid == std::process::id()
}
