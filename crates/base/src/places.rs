//! Where Kalino keeps things on this machine: its folder (kalino_wire::folder), with the settings and sign-ins (each
//! file readable by the user alone) and the records of each run (screenshots, trace, timings); what earlier versions
//! kept elsewhere, moved into it (gather); and where an agent listens. The file bytes are those of earlier versions, so
//! what they wrote is read here.

use crate::json;
use kalino_wire::folder;
use serde_json::{Map, Value};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// kalino-agent's port unless started with --port.
pub use kalino_wire::wire::PORT as AGENT_PORT;

/// The variable that names Kalino's folder (kalino_wire::folder).
pub use kalino_wire::folder::VARIABLE as KALINO_HOME;

/// What a line ends with in a file Python writes as text: Windows turns each new line into two characters.
pub const LINE_END: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// The user's home folder.
pub fn home() -> PathBuf {
    folder::user_home()
}

/// Kalino's folder (kalino_wire::folder): its settings and sign-ins, each run's record, what it unpacks.
pub fn kalino() -> PathBuf {
    folder::kalino()
}

/// The core's settings file, in Kalino's folder (kalino_wire::folder).
pub use kalino_wire::folder::SETTINGS;

/// The folder of each run's record, in Kalino's folder unless the setting records names another.
pub const RUNS: &str = "runs";

/// The folder of what each API has spent, in Kalino's folder.
pub const SPEND: &str = "spend";

/// What the API `kind` has spent (models' spend), in Kalino's folder `folder`.
pub fn spend_in(folder: &Path, kind: &str) -> PathBuf {
    folder.join(SPEND).join(format!("{kind}.json"))
}

/// The user's prices for models Kalino has none for (models' spend).
pub fn prices_file() -> PathBuf {
    kalino().join("prices.json")
}

/// The agent's token: this computer's, or a copy of another's.
pub fn agent_token() -> PathBuf {
    folder::agent_token()
}

/// Where versions before Kalino's folder kept its things: settings and sign-ins, records, and what they unpacked, in
/// the folders the XDG variables name (on Windows too, under the user's home); and on Windows the agent's own (its
/// settings and log), in %LOCALAPPDATA%\Kalino.
pub fn earlier(var: &dyn Fn(&str) -> Option<OsString>, home: &Path) -> Earlier {
    let named = |v: &str, fallback: &[&str]| {
        let given = var(v).filter(|x| !x.is_empty());
        given.map_or_else(|| fallback.iter().fold(home.to_path_buf(), |p, part| p.join(part)), PathBuf::from).join("kalino")
    };
    let local = var("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|l| PathBuf::from(l).join("Kalino"));
    Earlier { settings: named("XDG_CONFIG_HOME", &[".config"]), records: named("XDG_DATA_HOME", &[".local", "share"]),
              unpacked: named("XDG_CACHE_HOME", &[".cache"]), agent: local.filter(|_| cfg!(windows)) }
}

/// The folders earlier versions kept Kalino's things in (earlier).
pub struct Earlier {
    pub settings: PathBuf,
    pub records: PathBuf,
    pub unpacked: PathBuf,
    pub agent: Option<PathBuf>,
}

/// What Kalino keeps in its folder that earlier versions kept elsewhere: each file and folder by its name (`names`,
/// as each is named where it is defined), and in the folder they unpacked into, the folder of that (`unpacked`).
pub struct Kept<'a> {
    pub names: &'a [OsString],
    pub unpacked: &'a str,
}

/// What earlier versions kept outside Kalino's folder, moved into it at the first start of a version that has one,
/// where Kalino's folder is its own: the one it has with no KALINO_HOME. A folder named for one run alone (KALINO_HOME
/// set by hand, a build from source run where it was built) takes nothing in. The folders things were moved from,
/// each once.
pub fn gather(kept: &Kept) -> Vec<PathBuf> {
    let (to, home, var) = (kalino(), home(), |n: &str| std::env::var_os(n));
    if !its_own(&to, &var, &home) {
        return Vec::new();
    }
    gather_into(&to, &earlier(&var, &home), &home, kept)
}

/// Whether `to` is Kalino's own folder for a process with the environment `var` gives, in the home folder `home`: the
/// one it has with no KALINO_HOME.
pub fn its_own(to: &Path, var: &dyn Fn(&str) -> Option<OsString>, home: &Path) -> bool {
    to == folder::kalino_for(&|n| if n == folder::VARIABLE { None } else { var(n) }, home)
}

