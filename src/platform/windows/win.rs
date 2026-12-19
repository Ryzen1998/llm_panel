//! Small helpers the Windows bodies share: wide strings, owned handles, the last error.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree};

/// `s` as a NUL-terminated UTF-16 string, for the `W` functions.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

/// The NUL-terminated UTF-16 string at `p`.
///
/// # Safety
/// `p` points to a NUL-terminated UTF-16 string (or is null).
pub unsafe fn from_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    // SAFETY: the string is NUL-terminated (the caller's promise)
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: `n` UTF-16 units before the NUL
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}

/// The calling thread's last error, as an `io::Error`.
pub fn last_error() -> std::io::Error {
    // SAFETY: no preconditions
    std::io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
}

/// A handle that is closed when dropped.
pub struct Handle(pub HANDLE);

// SAFETY: a kernel handle may be used and closed from any thread
unsafe impl Send for Handle {}
// SAFETY: as above; the functions used on shared handles are thread-safe
unsafe impl Sync for Handle {}

impl Handle {
    /// `None` for the two values Windows uses for "no handle".
    pub fn new(h: HANDLE) -> Option<Handle> {
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(Handle(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle this value owns
        unsafe { CloseHandle(self.0) };
    }
}

/// Memory Windows allocated with `LocalAlloc` (security descriptors, SID strings), freed on drop.
pub struct Local(pub *mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: memory Windows gave us to free with LocalFree
            unsafe { LocalFree(self.0) };
        }
    }
}
