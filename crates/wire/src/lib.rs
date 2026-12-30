//! What the Kalino core and its agents both hold to, the one side asking and the other answering over HTTP: the values
//! and the errors on the wire, the clocks and what the HTTP is held to (wire), the agent's routes (route), the displays
//! and the one each picture is of (display), an action as the host sends it (action), the controls' roles and the caps
//! of their readings (controls), a picture of the screen and the squares of it that changed (frame), written as JPEG or
//! PNG (picture), Kalino's folder on the computer (folder), the languages file and the user's language (lang), the
//! process a child of Kalino's lives as long as (parent), how Kalino's programs ask the Windows agent to quit or to show
//! its window (signal), a TCP connection read with a wait that leaves it as it was, on every system (socket), and the
//! desktop sessions the Linux agent drives (session). The
//! agents are made of crates/agent besides; the core uses this crate alone of the two.

pub mod wire;
pub mod route;
pub mod display;
pub mod action;
pub mod controls;
pub mod frame;
pub mod picture;
pub mod folder;
pub mod lang;
pub mod parent;
pub mod signal;
pub mod socket;
pub mod session;
