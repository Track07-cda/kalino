//! The screen as a ScreenCast session hands it over: one PipeWire capture stream on the connection the portal opened
//! (portal), through libpipewire loaded while the agent runs (dl). Its frames come in shared memory (no buffer on the
//! graphics card is asked for); the newest is kept whole, with where the pointer is (the stream's cursor metadata) and
//! what each frame redrew (its damage metadata, told to Redraws). A still screen sends nothing, and the last frame
//! stands for it.
//!
//! The few calls and structures of libpipewire used are written out here (pipewire/stream.h, spa/buffer), with the
//! parameters as SPA's POD bytes (spa/pod): the format asked for and the buffers and metadata wanted.

use crate::dl::Library;
use kalino_agent_core::{
    frame::{Frame, Region},
    rest::Redraws,
    wire::{unable, Error},
};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::fd::{IntoRawFd, OwnedFd};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The library's name as the loader finds it.
const LIBRARY: &[u8] = b"libpipewire-0.3.so.0";

// ---------------------------------------------------------------------------------------------- SPA's numbers

const TYPE_ID: u32 = 3;
const TYPE_INT: u32 = 4;
const TYPE_RECTANGLE: u32 = 10;
const TYPE_FRACTION: u32 = 11;
const TYPE_OBJECT: u32 = 15;
const TYPE_CHOICE: u32 = 19;
const OBJECT_FORMAT: u32 = 0x40003;
const OBJECT_BUFFERS: u32 = 0x40004;
const OBJECT_META: u32 = 0x40005;
const PARAM_ENUM_FORMAT: u32 = 3;
const PARAM_FORMAT: u32 = 4;
const PARAM_BUFFERS: u32 = 5;
const PARAM_META: u32 = 6;
const FORMAT_MEDIA_TYPE: u32 = 1;
const FORMAT_MEDIA_SUBTYPE: u32 = 2;
const FORMAT_VIDEO_FORMAT: u32 = 0x20001;
const FORMAT_VIDEO_SIZE: u32 = 0x20003;
const FORMAT_VIDEO_FRAMERATE: u32 = 0x20004;
const MEDIA_VIDEO: u32 = 2;
const SUBTYPE_RAW: u32 = 1;
const CHOICE_RANGE: u32 = 1;
const CHOICE_ENUM: u32 = 3;
const CHOICE_FLAGS: u32 = 4;
const BUFFERS_DATA_TYPE: u32 = 6;
const META_TYPE: u32 = 1;
const META_SIZE: u32 = 2;
const META_DAMAGE: u32 = 3;
const META_CURSOR: u32 = 5;
const DATA_MEM_PTR: u32 = 1;
const DATA_MEM_FD: u32 = 2;
const CHUNK_CORRUPTED: i32 = 1;
const DIRECTION_INPUT: u32 = 0;
const STREAM_AUTOCONNECT: u32 = 1 << 0;
const STREAM_MAP_BUFFERS: u32 = 1 << 2;
const STATE_ERROR: c_int = -1;

/// The pixel formats taken, as SPA numbers them: four bytes a pixel, the colour's order and whether the fourth is
/// alpha or nothing.
pub mod format {
    pub const RGBX: u32 = 7;
    pub const BGRX: u32 = 8;
    pub const RGBA: u32 = 11;
    pub const BGRA: u32 = 12;
}

/// The largest pointer picture taken in the cursor metadata, in pixels each way: past what a compositor offers
/// (GNOME's Mutter offers 384 each way and nothing else; a range short of it settles on no pointer at all).
const CURSOR_MOST: u32 = 1024;
/// The most redrawn boxes one frame tells of.
const DAMAGE_MOST: u32 = 16;
/// A spa_meta_region: a position and a size, four 32-bit numbers.
const REGION: u32 = 16;
/// A spa_meta_cursor: id, flags, position, hotspot and the bitmap's offset.
const CURSOR_META: u32 = 28;
/// A spa_meta_bitmap: format, size, stride and the pixels' offset.
const BITMAP_META: u32 = 20;

// ---------------------------------------------------------------------------------------------- POD bytes

