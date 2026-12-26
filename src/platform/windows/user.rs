//! The user on Windows: the profile folder (as `HOME`) and the account's SID.

use super::win::{Handle, Local, from_wide};
use std::path::PathBuf;
use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetLengthSid, GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The profile folder: `%USERPROFILE%`, else `%HOMEDRIVE%%HOMEPATH%`.
fn profile() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("USERPROFILE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let mut p = std::env::var_os("HOMEDRIVE")?;
    p.push(std::env::var_os("HOMEPATH")?);
    Some(PathBuf::from(p))
}

/// LocalLM keeps its data under `HOME` (`~/local-llm`), which Windows doesn't set: it becomes
/// the profile folder when it's missing, so the data folder is `%USERPROFILE%\local-llm` and
/// every path the app builds from `HOME` works as it is. Called first thing in `main`, before any
/// thread starts. (A `HOME` that is already set, by Git Bash for one, is kept.)
pub fn init_home() {
    if std::env::var_os("HOME").is_some_and(|h| !h.is_empty()) {
        return;
    }
    if let Some(p) = profile() {
        // SAFETY: called at the start of main, before any other thread exists
        unsafe { std::env::set_var("HOME", p) };
    }
}

/// The account's own home folder, whatever `HOME` and `USERPROFILE` say (tests check they don't
/// run in it).
#[allow(dead_code)]
pub fn real_home() -> Option<String> {
    // SAFETY: a query on this process's own token, into a buffer of the length given
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0 {
            let token = Handle(token);
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            if windows_sys::Win32::UI::Shell::GetUserProfileDirectoryW(token.0, buf.as_mut_ptr(), &mut len) != 0 {
                return Some(from_wide(buf.as_ptr()));
            }
        }
    }
    profile().map(|p| p.to_string_lossy().into_owned())
}

/// The current user's SID, copied out of the process token.
pub(super) fn sid() -> Option<Vec<u8>> {
    // SAFETY: plain token queries into buffers of the size Windows asks for; the SID is copied
    // out before the buffer goes
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = Handle(token);
        let mut len = 0u32;
        GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut len);
        if len == 0 {
            return None;
        }
        // u64s, so the TOKEN_USER (which holds a pointer) is aligned
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        if GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) == 0 {
            return None;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let n = GetLengthSid(user.User.Sid) as usize;
        Some(std::slice::from_raw_parts(user.User.Sid as *const u8, n).to_vec())
    }
}

/// The current user's SID as text (`S-1-5-21-…`), for security descriptors.
pub(super) fn sid_string() -> Option<String> {
    let mut sid = sid()?;
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: a valid SID in, a LocalAlloc'd string out (freed by `Local`)
    unsafe {
        if ConvertSidToStringSidW(sid.as_mut_ptr() as PSID, &mut text) == 0 {
            return None;
        }
        let _free = Local(text.cast());
        Some(from_wide(text))
    }
}

/// A number for this user, for names of per-user folders in shared places (a hash of the SID).
pub fn id() -> u32 {
    let sid = sid().unwrap_or_default();
    let mut h: u32 = 0x811c_9dc5;
    for b in sid {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    h
}

/// The language of Windows' own words, as Windows names it: `de-AT`, `zh-Hant-TW`, or nothing.
pub fn locale() -> String {
    let mut name = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
    // SAFETY: the buffer is as long as the call is told, and what it writes there ends with a zero
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, name.as_mut_ptr(), name.len() as i32, 0) };
    String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize])
}
