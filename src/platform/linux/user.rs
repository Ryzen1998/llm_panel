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

/// `HOME` is the home folder on Linux: nothing to set up.
pub fn init_home() {}

/// The user's id, for names of per-user folders in shared places.
pub fn id() -> u32 {
    // SAFETY: getuid can't fail
    unsafe { libc::getuid() }
}

/// The language of the desktop's words, as the environment names it: `de_AT.UTF-8`, `C`, or nothing.
/// The first of these that says anything counts, even when it's `C`, as in every other program.
pub fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).unwrap_or_default()
}