/// One POD: its size and type, its body, padded to eight bytes.
fn pod(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + body.len() + 7);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(kind.to_le_bytes());
    out.extend(body);
    out.resize(out.len().next_multiple_of(8), 0);
    out
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn id(v: u32) -> Vec<u8> {
    pod(TYPE_ID, &v.to_le_bytes())
}

/// A choice of values of one type, each `values` entry one value's body.
fn choice(kind: u32, child: u32, values: &[Vec<u8>]) -> Vec<u8> {
    let size = values.first().map_or(0, Vec::len) as u32;
    let mut body = words(&[kind, 0, size, child]);
    for v in values {
        body.extend(v);
    }
    pod(TYPE_CHOICE, &body)
}

/// An object of SPA's (a parameter): its type, its id, then each property's key and value.
fn object(kind: u32, id: u32, properties: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut body = words(&[kind, id]);
    for (key, value) in properties {
        body.extend(words(&[*key, 0]));
        body.extend(value);
    }
    pod(TYPE_OBJECT, &body)
}

/// PODs as SPA reads them: eight-byte aligned.
pub struct Pod(Vec<u64>);

impl Pod {
    pub fn of(bytes: &[u8]) -> Pod {
        Pod(bytes.chunks(8).map(|c| {
            let mut word = [0u8; 8];
            word[..c.len()].copy_from_slice(c);
            u64::from_ne_bytes(word)
        }).collect())
    }

    fn ptr(&self) -> *const c_void {
        self.0.as_ptr().cast()
    }
}

/// The formats this stream takes: raw video in one of four 32-bit pixel formats, any size, any rate, and no modifier
/// (so the compositor sends shared memory, never a buffer on the graphics card).
pub fn enum_format() -> Vec<u8> {
    let formats = [format::BGRX, format::BGRX, format::BGRA, format::RGBX, format::RGBA];
    let rect = |w: u32, h: u32| words(&[w, h]);
    let fraction = |n: u32, d: u32| words(&[n, d]);
    object(OBJECT_FORMAT, PARAM_ENUM_FORMAT, &[
        (FORMAT_MEDIA_TYPE, id(MEDIA_VIDEO)),
        (FORMAT_MEDIA_SUBTYPE, id(SUBTYPE_RAW)),
        (FORMAT_VIDEO_FORMAT, choice(CHOICE_ENUM, TYPE_ID, &formats.map(|f| f.to_le_bytes().to_vec()))),
        (FORMAT_VIDEO_SIZE, choice(CHOICE_RANGE, TYPE_RECTANGLE, &[rect(1920, 1080), rect(1, 1), rect(16384, 16384)])),
        (FORMAT_VIDEO_FRAMERATE, choice(CHOICE_RANGE, TYPE_FRACTION,
                                        &[fraction(0, 1), fraction(0, 1), fraction(1000, 1)])),
    ])
}

/// What is asked once the format is settled: buffers in plain or shared memory, the pointer's position and picture,
/// and the boxes each frame redrew.
pub fn buffers_and_meta() -> [Vec<u8>; 3] {
    let int = |v: u32| v.to_le_bytes().to_vec();
    let range = |def: u32, low: u32, high: u32| choice(CHOICE_RANGE, TYPE_INT, &[int(def), int(low), int(high)]);
    let cursor = |side: u32| CURSOR_META + BITMAP_META + side * side * 4;
    [
        object(OBJECT_BUFFERS, PARAM_BUFFERS, &[(BUFFERS_DATA_TYPE, choice(CHOICE_FLAGS, TYPE_INT,
                                                 &[int(1 << DATA_MEM_PTR | 1 << DATA_MEM_FD)]))]),
        object(OBJECT_META, PARAM_META, &[(META_TYPE, id(META_CURSOR)),
                                          (META_SIZE, range(cursor(64), cursor(1), cursor(CURSOR_MOST)))]),
        object(OBJECT_META, PARAM_META, &[(META_TYPE, id(META_DAMAGE)),
                                          (META_SIZE, range(REGION * DAMAGE_MOST, REGION, REGION * DAMAGE_MOST))]),
    ]
}

