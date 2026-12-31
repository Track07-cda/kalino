//! A newer Kalino: the newest one released, and putting it in place of this one the way this one was put here. The
//! installer that comes with Kalino (install.sh, install.ps1 on Windows: the file the one-line install runs) knows the
//! releases: run with KALINO_NEWEST set, it says the newest version for this system and installs nothing; run with
//! KALINO_INSTALL_DIR naming the folder this version is kept in, it puts that version beside this one, in its
//! versions folder (kalino_wire::folder), and the versions before it go. An install it made has its record
//! (installed.txt) beside the program and is updated by it; uv's or pipx's tool is updated by uv or pipx; a wheel
//! installed with pip, by pip, which the user runs.
//! kalino update and the menu's item update it one way (update_now): the newest asked for there and then, and put in
//! place when it is later. Once a day besides, at Kalino's first start that day, the menu asks the same question by
//! itself (daily), where the setting check_updates is on: nothing about the user goes with it, nothing is put in place,
//! and a later version it saw is named in the menu. Versions are read as numbers alone (numbers): one Kalino cannot
//! read is never taken for one. As a version an installer put in place starts, its own installer tidies its install
//! (tidy): moves it into the versions folder where an earlier installer put it beside Kalino's files, and takes away a
//! version before it that was running as it was put in place.

use kalino_base::lang::tr;
use kalino_voice::install::{find, uv_tool};
use kalino_wire::folder::{self, is_version, version_folder, INSTALL_VARIABLE, VERSIONS};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Why a Kalino built from its source is not updated here.
fn built_line() -> String {
    tr("this Kalino was built from source: build the newer source", &[])
}

/// What the user sees while the newest Kalino is asked for.
pub fn asking_line() -> String {
    tr("Checking for updates…", &[])
}

/// What the user hears where this Kalino is the newest.
pub fn newest_line() -> String {
    tr("Kalino {version} is up to date", &[("version", VERSION)])
}

/// What the user hears where Kalino could not be updated.
pub fn not_updated_line(why: &str) -> String {
    tr("Kalino could not be updated: {why}", &[("why", why)])
}

/// This version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The installer that goes with the programs: every package carries it beside them.
pub const INSTALLER: &str = if cfg!(windows) { "install.ps1" } else { "install.sh" };
/// What an installer writes in the folder of an install it made: its package's SHA-256, then the files it put there.
pub use kalino_wire::folder::RECORD;
/// The longest the installer may take to name the newest version.
pub const ASKING: Duration = Duration::from_secs(30);
/// The longest a newer version may take to be put in place (a download on a slow line).
pub const PLACING: Duration = Duration::from_secs(15 * 60);
/// The variable that names, for the installer, the folder of the install it is to tidy (packaging/install.sh,
/// install.ps1).
pub const TIDY: &str = "KALINO_TIDY";
/// The longest the installer may take to tidy an install (a copy of it on a slow disk).
pub const TIDYING: Duration = Duration::from_secs(60);

/// How this Kalino was installed, and so how it is updated.
#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// By the installer, beside it: run again, it puts the newest version beside this one.
    Installer(PathBuf),
    /// As a tool, which this command updates (uv's, pipx's).
    Tool(&'static str),
    /// In a way only the user can update it in: with this command (pip's; uv's on Windows, once Kalino is quit).
    Yours(&'static str),
    /// Built from its source: nothing updates it but a new build.
    Built,
}

/// What putting a version in place ended in.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    /// The newer version is in place: the program to start it with.
    Placed(PathBuf),
    /// Only the user can do it: with this command.
    Yours(&'static str),
}

/// This program, as the system started it (kalino_wire::folder::program).
pub fn program() -> PathBuf {
    kalino_wire::folder::program()
}

/// How the program at `program` (a link followed) was installed.
pub fn how_of(program: &Path) -> How {
    let folder = program.parent().unwrap_or(Path::new(""));
    if folder.join(RECORD).is_file() {
        return How::Installer(folder.join(INSTALLER));
    }
    let path = program.to_string_lossy().replace('\\', "/");
    let tools = std::env::var("UV_TOOL_DIR").unwrap_or_default().replace('\\', "/");
    if path.contains("/uv/tools/kalino/") || (!tools.is_empty() && path.starts_with(&format!("{tools}/kalino/"))) {
        return How::Tool("uv tool upgrade kalino");
    }
    if path.contains("/pipx/venvs/kalino/") {
        return How::Tool("pipx upgrade kalino");
    }
    if folder.parent().is_some_and(|environment| kalino_voice::install::shared(environment).is_dir()) {
        return How::Yours("pip install -U kalino");
    }
    if cfg!(windows) && uv_tool().is_some_and(|tool| tool.is_dir()) {
        return How::Yours("uv tool upgrade kalino");     // uv copied the program out of its tool: it is in use
    }
    How::Built
}

/// The installer that came with the program at `program`, which knows the releases; none with a program built here.
pub fn installer(program: &Path) -> Option<PathBuf> {
    let folder = program.parent()?;
    Some(find(INSTALLER, folder, uv_tool().as_deref())).filter(|p| p.is_file())
}

/// A version's numbers, part by part (0.10.0: 0, 10, 0), as Kalino reads a version: MAJOR.MINOR.PATCH, each part a
/// number (the installers name the packages so, packaging/install.sh and install.ps1, and the Mac's app reads its
/// own so, AppBundle.numbers). None for a version it cannot read: a part that is no number (0.3.0-rc1, 1..2, an empty
/// one), or a number too large.
pub fn numbers(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok()).flatten())
        .collect()
}

