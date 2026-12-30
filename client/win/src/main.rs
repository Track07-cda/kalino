// kalino-agent: the Windows hands and eyes of the Kalino core, a small HTTP server on the loopback address, with Kalino's
// window and its tray icon.
//
//     kalino-agent [--port 28765] [--token-file PATH | --token T | --no-token] [--no-keys] [--fake] [--app]
//     kalino-agent --pipe 28765
//     kalino-agent --window
//
// The agent watches the user's keys as well as the mouse (a key to tap to be heard, Esc to stop), with a low-level
// keyboard hook; --no-keys leaves the hook out, for an antivirus that takes it for a key logger, and the tray icon is
// clicked instead.
// --app is the app the user opened (the Start menu's Kalino): its window shows at once and it runs the core itself; a
// second start brings the window of the one that runs to the front. --window says nothing where Kalino's window can be
// had here, else how to have it (the WebView2 Runtime), and ends with 1: the installer asks so.
// --fake serves a stand-in desktop (fake.rs), the only one a build for another system has. The token guards the
// port: any program on the machine could otherwise move the mouse through it. Without --token, a token is read
// from the token file, made there the first time. --pipe joins its standard input and output to the agent's port
// on this machine's loopback address: a way in from where that address cannot be reached (WSL's mirrored network
// behind a firewall, say: client/win/relay.py there runs it once a connection).
#![cfg_attr(windows, windows_subsystem = "windows")]

use kalino_agent_core::*;
mod place;
#[cfg(any(windows, test))]
mod settings;
#[cfg(any(windows, test))]
mod tray;
#[cfg(any(windows, test))]
mod canvas;
#[cfg(any(windows, test))]
mod named;
#[cfg(windows)]
mod win;

use place::log;
use std::sync::Arc;
use launch::fail;

#[cfg(windows)]
fn real_desktop() -> Arc<dyn desktop::Desktop> {
    win::init();
    // started by kalino start, it ends with it, at once where that has ended already (the core names itself in PARENT)
    let _following = parent::follow(std::env::var(parent::PARENT).ok().as_deref(), std::time::Duration::from_secs(1));
    win::desktop()
}

#[cfg(not(windows))]
fn real_desktop() -> Arc<dyn desktop::Desktop> {
    fail("only --fake runs here: the real desktop is Windows'")
}

fn main() {
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--window") {
        std::process::exit(win::window_check());
    }
    launch::start(real_desktop, log, |agent, started, server| {
        #[cfg(windows)]
        {
            if !win::first_instance() {
                if started.app && win::asked_another() {
                    log("Kalino is open already: its window comes to the front");
                    std::process::exit(0);
                }
                fail("kalino-agent is already running");
            }
            let port = server.port();
            std::thread::spawn(move || server.serve_forever());
            win::run(agent, started, port);
        }
        #[cfg(not(windows))]
        let _ = (agent, started, server);
    }, true);
}
