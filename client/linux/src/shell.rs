//! The agent's window, from its library beside the program (client/tauri, window::LIBRARY), loaded where this system
//! has what that library needs (WebKitGTK 4.1): the window then runs on a thread of its own, in this process
//! (window::Shell). Without it the agent goes on as it would in a terminal, and says once how to have the window.

use crate::dl::Library;
use kalino_agent_core::lang;
use kalino_agent_core::window::{self, Do, Run, Shell};
use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The window's library, loaded from beside the program at `program` (a link to it followed); why not where it could
/// not be: not there, or a library it needs missing from this system.
pub fn load(program: &Path) -> Result<&'static Shell, String> {
    if let Some(s) = Shell::loaded() {
        return Ok(s);
    }
    let real = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    let file = real.parent().unwrap_or(Path::new("/")).join(window::LIBRARY);
    if !file.is_file() {
        return Err(format!("{} is not there", file.display()));
    }
    let library = Library::open(file.as_os_str().as_bytes())?;
    let (run, act) = (library.find(window::RUN)?, library.find(window::DO)?);
    Ok(Shell::found(unsafe { std::mem::transmute::<*mut c_void, Run>(run) },
                    unsafe { std::mem::transmute::<*mut c_void, Do>(act) }))
}

/// The line that says, once, how to have the window, with why it is not there.
pub fn missing(why: &str) -> String {
    #[rustfmt::skip]
    let line = lang::tr("Kalino's window needs WebKitGTK 4.1 ({why}). On Ubuntu or Debian: sudo apt install libwebkit2gtk-4.1-0, then start Kalino again. Until then, Kalino runs without its window.", &[("why", why)]);
    line
}
