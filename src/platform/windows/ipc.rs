//! Local connections on Windows: named pipes.
//!
//! A socket path names a pipe ([`super::pipe_name`]), so every program reaches the panel's with the
//! paths the Linux code already uses. The panel's own pipes are for the current user only (a DACL with the user's SID alone),
//! refuse remote clients, and refuse to start if their name is already taken (another program
//! can't sit in front of them). Overlapped I/O gives the read and write timeouts the Linux code
//! sets on its sockets, and lets [`Stream::shutdown`] wake a thread blocked in a read.

use super::win::{Handle, Local, last_error, wide};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject};

/// Pipe names have no length limit worth worrying about (256 characters, and the name is a hash).
pub fn path_fits(_p: &Path) -> bool {
    true
}

/// A manual-reset event for one overlapped operation.
fn event() -> io::Result<Handle> {
    // SAFETY: no attributes, no name
    Handle::new(unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) }).ok_or_else(last_error)
}

/// The security descriptor of the panel's own pipes: full access for the current user, nobody
/// else (not even administrators: they can't connect by mistake, and a service can't either).
struct UserOnly(Local);

impl UserOnly {
    fn new() -> io::Result<UserOnly> {
        let sid = super::user::sid_string().ok_or_else(|| io::Error::other("couldn't read the user's SID"))?;
        let sddl = wide(format!("D:P(A;;GA;;;{sid})"));
        let mut sd = std::ptr::null_mut();
        // SAFETY: a valid SDDL string; the descriptor is LocalAlloc'd and freed by `Local`
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) } == 0 {
            return Err(last_error());
        }
        Ok(UserOnly(Local(sd)))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0.0, bInheritHandle: 0 }
    }
}

/// One more instance of the pipe `name`, waiting for a client. The first one refuses a name that
/// is already taken.
fn instance(name: &[u16], sd: &UserOnly, first: bool) -> io::Result<Handle> {
    let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let sa = sd.attributes();
    // SAFETY: a NUL-terminated name and valid attributes
    let h = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            &sa,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        let e = last_error();
        if first && e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "another program already has this pipe"));
        }
        return Err(e);
    }
    Ok(Handle(h))
}

/// Waits until a client connects to the instance `h`.
fn wait_for_client(h: HANDLE) -> io::Result<()> {
    let ev = event()?;
    // SAFETY: a zeroed OVERLAPPED with our event, which outlives the operation (waited for below)
    unsafe {
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.hEvent = ev.0;
        if ConnectNamedPipe(h, &mut ov) != 0 {
            return Ok(());
        }
        let e = last_error();
        match e.raw_os_error().map(|c| c as u32) {
            // (`ERROR_NO_DATA`: it came, wrote and went before anyone waited: what it wrote can still be read)
            Some(ERROR_PIPE_CONNECTED | ERROR_NO_DATA) => Ok(()),
            Some(ERROR_IO_PENDING) => {
                let mut n = 0u32;
                if GetOverlappedResult(h, &ov, &mut n, 1) != 0 { Ok(()) } else { Err(last_error()) }
            }
            _ => Err(e),
        }
    }
}

/// Listens on the pipe a path names. One instance always waits for the next client, so a client
/// never finds the name missing while the listener lives.
pub struct Listener {
    name: Vec<u16>,
    sd: UserOnly,
    waiting: Mutex<Option<Handle>>,
}

// SAFETY: the security descriptor is only read after creation; the handle is behind a Mutex
unsafe impl Send for Listener {}
// SAFETY: as above
unsafe impl Sync for Listener {}

impl Listener {
    pub fn bind(path: impl AsRef<Path>) -> io::Result<Listener> {
        let name = wide(super::pipe_name(path.as_ref()));
        let sd = UserOnly::new()?;
        let first = instance(&name, &sd, true)?;
        Ok(Listener { name, sd, waiting: Mutex::new(Some(first)) })
    }

    /// Waits for a client. (The second value stands for the peer address, which pipes don't have.)
    pub fn accept(&self) -> io::Result<(Stream, ())> {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let h = match waiting.take() {
            Some(h) => h,
            None => instance(&self.name, &self.sd, false)?,
        };
        if let Err(e) = wait_for_client(h.0) {
            // the instance can wait for the next one
            // SAFETY: an instance of ours
            unsafe { DisconnectNamedPipe(h.0) };
            *waiting = Some(h);
            return Err(e);
        }
        // the next instance before this one is handed out, so the name never disappears
        *waiting = instance(&self.name, &self.sd, false).ok();
        Ok((Stream::new(h), ()))
    }

    pub fn incoming(&self) -> Incoming<'_> {
        Incoming(self)
    }
}

pub struct Incoming<'a>(&'a Listener);

impl Iterator for Incoming<'_> {
    type Item = io::Result<Stream>;
    fn next(&mut self) -> Option<io::Result<Stream>> {
        Some(self.0.accept().map(|(s, _)| s))
    }
}

struct Inner {
    h: Handle,
    /// Set by `shutdown`: reads end, writes fail, and a waiting operation is woken.
    shut: AtomicBool,
    wake: Handle,
    read_timeout: Mutex<Option<Duration>>,
    write_timeout: Mutex<Option<Duration>>,
}

/// One end of a pipe connection. Clones share the connection (and its timeouts), as clones of a
/// Unix socket do; it closes when the last one goes.
pub struct Stream(Arc<Inner>);

