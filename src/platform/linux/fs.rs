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

/// A file only this user can change: theirs, and not writable by group or others. (`m` is the
/// metadata of `p`; Linux needs only that.)
pub fn private_to_me(_p: &Path, m: &Metadata) -> bool {
    // SAFETY: getuid can't fail
    m.uid() == unsafe { libc::getuid() } && m.mode() & 0o022 == 0
}

/// `d` is a directory we own and can create files in (not another user's `/run/user/N` kept by
/// `su`, nor one removed at logout).
pub fn usable_runtime_dir(d: &Path) -> bool {
    // SAFETY: geteuid has no preconditions
    let uid = unsafe { libc::geteuid() };
    std::fs::metadata(d).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o300 == 0o300)
}

/// For tests: nothing in `folder` can be made, replaced or deleted until the answer is dropped (on
/// Windows, only `file` in it).
#[cfg(test)]
pub fn hold_still(folder: &Path, _file: &Path) -> impl Drop + use<> {
    struct Again(std::path::PathBuf);
    impl Drop for Again {
        fn drop(&mut self) {
            let _ = set_mode(&self.0, 0o700);
        }
    }
    set_mode(folder, 0o500).unwrap();
    Again(folder.to_path_buf())
}

/// What tells that a file changed: size, modification time and status-change time (seconds,
/// nanoseconds), inode.
pub fn change_marks(_: &Path, m: &Metadata) -> (u64, (i64, i64), (i64, i64), u64) {
    (m.len(), (m.mtime(), m.mtime_nsec()), (m.ctime(), m.ctime_nsec()), m.ino())
}

/// A path that opens the executable of this process, even after it was replaced or deleted.
/// The real, absolute form of `p` (symlinks resolved).
pub fn canonicalize(p: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p)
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
