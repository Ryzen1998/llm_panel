//! Files on Windows: no permission bits but ACLs, file IDs instead of inodes, `LockFileEx`,
//! mapped files.
//!
//! Who may read or write a file is in its ACL. LLM Panel's files live in the profile folder,
//! whose ACL already keeps other users out, so the Unix modes it sets (0o600, 0o700) have nothing
//! to do there; the one bit Windows has, read-only, follows the owner's write bit. Where the Linux
//! code checks that a file is private (owner, no write for group or others), Windows reads the
//! ACL: owned by this user (or by Administrators or SYSTEM, which can do anything anyway), and no
//! one else allowed to change it.

use super::win::{Handle, Local, last_error, wide};
use std::fs::{File, Metadata, OpenOptions};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, GENERIC_ALL, GENERIC_WRITE, HANDLE};
use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce, INHERIT_ONLY_ACE, IsWellKnownSid,
    OWNER_SECURITY_INFORMATION, PSID, WinBuiltinAdministratorsSid, WinCreatorOwnerRightsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, CreateHardLinkW, DELETE, FILE_APPEND_DATA, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
    FILE_WRITE_DATA, FILE_WRITE_EA, FileBasicInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, LOCKFILE_EXCLUSIVE_LOCK,
    LOCKFILE_FAIL_IMMEDIATELY, LockFileEx, OPEN_EXISTING, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::IO::OVERLAPPED;
use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY};
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

/// Windows keeps access in ACLs: of a Unix mode only the owner's write bit has a counterpart,
/// the read-only attribute (files only; folders ignore it).
pub fn set_mode(p: &Path, mode: u32) -> std::io::Result<()> {
    let m = std::fs::metadata(p)?;
    if m.is_dir() {
        return Ok(());
    }
    let mut perm = m.permissions();
    let read_only = mode & 0o200 == 0;
    if perm.readonly() != read_only {
        perm.set_readonly(read_only);
        std::fs::set_permissions(p, perm)?;
    }
    Ok(())
}

/// New files get the folder's ACL (in the profile folder: the user's alone); nothing to add.
pub fn with_mode(opts: &mut OpenOptions, _mode: u32) -> &mut OpenOptions {
    opts
}

/// A Unix-style mode made from what Windows has: the type, and read-only or not.
pub fn mode(m: &Metadata) -> u32 {
    let base = if m.is_dir() { 0o040_755 } else { 0o100_644 };
    if m.permissions().readonly() { base & !0o222 } else { base }
}

/// Windows runs files by their extension; any file can be one.
pub fn is_executable(m: &Metadata) -> bool {
    m.is_file()
}

/// The ACE grants a right that changes the file or who may use it.
const WRITE_RIGHTS: u32 =
    FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_WRITE | GENERIC_ALL;

/// A SID that may own or change this user's files without that being a hole: the user, and
/// Administrators and SYSTEM (who can take any file anyway, like root on Linux).
///
/// # Safety
/// `sid` and `me` point to valid SIDs.
unsafe fn trusted(sid: PSID, me: PSID) -> bool {
    // SAFETY: valid SIDs (the caller's promise)
    unsafe {
        EqualSid(sid, me) != 0
            || IsWellKnownSid(sid, WinLocalSystemSid) != 0
            || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
            || IsWellKnownSid(sid, WinCreatorOwnerRightsSid) != 0
    }
}

/// A file only this user can change: owned by them (or Administrators or SYSTEM), and its ACL
/// lets no one else write to it, change its ACL or delete it. A link is never private.
pub fn private_to_me(p: &Path, m: &Metadata) -> bool {
    if m.file_type().is_symlink() {
        return false;
    }
    let Some(mut me) = super::user::sid() else { return false };
    let me = me.as_mut_ptr() as PSID;
    let path = wide(p);
    // SAFETY: GetNamedSecurityInfoW returns pointers into one LocalAlloc'd descriptor (freed by
    // `Local` after the last use); each ACE is read within the ACL's own bounds via GetAce
    unsafe {
        let (mut owner, mut dacl, mut sd): (PSID, *mut ACL, _) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        let r = GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        );
        if r != 0 {
            return false;
        }
        let _free = Local(sd);
        // no DACL at all means everyone may do anything
        if owner.is_null() || dacl.is_null() || !trusted(owner, me) {
            return false;
        }
        for i in 0..(*dacl).AceCount as u32 {
            let mut ace = std::ptr::null_mut();
            if GetAce(dacl, i, &mut ace) == 0 {
                return false;
            }
            let header = &*(ace as *const ACE_HEADER);
            // (inherit-only entries are for files made in a folder later, not for this one)
            if header.AceFlags as u32 & INHERIT_ONLY_ACE != 0 {
                continue;
            }
            match header.AceType as u32 {
                ACCESS_ALLOWED_ACE_TYPE => {
                    let a = &*(ace as *const ACCESS_ALLOWED_ACE);
                    let sid = (&raw const a.SidStart) as PSID;
                    if a.Mask & WRITE_RIGHTS != 0 && !trusted(sid, me) {
                        return false;
                    }
                }
                // a deny entry only takes rights away
                1 => {}
                // object, callback or conditional entries: can't tell what they allow
                _ => return false,
            }
        }
        true
    }
}