/// A version Kalino cannot read (numbers), as it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct Unreadable(pub String);

/// Why a version could not be compared, in the user's language: it cannot be read.
pub fn unreadable_line(version: &str) -> String {
    tr("unrecognized version {version}", &[("version", version)])
}

/// Whether version `a` comes after version `b`: part by part as numbers (0.10.0 after 0.9.0), a missing part 0. The
/// first of the two that cannot be read (numbers), where one cannot: it is never taken for a number.
pub fn later(a: &str, b: &str) -> Result<bool, Unreadable> {
    let read = |v: &str| numbers(v).ok_or_else(|| Unreadable(v.to_string()));
    let (a, b) = (read(a)?, read(b)?);
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return Ok(x > y);
        }
    }
    Ok(false)
}

/// The installer at `installer`, run as its system runs one.
fn command(installer: &Path) -> Command {
    let mut c = if cfg!(windows) {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]);
        c
    } else {
        Command::new("sh")
    };
    c.arg(installer);
    c
}

/// The last line `text` has that says something.
fn last_line(text: &str) -> &str {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("")
}

/// What `c` wrote (out, then its errors) and whether it ended well, when it ends within `within` (stopped after);
/// why not. The standard input is none.
fn run(mut c: Command, within: Duration) -> Result<(bool, String, String), std::io::Error> {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let read = |pipe: Option<Box<dyn Read + Send>>| std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()   // a console's other code page (GBK) said all the same
    });
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let end = Instant::now() + within;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((status.success(), out.join().unwrap_or_default(), err.join().unwrap_or_default()));
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            let seconds = within.as_secs().to_string();
            return Err(std::io::Error::other(tr("it took longer than {seconds} s", &[("seconds", &seconds)])));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The newest version released for this system, as the installer at `installer` names it; why not.
pub fn newest(installer: &Path) -> Result<String, String> {
    let mut c = command(installer);
    c.env("KALINO_NEWEST", "1");
    let (ok, out, err) = run(c, ASKING).map_err(|e| e.to_string())?;
    let said = last_line(&out);
    if ok && is_version(said) {
        Ok(said.to_string())
    } else {
        Err(match last_line(&err) {
            "" => tr("its installer reported no version", &[]),
            why => why.to_string(),
        })
    }
}

/// The newest version released for this system, as the installer that came with this program names it (newest); why
/// not.
pub fn newest_here() -> Result<String, String> {
    newest(&installer(&program()).ok_or_else(built_line)?)
}

/// The version the program at `program` says it is (kalino --version: its last word); empty where it says none.
pub fn version_of(program: &Path) -> String {
    let said = Command::new(program).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output();
    said.map(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().last().unwrap_or("").to_string())
        .unwrap_or_default()
}

/// Why a tool's update left the version it had: the package index it reads (PyPI, or a mirror behind it) does not
/// have the newest one yet, which the release's own page has.
fn not_in_index_line(version: &str) -> String {
    tr("{version} is not on PyPI yet; try again later", &[("version", version)])
}

