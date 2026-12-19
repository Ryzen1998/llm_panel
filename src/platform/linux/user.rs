//! The user on Linux: `HOME`, the uid, the passwd entry.

/// The account's own home folder, whatever `HOME` says (tests check they don't run in it).
#[allow(dead_code)]
pub fn real_home() -> Option<String> {
    // SAFETY: getpwuid returns a pointer into static storage or null; it's read at once
    unsafe {
        let pw = libc::getpwuid(libc::geteuid());
        (!pw.is_null()).then(|| std::ffi::CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned())
    }
}

/// The user's id, for names of per-user folders in shared places.
pub fn id() -> u32 {
    // SAFETY: getuid can't fail
    unsafe { libc::getuid() }
}
