//! What SQLite needs from its surroundings on wasm32-unknown-unknown (the browser demo): the few C
//! library functions it calls, and a VFS that only tells the time and makes random bytes. The DB is
//! in memory, so no file is ever opened. The matching C headers are in `web/sqlite-libc/include`.
use rusqlite::ffi;
use std::alloc::{Layout, alloc, dealloc, realloc as rust_realloc};
use std::ffi::{c_char, c_int, c_void};

/// Each block starts with its size, which `free` and `realloc` need for Rust's allocator.
const HEADER: usize = 16;

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_add(HEADER)?, HEADER).ok()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    let Some(l) = layout(size) else { return std::ptr::null_mut() };
    unsafe {
        let p = alloc(l);
        if p.is_null() {
            return std::ptr::null_mut();
        }
        p.cast::<usize>().write(size);
        p.add(HEADER).cast()
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn free(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    unsafe {
        let base = p.cast::<u8>().sub(HEADER);
        let size = base.cast::<usize>().read();
        dealloc(base, layout(size).unwrap());
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn realloc(p: *mut c_void, size: usize) -> *mut c_void {
    if p.is_null() {
        return unsafe { malloc(size) };
    }
    let Some(new) = layout(size) else { return std::ptr::null_mut() };
    unsafe {
        let base = p.cast::<u8>().sub(HEADER);
        let old = base.cast::<usize>().read();
        let moved = rust_realloc(base, layout(old).unwrap(), new.size());
        if moved.is_null() {
            return std::ptr::null_mut();
        }
        moved.cast::<usize>().write(size);
        moved.add(HEADER).cast()
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memchr(p: *const c_void, c: c_int, n: usize) -> *mut c_void {
    let p = p.cast::<u8>();
    (0..n).map(|i| unsafe { p.add(i) }).find(|q| unsafe { **q } == c as u8).map_or(std::ptr::null_mut(), |q| q as *mut c_void)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn strncmp(a: *const c_char, b: *const c_char, n: usize) -> c_int {
    for i in 0..n {
        let (x, y) = unsafe { (*a.add(i) as u8, *b.add(i) as u8) };
        if x != y || x == 0 {
            return x as c_int - y as c_int;
        }
    }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn strcmp(a: *const c_char, b: *const c_char) -> c_int {
    unsafe { strncmp(a, b, usize::MAX) }
}

/// The terminating NUL counts as part of the string, as in C.
fn bytes_with_nul<'a>(s: *const c_char) -> &'a [u8] {
    unsafe { std::ffi::CStr::from_ptr(s) }.to_bytes_with_nul()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn strchr(s: *const c_char, c: c_int) -> *mut c_char {
    bytes_with_nul(s).iter().position(|b| *b == c as u8).map_or(std::ptr::null_mut(), |i| unsafe { s.add(i) } as *mut c_char)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn strrchr(s: *const c_char, c: c_int) -> *mut c_char {
    bytes_with_nul(s).iter().rposition(|b| *b == c as u8).map_or(std::ptr::null_mut(), |i| unsafe { s.add(i) } as *mut c_char)
}

fn span(s: *const c_char, set: *const c_char, wanted: bool) -> usize {
    let (s, set) = unsafe { (std::ffi::CStr::from_ptr(s).to_bytes(), std::ffi::CStr::from_ptr(set).to_bytes()) };
    s.iter().take_while(|b| set.contains(b) == wanted).count()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn strspn(s: *const c_char, accept: *const c_char) -> usize {
    span(s, accept, true)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn strcspn(s: *const c_char, reject: *const c_char) -> usize {
    span(s, reject, false)
}

unsafe extern "C" fn vfs_open(_: *mut ffi::sqlite3_vfs, _: ffi::sqlite3_filename, _: *mut ffi::sqlite3_file, _: c_int, _: *mut c_int) -> c_int {
    ffi::SQLITE_CANTOPEN
}

unsafe extern "C" fn vfs_delete(_: *mut ffi::sqlite3_vfs, _: *const c_char, _: c_int) -> c_int {
    ffi::SQLITE_IOERR_DELETE
}

unsafe extern "C" fn vfs_access(_: *mut ffi::sqlite3_vfs, _: *const c_char, _: c_int, out: *mut c_int) -> c_int {
    unsafe { *out = 0 };
    ffi::SQLITE_OK
}

unsafe extern "C" fn vfs_full_pathname(_: *mut ffi::sqlite3_vfs, _: *const c_char, _: c_int, _: *mut c_char) -> c_int {
    ffi::SQLITE_CANTOPEN
}

unsafe extern "C" fn vfs_randomness(_: *mut ffi::sqlite3_vfs, n: c_int, out: *mut c_char) -> c_int {
    rand::fill(unsafe { std::slice::from_raw_parts_mut(out.cast::<u8>(), n as usize) });
    n
}

unsafe extern "C" fn vfs_sleep(_: *mut ffi::sqlite3_vfs, micros: c_int) -> c_int {
    micros
}

/// Milliseconds since the Julian epoch.
unsafe extern "C" fn vfs_current_time_ms(_: *mut ffi::sqlite3_vfs, out: *mut i64) -> c_int {
    unsafe { *out = 210_866_760_000_000 + chrono::Utc::now().timestamp_millis() };
    ffi::SQLITE_OK
}

unsafe extern "C" fn vfs_current_time(_: *mut ffi::sqlite3_vfs, out: *mut f64) -> c_int {
    unsafe { *out = 2_440_587.5 + chrono::Utc::now().timestamp_millis() as f64 / 86_400_000. };
    ffi::SQLITE_OK
}

unsafe extern "C" fn vfs_last_error(_: *mut ffi::sqlite3_vfs, _: c_int, _: *mut c_char) -> c_int {
    0
}

/// SQLite calls this once, the first time it is used (`SQLITE_OS_OTHER`).
#[unsafe(no_mangle)]
unsafe extern "C" fn sqlite3_os_init() -> c_int {
    let vfs = ffi::sqlite3_vfs {
        iVersion: 2,
        szOsFile: size_of::<ffi::sqlite3_file>() as c_int,
        mxPathname: 512,
        pNext: std::ptr::null_mut(),
        zName: c"track-memory".as_ptr(),
        pAppData: std::ptr::null_mut(),
        xOpen: Some(vfs_open),
        xDelete: Some(vfs_delete),
        xAccess: Some(vfs_access),
        xFullPathname: Some(vfs_full_pathname),
        xDlOpen: None,
        xDlError: None,
        xDlSym: None,
        xDlClose: None,
        xRandomness: Some(vfs_randomness),
        xSleep: Some(vfs_sleep),
        xCurrentTime: Some(vfs_current_time),
        xGetLastError: Some(vfs_last_error),
        xCurrentTimeInt64: Some(vfs_current_time_ms),
        xSetSystemCall: None,
        xGetSystemCall: None,
        xNextSystemCall: None,
    };
    unsafe { ffi::sqlite3_vfs_register(Box::leak(Box::new(vfs)), 1) }
}

#[unsafe(no_mangle)]
extern "C" fn sqlite3_os_end() -> c_int {
    ffi::SQLITE_OK
}
