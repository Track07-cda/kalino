//! The displays: each monitor, its box in pixels of the virtual screen (the agent is aware of each monitor's dpi, so
//! Windows gives every position in pixels) and its scale; a grab of one (GDI's BitBlt, layered windows included, the
//! agent's own overlay left out by its display affinity), and the picture the host gets: one pixel a logical unit, the
//! pointer drawn in where it is.

use crate::display::Display;
use crate::frame::{shrink, Frame, Region};
use crate::wire::{unable, Error};
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::{w, BOOL};
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How many pixels make one logical unit on a monitor (1.25 at 120 dpi).
fn scale_of(m: HMONITOR) -> f64 {
    let (mut x, mut y) = (96u32, 96u32);
    if unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_err() || x == 0 {
        return 1.0;
    }
    x as f64 / 96.0
}

/// How many pixels make one logical unit on the primary screen, the tray's.
pub fn scale() -> f64 {
    scale_of(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) })
}

/// A monitor as a display: its device name, its box and its scale; the desktop's units are pixels, so a logical unit
/// is its scale of them.
fn display_of(m: HMONITOR) -> Option<Display> {
    let size = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let mut info = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size, ..Default::default() },
                                    ..Default::default() };
    if !unsafe { GetMonitorInfoW(m, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        return None;
    }
    let r = info.monitorInfo.rcMonitor;
    let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
    let s = scale_of(m);
    Some(Display { id: String::from_utf16_lossy(&info.szDevice[..end]), x: r.left.into(), y: r.top.into(),
                   w: (r.right - r.left).into(), h: (r.bottom - r.top).into(), unit: s, scale: s,
                   main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0 })
}

/// The monitors as they are now.
pub fn displays() -> Vec<Display> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        unsafe { (*(found.0 as *mut Vec<HMONITOR>)).push(m) };
        BOOL(1)
    }
    let mut found: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut found as *mut Vec<HMONITOR> as isize));
    }
    found.into_iter().filter_map(display_of).collect()
}

/// The virtual screen, every monitor's box together: its top left and size in pixels.
pub fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN),
         GetSystemMetrics(SM_CYVIRTUALSCREEN))
    }
}

/// A display's box in whole pixels: its left, top, width and height.
pub fn pixels_of(on: &Display) -> (i32, i32, i32, i32) {
    (on.x.round() as i32, on.y.round() as i32, (on.w.round() as i32).max(1), (on.h.round() as i32).max(1))
}

/// The taskbar's strip on a display (the primary one's, or one of the others'), in the pixels of its picture; None
/// when it does not show there (it hides itself, or a window is over it).
pub fn taskbar(on: &Display) -> Option<Region> {
    let (ox, oy, ow, oh) = pixels_of(on);
    let mut after = None;
    loop {
        let class = if on.main { w!("Shell_TrayWnd") } else { w!("Shell_SecondaryTrayWnd") };
        let bar = unsafe { FindWindowExW(None, after, class, None) }.ok()?;
        after = Some(bar);
        let mut r = RECT::default();
        if unsafe { GetWindowRect(bar, &mut r) }.is_err() {
            continue;
        }
        let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        if !(ox..ox + ow).contains(&cx) || !(oy..oy + oh).contains(&cy) {
            continue;                                       // another monitor's
        }
        let middle = unsafe { WindowFromPoint(POINT { x: cx, y: cy }) };
        if unsafe { GetAncestor(middle, GA_ROOT) } != bar {
            return None;
        }
        return Region::at((r.left - ox).into(), (r.top - oy).into(), (r.right - r.left).into(),
                          (r.bottom - r.top).into());
    }
}

/// A bitmap in memory GDI draws into, its pixels readable as they are.
pub struct Dib {
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pub bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

unsafe impl Send for Dib {}

impl Dib {
    pub fn new(w: i32, h: i32) -> Result<Dib, Error> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return unable("no memory device context");
            }
            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w,
                biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return unable(format!("no bitmap of {w} by {h}: {e}"));
                }
            };
            let old = SelectObject(dc, bitmap.into());
            Ok(Dib { dc, bitmap, old, bits: bits as *mut u8, w, h })
        }
    }

    pub fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) }
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub struct Screen {
    dib: Mutex<Option<Dib>>,     // as it was last grabbed
    cursors: Mutex<HashMap<isize, ((i32, i32), (i32, i32))>>,   // a pointer's hot spot and size, by its handle
}

impl Screen {
    pub fn new() -> Screen {
        Screen { dib: Mutex::new(None), cursors: Mutex::new(HashMap::new()) }
    }