/// A program only this user can change (see [`private_to_me`]).
pub fn private_executable(p: &Path, m: &Metadata) -> bool {
    m.is_file() && private_to_me(p, m)
}

/// `XDG_RUNTIME_DIR` isn't a Windows thing: one that is set (by MSYS, say) is used if it's a folder.
pub fn usable_runtime_dir(d: &Path) -> bool {
    d.is_dir()
}

/// 100 ns units since 1601 → (seconds, nanoseconds).
fn split_time(t: u64) -> (i64, i64) {
    ((t / 10_000_000) as i64, ((t % 10_000_000) * 100) as i64)
}

/// What tells that a file changed: size and modification time. (Windows' metadata has no change
/// time or inode number to add; both places hold the modification time and 0.)
pub fn change_marks(m: &Metadata) -> (u64, (i64, i64), (i64, i64), u64) {
    let t = split_time(m.last_write_time());
    (m.len(), t, t, 0)
}

/// The executable of this process. (Windows can't delete a running program's file, but it can
/// rename it, and then this path may name another file: [`Stamp`] tells.)
/// The real, absolute form of `p` (links resolved), in the usual `C:\\…` or `\\\\server\\share\\…`
/// form where that names the same file: Windows' own answer starts with `\\\\?\\`, which cmd.exe
/// can't use as a folder and other programs read as a different path.
pub fn canonicalize(p: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(|c| plain_path(&c))
}

/// `\\?\C:\x` → `C:\x` and `\\?\UNC\s\x` → `\\s\x`, when the short form means the same: under
/// MAX_PATH, and no part that the usual form would read differently (`.`, `..`, a trailing dot
/// or space, a device name like `NUL` or `COM1`).
pub fn plain_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let (prefix, rest) = if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        (r"\\", r)
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        let b = r.as_bytes();
        if !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\') {
            return p.to_path_buf();
        }
        ("", r)
    } else {
        return p.to_path_buf();
    };
    let plain = format!("{prefix}{rest}");
    // (a drive's root keeps its backslash: `C:\\`)
    let parts_ok = rest.trim_end_matches('\\').split('\\').skip(if prefix.is_empty() { 1 } else { 0 }).all(|c| {
        let base = c.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || (base.len() == 4
                && (base.starts_with("COM") || base.starts_with("LPT"))
                && base.as_bytes()[3].is_ascii_digit()
                && base.as_bytes()[3] != b'0');
        !c.is_empty() && c != "." && c != ".." && !c.ends_with('.') && !c.ends_with(' ') && !device
    });
    if parts_ok && plain.encode_utf16().count() < 260 && !s.contains('\u{FFFD}') {
        PathBuf::from(plain)
    } else {
        p.to_path_buf()
    }
}

pub fn self_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

/// What the file system says about a file: same volume, file ID, size and times means nobody has
/// written to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    /// The stamp of the file at `p` (of the link itself unless `follow`).
    pub fn at(p: &Path, follow: bool) -> std::io::Result<Stamp> {
        let path = wide(p);
        let mut flags = FILE_FLAG_BACKUP_SEMANTICS;
        if !follow {
            flags |= FILE_FLAG_OPEN_REPARSE_POINT;
        }
        // SAFETY: a NUL-terminated path; the handle is closed by `Handle`
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                flags,
                std::ptr::null_mut(),
            )
        };
        let h = Handle::new(h).ok_or_else(last_error)?;
        // SAFETY: zeroed out-structures of the sizes given
        unsafe {
            let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            if GetFileInformationByHandle(h.0, &mut info) == 0 {
                return Err(last_error());
            }
            let ft = |f: windows_sys::Win32::Foundation::FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
            let mtime = ft(info.ftLastWriteTime);
            // NTFS's change time moves on every write and every change of attributes
            let mut basic: FILE_BASIC_INFO = std::mem::zeroed();
            let ctime = if GetFileInformationByHandleEx(h.0, FileBasicInfo, (&raw mut basic).cast(), size_of::<FILE_BASIC_INFO>() as u32) != 0 {
                basic.ChangeTime as u64
            } else {
                mtime
            };
            Ok(Stamp {
                dev: info.dwVolumeSerialNumber as u64,
                ino: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
                size: ((info.nFileSizeHigh as u64) << 32) | info.nFileSizeLow as u64,
                mtime: split_time(mtime),
                ctime: split_time(ctime),
            })
        }
    }

    /// Both stamps are of the same file on disk (one volume, one file ID), changed or not.
    pub fn same_file(&self, other: &Stamp) -> bool {
        (self.dev, self.ino) == (other.dev, other.ino)
    }

    pub fn line(&self) -> String {
        format!("{} {} {} {} {} {} {}", self.dev, self.ino, self.size, self.mtime.0, self.mtime.1, self.ctime.0, self.ctime.1)
    }

    pub fn parse(line: &str) -> Option<Stamp> {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [dev, ino, size, ms, mn, cs, cn] = f[..] else { return None };
        Some(Stamp { dev: dev.parse().ok()?, ino: ino.parse().ok()?, size: size.parse().ok()?, mtime: (ms.parse().ok()?, mn.parse().ok()?), ctime: (cs.parse().ok()?, cn.parse().ok()?) })
    }
}

