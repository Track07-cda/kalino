//! Where windows are on a GNOME Wayland desktop, which tells a program nothing of the others' windows: GNOME Shell's
//! own accessible tree (Cally) holds its stage, and on the stage each window's actor, with its box on the screen,
//! stacked bottom to top (trials of 12-28). The boxes have no names, and hold each window's shadow, so a window
//! AT-SPI lists (access::tops, its frame in its own coordinates) is matched to its box by size (origin).

use crate::access::{Atspi, Node};

/// A box on the screen: left, top, width, height.
pub type Box4 = (i32, i32, i32, i32);

/// The stage's group of window actors: GNOME Shell's window, its stage, and the stage's first child (the window
/// group, stacked bottom to top; its own box says nothing, 0 by 0 at times). None where the shell shows no such tree
/// (another desktop).
pub fn group<A: Atspi>(bus: &A, apps: &[Node]) -> Option<Node> {
    let shell = apps.iter().find(|a| bus.name(a).is_ok_and(|n| n == "gnome-shell"))?;
    let window = bus.children(shell).ok()?.into_iter().next()?;
    let stage = bus.children(&window).ok()?.into_iter().next()?;
    bus.children(&stage).ok()?.into_iter().next()
}

/// The windows' boxes in the group, the frontmost first; those of no size left out.
pub fn boxes<A: Atspi>(bus: &A, group: &Node) -> Vec<Box4> {
    let mut out: Vec<Box4> = bus.children(group).unwrap_or_default().iter()
        .filter_map(|w| bus.extents(w).ok()).filter(|b| b.2 > 0 && b.3 > 0).collect();
    out.reverse();
    out
}

/// How a window's frame fits a box of the stage, the surest first: the box is the frame (a window with no shadow,
/// Chromium's surface), so the frame is where its box is; the box is the window's surface, as wide as the frame and
/// its offset on both sides, the toolkit's coordinates the surface's (Firefox); or the box holds GTK's shadow round a
/// frame at none, about as much each way (GTK 4's Adwaita has 61 px at the sides, 55 above and 67 below: the frame is
/// taken to be in the middle, some 6 px low).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    Exact,
    Surface,
    Shadow,
}

/// The most the shadow round a GTK window may differ between across and up and down, in pixels.
const LOPSIDED: i32 = 24;

/// Where a frame's own coordinates begin on the screen if it fits box `b` that way.
pub fn fits(frame: Box4, b: Box4, how: Fit) -> Option<(i32, i32)> {
    let (fx, fy, fw, fh) = frame;
    match how {
        Fit::Exact => ((b.2, b.3) == (fw, fh)).then_some((b.0 - fx, b.1 - fy)),
        Fit::Surface => (fx > 0 && b.2 == fw + 2 * fx && b.3 > fh + fy).then_some((b.0, b.1)),
        Fit::Shadow => {
            let (across, down) = (b.2 - fw, b.3 - fh);
            ((fx, fy) == (0, 0) && across > 0 && down > 0 && across % 2 == 0 && (across - down).abs() <= LOPSIDED)
                .then_some((b.0 + across / 2, b.1 + down / 2))
        }
    }
}

/// Each frame's box among `boxes` (the frontmost first) and where its own coordinates begin: frames in `order` (the
/// active window first, so of two windows alike it takes the frontmost box), the surest fit first for all of them,
/// a box given once. None for a frame no box fits.
pub fn place(frames: &[Box4], order: &[usize], boxes: &[Box4]) -> Vec<Option<(usize, (i32, i32))>> {
    let mut found: Vec<Option<(usize, (i32, i32))>> = vec![None; frames.len()];
    let mut taken = vec![false; boxes.len()];
    for how in [Fit::Exact, Fit::Surface, Fit::Shadow] {
        for &i in order {
            if found[i].is_some() {
                continue;
            }
            let fit = boxes.iter().enumerate().filter(|(b, _)| !taken[*b])
                .find_map(|(b, &one)| fits(frames[i], one, how).map(|at| (b, at)));
            if let Some((b, at)) = fit {
                taken[b] = true;
                found[i] = Some((b, at));
            }
        }
    }
    found
}