impl Stream {
    fn new(h: Handle) -> Stream {
        // without the wake event, shutdown can still end reads and writes that start after it
        let wake = event().unwrap_or(Handle(std::ptr::null_mut()));
        Stream(Arc::new(Inner { h, shut: AtomicBool::new(false), wake, read_timeout: Mutex::new(None), write_timeout: Mutex::new(None) }))
    }

    /// Connects to the pipe a path names, waiting up to 5 s while all its instances are busy.
    pub fn connect(path: impl AsRef<Path>) -> io::Result<Stream> {
        let name = wide(super::pipe_name(path.as_ref()));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // SAFETY: a NUL-terminated name; SECURITY_IDENTIFICATION: the server may learn who we
            // are but can't act as us
            let h = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    std::ptr::null_mut(),
                )
            };
            if let Some(h) = Handle::new(h) {
                return Ok(Stream::new(h));
            }
            let e = last_error();
            if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < deadline {
                // SAFETY: a NUL-terminated name
                unsafe { WaitNamedPipeW(name.as_ptr(), 500) };
                continue;
            }
            return Err(e);
        }
    }

    /// A connected pair (for tests).
    #[allow(dead_code)]
    pub fn pair() -> io::Result<(Stream, Stream)> {
        static N: AtomicU64 = AtomicU64::new(0);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = format!("llm-panel-pair-{}-{}-{t}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let l = Listener::bind(&path)?;
        let client = Stream::connect(&path)?;
        let (server, _) = l.accept()?;
        Ok((server, client))
    }

    pub fn try_clone(&self) -> io::Result<Stream> {
        Ok(Stream(self.0.clone()))
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        check_timeout(d)?;
        *self.0.read_timeout.lock().unwrap_or_else(|e| e.into_inner()) = d;
        Ok(())
    }

    pub fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        check_timeout(d)?;
        *self.0.write_timeout.lock().unwrap_or_else(|e| e.into_inner()) = d;
        Ok(())
    }

    /// Ends the connection for this side: reads see the end, writes fail, and a read or write
    /// waiting now returns. (Pipes can't be half-closed: every `how` does all of that.)
    pub fn shutdown(&self, _how: std::net::Shutdown) -> io::Result<()> {
        self.0.shut.store(true, Ordering::SeqCst);
        if !self.0.wake.0.is_null() {
            // SAFETY: our event
            unsafe { SetEvent(self.0.wake.0) };
        }
        Ok(())
    }
}

fn check_timeout(d: Option<Duration>) -> io::Result<()> {
    if d == Some(Duration::ZERO) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cannot set a 0 duration timeout"));
    }
    Ok(())
}

impl Inner {
    /// What a read or write gets once the connection is over.
    fn ended(write: bool) -> io::Result<usize> {
        if write { Err(io::ErrorKind::BrokenPipe.into()) } else { Ok(0) }
    }

    fn failed(write: bool, e: io::Error) -> io::Result<usize> {
        match e.raw_os_error().map(|c| c as u32) {
            Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED | ERROR_NO_DATA) => Self::ended(write),
            _ => Err(e),
        }
    }

    /// One overlapped read (into `buf`) or write (from it), with the timeout set for it.
    fn io(&self, write: bool, buf: *mut u8, len: usize) -> io::Result<usize> {
        if self.shut.load(Ordering::SeqCst) {
            return Self::ended(write);
        }
        if len == 0 {
            return Ok(0);
        }
        let timeout = *if write { &self.write_timeout } else { &self.read_timeout }.lock().unwrap_or_else(|e| e.into_inner());
        let ev = event()?;
        let len = len.min(u32::MAX as usize) as u32;
        // SAFETY: `buf` holds `len` bytes and outlives the operation: every path below waits for
        // it to finish (GetOverlappedResult with bWait) before returning
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = ev.0;
            let started = if write {
                WriteFile(self.h.0, buf, len, std::ptr::null_mut(), &mut ov)
            } else {
                ReadFile(self.h.0, buf, len, std::ptr::null_mut(), &mut ov)
            };
            let mut gave_up = false;
            if started == 0 {
                let e = last_error();
                if e.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                    return Self::failed(write, e);
                }
                let ms = timeout.map(|d| d.as_millis().clamp(1, (INFINITE - 1) as u128) as u32).unwrap_or(INFINITE);
                let done = if self.wake.0.is_null() {
                    WaitForSingleObject(ev.0, ms)
                } else {
                    let both = [ev.0, self.wake.0];
                    WaitForMultipleObjects(2, both.as_ptr(), 0, ms)
                };
                if done != WAIT_OBJECT_0 {
                    // timed out or shut down: cancel, then wait for the cancel (the buffer is in use until then)
                    CancelIoEx(self.h.0, &ov);
                    gave_up = true;
                }
            }
            let mut n = 0u32;
            if GetOverlappedResult(self.h.0, &ov, &mut n, 1) != 0 {
                // (it may have finished just before the cancel)
                return Ok(n as usize);
            }
            let e = last_error();
            if gave_up && e.raw_os_error() == Some(ERROR_OPERATION_ABORTED as i32) {
                if self.shut.load(Ordering::SeqCst) {
                    return Self::ended(write);
                }
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the pipe timed out"));
            }
            Self::failed(write, e)
        }
    }
}

impl io::Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.io(false, buf.as_mut_ptr(), buf.len())
    }
}

impl io::Write for &Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // (WriteFile only reads from the buffer)
        self.0.io(true, buf.as_ptr() as *mut u8, buf.len())
    }

    /// Writes reach the pipe at once: nothing to flush (as with a Unix socket).
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl io::Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buf)
    }
}

impl io::Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
