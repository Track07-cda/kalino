//! Lettering set by GDI as shapes (how much of each pixel they cover), for canvas.rs to lay in a colour, words written
//! across a picture, and a window's pixels put on the screen.

use super::screen::Dib;
use crate::canvas::{fill, tint};
use crate::frame::Frame;
use crate::mark::Shape;
use std::cell::RefCell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

const LIT: COLORREF = COLORREF(0xFF_FFFF);           // white, on a bitmap's black: what is lit is what is covered

fn shape(d: &Dib) -> Shape {
    Shape { w: d.w, h: d.h, cover: d.pixels().chunks_exact(4).map(|p| p[2]).collect() }
}

const TEXT: PCWSTR = w!("Microsoft YaHei UI");

fn face(px: i32, weight: i32, name: PCWSTR) -> HFONT {
    unsafe {
        CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY, 0, name)
    }
}

/// A font of GDI's, deleted when it goes.
pub struct Font(pub HFONT);

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

pub fn font(px: i32) -> Font {
    Font(face(px, 500, TEXT))
}

pub fn font_weight(px: i32, weight: i32) -> Font {
    Font(face(px, weight, TEXT))
}

/// Text on one line, `pad` pixels round it.
pub fn lettered(text: &str, px: i32, pad: (i32, i32)) -> Option<Shape> {
    letters(text, &font(px), pad)
}

fn letters(text: &str, f: &Font, pad: (i32, i32)) -> Option<Shape> {
    let f = f.0;
    unsafe {
        let probe = Dib::new(1, 1).ok()?;
        let old = SelectObject(probe.dc, f.into());
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        let _ = GetTextExtentPoint32W(probe.dc, &units, &mut size);
        SelectObject(probe.dc, old);
        let d = Dib::new(size.cx + pad.0 * 2, size.cy + pad.1 * 2).ok()?;
        let old = SelectObject(d.dc, f.into());
        SetBkMode(d.dc, TRANSPARENT);
        SetTextColor(d.dc, LIT);
        let _ = ExtTextOutW(d.dc, pad.0, pad.1, ETO_OPTIONS(0), None, PCWSTR(units.as_ptr()), units.len() as u32, None);
        let _ = GdiFlush();
        SelectObject(d.dc, old);
        Some(shape(&d))
    }
}

thread_local! {
    /// A device context to measure text in, with the font of the size last measured selected.
    static MEASURE: RefCell<Option<(HDC, i32, Font)>> = const { RefCell::new(None) };
}

/// How wide text on one line is, in pixels.
pub fn text_width(text: &str, px: i32) -> i32 {
    MEASURE.with(|m| {
        let mut m = m.borrow_mut();
        let dc = match m.as_ref() {
            Some((dc, ..)) => *dc,
            None => unsafe { CreateCompatibleDC(None) },
        };
        if dc.is_invalid() {
            return 0;
        }
        if m.as_ref().is_none_or(|(_, size, _)| *size != px) {
            let f = font(px);
            unsafe { SelectObject(dc, f.0.into()) };
            *m = Some((dc, px, f));                 // the font before is deleted once it is no longer selected
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        let _ = unsafe { GetTextExtentPoint32W(dc, &units, &mut size) };
        size.cx
    })
}

fn wrapped(text: &str, px: i32, width: i32, bold: bool) -> Option<Shape> {
    if text.is_empty() || width <= 0 {
        return None;
    }
    unsafe {
        let chosen = if bold { font_weight(px, 650) } else { font(px) };
        let f = chosen.0;
        let probe = Dib::new(1, 1).ok()?;
        let old = SelectObject(probe.dc, f.into());
        let mut units: Vec<u16> = text.encode_utf16().collect();
        let mut r = RECT { left: 0, top: 0, right: width, bottom: 0 };
        let how = DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX | DT_EXPANDTABS;
        DrawTextW(probe.dc, &mut units, &mut r, how | DT_CALCRECT);
        SelectObject(probe.dc, old);
        let d = Dib::new(r.right.max(1), r.bottom.max(1)).ok()?;
        let old = SelectObject(d.dc, f.into());
        SetBkMode(d.dc, TRANSPARENT);
        SetTextColor(d.dc, LIT);
        let mut at = RECT { left: 0, top: 0, right: r.right, bottom: r.bottom };
        DrawTextW(d.dc, &mut units, &mut at, how);
        let _ = GdiFlush();
        SelectObject(d.dc, old);
        Some(shape(&d))
    }
}

/// A picture darkened, as Windows darkens the screen behind a question of its own, with `words` on a white box across
/// it, drawn at `s` pixels a logical unit (the display's).
pub fn covered(mut f: Frame, words: &str, s: f64) -> Frame {
    f.pixels.iter_mut().for_each(|v| *v = (*v as u32 * 2 / 5) as u8);
    let (w, h) = (f.width as i32, f.height as i32);
    let unit = |v: f64| (v * s).round() as i32;
    if let Some(text) = wrapped(words, unit(18.0), unit(440.0).min(w - unit(56.0)), true) {
        let (x, y, pad) = ((w - text.w) / 2, (h - text.h) / 2, unit(28.0));
        fill(&mut f.pixels, w, h, (x - pad, y - pad, text.w + pad * 2, text.h + pad * 2), unit(4.0), (255, 255, 255), 1.0);
        tint(&mut f.pixels, w, h, &text, x, y, (20, 20, 20));
    }
    f
}

/// A layered window shown as `d` has it, its top left at `at`.
pub fn put(hwnd: HWND, d: &Dib, at: (i32, i32)) {
    unsafe {
        let screen = GetDC(None);
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255,
                                    AlphaFormat: AC_SRC_ALPHA as u8 };
        let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&POINT { x: at.0, y: at.1 }), Some(&SIZE { cx: d.w, cy: d.h }),
                                    Some(d.dc), Some(&POINT { x: 0, y: 0 }), COLORREF(0), Some(&blend), ULW_ALPHA);
        ReleaseDC(None, screen);
    }
}