/// The settled format: its pixel format and size, from a Format object; None where it says neither.
pub fn settled(bytes: &[u8]) -> Option<(u32, u32, u32)> {
    let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if word(4)? != TYPE_OBJECT {
        return None;
    }
    let end = (8 + word(0)? as usize).min(bytes.len());
    let (mut at, mut found) = (16, (None, None));
    while at + 16 <= end {
        let (key, size, kind) = (word(at)?, word(at + 8)? as usize, word(at + 12)?);
        let body = at + 16;
        // a choice's first value, after its own header (its kind and flags) and its values' size and type
        let (value, kind) = if kind == TYPE_CHOICE { (body + 16, word(body + 12)?) } else { (body, kind) };
        match (key, kind) {
            (FORMAT_VIDEO_FORMAT, TYPE_ID) => found.0 = word(value),
            (FORMAT_VIDEO_SIZE, TYPE_RECTANGLE) => found.1 = Some((word(value)?, word(value + 4)?)),
            _ => {}
        }
        at = body + size.next_multiple_of(8);
    }
    let (format, (w, h)) = (found.0?, found.1?);
    Some((format, w, h))
}

/// One frame's pixels as Kalino keeps them (BGRA, rows with no gap): the rows of `data`, each `stride` bytes apart,
/// in `format`; the fourth byte opaque where the format has none.
pub fn pixels(data: &[u8], stride: usize, (w, h): (usize, usize), format: u32) -> Option<Vec<u8>> {
    let row = w.checked_mul(4)?;
    if stride < row || data.len() < stride.checked_mul(h.max(1) - 1)?.checked_add(row)? {
        return None;
    }
    let mut out = Vec::with_capacity(row.checked_mul(h)?);
    for y in 0..h {
        out.extend_from_slice(&data[y * stride..y * stride + row]);
    }
    match format {
        format::BGRA => {}
        format::BGRX => out.chunks_exact_mut(4).for_each(|p| p[3] = 255),
        format::RGBA => out.chunks_exact_mut(4).for_each(|p| p.swap(0, 2)),
        format::RGBX => out.chunks_exact_mut(4).for_each(|p| {
            p.swap(0, 2);
            p[3] = 255
        }),
        _ => return None,
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------- libpipewire

#[repr(C)]
struct StreamEvents {
    version: u32,
    destroy: Option<extern "C" fn(*mut c_void)>,
    state_changed: Option<extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    control_info: Option<extern "C" fn(*mut c_void, u32, *const c_void)>,
    io_changed: Option<extern "C" fn(*mut c_void, u32, *mut c_void, u32)>,
    param_changed: Option<extern "C" fn(*mut c_void, u32, *const c_void)>,
    add_buffer: Option<extern "C" fn(*mut c_void, *mut c_void)>,
    remove_buffer: Option<extern "C" fn(*mut c_void, *mut c_void)>,
    process: Option<extern "C" fn(*mut c_void)>,
    drained: Option<extern "C" fn(*mut c_void)>,
    command: Option<extern "C" fn(*mut c_void, *const c_void)>,
    trigger_done: Option<extern "C" fn(*mut c_void)>,
}

#[repr(C)]
struct PwBuffer {
    buffer: *mut SpaBuffer,
}

#[repr(C)]
struct SpaBuffer {
    n_metas: u32,
    n_datas: u32,
    metas: *mut SpaMeta,
    datas: *mut SpaData,
}

#[repr(C)]
struct SpaMeta {
    kind: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct SpaData {
    kind: u32,
    flags: u32,
    fd: i64,
    mapoffset: u32,
    maxsize: u32,
    data: *mut c_void,
    chunk: *mut SpaChunk,
}

#[repr(C)]
struct SpaChunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

type Opaque = *mut c_void;

/// The calls of libpipewire this uses, found once.
struct Calls {
    _library: Library,
    thread_loop_new: unsafe extern "C" fn(*const c_char, *const c_void) -> Opaque,
    thread_loop_get_loop: unsafe extern "C" fn(Opaque) -> Opaque,
    thread_loop_start: unsafe extern "C" fn(Opaque) -> c_int,
    thread_loop_lock: unsafe extern "C" fn(Opaque),
    thread_loop_unlock: unsafe extern "C" fn(Opaque),
    thread_loop_stop: unsafe extern "C" fn(Opaque),
    thread_loop_destroy: unsafe extern "C" fn(Opaque),
    context_new: unsafe extern "C" fn(Opaque, Opaque, usize) -> Opaque,
    context_destroy: unsafe extern "C" fn(Opaque),
    context_connect_fd: unsafe extern "C" fn(Opaque, c_int, Opaque, usize) -> Opaque,
    core_disconnect: unsafe extern "C" fn(Opaque) -> c_int,
    properties_new_string: unsafe extern "C" fn(*const c_char) -> Opaque,
    stream_new: unsafe extern "C" fn(Opaque, *const c_char, Opaque) -> Opaque,
    stream_add_listener: unsafe extern "C" fn(Opaque, *mut c_void, *const StreamEvents, *mut c_void),
    stream_connect: unsafe extern "C" fn(Opaque, u32, u32, u32, *mut *const c_void, u32) -> c_int,
    stream_update_params: unsafe extern "C" fn(Opaque, *mut *const c_void, u32) -> c_int,
    stream_dequeue_buffer: unsafe extern "C" fn(Opaque) -> *mut PwBuffer,
    stream_queue_buffer: unsafe extern "C" fn(Opaque, *mut PwBuffer) -> c_int,
    stream_disconnect: unsafe extern "C" fn(Opaque) -> c_int,
    stream_destroy: unsafe extern "C" fn(Opaque),
}

/// libpipewire's calls, loaded and set up (pw_init) once; why not where it is not on this system.
fn calls() -> Result<&'static Calls, String> {
    static CALLS: OnceLock<Result<Calls, String>> = OnceLock::new();
    CALLS.get_or_init(|| {
        let library = Library::open(LIBRARY)?;
        macro_rules! find {
            ($name:literal) => {
                unsafe { std::mem::transmute::<*mut c_void, _>(library.find($name)?) }
            };
        }
        let init: unsafe extern "C" fn(*mut c_int, *mut c_void) = find!("pw_init");
        unsafe { init(std::ptr::null_mut(), std::ptr::null_mut()) };
        Ok(Calls {
            thread_loop_new: find!("pw_thread_loop_new"),
            thread_loop_get_loop: find!("pw_thread_loop_get_loop"),
            thread_loop_start: find!("pw_thread_loop_start"),
            thread_loop_lock: find!("pw_thread_loop_lock"),
            thread_loop_unlock: find!("pw_thread_loop_unlock"),
            thread_loop_stop: find!("pw_thread_loop_stop"),
            thread_loop_destroy: find!("pw_thread_loop_destroy"),
            context_new: find!("pw_context_new"),
            context_destroy: find!("pw_context_destroy"),
            context_connect_fd: find!("pw_context_connect_fd"),
            core_disconnect: find!("pw_core_disconnect"),
            properties_new_string: find!("pw_properties_new_string"),
            stream_new: find!("pw_stream_new"),
            stream_add_listener: find!("pw_stream_add_listener"),
            stream_connect: find!("pw_stream_connect"),
            stream_update_params: find!("pw_stream_update_params"),
            stream_dequeue_buffer: find!("pw_stream_dequeue_buffer"),
            stream_queue_buffer: find!("pw_stream_queue_buffer"),
            stream_disconnect: find!("pw_stream_disconnect"),
            stream_destroy: find!("pw_stream_destroy"),
            _library: library,
        })
    }).as_ref().map_err(Clone::clone)
}

// ---------------------------------------------------------------------------------------------- the capture

/// Where the pointer is on the stream's frames, and its picture where the compositor sent one (BGRA, its width and
/// height, and the point of it that is the pointer's).
#[derive(Clone, Default)]
pub struct Pointer {
    pub at: Option<(i32, i32)>,
    pub picture: Option<Arc<(usize, usize, (i32, i32), Vec<u8>)>>,
}

/// What the stream's thread keeps for the rest of the agent.
#[derive(Default)]
struct Kept {
    format: Option<(u32, usize, usize)>,
    frame: Option<Arc<Frame>>,
    frames: u64,
    pointer: Pointer,
    failed: Option<String>,
}

/// What the stream's callbacks reach, on PipeWire's thread.
struct Shared {
    kept: Mutex<Kept>,
    came: Condvar,
    redraws: Arc<Redraws>,
    stream: Mutex<Opaque>,
}

// The stream's pointer is used under the thread loop's lock, or on its thread.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

/// One capture stream, until it is dropped.
pub struct Capture {
    shared: Arc<Shared>,
    thread_loop: Opaque,
    context: Opaque,
    core: Opaque,
    stream: Opaque,
    _hook: Box<[u64; 8]>,
    _events: Box<StreamEvents>,
}

unsafe impl Send for Capture {}
unsafe impl Sync for Capture {}

/// How long the first frame is waited for.
const FIRST: Duration = Duration::from_secs(3);

impl Capture {
    /// The stream of node `node` on the PipeWire connection `fd` (the portal's OpenPipeWireRemote), started; each
    /// frame told to `redraws`.
    pub fn start(fd: OwnedFd, node: u32, redraws: Arc<Redraws>) -> Result<Capture, String> {
        let pw = calls()?;
        let shared = Arc::new(Shared { kept: Mutex::default(), came: Condvar::new(), redraws,
                                       stream: Mutex::new(std::ptr::null_mut()) });
        let events = Box::new(StreamEvents {
            version: 2, destroy: None, state_changed: Some(state_changed), control_info: None, io_changed: None,
            param_changed: Some(param_changed), add_buffer: None, remove_buffer: None, process: Some(process),
            drained: None, command: None, trigger_done: None,
        });
        let mut hook = Box::new([0u64; 8]);
        unsafe {
            let name = CString::new("kalino-screen").unwrap();
            let thread_loop = (pw.thread_loop_new)(name.as_ptr(), std::ptr::null());
            if thread_loop.is_null() {
                return Err("PipeWire made no loop".into());
            }
            let context = (pw.context_new)((pw.thread_loop_get_loop)(thread_loop), std::ptr::null_mut(), 0);
            if context.is_null() {
                (pw.thread_loop_destroy)(thread_loop);
                return Err("PipeWire made no context".into());
            }
            if (pw.thread_loop_start)(thread_loop) < 0 {
                (pw.context_destroy)(context);
                (pw.thread_loop_destroy)(thread_loop);
                return Err("PipeWire's loop did not start".into());
            }
            (pw.thread_loop_lock)(thread_loop);
            let mut capture = Capture { shared: shared.clone(), thread_loop, context, core: std::ptr::null_mut(),
                                        stream: std::ptr::null_mut(), _hook: Box::new([0; 8]), _events: events };
            let core = (pw.context_connect_fd)(context, fd.into_raw_fd(), std::ptr::null_mut(), 0);
            if core.is_null() {
                (pw.thread_loop_unlock)(thread_loop);
                return Err("PipeWire did not take the portal's connection".into());
            }
            capture.core = core;
            let props = CString::new("{ media.type = Video media.category = Capture media.role = Screen }").unwrap();
            let stream = (pw.stream_new)(core, name.as_ptr(), (pw.properties_new_string)(props.as_ptr()));
            if stream.is_null() {
                (pw.thread_loop_unlock)(thread_loop);
                return Err("PipeWire made no stream".into());
            }
            capture.stream = stream;
            *shared.stream.lock().unwrap() = stream;
            (pw.stream_add_listener)(stream, hook.as_mut_ptr().cast(), &*capture._events,
                                     Arc::as_ptr(&shared) as *mut c_void);
            capture._hook = hook;
            let format = Pod::of(&enum_format());
            let mut params = [format.ptr()];
            let connected = (pw.stream_connect)(stream, DIRECTION_INPUT, node, STREAM_AUTOCONNECT | STREAM_MAP_BUFFERS,
                                                params.as_mut_ptr(), 1);
            (pw.thread_loop_unlock)(thread_loop);
            if connected < 0 {
                return Err(format!("PipeWire did not connect to the screen's stream ({connected})"));
            }
            Ok(capture)
        }
    }

    /// The newest frame, the first waited for a while; an error where the stream failed or sent none in time.
    pub fn newest(&self) -> Result<Arc<Frame>, Error> {
        let end = Instant::now() + FIRST;
        let mut kept = self.shared.kept.lock().unwrap();
        loop {
            if let Some(why) = &kept.failed {
                return unable(format!("the screen's stream failed: {why}"));
            }
            if let Some(f) = &kept.frame {
                return Ok(f.clone());
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return unable("the screen's stream sent no picture");
            }
            kept = self.shared.came.wait_timeout(kept, left).unwrap().0;
        }
    }

    /// Where the pointer is, and its picture.
    pub fn pointer(&self) -> Pointer {
        self.shared.kept.lock().unwrap().pointer.clone()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let Ok(pw) = calls() else { return };
        unsafe {
            (pw.thread_loop_lock)(self.thread_loop);
            *self.shared.stream.lock().unwrap() = std::ptr::null_mut();
            if !self.stream.is_null() {
                (pw.stream_disconnect)(self.stream);
                (pw.stream_destroy)(self.stream);
            }
            if !self.core.is_null() {
                (pw.core_disconnect)(self.core);
            }
            (pw.thread_loop_unlock)(self.thread_loop);
            (pw.thread_loop_stop)(self.thread_loop);
            (pw.context_destroy)(self.context);
            (pw.thread_loop_destroy)(self.thread_loop);
        }
    }
}

/// The callbacks' data back as what it is.
fn shared<'a>(data: *mut c_void) -> &'a Shared {
    unsafe { &*(data as *const Shared) }
}

/// A callback's work, kept from unwinding into PipeWire: a panic in it fails the stream, said as the reason.
fn guarded(data: *mut c_void, work: impl FnOnce(&Shared)) {
    let s = shared(data);
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(s))).is_err() {
        s.kept.lock().unwrap_or_else(|e| e.into_inner()).failed = Some("the screen's stream broke".into());
        s.came.notify_all();
    }
}

