//! The desktop sessions the Linux agent drives: X11, or GNOME's Wayland session (its portal there); another Wayland
//! desktop is turned away, by the core before it starts the agent and by the agent started as the app.

use std::time::Duration;

/// How long the user has to answer GNOME's dialog that asks to share the screen as the agent starts.
pub const ASKED_WITHIN: Duration = Duration::from_secs(170);

// What the user is told, in English: each is put into the user's language where it is said (lang::tr).
pub const WAYLAND: &str = "On Wayland Kalino works on GNOME, and this desktop is {desktop}. Log out, and on the login \
                           screen pick GNOME, or a session with Xorg or X11 in its name.";

/// Whether a session of this type and desktop (XDG_SESSION_TYPE, XDG_CURRENT_DESKTOP) is GNOME's Wayland session
/// (ubuntu:GNOME, GNOME).
pub fn gnome_on_wayland(session: &str, desktop: &str) -> bool {
    session == "wayland" && desktop.split(':').any(|d| d.eq_ignore_ascii_case("GNOME"))
}

/// The desktop of a Wayland session the Linux agent cannot drive (not GNOME's), as WAYLAND names it ("?" for one that
/// says none); None for any other session.
pub fn not_gnome<'a>(session: &str, desktop: &'a str) -> Option<&'a str> {
    (session == "wayland" && !gnome_on_wayland(session, desktop)).then_some(if desktop.is_empty() { "?" } else { desktop })
}
