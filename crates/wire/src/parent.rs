//! The process a child of Kalino's lives as long as. Whoever starts one names itself in the child's environment
//! (PARENT): the core its agent and its ears, an app the core it starts. The child ends once that process is gone,
//! however it ended (follow), where no kernel ends it with its parent (Linux's does, asked by the core:
//! PR_SET_PDEATHSIG). The one rule for every child, whichever program and system it is.

use std::thread::JoinHandle;
use std::time::Duration;

/// In a child's environment: the process it lives as long as.
pub const PARENT: &str = "KALINO_PARENT";

/// How a child of Kalino's is made on Windows, unseen: a console program given no console window of its own
/// (CREATE_NO_WINDOW), the core's agent and ears, an app's core, and what stops it.
pub const NO_WINDOW: u32 = 0x0800_0000;

/// The process PARENT names, its value `given`: none unless that is a number, spaces round it aside. On Unix pid 1 is
/// no parent to wait for: a process whose parent has ended is pid 1's child. Windows gives a process no other parent,
/// and any process may be waited for.
pub fn named(given: Option<&str>) -> Option<u32> {
    let given = given.map_or("", str::trim);
    if given.is_empty() || !given.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let least = if cfg!(windows) { 1 } else { 2 };
    given.parse::<u32>().ok().filter(|&p| p >= least)
}

/// A thread that ends this process once the process PARENT names (its value `given`) is gone, looking every `every`
/// on Unix (Windows says when). A parent gone already ends this process here and now, before it does anything (no
/// tray icon comes up, no line is written). Ended so, the process lets go of what it holds (its locks with its
/// files). None where PARENT names none.
pub fn follow(given: Option<&str>, every: Duration) -> Option<JoinHandle<()>> {
    let parent = named(given)?;
    let Some(there) = Parent::there(parent) else {
        std::process::exit(0);
    };
    std::thread::Builder::new().name("follow-parent".into()).spawn(move || {
        there.outlive(every);
        std::process::exit(0);
    }).ok()
}

/// The parent while it is there: on Unix its pid, the pid of this process's parent for as long as it lives.
#[cfg(unix)]
struct Parent(u32);

#[cfg(unix)]
impl Parent {
    /// Process `pid`, where it is this process's parent still.
    fn there(pid: u32) -> Option<Parent> {
        (std::os::unix::process::parent_id() == pid).then_some(Parent(pid))
    }

    /// Until it is gone.
    fn outlive(self, every: Duration) {
        while std::os::unix::process::parent_id() == self.0 {
            std::thread::sleep(every);
        }
    }
}

/// On Windows a handle to it, which the system signals once it has ended: as a number, for the thread to take.
#[cfg(windows)]
struct Parent(isize);

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    fn WaitForSingleObject(handle: *mut std::ffi::c_void, ms: u32) -> u32;
}

#[cfg(windows)]
impl Parent {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const SIGNALLED: u32 = 0;              // WAIT_OBJECT_0

    /// Process `pid`, where there is one and it has not ended.
    fn there(pid: u32) -> Option<Parent> {
        let handle = unsafe { OpenProcess(Self::SYNCHRONIZE, 0, pid) };
        let ended = handle.is_null() || unsafe { WaitForSingleObject(handle, 0) } == Self::SIGNALLED;
        (!ended).then_some(Parent(handle as isize))
    }

    /// Until it is gone.
    fn outlive(self, _every: Duration) {
        unsafe { WaitForSingleObject(self.0 as *mut std::ffi::c_void, u32::MAX) };
    }
}
