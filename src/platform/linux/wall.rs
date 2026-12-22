//! A folder hidden from a program and everything it starts: the program gets a user and a mount
//! namespace of its own, where an empty, read-only file system lies over the folder. No privilege
//! is needed, and none gets past it: a process inside can't unmount it, can't join the namespaces
//! outside, and the kernel refuses it `/proc/<pid>/root`, `cwd`, `fd`, `environ` and `mem` of every
//! process outside. Pids, the network, sockets and all other files stay as they are.
//!
//! What it costs inside: programs that get their rights from their file don't (`sudo`, `pkexec`,
//! `fusermount`, rootless `podman`), and other users' files, root's too, show as `nobody`'s. OpenSSH
//! refuses a configuration of `nobody`'s, so the system's files that its own includes are covered
//! with copies of this user's. Nothing inside leaves a core dump.
//!
//! The program's own memory is another matter: what it starts is in here with it. Linux keeps a
//! process from reading its parent's only while `kernel.yama.ptrace_scope` isn't 0
//! ([`memory_guarded`]).
//!
//! A folder, not a file: a rename onto a file takes away what is mounted over it elsewhere.

use std::collections::BTreeSet;
use std::ffi::{CStr, CString};
use std::io::{Error, Result};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// What the child needs, made before the fork: after it nothing may allocate.
struct Plan {
    dir: CString,
    /// Something in the folder, if there is anything: it must be gone behind the wall.
    inside: Option<CString>,
    uid_map: String,
    gid_map: String,
    /// OpenSSH's files: where each is, its copy's name behind the wall, its text.
    ssh: Vec<(CString, CString, Vec<u8>)>,
}

fn c(p: &Path) -> Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| Error::other("a NUL in a path"))
}

impl Plan {
    fn new(dir: &Path) -> Result<Plan> {
        let dir = std::fs::canonicalize(dir)?;
        let inside = std::fs::read_dir(&dir)?.flatten().next().map(|e| c(&e.path())).transpose()?;
        // SAFETY: they can't fail
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        let ssh = ssh_includes(Path::new("/etc/ssh/ssh_config"))
            .into_iter()
            .enumerate()
            .filter_map(|(i, p)| Some((c(&p).ok()?, c(&dir.join(format!("ssh{i}"))).ok()?, std::fs::read(&p).ok()?)))
            .collect();
        Ok(Plan { dir: c(&dir)?, inside, uid_map: format!("{uid} {uid} 1"), gid_map: format!("{gid} {gid} 1"), ssh })
    }

    /// In the child, between fork and exec: only system calls.
    fn put_up(&self) -> Result<()> {
        const FLAGS: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
        let null = std::ptr::null();
        // SAFETY: C strings and buffers that outlive the calls
        unsafe {
            check(libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS))?;
            write(c"/proc/self/setgroups", b"deny", 0)?;
            write(c"/proc/self/uid_map", self.uid_map.as_bytes(), 0)?;
            write(c"/proc/self/gid_map", self.gid_map.as_bytes(), 0)?;
            // what is mounted outside later (a USB drive) still comes in; nothing goes out
            check(libc::mount(null, c"/".as_ptr(), null, libc::MS_REC | libc::MS_SLAVE, null.cast()))?;
            let empty = || check(libc::mount(c"tmpfs".as_ptr(), self.dir.as_ptr(), c"tmpfs".as_ptr(), FLAGS, c"mode=0700,size=1m".as_ptr().cast()));
            if !self.ssh.is_empty() {
                // the copies are on a file system of their own, which the next one covers
                empty()?;
                for (at, copy, text) in &self.ssh {
                    // (one that fails costs ssh, not the wall)
                    if write(copy, text, libc::O_CREAT | libc::O_EXCL).is_ok() && libc::mount(copy.as_ptr(), at.as_ptr(), null, libc::MS_BIND, null.cast()) == 0 {
                        libc::mount(null, at.as_ptr(), null, libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY | FLAGS, null.cast());
                    }
                }
            }
            empty()?;
            check(libc::mount(null, self.dir.as_ptr(), null, libc::MS_REMOUNT | libc::MS_RDONLY | FLAGS, null.cast()))?;
            // seen from here, the folder is empty
            if self.inside.as_ref().is_some_and(|f| libc::access(f.as_ptr(), libc::F_OK) == 0) {
                return Err(Error::from_raw_os_error(libc::EEXIST));
            }
            // a crash of the program (any of its children can cause one) leaves no copy of its memory
            // where this user's programs can read it
            check(libc::setrlimit(libc::RLIMIT_CORE, &libc::rlimit { rlim_cur: 0, rlim_max: 0 }))?;
            // a program's own rights (file capabilities) could take it down again
            check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))
        }
    }
}

