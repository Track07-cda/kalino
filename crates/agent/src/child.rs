//! The core as the child of the agent that is the app the user opened (kalino-agent --app): started again each time
//! it ends, after a wait that grows while it keeps ending, and stopped before the app quits. The same as the Mac's
//! (client/mac/Sources/KalinoCore/Child.swift).

use crate::bridge::CORE_LINES;
use crate::lang;
use crate::parent::PARENT;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long to wait before starting again a program that ended: 1, 2, 4 … seconds, at most `most`; from `first` again
/// once it had run `settled` seconds.
#[derive(Clone, Debug)]
pub struct Backoff {
    pub first: f64,
    pub most: f64,
    pub settled: f64,
    wait: f64,
}

impl Backoff {
    pub fn new(first: f64, most: f64, settled: f64) -> Backoff {
        Backoff { first, most, settled, wait: first }
    }

    /// The wait before the next start, the program having run `ran` seconds this time.
    pub fn next(&mut self, ran: f64) -> f64 {
        if ran >= self.settled {
            self.wait = self.first;
        }
        let now = self.wait;
        self.wait = self.most.min(self.wait * 2.0);
        now
    }
}

impl Default for Backoff {
    fn default() -> Backoff {
        Backoff::new(1.0, 30.0, 60.0)
    }
}

/// The last lines a program wrote, from the pieces its output comes in: a line cut between two pieces is one line once
/// its end has come.
#[derive(Clone, Debug)]
pub struct Tail {
    pub most: usize,
    lines: Vec<String>,
    partial: Vec<u8>,
}

impl Tail {
    pub fn new(most: usize) -> Tail {
        Tail { most, lines: Vec::new(), partial: Vec::new() }
    }

    pub fn put(&mut self, piece: &[u8]) {
        self.partial.extend_from_slice(piece);
        while let Some(end) = self.partial.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            self.lines.push(String::from_utf8_lossy(&line[..line.len() - 1]).into_owned());
        }
        if self.lines.len() > self.most {
            self.lines.drain(..self.lines.len() - self.most);
        }
    }

    /// The whole lines so far.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The lines, the one still being written last.
    pub fn all(&self) -> Vec<String> {
        let mut all = self.lines.clone();
        if !self.partial.is_empty() {
            all.push(String::from_utf8_lossy(&self.partial).into_owned());
        }
        let from = all.len().saturating_sub(self.most);
        all.split_off(from)
    }

    pub fn text(&self) -> String {
        self.all().join("\n")
    }
}

struct State {
    backoff: Backoff,
    pid: Option<u32>,                           // the program while it runs
    started_at: Instant,
    stopping: bool,
    output: Tail,
    starts: usize,
    missing: bool,
}

struct Inner {
    program: PathBuf,
    arguments: Vec<String>,
    environment: Vec<(String, String)>,
    once: bool,
    state: Mutex<State>,
    ended: Condvar,                             // told when the program ends, and when it is to stop
    changed: Box<dyn Fn(bool) + Send + Sync>,
    finished: Box<dyn Fn(i32) + Send + Sync>,
}

/// A program the agent runs as its child and starts again each time it ends, after a wait that grows while it keeps
/// ending (Backoff): the core, for the app that holds the user's window. Its input is empty, its output kept, the last
/// lines of it (Tail), and it is told who its parent is in PARENT, so it ends with the agent however the agent ends.
/// Stopped, it is asked to end (SIGTERM), then made to (SIGKILL) when it has not within the time given, and is not
/// started again; nor is a program that is not there (Kalino removed): `gone` says so. Run `once`, it is not started
/// again when it ends, and `finished` is told how it ended. `changed` is told whether it runs, each time that changes.
#[derive(Clone)]
pub struct Child(Arc<Inner>);