/// Puts version `newest` in place of the program at `program`, installed as `how` says: what it ended in, else why
/// not. What the installer or tool writes is kept from the terminal, and its last line is why it failed. A tool that
/// ends well with the version it had (its index has no newer one) has not updated it; one whose program says no
/// version, or one that cannot be read, is not known to have left it, and has.
pub fn apply(program: &Path, newest: &str, how: &How) -> Result<Done, String> {
    let (c, then) = match how {
        How::Installer(installer) => {
            // the newer version goes where this one is kept, wherever the user had it installed
            let exe = program.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("kalino"));
            let kept = install_folder(program).unwrap_or_default();
            let mut c = command(installer);
            c.env(INSTALL_VARIABLE, &kept);
            (c, version_folder(&kept, newest).join(exe))
        }
        How::Tool(line) => {
            let mut words = line.split(' ');
            let name = words.next().unwrap_or_default();
            let mut c = Command::new(folder::program_in_reach(name).unwrap_or_else(|| PathBuf::from(name)));
            c.args(words);
            (c, program.to_path_buf())
        }
        How::Yours(line) => return Ok(Done::Yours(line)),
        How::Built => return Err(built_line()),
    };
    match run(c, PLACING) {
        Ok((true, ..)) if matches!(how, How::Tool(_)) && then.is_file()
                          && later(newest, &version_of(&then)) == Ok(true) => Err(not_in_index_line(newest)),
        Ok((true, ..)) if then.is_file() => Ok(Done::Placed(then)),
        Ok((true, ..)) => Err(tr("the new version was not found at {path}",
                                 &[("path", &then.display().to_string())])),
        Ok((false, out, err)) => Err(match (last_line(&err), last_line(&out)) {
            ("", "") => tr("its installer failed", &[]),
            ("", why) | (why, _) => why.to_string(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match how {
            How::Tool(line) => Ok(Done::Yours(line)),          // the tool is not on the PATH: the user has it
            _ => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    }
}

/// Where an earlier installer put the versions before Kalino had its folder: among the records (places::earlier).
fn earlier_records() -> PathBuf {
    kalino_base::places::earlier(&|name| std::env::var_os(name), &kalino_base::places::home()).records
}

/// The folder the install of the program at `program` is kept in (folder::install_folder_of), but Kalino's folder for
/// one an earlier installer put among the records (earlier_records, ~/.local/share/kalino): where the installer is to
/// put its versions. None for a program no installer put there.
pub fn install_folder(program: &Path) -> Option<PathBuf> {
    let kept = folder::install_folder_of(program)?;
    Some(if earlier_records().canonicalize().is_ok_and(|r| r == kept) { kalino_base::places::kalino() } else { kept })
}

/// Whether the install of the program at `program` is its installer's to tidy: where an earlier installer put it
/// (folder::laid_out_before, or among the records), or with another version's install (folder::is_install) still
/// there (in the versions folder, beside Kalino's files, or among the records), one that ran as this one was put in
/// place. False for a program no installer put there.
pub fn untidy(program: &Path) -> bool {
    let (Some(own), Some(kept)) = (program.parent(), install_folder(program)) else {
        return false;
    };
    if folder::laid_out_before(program) || folder::install_folder_of(program).as_ref() != Some(&kept) {
        return true;
    }
    let within = |f: &PathBuf| std::fs::read_dir(f).into_iter().flatten().flatten();
    [kept.join(VERSIONS), kept, earlier_records()].iter().flat_map(within).any(|e| {
        let path = e.path();
        path != own && folder::is_install(&path)
    })
}

/// The install of the program at `program` tidied as it starts, where it is untidy, by the installer beside it (TIDY
/// naming the install's folder, INSTALL_VARIABLE the folder it is to be kept in: install_folder), where the kalino link
/// (on Windows the user's PATH) leads to it: moved into the versions folder there where an earlier installer put it,
/// the link (the PATH) led there; then the versions before it gone, each but one that runs (it goes at a later start).
/// This one is left whole. Where it was moved: the program to run in place of this one. What the installer writes is
/// kept from the terminal.
pub fn tidy(program: &Path) -> Option<PathBuf> {
    if !untidy(program) {
        return None;
    }
    let (own, installer, kept) = (program.parent()?, installer(program)?, install_folder(program)?);
    let mut c = command(&installer);
    c.env(TIDY, own).env(INSTALL_VARIABLE, &kept);
    let (ok, out, _) = run(c, TIDYING).ok()?;
    let moved = Path::new(last_line(&out)).join(program.file_name()?);
    (ok && moved.is_absolute() && moved.is_file()).then_some(moved)
}

/// What updating now ended in.
#[derive(Clone, Debug, PartialEq)]
pub enum Updated {
    /// This one is the newest.
    Newest,
    /// That version is in place: the program to start it with.
    Placed(String, PathBuf),
    /// That version is out, and only the user can put it in place: with this command.
    Yours(String, &'static str),
}

/// Kalino updated now, the one way kalino update and the menu's item update it: the newest version asked for there and
/// then, and when it is later than this one, put in place the way the program at `program` was installed, `said` told
/// first which version is being put in place. Why not, else: a version of the two that cannot be read is said so.
pub fn update_now(program: &Path, said: &mut dyn FnMut(&str)) -> Result<Updated, String> {
    let Some(installer) = installer(program) else {
        return Err(built_line());
    };
    let newest = newest(&installer)?;
    match later(&newest, VERSION) {
        Ok(true) => {}
        Ok(false) => return Ok(Updated::Newest),
        Err(Unreadable(version)) => return Err(unreadable_line(&version)),
    }
    said(&tr("Updating Kalino to {version}…", &[("version", &newest)]));
    Ok(match apply(program, &newest, &how_of(program))? {
        Done::Placed(next) => Updated::Placed(newest, next),
        Done::Yours(command) => Updated::Yours(newest, command),
    })
}

/// The day as the daily look counts days: the local date, as 2026-12-29.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// The file the daily look keeps what it saw in, in Kalino's folder (folder::NEWEST).
pub fn looked_file() -> PathBuf {
    kalino_base::places::kalino().join(folder::NEWEST)
}

/// What the daily look keeps: the day it last looked, the newest version for this system it saw then, and the version
/// it could not read (numbers) as it compared them, where one could not be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looked {
    pub day: String,
    pub newest: String,
    pub unreadable: String,
}

impl Looked {
    /// What `file` keeps: nothing looked at where it keeps nothing, or cannot be read.
    pub fn read(file: &Path) -> Looked {
        let kept = kalino_base::places::read_private(file).unwrap_or_default();
        let text = |key: &str| kept.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        Looked { day: text("looked"), newest: text("newest"), unreadable: text("unreadable") }
    }

    fn write(&self, file: &Path) -> std::io::Result<()> {
        let mut kept = json!({"looked": self.day, "newest": self.newest});
        if !self.unreadable.is_empty() {
            kept["unreadable"] = json!(self.unreadable);
        }
        kalino_base::places::write_private(file, &kept)
    }
}

/// Whether the daily look is due on day `today` (as today() says it), the last one kept being `looked`: once a day, at
/// the first start that day.
pub fn due(looked: &Looked, today: &str) -> bool {
    looked.day != today
}

/// The daily look, kept in `file`: where it is due on day `today` (due), the newest version for this system asked for
/// with `ask` (newest_here, which a test stands in for) and kept with the day; else what the last look kept. A later
/// version than `this` that it saw, else None. Nothing is said: a look that failed keeps nothing (the next start looks
/// again) and goes on with what the last one saw; a version that cannot be read is kept as unreadable, never named.
pub fn daily(file: &Path, today: &str, this: &str, ask: &dyn Fn() -> Result<String, String>) -> Option<String> {
    let mut looked = Looked::read(file);
    let mut changed = false;
    if due(&looked, today) {
        if let Ok(newest) = ask() {
            looked = Looked { day: today.to_string(), newest, unreadable: String::new() };
            changed = true;
        }
    }
    let found = match later(&looked.newest, this) {
        _ if looked.newest.is_empty() => None,
        Ok(newer) => newer.then(|| looked.newest.clone()),
        Err(Unreadable(version)) => {
            changed |= looked.unreadable != version;
            looked.unreadable = version;
            None
        }
    };
    if changed {
        let _ = looked.write(file);
    }
    found
}

/// The program to start in this process's place once the session has ended.
static AGAIN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Has `program` started in this process's place once the session has ended (the program's main does it).
pub fn start_again(program: PathBuf) {
    *AGAIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(program);
}

/// The program to start in this process's place, once start_again asked for it.
pub fn again() -> Option<PathBuf> {
    AGAIN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether a session started again after an update can be in this process's place: where a process can be replaced
/// (Unix). Elsewhere the user starts it.
pub const IN_PLACE: bool = cfg!(unix);

/// What the program started again is given, of this one's command line (`args`, after the program's name): the same,
/// but the language (kept already, and not to be said again) and a sign-in done (kalino login starts the session
/// after it: the session is what starts again).
pub fn again_args(args: &[String]) -> Vec<String> {
    if args.first().is_some_and(|a| a == "login") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == kalino_base::lang::OPTION {
            words.next();
        } else if !word.starts_with(&format!("{}=", kalino_base::lang::OPTION)) {
            out.push(word.clone());
        }
    }
    out
}

/// Puts `program` in this process's place, given `args`; why it could not (this process goes on then).
pub fn replace(program: &Path, args: &[String]) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Command::new(program).args(args).exec().to_string()
    }
    #[cfg(not(unix))]
    {
        let _ = (program, args);
        tr("a running program cannot be replaced here", &[])
    }
}
