//! Kalino's folder: what Kalino keeps of the user's on a computer, in one place of the user's own. Its settings, API
//! keys and sign-ins, the agent's token, each run's record, what the daily look at the releases saw, and what it
//! unpacks to run; and, unless the user chose another folder for them (INSTALL_VARIABLE), the versions an installer
//! put there, in a folder of their own (<folder>/versions/<version>/, its record beside the program). Outside it, each
//! where its system has such things:
//! the voice models in Hugging Face's cache, the kalino command in ~/.local/bin, Kalino.app among a Mac's
//! applications, the entry among a Linux desktop's applications.
//!
//! The folder is the one KALINO_HOME names, else ~/.kalino on macOS and Linux and %LOCALAPPDATA%\Kalino on Windows,
//! wherever the program is: as Windows software keeps its settings in the user's folder whichever disk it was
//! installed on. The one rule for the core and its agents (the Mac's agent, in Swift, keeps its own copy:
//! client/mac/Sources/KalinoCore/Folder.swift).

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The variable that names Kalino's folder.
pub const VARIABLE: &str = "KALINO_HOME";

/// The variable that names the folder an installer puts the versions in (each in its VERSIONS), where it is not
/// Kalino's folder: a disk of the user's choice. kalino update names it for the installer as the one its own version
/// is in (install_folder_of).
pub const INSTALL_VARIABLE: &str = "KALINO_INSTALL_DIR";

/// The folder the versions are in, in the folder an installer puts them in: each in a folder of its version's name
/// there, <folder>/versions/<version>/. An earlier installer put each beside Kalino's files, <folder>/<version>/.
pub const VERSIONS: &str = "versions";

/// An installer's record of an install, in its version's folder beside the program: the package's SHA-256, then the
/// files it put there.
pub const RECORD: &str = "installed.txt";

/// The core's settings file, in Kalino's folder (the language is kept in it, and the rest of config's).
pub const SETTINGS: &str = "settings.json";

/// What the daily look at the releases saw, in Kalino's folder: the day it last looked and the newest version for this
/// system it saw then (crates/kalino's update).
pub const NEWEST: &str = "newest.json";

/// The agent's token, in Kalino's folder: the core reads it and its agent on this computer writes it.
pub const TOKEN: &str = "agent.token";

/// The agent's log, where it has no console to write to (the Windows agent's, in Kalino's folder).
pub const AGENT_LOG: &str = "agent.log";

/// The Windows agent's own file in Kalino's folder, apart from the core's settings.json: what an older agent kept there
/// of the core's settings, until the core has it.
pub const WINDOW: &str = "window.json";

/// The folder in Kalino's folder where the window's web view keeps its own files (WebView2's, on Windows).
pub const WEB_VIEW: &str = "webview";

/// The user's home folder.
pub fn user_home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// The folder of the user's own programs: where Kalino's installer puts the kalino link, and uv and pipx their tools.
pub fn user_bin(home: &Path) -> PathBuf {
    home.join(".local").join("bin")
}

/// Whether the file at `p` is a program that runs: executable on Unix, there at all on Windows.
pub fn runnable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// The program `name` as a terminal finds it: on the PATH, else in the user's or a package manager's folder of
/// programs (user_bin, cargo's, Homebrew's), which an app opened from the Dock or a menu has none of on its PATH.
pub fn program_in_reach(name: &str) -> Option<PathBuf> {
    in_reach_of(name, &user_home())
}

/// program_in_reach for the user whose home is `home`.
fn in_reach_of(name: &str, home: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let usual = [user_bin(home), home.join(".cargo").join("bin"), PathBuf::from("/opt/homebrew/bin"),
                 PathBuf::from("/usr/local/bin")];
    path.into_iter().chain(usual).map(|d| d.join(&exe)).find(|p| runnable(p))
}

/// Kalino's folder, for this process.
pub fn kalino() -> PathBuf {
    kalino_for(&|name| std::env::var_os(name), &user_home())
}