/// gather, into the folder `to`, from the folders `from`, `home` being the user's home folder. Each of the kept names
/// in the settings' and the records' folders goes in, but one the folder has already (that stays where it was, as it
/// was) and a link (where it leads is the user's); their locks are let go; anything else of theirs stays, and the folder
/// with it. A file or folder that cannot be renamed into place (another disk) is copied under a name of its own, then
/// renamed, then let go where it was. What they unpacked is let go, to be unpacked again. On Windows the agent kept its
/// own settings in settings.json in %LOCALAPPDATA%\Kalino (its log beside them): they come in under their own name
/// (folder::WINDOW), from there or in what is now Kalino's folder; and emptied folders that are no system's own go (the
/// .config, .local and .cache the earlier versions made under the user's home).
pub fn gather_into(to: &Path, from: &Earlier, home: &Path, kept: &Kept) -> Vec<PathBuf> {
    let theirs = |old: &Path| old.is_dir() && !same(old, to);
    let own = to.join(SETTINGS);                       // the Windows agent's, in what is now Kalino's folder
    let agents_here = cfg!(windows) && own.is_file() && agents_own(&own);
    let mut moved = Vec::new();
    let olds: Vec<&PathBuf> = [Some(&from.settings), Some(&from.records), from.agent.as_ref()].into_iter().flatten()
        .filter(|old| theirs(old)).collect();
    if (olds.is_empty() && !agents_here) || private_folder(to).is_err() {
        return moved;
    }
    if agents_here {
        // the agent's own settings, under their own name: an older copy where the agent wrote its newer ones there
        let window = to.join(folder::WINDOW);
        let _ = if window.exists() { fs::remove_file(&own) } else { fs::rename(&own, window) };
    }
    for old in olds {
        let agents = from.agent.as_ref() == Some(old);
        for name in kept.names {
            let path = old.join(name);
            let _ = fs::remove_file(old.join(format!("{}.lock", name.to_string_lossy())));     // its file there or not
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            let windows = agents && name.as_os_str() == SETTINGS && agents_own(&path);
            let into = to.join(if windows { OsString::from(folder::WINDOW) } else { name.clone() });
            if into.exists() {
                if name.as_os_str() == folder::TOKEN || windows {
                    let _ = fs::remove_file(&path);    // made anew already (the agent started first): this one is old
                }
                continue;
            }
            if move_into(&path, &into) && !moved.contains(old) {
                moved.push(old.clone());
            }
        }
        if agents {
            let _ = fs::remove_file(old.join(folder::AGENT_LOG));
        }
        let _ = fs::remove_dir(old);                   // emptied
    }
    if theirs(&from.unpacked) {
        let unpacked = from.unpacked.join(kept.unpacked);
        if fs::symlink_metadata(&unpacked).is_ok_and(|m| m.is_dir()) {
            let _ = fs::remove_dir_all(&unpacked);
        }
        let _ = fs::remove_dir(&from.unpacked);
    }
    if cfg!(windows) {
        for made in [home.join(".config"), home.join(".local").join("share"), home.join(".local"), home.join(".cache")] {
            let _ = fs::remove_dir(made);              // only an empty one goes
        }
    }
    moved
}

/// `path` (a file or a folder of Kalino's) at `into`: renamed there, else copied (copy_into). Whether it is there now.
fn move_into(path: &Path, into: &Path) -> bool {
    fs::rename(path, into).is_ok() || copy_into(path, into)
}

/// move_into where `path` cannot be renamed: copied under a name of its own beside `into`, renamed into place once
/// whole, then let go where it was.
fn copy_into(path: &Path, into: &Path) -> bool {
    let name = into.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let coming = into.with_file_name(format!(".{name}.{}.moving", std::process::id()));
    let copied = if path.is_dir() { copy_folder(path, &coming) } else { fs::copy(path, &coming).map(|_| ()) };
    if copied.and_then(|()| fs::rename(&coming, into)).is_err() {
        let _ = if coming.is_dir() { fs::remove_dir_all(&coming) } else { fs::remove_file(&coming) };
        return false;
    }
    let _ = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    true
}

/// The folder `from` copied whole to `to`, its links left out.
fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let into = to.join(entry.file_name());
        if kind.is_dir() {
            copy_folder(&entry.path(), &into)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), into)?;
        }
    }
    Ok(())
}

/// Whether a settings file is the Windows agent's own (its panel and where it was: client/win/src/settings.rs): the
/// core writes none of these.
fn agents_own(file: &Path) -> bool {
    read_private(file).is_ok_and(|v| ["panel", "place", "trigger"].iter().any(|k| v.get(k).is_some()))
}

/// Whether two paths are the same folder, or one is in the other (Kalino's folder named as an earlier one).
fn same(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let (a, b) = (full(a), full(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// A settings or sign-in file: written whole in one step, readable by the user alone (its folder too, when it is
/// made here), laid out as Python's json.dump(data, f, indent=1) lays it out.
pub fn write_private(path: &Path, data: &Value) -> io::Result<()> {
    private_folder(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // the process and a count of its own: two threads writing at once each write a file of their own
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let tmp = path.with_file_name(format!("{name}.{}.{n}.tmp", std::process::id()));
    let mut open = OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(&tmp)?.write_all(json::dumps(data, json::FILE).replace('\n', LINE_END).as_bytes())?;
    fs::rename(&tmp, path)
}

/// What write_private wrote; {} when there is no such file, and an error of kind InvalidData when it is not JSON.
pub fn read_private(path: &Path) -> io::Result<Value> {
    if !path.exists() {
        return Ok(Value::Object(Map::new()));
    }
    serde_json::from_slice(&fs::read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// The folder, made when missing, readable by the user alone (kalino_wire::folder).
pub use kalino_wire::folder::private_folder;
