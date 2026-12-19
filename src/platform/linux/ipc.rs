//! Local connections on Linux: Unix sockets. A socket's path is its address; the folder it's in
//! decides who can connect (callers keep sockets in folders only the user can open).

use std::path::Path;

pub use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};

/// A socket can be made at `p`: Unix socket paths must fit in 108 bytes (100 leaves a margin).
pub fn path_fits(p: &Path) -> bool {
    p.as_os_str().len() <= 100
}