impl Child {
    pub fn new(program: &Path, arguments: &[String], environment: &[(String, String)], backoff: Backoff, once: bool,
               changed: impl Fn(bool) + Send + Sync + 'static, finished: impl Fn(i32) + Send + Sync + 'static) -> Child {
        let mut env: Vec<(String, String)> = environment.iter().filter(|(k, _)| k != PARENT).cloned().collect();
        env.push((PARENT.into(), std::process::id().to_string()));
        Child(Arc::new(Inner {
            program: program.to_path_buf(),
            arguments: arguments.to_vec(),
            environment: env,
            once,
            state: Mutex::new(State { backoff, pid: None, started_at: Instant::now(), stopping: false,
                                      output: Tail::new(CORE_LINES), starts: 0, missing: false }),
            ended: Condvar::new(),
            changed: Box::new(changed),
            finished: Box::new(finished),
        }))
    }

    /// The program, run again each time it ends, until stopped.
    pub fn start(&self) {
        let inner = self.0.clone();
        std::thread::Builder::new().name("kalino-child".into()).spawn(move || inner.keep_running())
            .expect("a thread for the child");
    }

    /// The last lines it wrote, or why it could not be started.
    pub fn said(&self) -> String {
        self.0.state.lock().unwrap().output.text()
    }

    /// The same, line by line, the newest last.
    pub fn lines(&self) -> Vec<String> {
        self.0.state.lock().unwrap().output.all()
    }

    /// How many times it has been started.
    pub fn started(&self) -> usize {
        self.0.state.lock().unwrap().starts
    }

    pub fn running(&self) -> bool {
        self.0.state.lock().unwrap().pid.is_some()
    }

    /// Its program is not there: it is not started again.
    pub fn gone(&self) -> bool {
        self.0.state.lock().unwrap().missing
    }

    /// Ask it to end and wait up to `within` seconds, then end it (and wait for it to be gone); it is not started
    /// again. From any thread.
    pub fn stop(&self, within: f64) {
        let inner = &self.0;
        let mut s = inner.state.lock().unwrap();
        s.stopping = true;
        inner.ended.notify_all();
        let Some(pid) = s.pid else { return };
        signal(pid, TERM);
        let deadline = Instant::now() + Duration::from_secs_f64(within.max(0.0));
        while s.pid == Some(pid) && Instant::now() < deadline {
            s = inner.ended.wait_timeout(s, deadline - Instant::now()).unwrap().0;
        }
        if s.pid == Some(pid) {
            signal(pid, KILL);
            let reaped = Instant::now() + Duration::from_secs(2);
            while s.pid == Some(pid) && Instant::now() < reaped {
                s = inner.ended.wait_timeout(s, reaped - Instant::now()).unwrap().0;
            }
        }
    }
}

impl Inner {
    /// On the child's own thread: the program started, waited for, and started again after the wait, until it is
    /// stopped, run once, or not there.
    fn keep_running(self: Arc<Self>) {
        loop {
            if self.state.lock().unwrap().stopping {
                return;
            }
            if !runnable(&self.program) {
                let path = self.program.display().to_string();
                {
                    let mut s = self.state.lock().unwrap();
                    s.missing = true;
                    let why = lang::tr("Kalino was not found at {path}: reinstall it", &[("path", &path)]);
                    s.output.put(format!("{why}\n").as_bytes());
                }
                (self.changed)(false);
                (self.finished)(-1);
                return;
            }
            let status = self.run();
            (self.changed)(false);
            if self.once {
                (self.finished)(status);
                return;
            }
            let mut s = self.state.lock().unwrap();
            if s.stopping {
                return;
            }
            let ran = s.started_at.elapsed().as_secs_f64();
            let wait = Duration::from_secs_f64(s.backoff.next(ran));
            let until = Instant::now() + wait;
            while !s.stopping && Instant::now() < until {
                s = self.ended.wait_timeout(s, until - Instant::now()).unwrap().0;
            }
        }
    }