extern "C" fn state_changed(data: *mut c_void, _old: c_int, state: c_int, error: *const c_char) {
    guarded(data, |s| {
        if state == STATE_ERROR {
            let why = if error.is_null() { String::new() } else { unsafe { CStr::from_ptr(error) }.to_string_lossy().into() };
            s.kept.lock().unwrap().failed = Some(why);
            s.came.notify_all();
        }
    });
}

extern "C" fn param_changed(data: *mut c_void, id: u32, param: *const c_void) {
    if id != PARAM_FORMAT || param.is_null() {
        return;
    }
    guarded(data, |s| settle(s, param));
}

/// The format settled: kept, and the buffers and metadata asked for.
fn settle(s: &Shared, param: *const c_void) {
    let header = unsafe { std::slice::from_raw_parts(param.cast::<u8>(), 8) };
    let size = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    let bytes = unsafe { std::slice::from_raw_parts(param.cast::<u8>(), 8 + size) };
    let Some((format, w, h)) = settled(bytes) else { return };
    s.kept.lock().unwrap().format = Some((format, w as usize, h as usize));
    let stream = *s.stream.lock().unwrap();
    let Ok(pw) = calls() else { return };
    if stream.is_null() {
        return;
    }
    let wanted: Vec<Pod> = buffers_and_meta().iter().map(|p| Pod::of(p)).collect();
    let mut params: Vec<*const c_void> = wanted.iter().map(Pod::ptr).collect();
    unsafe { (pw.stream_update_params)(stream, params.as_mut_ptr(), params.len() as u32) };
}