fn check(r: libc::c_int) -> Result<()> {
    if r == 0 { Ok(()) } else { Err(Error::last_os_error()) }
}

fn write(path: &CStr, text: &[u8], flags: libc::c_int) -> Result<()> {
    // SAFETY: a C string and a buffer that outlive the calls; the descriptor is closed here
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC | flags, 0o600);
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        let n = libc::write(fd, text.as_ptr().cast(), text.len());
        let e = Error::last_os_error();
        libc::close(fd);
        if n == text.len() as isize { Ok(()) } else { Err(e) }
    }
}

/// The files of other users that `config`'s `Include` lines name, and theirs, real paths.
fn ssh_includes(config: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut todo = vec![config.to_path_buf()];
    // SAFETY: it can't fail
    let me = unsafe { libc::geteuid() };
    while let Some(f) = todo.pop() {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        for line in text.lines().map(str::trim) {
            let Some((word, names)) = line.split_once([' ', '\t', '=']) else { continue };
            if !word.eq_ignore_ascii_case("include") {
                continue;
            }
            for name in names.split_whitespace().map(|n| n.trim_matches('"')).filter(|n| !n.starts_with('~')) {
                for p in glob(&Path::new("/etc/ssh").join(name)) {
                    let Ok(p) = std::fs::canonicalize(p) else { continue };
                    let theirs = std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.uid() != me && m.len() < 64 << 10);
                    if theirs && out.len() < 64 && out.insert(p.clone()) {
                        todo.push(p);
                    }
                }
            }
        }
    }
    out
}

/// `dir/*.conf` and the like: one `*`, in the last part.
fn glob(p: &Path) -> Vec<PathBuf> {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some((a, b)) = name.split_once('*') else { return vec![p.to_path_buf()] };
    let fits = |n: &str| n.len() >= a.len() + b.len() && n.starts_with(a) && n.ends_with(b) && !n.starts_with('.');
    let list = p.parent().and_then(|d| std::fs::read_dir(d).ok());
    list.into_iter().flatten().flatten().map(|e| e.path()).filter(|e| e.file_name().is_some_and(|n| fits(&n.to_string_lossy()))).collect()
}

/// Starts `cmd` as `proc::spawn_owned` does, with `dir` (which must exist) hidden from it and from
/// all it starts. An error may be the wall's or the program's: nothing runs then.
pub fn spawn_owned_without(cmd: &mut Command, dir: &Path) -> Result<Child> {
    let plan = Plan::new(dir)?;
    // SAFETY: only system calls on memory made before the fork
    unsafe {
        cmd.pre_exec(move || plan.put_up());
    }
    // (after it, so that nothing the wall does clears the wish to end with this process)
    super::proc::spawn_owned(cmd)
}

/// Whether a process may not read the memory of the program that started it.
pub fn memory_guarded() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope").is_ok_and(|s| s.trim() != "0")
}

/// Whether this computer lets a program be started so (some distributions forbid it), and why not.
pub fn works(dir: &Path) -> std::result::Result<(), String> {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", ":"]).env_clear();
    let ended = spawn_owned_without(&mut cmd, dir).and_then(|mut c| c.wait()).map_err(|e| e.to_string())?;
    if ended.success() { Ok(()) } else { Err(ended.to_string()) }
}