    /// A display now, without the pointer, in its pixels.
    pub fn grab(&self, on: &Display) -> Result<Frame, Error> {
        let (x, y, w, h) = pixels_of(on);
        let mut slot = self.dib.lock().unwrap();
        if slot.as_ref().map_or(true, |d| d.w != w || d.h != h) {
            *slot = None;
            *slot = Some(Dib::new(w, h)?);
        }
        let d = slot.as_ref().unwrap();
        unsafe {
            let screen = GetDC(None);
            let done = BitBlt(d.dc, 0, 0, w, h, Some(screen), x, y, ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0));
            ReleaseDC(None, screen);
            let _ = GdiFlush();
            if let Err(e) = done {
                return unable(format!("the screen cannot be read now: {e}"));
            }
        }
        Frame::new(w as usize, h as usize, d.pixels().to_vec()).map_err(Error::Unable)
    }

    /// A display as it was last grabbed; black when it has not been at its size; an error when it has no size.
    pub fn last(&self, on: &Display) -> Result<Frame, Error> {
        let (_, _, w, h) = pixels_of(on);
        let pixels = match self.dib.lock().unwrap().as_ref().filter(|d| (d.w, d.h) == (w, h)) {
            Some(d) => d.pixels().to_vec(),
            None => vec![0; (w * h * 4) as usize],
        };
        Frame::new(w as usize, h as usize, pixels).map_err(Error::Unable)
    }

    /// The picture the host gets of a display: one pixel a logical unit (or `width` pixels wide when that is
    /// narrower), the pointer drawn in.
    pub fn composed(&self, f: &Frame, on: &Display, width: usize) -> Result<Frame, Error> {
        let logical = (on.size().0 as usize).max(1);
        let target = if width > 0 && width < logical { width } else { logical };
        let mut picture = shrink(f, target);
        let s = picture.width as f64 / f.width as f64;
        let (x, y, _, _) = pixels_of(on);
        self.draw_pointer(&mut picture, s, (x, y));
        Ok(picture)
    }

    /// A pointer's hot spot and size in pixels, kept by its handle.
    fn cursor(&self, h: HCURSOR) -> Option<((i32, i32), (i32, i32))> {
        let key = h.0 as isize;
        if let Some(c) = self.cursors.lock().unwrap().get(&key) {
            return Some(*c);
        }
        unsafe {
            let mut info = ICONINFO::default();
            GetIconInfo(HICON(h.0), &mut info).ok()?;
            let mut bm = BITMAP::default();
            let (of, mono) = if !info.hbmColor.is_invalid() { (info.hbmColor, false) } else { (info.hbmMask, true) };
            GetObjectW(of.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
            for b in [info.hbmColor, info.hbmMask] {
                if !b.is_invalid() {
                    let _ = DeleteObject(b.into());
                }
            }
            let size = (bm.bmWidth, if mono { bm.bmHeight / 2 } else { bm.bmHeight });
            if size.0 <= 0 || size.1 <= 0 {
                return None;
            }
            let c = ((info.xHotspot as i32, info.yHotspot as i32), size);
            self.cursors.lock().unwrap().insert(key, c);
            Some(c)
        }
    }

    /// The pointer as Windows draws it (arrows, the I-beam that inverts what is under it, hands), at `s` picture
    /// pixels a screen pixel, on a picture whose top left is the screen's pixel `origin`.
    fn draw_pointer(&self, p: &mut Frame, s: f64, origin: (i32, i32)) {
        unsafe {
            let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
            if GetCursorInfo(&mut ci).is_err() || ci.flags.0 & CURSOR_SHOWING.0 == 0 || ci.hCursor.is_invalid() {
                return;
            }
            let Some(((hx, hy), (cw, ch))) = self.cursor(ci.hCursor) else { return };
            let (w, h) = (((cw as f64) * s).round().max(1.0) as i32, ((ch as f64) * s).round().max(1.0) as i32);
            let x = ((ci.ptScreenPos.x - hx - origin.0) as f64 * s).round() as i32;
            let y = ((ci.ptScreenPos.y - hy - origin.1) as f64 * s).round() as i32;
            let Ok(mut patch) = Dib::new(w, h) else { return };
            let (pw, ph) = (p.width as i32, p.height as i32);
            let copy = |area: &mut [u8], pic: &mut [u8], into_patch: bool| {
                for row in 0..h {
                    let py = y + row;
                    if py < 0 || py >= ph {
                        continue;
                    }
                    let (x0, x1) = (x.max(0), (x + w).min(pw));
                    if x0 >= x1 {
                        continue;
                    }
                    let n = ((x1 - x0) * 4) as usize;
                    let a = ((row * w + (x0 - x)) * 4) as usize;
                    let b = ((py * pw + x0) * 4) as usize;
                    if into_patch {
                        area[a..a + n].copy_from_slice(&pic[b..b + n]);
                    } else {
                        pic[b..b + n].copy_from_slice(&area[a..a + n]);
                    }
                }
            };
            copy(patch.pixels_mut(), &mut p.pixels, true);
            if DrawIconEx(patch.dc, 0, 0, HICON(ci.hCursor.0), w, h, 0, None, DI_NORMAL).is_ok() {
                let _ = GdiFlush();
                copy(patch.pixels_mut(), &mut p.pixels, false);
            }
        }
    }
}
