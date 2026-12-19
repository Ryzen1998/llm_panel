//! Files on Linux: permission bits and owners, links and reflinks, `flock`, mapped files.

use std::fs::{File, Metadata, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Sets the permission bits of `p` (`0o700`, `0o600`, `0o755`…).
pub fn set_mode(p: &Path, mode: u32) -> std::io::Result<()> {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
}

/// Makes `opts` create files with these permission bits.
pub fn with_mode(opts: &mut OpenOptions, mode: u32) -> &mut OpenOptions {
    opts.mode(mode)
}

/// The file's mode: permission bits (and the type bits above them).
pub fn mode(m: &Metadata) -> u32 {
    m.mode()
}

/// Someone may run it: an execute bit is set.
pub fn is_executable(m: &Metadata) -> bool {
    m.permissions().mode() & 0o111 != 0
}

/// A file only this user can change: theirs, and not writable by group or others. (`m` is the
/// metadata of `p`; Linux needs only that.)
pub fn private_to_me(_p: &Path, m: &Metadata) -> bool {
    // SAFETY: getuid can't fail
    m.uid() == unsafe { libc::getuid() } && m.mode() & 0o022 == 0
}

/// A program only this user can run or change: theirs, executable by them, nothing for group
/// or others, no set-id bits.
pub fn private_executable(_p: &Path, m: &Metadata) -> bool {
    // SAFETY: getuid can't fail
    m.uid() == unsafe { libc::getuid() } && m.mode() & 0o7077 == 0 && m.mode() & 0o100 != 0
}

/// `d` is a directory we own and can create files in (not another user's `/run/user/N` kept by
/// `su`, nor one removed at logout).
pub fn usable_runtime_dir(d: &Path) -> bool {
    // SAFETY: geteuid has no preconditions
    let uid = unsafe { libc::geteuid() };
    std::fs::metadata(d).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o300 == 0o300)
}

/// What tells that a file changed: size, modification time and status-change time (seconds,
/// nanoseconds), inode.
pub fn change_marks(m: &Metadata) -> (u64, (i64, i64), (i64, i64), u64) {
    (m.len(), (m.mtime(), m.mtime_nsec()), (m.ctime(), m.ctime_nsec()), m.ino())
}

/// A path that opens the executable of this process, even after it was replaced or deleted.
/// The real, absolute form of `p` (symlinks resolved).
pub fn canonicalize(p: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p)
}

pub fn self_exe() -> PathBuf {
    PathBuf::from("/proc/self/exe")
}

/// What the file system says about a file: same device, inode, size and times means nobody has
/// written to it (any write moves its change time, which can't be set back).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    fn of(m: &Metadata) -> Stamp {
        Stamp { dev: m.dev(), ino: m.ino(), size: m.size(), mtime: (m.mtime(), m.mtime_nsec()), ctime: (m.ctime(), m.ctime_nsec()) }
    }

    /// The stamp of the file at `p` (of the link itself unless `follow`).
    pub fn at(p: &Path, follow: bool) -> std::io::Result<Stamp> {
        let m = if follow { std::fs::metadata(p)? } else { std::fs::symlink_metadata(p)? };
        Ok(Stamp::of(&m))
    }

    /// Both stamps are of the same file on disk (one device, one inode), changed or not.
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

/// A hard link at `dst` to the binary this process runs (`me` is its stamp): through
/// `/proc/self/exe`, which names that very file even if its path now holds another one.
pub fn link_self(dst: &Path, me: &Stamp) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(to) = std::ffi::CString::new(dst.as_os_str().as_bytes()) else { return false };
    // SAFETY: two valid C strings
    if unsafe { libc::linkat(libc::AT_FDCWD, c"/proc/self/exe".as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::AT_SYMLINK_FOLLOW) } == 0 {
        return true;
    }
    // where links through /proc are refused: the path, if it still names the same file
    let same = |p: &PathBuf| Stamp::at(p, true).is_ok_and(|s| s.same_file(me));
    std::env::current_exe().ok().filter(same).is_some_and(|exe| std::fs::hard_link(exe, dst).is_ok())
}

/// Makes `to` share `from`'s data on disk (a reflink, on btrfs or XFS), so nothing is copied.
/// False where the file system can't.
pub fn reflink(from: &File, to: &File) -> bool {
    // SAFETY: FICLONE between two open files
    unsafe { libc::ioctl(to.as_raw_fd(), libc::FICLONE, from.as_raw_fd()) == 0 }
}

/// A symbolic link at `link` to `target`.
pub fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Locks `f` without waiting: exclusively, or shared. `Ok(false)` when someone else holds it.
/// The lock goes with the file handle.
pub fn try_lock(f: &File, exclusive: bool) -> std::io::Result<bool> {
    let op = if exclusive { libc::LOCK_EX } else { libc::LOCK_SH };
    // SAFETY: flock on a file descriptor we own
    if unsafe { libc::flock(f.as_raw_fd(), op | libc::LOCK_NB) } == 0 {
        return Ok(true);
    }
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::EWOULDBLOCK) { Ok(false) } else { Err(e) }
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
    // SAFETY: a private read-only mapping of a file opened here; it is never unmapped, so the
    // slice below stays valid for the life of the process
    let p = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
    if p == libc::MAP_FAILED {
        return None;
    }
    // SAFETY: `p` points to `len` readable bytes (see above)
    let bytes: &'static [u8] = unsafe { std::slice::from_raw_parts(p as *const u8, len) };
    mapped.push((path.to_string(), bytes));
    Some(bytes)
}
