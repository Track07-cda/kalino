//! The kalino program: its command line, the questions it asks in a terminal, the model picked and
//! kept, the sign-in, and the start up to the session, which the engine runs.
//!
//! The modules: the terminal (screen), a command line read as argparse reads it (args),
//! the lines and questions of the start (prompt), a newer version and putting it in place (update), the settings
//! besides the providers' (config), the providers and their settings (providers), the model picked in a terminal
//! (choose), the agent's menu (menu), a session's options and the engine that runs one (session), the ears speech
//! recognition is heard with (hearing), the start (start), the session run by the engine's runtime (live), and the
//! command line (cli). How a line looks in a terminal is the engine's (kalino_engine::terminal).

#[cfg(test)]
pub mod testing;
pub mod screen;
pub mod args;
pub mod prompt;
pub mod update;
pub mod config;
pub mod providers;
pub mod hearing;
pub mod choose;
pub mod menu;
pub mod session;
pub mod start;
pub mod live;
pub mod cli;