/// This program, as the system started it: a link followed to the file, written plain.
pub fn program() -> PathBuf {
    std::env::current_exe().map(|p| p.canonicalize().map_or(p, plain)).unwrap_or_default()
}

/// The path as Python resolves it and as a user writes it: on Windows without the \\?\ that canonicalize puts in front,
/// so the core and its agents keep the same mark for a file.
pub fn plain(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    match s.strip_prefix("\\\\?\\") {
        Some(rest) if rest.starts_with("UNC\\") => PathBuf::from(format!("\\\\{}", &rest[4..])),
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// Kalino's folder for a process with the environment `var` gives, in the home folder `home`.
pub fn kalino_for(var: &dyn Fn(&str) -> Option<OsString>, home: &Path) -> PathBuf {
    if let Some(named) = var(VARIABLE).filter(|v| !v.is_empty()) {
        return PathBuf::from(named);
    }
    if cfg!(windows) {
        let local = var("LOCALAPPDATA").filter(|v| !v.is_empty()).map_or_else(|| home.join("AppData").join("Local"),
                                                                             PathBuf::from);
        return local.join("Kalino");
    }
    home.join(".kalino")
}

/// Whether `name` is a version's, as an installer names a version's folder and as its release names the version:
/// digits and dots.
pub fn is_version(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Whether the folder `folder` is an install an installer made: named as a version is, with a record whose first line
/// is a SHA-256 (the installers' own copies of this: installed in packaging/install.sh, Test-Installed in install.ps1).
pub fn is_install(folder: &Path) -> bool {
    let named = folder.file_name().and_then(|n| n.to_str()).is_some_and(is_version);
    let first = fs::read_to_string(folder.join(RECORD)).ok().and_then(|r| r.lines().next().map(str::to_string));
    named && first.is_some_and(|f| f.len() == 64 && f.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The folder of version `version` in the folder `folder` an installer puts the versions in.
pub fn version_folder(folder: &Path, version: &str) -> PathBuf {
    folder.join(VERSIONS).join(version)
}

/// The folder an installed program's version is kept in (Kalino's folder, or the one the user chose for them), its
/// own folder having the installer's record: the one above VERSIONS, or the one above its own where an earlier
/// installer put it beside Kalino's files (laid_out_before). None for a program no installer put there.
pub fn install_folder_of(program: &Path) -> Option<PathBuf> {
    let own = program.parent()?;
    if !own.join(RECORD).is_file() {
        return None;
    }
    let up = own.parent()?;
    match up.parent() {
        Some(top) if up.file_name().is_some_and(|n| n == VERSIONS) => Some(top.to_path_buf()),
        _ => Some(up.to_path_buf()),
    }
}

/// Whether an installed program is where an earlier installer put it: in a folder of its version's name beside
/// Kalino's files (<folder>/<version>/), outside VERSIONS.
pub fn laid_out_before(program: &Path) -> bool {
    let (Some(own), Some(folder)) = (program.parent(), install_folder_of(program)) else {
        return false;
    };
    own.parent() != Some(folder.join(VERSIONS).as_path())
}

/// The agent's token on this computer.
pub fn agent_token() -> PathBuf {
    kalino().join(TOKEN)
}

/// The folder, made when missing: its own folders as the system makes them, itself readable by the user alone.
pub fn private_folder(folder: &Path) -> io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    if let Some(up) = folder.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(up)?;
    }
    match private_builder().create(folder) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && folder.is_dir() => Ok(()),
        done => done,
    }
}

/// What makes a folder readable by the user alone, where the system has such modes.
#[cfg(unix)]
fn private_builder() -> fs::DirBuilder {
    let mut builder = fs::DirBuilder::new();
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

#[cfg(not(unix))]
fn private_builder() -> fs::DirBuilder {
    fs::DirBuilder::new()
}