extern "C" fn process(data: *mut c_void) {
    guarded(data, frames);
}

/// The buffers that wait, each read.
fn frames(s: &Shared) {
    let stream = *s.stream.lock().unwrap();
    let Ok(pw) = calls() else { return };
    if stream.is_null() {
        return;
    }
    // each that waits, in order: one may carry the pointer alone, the next the frame
    loop {
        let b = unsafe { (pw.stream_dequeue_buffer)(stream) };
        if b.is_null() {
            break;
        }
        unsafe {
            take(s, &*(*b).buffer);
            (pw.stream_queue_buffer)(stream, b);
        }
    }
}

/// What a buffer brings: the pointer, and the frame where it has one (a buffer may carry the pointer alone).
unsafe fn take(s: &Shared, buffer: &SpaBuffer) {
    let metas = if buffer.metas.is_null() { &[][..] } else {
        std::slice::from_raw_parts(buffer.metas, buffer.n_metas as usize)
    };
    let mut kept = s.kept.lock().unwrap();
    let mut damage = Vec::new();
    for m in metas.iter().filter(|m| !m.data.is_null()) {
        let bytes = std::slice::from_raw_parts(m.data.cast::<u8>(), m.size as usize);
        match m.kind {
            META_CURSOR => cursor(bytes, &mut kept.pointer),
            META_DAMAGE => damage = regions(bytes),
            _ => {}
        }
    }
    let Some((format, w, h)) = kept.format else { return };
    if buffer.n_datas == 0 || buffer.datas.is_null() {
        return;
    }
    let d = &*buffer.datas;
    if d.data.is_null() || d.chunk.is_null() || (d.kind != DATA_MEM_PTR && d.kind != DATA_MEM_FD) {
        if d.kind != DATA_MEM_PTR && d.kind != DATA_MEM_FD {
            kept.failed = Some("the frames come on the graphics card only".into());
            s.came.notify_all();
        }
        return;
    }
    let chunk = &*d.chunk;
    if chunk.size == 0 || chunk.flags & CHUNK_CORRUPTED != 0 {
        return;
    }
    let stride = if chunk.stride > 0 { chunk.stride as usize } else { w * 4 };
    let start = chunk.offset.min(d.maxsize) as usize;
    let all = std::slice::from_raw_parts(d.data.cast::<u8>(), d.maxsize as usize);
    let Some(bytes) = pixels(&all[start..], stride, (w, h), format) else { return };
    let Ok(frame) = Frame::new(w, h, bytes) else { return };
    kept.frame = Some(Arc::new(frame));
    kept.frames += 1;
    drop(kept);
    s.redraws.note(&damage);
    s.came.notify_all();
}