/// A hard link at `dst` to the binary this process runs (`me` is its stamp), if its path still
/// names that file (NTFS links a running program's file fine).
pub fn link_self(dst: &Path, me: &Stamp) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if !Stamp::at(&exe, true).is_ok_and(|s| s.same_file(me)) {
        return false;
    }
    let (to, from) = (wide(dst), wide(&exe));
    // SAFETY: two NUL-terminated paths
    unsafe { CreateHardLinkW(to.as_ptr(), from.as_ptr(), std::ptr::null()) != 0 }
}

/// Block cloning (ReFS, Dev Drives) isn't used: the caller copies instead.
pub fn reflink(_from: &File, _to: &File) -> bool {
    false
}

/// A symbolic link at `link` to the file `target` (Windows needs Developer Mode or an
/// administrator for this).
pub fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

/// Locks `f` without waiting: exclusively, or shared. `Ok(false)` when someone else holds it.
/// The lock goes with the file handle. It covers one byte far past the end of the file: Windows
/// locks are mandatory, and a lock on the content would stop others from reading the owner line
/// the lock file holds.
pub fn try_lock(f: &File, exclusive: bool) -> std::io::Result<bool> {
    let mut flags = LOCKFILE_FAIL_IMMEDIATELY;
    if exclusive {
        flags |= LOCKFILE_EXCLUSIVE_LOCK;
    }
    // SAFETY: a file handle we own and an OVERLAPPED that gives the offset (the handle is
    // synchronous, so the call finishes before returning)
    unsafe {
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.Anonymous.Anonymous.Offset = 0;
        ov.Anonymous.Anonymous.OffsetHigh = 0x7FFF_FFFF;
        if LockFileEx(f.as_raw_handle() as HANDLE, flags, 0, 1, 0, &mut ov) != 0 {
            return Ok(true);
        }
    }
    let e = last_error();
    if e.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) { Ok(false) } else { Err(e) }
}

/// The file's bytes, mapped read-only for the life of the app (once per file): only the pages in
/// use cost RAM.
pub fn map_readonly(path: &str) -> Option<&'static [u8]> {
    static MAPPED: std::sync::Mutex<Vec<(String, &'static [u8])>> = std::sync::Mutex::new(Vec::new());
    let mut mapped = MAPPED.lock().ok()?;
    if let Some((_, b)) = mapped.iter().find(|(p, _)| p == path) {
        return Some(b);
    }
    let file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok().filter(|l| *l > 0)?;
    // SAFETY: a read-only mapping of a file opened here; the view is never unmapped (it keeps the
    // mapping alive after both handles close), so the slice stays valid for the life of the process
    let bytes: &'static [u8] = unsafe {
        let m = Handle::new(CreateFileMappingW(file.as_raw_handle() as HANDLE, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null()))?;
        let view = MapViewOfFile(m.0, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            return None;
        }
        std::slice::from_raw_parts(view.Value as *const u8, len)
    };
    mapped.push((path.to_string(), bytes));
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::plain_path;
    use std::path::{Path, PathBuf};

    #[test]
    fn verbatim_paths_lose_their_prefix_only_when_it_changes_nothing() {
        let plain = |s: &str| plain_path(Path::new(s));
        assert_eq!(plain(r"\\?\C:\Users\Zoë\proj"), PathBuf::from(r"C:\Users\Zoë\proj"));
        assert_eq!(plain(r"\\?\C:\"), PathBuf::from(r"C:\"));
        assert_eq!(plain(r"\\?\UNC\server\share\x"), PathBuf::from(r"\\server\share\x"));
        // kept: names the usual form reads differently, devices, other namespaces, long paths
        for keep in [r"\\?\C:\a\nul", r"\\?\C:\a\com1.txt", r"\\?\C:\a.", r"\\?\C:\a \b", r"\\?\Volume{x}\a", r"\\?\GLOBALROOT\x"] {
            assert_eq!(plain(keep), PathBuf::from(keep), "{keep}");
        }
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(plain(&long), PathBuf::from(&long));
        assert_eq!(plain(r"C:\already\plain"), PathBuf::from(r"C:\already\plain"));
    }
}
