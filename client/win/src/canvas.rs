//! Pixels painted on the agent's own: the overlay, and the picture of the screen while Windows' secure screen is up
//! (paint::covered); shapes and lettering laid in a colour onto BGRA rows, the way the platform puts them on the
//! screen.

use crate::mark::Shape;

pub type Rgb = (u8, u8, u8);

/// A colour laid over the pixel at `o`, covering `a` of it (0 to 1).
fn over(canvas: &mut [u8], o: usize, color: Rgb, a: f64) {
    let under = &mut canvas[o..o + 4];
    for (k, v) in [color.2, color.1, color.0].iter().enumerate() {
        under[k] = (*v as f64 * a + under[k] as f64 * (1.0 - a)).round() as u8;
    }
    under[3] = (255.0 * a + under[3] as f64 * (1.0 - a)).round() as u8;
}

/// Lettering on a dark rounded box, laid onto the overlay's premultiplied pixels with its top left at (x, y).
pub fn lay(canvas: &mut [u8], cw: i32, ch: i32, l: &Shape, x: i32, y: i32, radius: i32) {
    let r = radius as f64;
    for j in 0..l.h {
        let py = y + j;
        if py < 0 || py >= ch {
            continue;
        }
        for i in 0..l.w {
            let px = x + i;
            if px < 0 || px >= cw {
                continue;
            }
            // outside the rounded corners: nothing
            let (dx, dy) = ((r - i as f64 - 0.5).max(i as f64 + 0.5 - (l.w as f64 - r)).max(0.0),
                            (r - j as f64 - 0.5).max(j as f64 + 0.5 - (l.h as f64 - r)).max(0.0));
            let edge = (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            if edge <= 0.0 {
                continue;
            }
            let c = l.cover[(j * l.w + i) as usize] as f64 / 255.0;
            let back = 0.72 * edge;
            let a = c * edge + back * (1.0 - c);
            let v = (255.0 * c * edge).round() as u8;
            let o = ((py * cw + px) * 4) as usize;
            canvas[o..o + 4].copy_from_slice(&[v, v, v, (a * 255.0).round() as u8]);
        }
    }
}

/// Lettering's coverage laid onto the canvas in a colour, its top left at (x, y), over what is there.
pub fn tint(canvas: &mut [u8], cw: i32, ch: i32, l: &Shape, x: i32, y: i32, color: Rgb) {
    for j in 0..l.h {
        let py = y + j;
        if py < 0 || py >= ch {
            continue;
        }
        for i in 0..l.w {
            let px = x + i;
            if px < 0 || px >= cw {
                continue;
            }
            let c = l.cover[(j * l.w + i) as usize] as f64 / 255.0;
            if c <= 0.0 {
                continue;
            }
            over(canvas, ((py * cw + px) * 4) as usize, color, c);
        }
    }
}

/// A rounded box of `radius` in a colour at `alpha`, over what is there.
pub fn fill(canvas: &mut [u8], cw: i32, ch: i32, r: (i32, i32, i32, i32), radius: i32, color: Rgb, alpha: f64) {
    let (x0, y0, w, h) = r;
    let rad = (radius as f64).max(0.5);                 // square corners: whole pixels to the edge
    for j in 0..h {
        let py = y0 + j;
        if py < 0 || py >= ch {
            continue;
        }
        for i in 0..w {
            let px = x0 + i;
            if px < 0 || px >= cw {
                continue;
            }
            let (dx, dy) = ((rad - i as f64 - 0.5).max(i as f64 + 0.5 - (w as f64 - rad)).max(0.0),
                            (rad - j as f64 - 0.5).max(j as f64 + 0.5 - (h as f64 - rad)).max(0.0));
            let a = alpha * (rad + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            over(canvas, ((py * cw + px) * 4) as usize, color, a);
        }
    }
}