/// The pointer from a cursor metadata: where it is, and its picture where this buffer brings a new one. An id of none
/// says this buffer brings nothing new of it (spa/buffer/meta.h).
fn cursor(bytes: &[u8], pointer: &mut Pointer) {
    let int = |at: usize| bytes.get(at..at + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap()));
    let (Some(id), Some(x), Some(y)) = (int(0), int(8), int(12)) else { return };
    if id == 0 {
        return;
    }
    pointer.at = Some((x, y));
    let (Some(hx), Some(hy), Some(offset)) = (int(16), int(20), int(24)) else { return };
    let Ok(offset) = usize::try_from(offset) else { return };
    if offset < CURSOR_META as usize {
        return;
    }
    let bitmap = |at: usize| offset.checked_add(at).and_then(int);
    let (Some(format), Some(w), Some(h), Some(stride), Some(pixels_at)) =
        (bitmap(0), bitmap(4), bitmap(8), bitmap(12), bitmap(16)) else { return };
    let side = |v: i32| usize::try_from(v).ok().filter(|v| (1..=CURSOR_MOST as usize).contains(v));
    let (Some(w), Some(h), Ok(stride), Ok(pixels_at)) = (side(w), side(h), usize::try_from(stride), usize::try_from(pixels_at))
    else {
        return;
    };
    let Some(from) = offset.checked_add(pixels_at) else { return };
    let picture = bytes.get(from..).and_then(|data| pixels(data, stride, (w, h), format as u32));
    if let Some(p) = picture {
        pointer.picture = Some(Arc::new((w, h, (hx, hy), p)));
    }
}

/// The boxes a damage metadata says were redrawn: until the first of no size.
fn regions(bytes: &[u8]) -> Vec<Region> {
    bytes.chunks_exact(REGION as usize).map(|r| {
        let n = |i: usize| i32::from_le_bytes(r[i * 4..i * 4 + 4].try_into().unwrap()) as i64;
        (n(0), n(1), n(2), n(3))
    }).take_while(|(_, _, w, h)| *w > 0 && *h > 0).filter_map(|(x, y, w, h)| Region::at(x, y, w, h)).collect()
}
