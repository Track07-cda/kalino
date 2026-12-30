//! Libraries loaded while the agent runs (the window's, PipeWire's), found by the system's loader: the agent links to
//! none of them, so it starts where they are missing and says what it cannot do without them.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *mut c_char;
}

const RTLD_NOW: c_int = 2;

/// A library loaded for as long as the agent runs (never closed: what it made may outlive any one use).
pub struct Library(*mut c_void);

// The loader's handle may be used from any thread.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

impl Library {
    /// The library at `path`, or by the name the loader finds it by ("libpipewire-0.3.so.0"); why not where it cannot
    /// be loaded: not there, or a library it needs missing from this system.
    pub fn open(path: &[u8]) -> Result<Library, String> {
        let path = CString::new(path).map_err(|e| e.to_string())?;
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
        if handle.is_null() {
            return Err(said());
        }
        Ok(Library(handle))
    }

    /// The address of one of its functions, by name.
    pub fn find(&self, name: &str) -> Result<*mut c_void, String> {
        let name = CString::new(name).map_err(|e| e.to_string())?;
        let found = unsafe { dlsym(self.0, name.as_ptr()) };
        if found.is_null() { Err(said()) } else { Ok(found) }
    }
}

/// What the loader said of the last thing it could not do.
fn said() -> String {
    let e = unsafe { dlerror() };
    if e.is_null() { String::new() } else { unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned() }
}