    /// The program once, from its start to its end: how it ended (-1: it did not start, or a signal ended it).
    fn run(self: &Arc<Self>) -> i32 {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).envs(self.environment.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        unseen(&mut command);
        let mut s = self.state.lock().unwrap();
        s.starts += 1;
        s.started_at = Instant::now();
        let mut process = match command.spawn() {
            Ok(p) => p,
            Err(e) => {
                let why = lang::tr("Kalino at {path} did not start: {error}",
                                   &[("path", &self.program.display().to_string()), ("error", &e.to_string())]);
                s.output.put(format!("{why}\n").as_bytes());
                return -1;
            }
        };
        s.pid = Some(process.id());
        drop(s);
        let readers: Vec<_> = [process.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>),
                               process.stderr.take().map(|e| Box::new(e) as Box<dyn Read + Send>)]
            .into_iter().flatten().map(|from| self.reader(from)).collect();
        (self.changed)(true);
        let status = process.wait().ok().and_then(|st| st.code()).unwrap_or(-1);
        for r in readers {
            let _ = r.join();
        }
        let mut s = self.state.lock().unwrap();
        s.pid = None;
        self.ended.notify_all();
        status
    }

    /// A thread that keeps what the program writes to one of its outputs, in its Tail.
    fn reader(self: &Arc<Self>, mut from: Box<dyn Read + Send>) -> std::thread::JoinHandle<()> {
        let inner = self.clone();
        std::thread::spawn(move || {
            let mut piece = [0u8; 4096];
            while let Ok(n) = from.read(&mut piece) {
                if n == 0 {
                    break;
                }
                inner.state.lock().unwrap().output.put(&piece[..n]);
            }
        })
    }
}

/// The variable that names the core for a build of one's own (a checkout).
pub const CORE_VARIABLE: &str = "KALINO_CORE";

/// The core the app runs: the one KALINO_CORE names (`named`), else kalino beside the agent's program (a link to it
/// followed: an install's folder), else the one in the bin beside the share/kalino the program is in (a wheel's, as
/// uv and pipx install it), else the user's (~/.local/bin/kalino, where an install puts its link). The first that is
/// there; the first named when none is (the app then says it is gone).
pub fn core(named: Option<&str>, program: &Path, home: &Path) -> PathBuf {
    let exe = if cfg!(windows) { "kalino.exe" } else { "kalino" };
    let real = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    let folder = real.parent().unwrap_or(Path::new("/"));
    let mut all: Vec<PathBuf> = named.filter(|n| !n.is_empty()).map(PathBuf::from).into_iter().collect();
    all.push(folder.join(exe));
    if folder.ends_with("share/kalino") {
        if let Some(top) = folder.parent().and_then(Path::parent) {
            all.push(top.join("bin").join(exe));
        }
    }
    all.push(home.join(".local").join("bin").join(exe));
    all.iter().find(|p| runnable(p)).unwrap_or(&all[0]).clone()
}

/// The core's flags for the agent it is to use (crates/kalino/src/cli.rs: AGENT), its URL and its token's file.
pub const AGENT_FLAGS: [&str; 2] = ["--agent", "--agent-token-file"];

/// What the app runs the core with: the session's start, on the agent at `url` with its token in `token_file`.
pub fn arguments(url: &str, token_file: &str) -> Vec<String> {
    vec!["start".into(), AGENT_FLAGS[0].into(), url.into(), AGENT_FLAGS[1].into(), token_file.into()]
}

#[cfg(unix)]
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(p: &Path) -> bool {
    p.is_file()
}

const TERM: i32 = 15;
const KILL: i32 = 9;

#[cfg(unix)]
fn signal(pid: u32, sig: i32) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    unsafe {
        kill(pid as i32, sig);
    }
}

#[cfg(not(unix))]
fn signal(pid: u32, _sig: i32) {
    let mut kill = Command::new("taskkill");
    kill.args(["/PID", &pid.to_string(), "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
    unseen(&mut kill);
    let _ = kill.status();
}

/// A console program the app starts (the core, taskkill) given no console window on Windows (parent::NO_WINDOW): the
/// app has none of its own to share, and one would come up on the user's screen.
#[cfg(windows)]
fn unseen(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(crate::parent::NO_WINDOW);
}

#[cfg(not(windows))]
fn unseen(_command: &mut Command) {}
