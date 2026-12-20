//! The compositor's own screen copy, on a Wayland connection of LLM Panel's own:
//! `ext-image-copy-capture-v1` (the standard one: wlroots 0.19 and later, COSMIC) or else
//! `wlr-screencopy-unstable-v1` (Sway, Hyprland, river, labwc, niri, Wayfire). It asks nobody and
//! shows nothing. GNOME and KDE offer neither to ordinary apps; there the portal does the job.
//!
//! Every monitor is copied into shared memory at once, turned upright and put where it is in the
//! desktop's layout (`xdg-output`), the way grim does it.

use std::fs::File;
use std::io::ErrorKind;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use image::RgbaImage;
use wayland_client::backend::WaylandError;
use wayland_client::protocol::{wl_buffer, wl_callback, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_image_capture_source_v1 as ext_source, ext_output_image_capture_source_manager_v1 as ext_sources,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1 as ext_frame, ext_image_copy_capture_manager_v1 as ext_copy,
    ext_image_copy_capture_session_v1 as ext_session,
};
use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1 as xdg_outputs, zxdg_output_v1 as xdg_output};
use wayland_protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1 as wlr_frame, zwlr_screencopy_manager_v1 as wlr_copy};

use super::pixels::{self, Part, fmt};

pub enum Error {
    /// There's no screen copy to ask for here (no compositor, or one that doesn't offer it):
    /// the next way is tried without a word.
    Missing(String),
    Failed(String),
    Stopped,
}

/// The picture, how many monitors are in it and how many couldn't be copied.
pub struct Captured {
    pub img: RgbaImage,
    pub monitors: usize,
    pub missed: usize,
    pub protocol: &'static str,
}

/// The compositor offers apps a screen copy (so a screenshot asks nobody).
pub fn offered(wait: Duration) -> bool {
    Connection::connect_to_env().is_ok_and(|conn| offered_on(&conn, wait))
}

fn offered_on(conn: &Connection, wait: Duration) -> bool {
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let mut state = State::default();
    let _registry = conn.display().get_registry(&qh, ());
    let ok = sync(conn, &mut queue, &mut state, Instant::now() + wait, &AtomicBool::new(false)).is_ok();
    ok && ((state.ext_sources.is_some() && state.ext_copy.is_some()) || state.wlr.is_some()) && state.shm.is_some()
}

/// Copies every monitor. `wait` bounds the whole exchange; `cancel` ends it early.
pub fn capture(cancel: &AtomicBool, wait: Duration) -> Result<Captured, Error> {
    let conn = Connection::connect_to_env().map_err(|e| Error::Missing(format!("no Wayland compositor to ask ({e})")))?;
    capture_on(&conn, cancel, wait)
}

fn capture_on(conn: &Connection, cancel: &AtomicBool, wait: Duration) -> Result<Captured, Error> {
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let mut state = State::default();
    let deadline = Instant::now() + wait;
    let _registry = conn.display().get_registry(&qh, ());
    // the globals (bound as they're announced), then the monitors' own details
    sync(conn, &mut queue, &mut state, deadline, cancel)?;
    sync(conn, &mut queue, &mut state, deadline, cancel)?;
    if let Some(xdg) = state.xdg.clone() {
        for (i, out) in state.outs.iter().enumerate() {
            xdg.get_xdg_output(&out.output, &qh, i);
        }
        sync(conn, &mut queue, &mut state, deadline, cancel)?;
    }
    let ext = state.ext_sources.is_some() && state.ext_copy.is_some();
    if !ext && state.wlr.is_none() {
        return Err(Error::Missing("the compositor offers apps no screen copy".into()));
    }
    if state.shm.is_none() {
        return Err(Error::Missing("the compositor offers no shared memory".into()));
    }
    if state.outs.is_empty() {
        return Err(Error::Failed("the compositor shows no monitors".into()));
    }
    let first = if ext { How::Ext } else { How::Wlr };
    match grab(conn, &mut queue, &mut state, first, deadline, cancel) {
        // the newer protocol didn't work at all here: the older one may
        Err(Error::Failed(_)) if first == How::Ext && state.wlr.is_some() => grab(conn, &mut queue, &mut state, How::Wlr, deadline, cancel),
        other => other,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Ext,
    Wlr,
}

/// One monitor.
struct Out {
    output: wl_output::WlOutput,
    transform: u32,
    pos: (i32, i32),
    scale: i32,
    logical: (Option<(i32, i32)>, Option<(i32, i32)>),
    cap: Cap,
}

/// One monitor's copy in progress.
#[derive(Default)]
struct Cap {
    session: Option<ext_session::ExtImageCopyCaptureSessionV1>,
    /// the session's buffer size and formats (ext)
    size: Option<(u32, u32)>,
    formats: Vec<u32>,
    /// the buffer the compositor asks for: format, width, height, stride (wlr)
    offer: Option<(u32, u32, u32, u32)>,
    started: bool,
    tries: u32,
    buf: Option<Buf>,
    transform: Option<u32>,
    y_invert: bool,
    ready: bool,
    failed: Option<String>,
}

/// A buffer in shared memory the compositor copies into.
struct Buf {
    file: File,
    format: u32,
    w: u32,
    h: u32,
    stride: u32,
    buffer: wl_buffer::WlBuffer,
}

#[derive(Default)]
struct State {
    outs: Vec<Out>,
    shm: Option<wl_shm::WlShm>,
    xdg: Option<xdg_outputs::ZxdgOutputManagerV1>,
    wlr: Option<wlr_copy::ZwlrScreencopyManagerV1>,
    ext_sources: Option<ext_sources::ExtOutputImageCaptureSourceManagerV1>,
    ext_copy: Option<ext_copy::ExtImageCopyCaptureManagerV1>,
    synced: u32,
}

/// Copies every monitor one way and puts the copies together.
fn grab(conn: &Connection, queue: &mut EventQueue<State>, state: &mut State, how: How, deadline: Instant, cancel: &AtomicBool) -> Result<Captured, Error> {
    let qh = queue.handle();
    for (i, out) in state.outs.iter_mut().enumerate() {
        out.cap = Cap::default();
        match how {
            How::Ext => {
                let (Some(sources), Some(copy)) = (&state.ext_sources, &state.ext_copy) else { return Err(Error::Missing("no ext-image-copy-capture".into())) };
                let source = sources.create_source(&out.output, &qh, ());
                out.cap.session = Some(copy.create_session(&source, ext_copy::Options::empty(), &qh, i));
            }
            How::Wlr => {
                let Some(copy) = &state.wlr else { return Err(Error::Missing("no wlr-screencopy".into())) };
                copy.capture_output(0, &out.output, &qh, i);
            }
        }
    }
    let all_done = pump(conn, queue, state, deadline, cancel, |s| s.outs.iter().all(|o| o.cap.ready || o.cap.failed.is_some()))?;
    let mut parts = Vec::new();
    let mut why = None;
    for out in &mut state.outs {
        let cap = std::mem::take(&mut out.cap);
        let buf = match (cap.ready, cap.buf) {
            (true, Some(buf)) => buf,
            _ => {
                why = why.or(cap.failed).or_else(|| Some("the compositor didn't finish the copy in time".into()));
                continue;
            }
        };
        let mut data = vec![0u8; buf.stride as usize * buf.h as usize];
        if let Err(e) = buf.file.read_exact_at(&mut data, 0) {
            why = Some(format!("couldn't read the copy: {e}"));
            continue;
        }
        buf.buffer.destroy();
        let Some(img) = pixels::to_rgba(buf.format, buf.w, buf.h, buf.stride as usize, &data) else {
            why = Some(format!("the copy came in a pixel format LLM Panel doesn't read ({:#x})", buf.format));
            continue;
        };
        // ext says how the copy is turned; wlr's copy is turned as the monitor is
        let img = pixels::upright(img, cap.transform.unwrap_or(if how == How::Wlr { out.transform } else { 0 }), cap.y_invert);
        let scale = out.scale.max(1);
        let (x, y) = out.logical.0.unwrap_or(out.pos);
        let (w, h) = out.logical.1.unwrap_or((img.width() as i32 / scale, img.height() as i32 / scale));
        parts.push(Part { img, x, y, w, h });
    }
    let protocol = if how == How::Ext { "ext-image-copy-capture" } else { "wlr-screencopy" };
    if parts.is_empty() {
        let why = why.unwrap_or_else(|| "nothing came back".into());
        return Err(Error::Failed(if all_done { format!("{protocol}: {why}") } else { format!("{protocol}: {why}") }));
    }
    let (monitors, missed) = (parts.len(), state.outs.len() - parts.len());
    let img = pixels::compose(parts).ok_or_else(|| Error::Failed("the monitors together are too big for one picture".into()))?;
    Ok(Captured { img, monitors, missed, protocol })
}

/// Waits for the compositor to have answered everything asked so far.
fn sync(conn: &Connection, queue: &mut EventQueue<State>, state: &mut State, deadline: Instant, cancel: &AtomicBool) -> Result<(), Error> {
    let want = state.synced + 1;
    conn.display().sync(&queue.handle(), ());
    if pump(conn, queue, state, deadline, cancel, |s| s.synced >= want)? {
        Ok(())
    } else {
        Err(Error::Failed("the compositor didn't answer in time".into()))
    }
}

/// Handles the compositor's events until `done` holds (true), the deadline passes (false) or
/// `cancel` is set.
fn pump(conn: &Connection, queue: &mut EventQueue<State>, state: &mut State, deadline: Instant, cancel: &AtomicBool, done: impl Fn(&State) -> bool) -> Result<bool, Error> {
    let lost = |e: WaylandError| Error::Failed(format!("lost the compositor: {e}"));
    loop {
        queue.dispatch_pending(state).map_err(|e| Error::Failed(format!("the compositor's answer: {e}")))?;
        if done(state) {
            return Ok(true);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Stopped);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        match conn.flush() {
            Err(WaylandError::Io(e)) if e.kind() != ErrorKind::WouldBlock => return Err(lost(WaylandError::Io(e))),
            Err(e @ WaylandError::Protocol(_)) => return Err(lost(e)),
            _ => {}
        }
        // dropping the guard without reading gives the read up
        let Some(guard) = queue.prepare_read() else { continue };
        let mut pfd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = left.min(Duration::from_millis(100)).as_millis().max(1) as libc::c_int;
        // SAFETY: one pollfd, valid for the call
        if unsafe { libc::poll(&mut pfd, 1, ms) } > 0 {
            match guard.read() {
                Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(lost(e)),
                Ok(_) => {}
            }
        }
    }
}

/// A `w`×`h` buffer of `format` in a fresh memfd.
fn new_buf(shm: &wl_shm::WlShm, qh: &QueueHandle<State>, format: u32, w: u32, h: u32, stride: u32) -> Result<Buf, String> {
    let size = stride as u64 * h as u64;
    if w == 0 || h == 0 || size > i32::MAX as u64 {
        return Err(format!("the compositor asked for a {w}×{h} buffer"));
    }
    let wl_format = wl_shm::Format::try_from(format).map_err(|_| format!("unknown pixel format {format:#x}"))?;
    // SAFETY: a nul-terminated name and a known flag; the descriptor returned is ours alone
    let fd = unsafe { libc::memfd_create(c"llm-panel-screenshot".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(format!("no shared memory for the copy: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: fd was just made and nothing else owns it
    let file = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    file.set_len(size).map_err(|e| format!("no shared memory for the copy: {e}"))?;
    let pool = shm.create_pool(file.as_fd(), size as i32, qh, ());
    let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, wl_format, qh, ());
    pool.destroy();
    Ok(Buf { file, format, w, h, stride, buffer })
}

/// Asks for one monitor's copy once the session has said what buffer it takes (ext).
fn start_ext(state: &mut State, i: usize, qh: &QueueHandle<State>) {
    let Some(shm) = state.shm.clone() else { return };
    let cap = &mut state.outs[i].cap;
    let (Some(session), Some((w, h))) = (cap.session.clone(), cap.size) else { return };
    let Some(format) = fmt::SUPPORTED.iter().copied().find(|f| cap.formats.contains(f)) else {
        cap.failed = Some(format!("the compositor offers only pixel formats LLM Panel doesn't read ({:x?})", cap.formats));
        return;
    };
    let stride = w * fmt::bytes_per_pixel(format).unwrap_or(4);
    match new_buf(&shm, qh, format, w, h, stride) {
        Ok(buf) => {
            let frame = session.create_frame(qh, i);
            frame.attach_buffer(&buf.buffer);
            frame.damage_buffer(0, 0, w as i32, h as i32);
            frame.capture();
            cap.buf = Some(buf);
            cap.started = true;
            cap.tries += 1;
        }
        Err(e) => cap.failed = Some(e),
    }
}

/// Asks for one monitor's copy into the buffer the compositor described (wlr).
fn start_wlr(state: &mut State, i: usize, frame: &wlr_frame::ZwlrScreencopyFrameV1, qh: &QueueHandle<State>) {
    let Some(shm) = state.shm.clone() else { return };
    let cap = &mut state.outs[i].cap;
    if cap.started {
        return;
    }
    cap.started = true;
    let Some((format, w, h, stride)) = cap.offer else {
        cap.failed = Some("the compositor offers no shared-memory copy".into());
        return;
    };
    match new_buf(&shm, qh, format, w, h, stride) {
        Ok(buf) => {
            frame.copy(&buf.buffer);
            cap.buf = Some(buf);
        }
        Err(e) => cap.failed = Some(e),
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(s: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let wl_registry::Event::Global { name, interface, version } = event else { return };
        match interface.as_str() {
            "wl_output" => {
                let output = registry.bind(name, version.min(4), qh, s.outs.len());
                s.outs.push(Out { output, transform: 0, pos: (0, 0), scale: 1, logical: (None, None), cap: Cap::default() });
            }
            "wl_shm" => s.shm = Some(registry.bind(name, 1, qh, ())),
            "zxdg_output_manager_v1" => s.xdg = Some(registry.bind(name, version.min(3), qh, ())),
            "zwlr_screencopy_manager_v1" => s.wlr = Some(registry.bind(name, version.min(3), qh, ())),
            "ext_output_image_capture_source_manager_v1" => s.ext_sources = Some(registry.bind(name, 1, qh, ())),
            "ext_image_copy_capture_manager_v1" => s.ext_copy = Some(registry.bind(name, 1, qh, ())),
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for State {
    fn event(s: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        s.synced += 1;
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(s: &mut Self, _: &wl_output::WlOutput, event: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let Some(out) = s.outs.get_mut(*i) else { return };
        match event {
            wl_output::Event::Geometry { x, y, transform, .. } => {
                out.pos = (x, y);
                out.transform = u32::from(transform) & 7;
            }
            wl_output::Event::Scale { factor } => out.scale = factor,
            _ => {}
        }
    }
}

impl Dispatch<xdg_output::ZxdgOutputV1, usize> for State {
    fn event(s: &mut Self, _: &xdg_output::ZxdgOutputV1, event: xdg_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let Some(out) = s.outs.get_mut(*i) else { return };
        match event {
            xdg_output::Event::LogicalPosition { x, y } => out.logical.0 = Some((x, y)),
            xdg_output::Event::LogicalSize { width, height } => out.logical.1 = Some((width, height)),
            _ => {}
        }
    }
}

impl Dispatch<ext_session::ExtImageCopyCaptureSessionV1, usize> for State {
    fn event(s: &mut Self, _: &ext_session::ExtImageCopyCaptureSessionV1, event: ext_session::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        let Some(out) = s.outs.get_mut(*i) else { return };
        let cap = &mut out.cap;
        match event {
            ext_session::Event::BufferSize { width, height } => {
                cap.size = Some((width, height));
                cap.formats.clear();
            }
            ext_session::Event::ShmFormat { format } => cap.formats.push(u32::from(format)),
            ext_session::Event::Done if !cap.started && cap.failed.is_none() => start_ext(s, *i, qh),
            ext_session::Event::Stopped if !cap.ready => cap.failed = Some("the monitor went away".into()),
            _ => {}
        }
    }
}

impl Dispatch<ext_frame::ExtImageCopyCaptureFrameV1, usize> for State {
    fn event(s: &mut Self, frame: &ext_frame::ExtImageCopyCaptureFrameV1, event: ext_frame::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        let Some(out) = s.outs.get_mut(*i) else { return };
        let cap = &mut out.cap;
        match event {
            ext_frame::Event::Transform { transform } => cap.transform = Some(u32::from(transform) & 7),
            ext_frame::Event::Ready => {
                cap.ready = true;
                frame.destroy();
            }
            ext_frame::Event::Failed { reason } => {
                frame.destroy();
                // the buffer it wants changed: once more with the new one
                if reason == WEnum::Value(ext_frame::FailureReason::BufferConstraints) && cap.tries < 3 {
                    cap.started = false;
                    if let Some(buf) = cap.buf.take() {
                        buf.buffer.destroy();
                    }
                    start_ext(s, *i, qh);
                } else {
                    cap.failed = Some(match reason {
                        WEnum::Value(ext_frame::FailureReason::Stopped) => "the monitor went away".into(),
                        _ => "the compositor refused the copy".into(),
                    });
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wlr_frame::ZwlrScreencopyFrameV1, usize> for State {
    fn event(s: &mut Self, frame: &wlr_frame::ZwlrScreencopyFrameV1, event: wlr_frame::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        let Some(out) = s.outs.get_mut(*i) else { return };
        let cap = &mut out.cap;
        match event {
            wlr_frame::Event::Buffer { format, width, height, stride } => {
                cap.offer = Some((u32::from(format), width, height, stride));
                // before version 3 nothing more is said about buffers
                if frame.version() < 3 {
                    start_wlr(s, *i, frame, qh);
                }
            }
            wlr_frame::Event::BufferDone => start_wlr(s, *i, frame, qh),
            wlr_frame::Event::Flags { flags } => cap.y_invert = u32::from(flags) & 1 != 0,
            wlr_frame::Event::Ready { .. } => {
                cap.ready = true;
                frame.destroy();
            }
            wlr_frame::Event::Failed => {
                cap.failed = Some("the compositor refused the copy".into());
                frame.destroy();
            }
            _ => {}
        }
    }
}

/// Objects with no events of their own.
macro_rules! quiet {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
quiet!(
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    xdg_outputs::ZxdgOutputManagerV1,
    wlr_copy::ZwlrScreencopyManagerV1,
    ext_sources::ExtOutputImageCaptureSourceManagerV1,
    ext_source::ExtImageCaptureSourceV1,
    ext_copy::ExtImageCopyCaptureManagerV1
);

#[cfg(test)]
mod tests {
    //! A fake compositor at the other end of a socket pair. It speaks the Wayland wire protocol
    //! (the registry, `wl_output`, `wl_shm`, xdg-output, wlr-screencopy, ext-image-copy-capture)
    //! well enough to be asked for a screenshot, and paints each monitor into the buffers it gets.
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    const RED: [u8; 3] = [200, 30, 40];
    const BLUE: [u8; 3] = [20, 60, 220];
    const GREEN: [u8; 3] = [30, 180, 70];
    const WHITE: [u8; 3] = [255, 255, 255];
    /// A pixel format screenshots don't read, offered first to be passed over.
    const NV12: u32 = u32::from_le_bytes(*b"NV12");
    const WAIT: Duration = Duration::from_secs(10);

    /// One monitor: its copy (physical pixels in `color`, the top left 4×4 white) and where it
    /// is on the desktop.
    #[derive(Clone)]
    struct Mon {
        size: (u32, u32),
        scale: i32,
        transform: u32,
        /// logical x, y, width, height (`wl_output` gives x and y, xdg-output all four)
        place: (i32, i32, i32, i32),
        color: [u8; 3],
        /// the copy comes bottom row first (wlr)
        y_invert: bool,
        /// bytes a row beyond the pixels (wlr)
        pad: u32,
    }

    fn mon(size: (u32, u32), scale: i32, place: (i32, i32, i32, i32), color: [u8; 3]) -> Mon {
        Mon { size, scale, transform: 0, place, color, y_invert: false, pad: 0 }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Ext {
        No,
        Works,
        /// every frame fails
        Refuses,
        /// the first frame fails: the monitor's size changed under it
        Resizes,
    }

    #[derive(Clone)]
    struct Fake {
        mons: Vec<Mon>,
        shm: bool,
        xdg: bool,
        /// the wlr-screencopy version offered (0: none)
        wlr: u32,
        ext: Ext,
        /// copies are answered (else never: the screenshot runs out of time)
        answers: bool,
    }

    fn fake(mons: Vec<Mon>) -> Fake {
        Fake { mons, shm: true, xdg: true, wlr: 3, ext: Ext::No, answers: true }
    }

    #[derive(Clone)]
    enum Obj {
        Display,
        Registry,
        Output(usize),
        Shm,
        Pool(Arc<File>),
        Buffer { file: Arc<File>, offset: u64, w: u32, h: u32, stride: u32, format: u32 },
        XdgManager,
        WlrManager(u32),
        WlrFrame(usize),
        Sources,
        Source(usize),
        Copier,
        Session(usize),
        ExtFrame { mon: usize, session: u32, buffer: Option<u32> },
        Other,
    }

    /// An event's argument.
    enum A<'a> {
        U(u32),
        I(i32),
        S(&'a str),
    }

    /// A request's arguments, read in order.
    struct Args<'a>(&'a [u8]);

    impl Args<'_> {
        fn u(&mut self) -> u32 {
            let (v, rest) = self.0.split_at(4);
            self.0 = rest;
            u32::from_ne_bytes(v.try_into().unwrap())
        }
        fn i(&mut self) -> i32 {
            self.u() as i32
        }
        fn s(&mut self) -> String {
            let n = self.u() as usize;
            let s = String::from_utf8_lossy(&self.0[..n.saturating_sub(1)]).into_owned();
            self.0 = &self.0[n.div_ceil(4) * 4..];
            s
        }
    }

    struct Server {
        fake: Fake,
        sock: UnixStream,
        objs: HashMap<u32, Obj>,
        fds: VecDeque<OwnedFd>,
        input: Vec<u8>,
        out: Vec<u8>,
        /// what the client asked for, in order
        seen: Vec<String>,
        resized: bool,
    }

    impl Server {
        fn send(&mut self, id: u32, op: u32, args: &[A]) {
            let mut body = Vec::new();
            for a in args {
                match a {
                    A::U(v) => body.extend_from_slice(&v.to_ne_bytes()),
                    A::I(v) => body.extend_from_slice(&v.to_ne_bytes()),
                    A::S(s) => {
                        body.extend_from_slice(&(s.len() as u32 + 1).to_ne_bytes());
                        body.extend_from_slice(s.as_bytes());
                        body.push(0);
                        body.resize(body.len().div_ceil(4) * 4, 0);
                    }
                }
            }
            self.out.extend_from_slice(&id.to_ne_bytes());
            self.out.extend_from_slice(&(((8 + body.len() as u32) << 16) | op).to_ne_bytes());
            self.out.extend_from_slice(&body);
        }

        /// Reads what the client sent and the descriptors that came with it. False once it's gone.
        fn recv(&mut self) -> bool {
            let mut data = [0u8; 4096];
            let mut control = [0u64; 32];
            let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
            // SAFETY: an all-zero msghdr is valid; the buffers it's given outlive the call
            let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = std::mem::size_of_val(&control) as _;
            // SAFETY: an open socket and the msghdr above
            let n = unsafe { libc::recvmsg(self.sock.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
            if n <= 0 {
                return false;
            }
            // SAFETY: the control messages recvmsg wrote, walked the way the CMSG macros say; each
            // descriptor in them is ours
            unsafe {
                let mut c = libc::CMSG_FIRSTHDR(&msg);
                while !c.is_null() {
                    if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                        let fds = libc::CMSG_DATA(c).cast::<i32>();
                        for k in 0..((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / 4 {
                            self.fds.push_back(OwnedFd::from_raw_fd(fds.add(k).read_unaligned()));
                        }
                    }
                    c = libc::CMSG_NXTHDR(&msg, c);
                }
            }
            self.input.extend_from_slice(&data[..n as usize]);
            true
        }

        /// Paints monitor `m` into `buffer`, bottom row first if `invert`.
        fn paint(&self, buffer: u32, m: &Mon, invert: bool) {
            let Some(Obj::Buffer { file, offset, w, h, stride, format }) = self.objs.get(&buffer) else { return };
            let mut data = vec![0u8; (*stride * *h) as usize];
            for y in 0..*h {
                let row = if invert { *h - 1 - y } else { y };
                for x in 0..*w {
                    let [r, g, b] = if x < 4 && y < 4 { WHITE } else { m.color };
                    let px = if *format == fmt::ABGR8888 { [r, g, b, 255] } else { [b, g, r, 255] };
                    let at = (row * *stride + x * 4) as usize;
                    data[at..at + 4].copy_from_slice(&px);
                }
            }
            file.write_all_at(&data, *offset).unwrap();
        }

        /// What buffer an ext session takes: its size and formats, then done.
        fn constraints(&mut self, session: u32, (w, h): (u32, u32)) {
            self.send(session, 0, &[A::U(w), A::U(h)]);
            self.send(session, 1, &[A::U(NV12)]);
            self.send(session, 1, &[A::U(fmt::ABGR8888)]);
            self.send(session, 4, &[]);
        }

        fn gone(&mut self, id: u32) {
            self.objs.remove(&id);
            self.send(1, 1, &[A::U(id)]);
        }

        fn request(&mut self, id: u32, op: u32, body: &[u8]) {
            let mut a = Args(body);
            let Some(obj) = self.objs.get(&id).cloned() else { return };
            let output = |s: &Self, id: u32| match s.objs.get(&id) {
                Some(Obj::Output(i)) => Some(*i),
                _ => None,
            };
            match (obj, op) {
                // wl_display.sync, .get_registry
                (Obj::Display, 0) => {
                    let callback = a.u();
                    self.send(callback, 0, &[A::U(1)]);
                    self.send(1, 1, &[A::U(callback)]);
                }
                (Obj::Display, 1) => {
                    let registry = a.u();
                    self.objs.insert(registry, Obj::Registry);
                    let f = &self.fake;
                    let mut globals = vec![];
                    if f.shm {
                        globals.push((1, "wl_shm", 1));
                    }
                    if f.xdg {
                        globals.push((2, "zxdg_output_manager_v1", 3));
                    }
                    if f.wlr > 0 {
                        globals.push((3, "zwlr_screencopy_manager_v1", f.wlr));
                    }
                    if f.ext != Ext::No {
                        globals.push((4, "ext_output_image_capture_source_manager_v1", 1));
                        globals.push((5, "ext_image_copy_capture_manager_v1", 1));
                    }
                    for i in 0..f.mons.len() as u32 {
                        globals.push((10 + i, "wl_output", 4));
                    }
                    for (name, interface, version) in globals {
                        self.send(registry, 0, &[A::U(name), A::S(interface), A::U(version)]);
                    }
                }
                // wl_registry.bind
                (Obj::Registry, 0) => {
                    let (name, interface, version, new) = (a.u(), a.s(), a.u(), a.u());
                    self.seen.push(format!("bind {interface} {version}"));
                    let obj = match interface.as_str() {
                        "wl_shm" => Obj::Shm,
                        "zxdg_output_manager_v1" => Obj::XdgManager,
                        "zwlr_screencopy_manager_v1" => Obj::WlrManager(version),
                        "ext_output_image_capture_source_manager_v1" => Obj::Sources,
                        "ext_image_copy_capture_manager_v1" => Obj::Copier,
                        "wl_output" => {
                            let i = (name - 10) as usize;
                            let m = self.fake.mons[i].clone();
                            let (x, y, ..) = m.place;
                            let geometry = [A::I(x), A::I(y), A::I(600), A::I(340), A::I(0), A::S("Fake"), A::S("Monitor"), A::I(m.transform as i32)];
                            self.send(new, 0, &geometry);
                            self.send(new, 3, &[A::I(m.scale)]);
                            self.send(new, 2, &[]);
                            Obj::Output(i)
                        }
                        _ => Obj::Other,
                    };
                    self.objs.insert(new, obj);
                }
                // wl_shm.create_pool, wl_shm_pool.create_buffer
                (Obj::Shm, 0) => {
                    let new = a.u();
                    let fd = self.fds.pop_front().expect("create_pool comes with its memory");
                    self.objs.insert(new, Obj::Pool(Arc::new(File::from(fd))));
                }
                (Obj::Pool(file), 0) => {
                    let (new, offset, w, h, stride, format) = (a.u(), a.i(), a.i(), a.i(), a.i(), a.u());
                    self.objs.insert(new, Obj::Buffer { file, offset: offset as u64, w: w as u32, h: h as u32, stride: stride as u32, format });
                }
                // the destructors used: wl_shm_pool's, wl_buffer's, both kinds of frame's
                (Obj::Pool(_), 1) | (Obj::Buffer { .. }, 0) | (Obj::WlrFrame(_), 1) | (Obj::ExtFrame { .. }, 0) => self.gone(id),
                // zxdg_output_manager_v1.get_xdg_output
                (Obj::XdgManager, 1) => {
                    let (new, out) = (a.u(), a.u());
                    let Some(i) = output(self, out) else { return };
                    let (x, y, w, h) = self.fake.mons[i].place;
                    self.send(new, 0, &[A::I(x), A::I(y)]);
                    self.send(new, 1, &[A::I(w), A::I(h)]);
                    self.objs.insert(new, Obj::Other);
                }
                // zwlr_screencopy_manager_v1.capture_output, zwlr_screencopy_frame_v1.copy
                (Obj::WlrManager(version), 0) => {
                    let (new, _cursor, out) = (a.u(), a.i(), a.u());
                    let Some(i) = output(self, out) else { return };
                    self.seen.push(format!("wlr capture {i}"));
                    let m = &self.fake.mons[i];
                    let ((w, h), stride) = (m.size, m.size.0 * 4 + m.pad);
                    self.send(new, 0, &[A::U(fmt::XRGB8888), A::U(w), A::U(h), A::U(stride)]);
                    if version >= 3 {
                        self.send(new, 6, &[]);
                    }
                    self.objs.insert(new, Obj::WlrFrame(i));
                }
                (Obj::WlrFrame(i), 0) => {
                    let buffer = a.u();
                    self.seen.push(format!("wlr copy {i}"));
                    if self.fake.answers {
                        let m = self.fake.mons[i].clone();
                        self.paint(buffer, &m, m.y_invert);
                        self.send(id, 1, &[A::U(m.y_invert as u32)]);
                        self.send(id, 2, &[A::U(0), A::U(0), A::U(0)]);
                    }
                }
                // ext: a monitor as a source, a session on it, the session's frames
                (Obj::Sources, 0) => {
                    let (new, out) = (a.u(), a.u());
                    let Some(i) = output(self, out) else { return };
                    self.objs.insert(new, Obj::Source(i));
                }
                (Obj::Copier, 0) => {
                    let (new, source) = (a.u(), a.u());
                    let Some(Obj::Source(i)) = self.objs.get(&source).cloned() else { return };
                    self.objs.insert(new, Obj::Session(i));
                    let size = self.fake.mons[i].size;
                    self.constraints(new, size);
                }
                (Obj::Session(mon), 0) => {
                    let new = a.u();
                    self.objs.insert(new, Obj::ExtFrame { mon, session: id, buffer: None });
                }
                (Obj::ExtFrame { mon, session, .. }, 1) => {
                    let buffer = Some(a.u());
                    self.objs.insert(id, Obj::ExtFrame { mon, session, buffer });
                }
                (Obj::ExtFrame { mon, session, buffer }, 3) => {
                    self.seen.push(format!("ext capture {mon}"));
                    let ext = self.fake.ext;
                    match ext {
                        // failure_reason: unknown 0, buffer_constraints 1
                        Ext::Refuses => self.send(id, 4, &[A::U(0)]),
                        Ext::Resizes if !self.resized => {
                            self.resized = true;
                            let m = &mut self.fake.mons[mon];
                            m.size = (m.size.0 * 2, m.size.1 * 2);
                            let size = m.size;
                            self.constraints(session, size);
                            self.send(id, 4, &[A::U(1)]);
                        }
                        _ if self.fake.answers => {
                            let m = self.fake.mons[mon].clone();
                            if let Some(b) = buffer {
                                self.paint(b, &m, false);
                            }
                            self.send(id, 0, &[A::U(m.transform)]);
                            self.send(id, 3, &[]);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Runs the fake compositor `f` on `sock` until the client hangs up; gives what it was asked.
    fn serve(f: Fake, sock: UnixStream) -> std::thread::JoinHandle<Vec<String>> {
        sock.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        std::thread::spawn(move || {
            let objs = HashMap::from([(1, Obj::Display)]);
            let mut s = Server { fake: f, sock, objs, fds: VecDeque::new(), input: vec![], out: vec![], seen: vec![], resized: false };
            while s.recv() {
                while s.input.len() >= 8 {
                    let word = |k: usize| u32::from_ne_bytes(s.input[k..k + 4].try_into().unwrap());
                    let (id, head) = (word(0), word(4));
                    let size = (head >> 16) as usize;
                    if size < 8 || s.input.len() < size {
                        break;
                    }
                    let body: Vec<u8> = s.input.drain(..size).skip(8).collect();
                    s.request(id, head & 0xffff, &body);
                }
                let out = std::mem::take(&mut s.out);
                if s.sock.write_all(&out).is_err() {
                    break;
                }
            }
            s.seen
        })
    }

    /// Runs `ask` on a connection to the fake compositor `f`; gives its answer and what the
    /// compositor was asked.
    fn with_fake<T>(f: Fake, ask: impl FnOnce(&Connection) -> T) -> (T, Vec<String>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let hang_up = ours.try_clone().unwrap();
        let server = serve(f, theirs);
        let conn = Connection::from_socket(ours).unwrap();
        let got = ask(&conn);
        drop(conn);
        let _ = hang_up.shutdown(std::net::Shutdown::Both);
        (got, server.join().unwrap())
    }

    fn shoot(f: Fake, cancel: bool, wait: Duration) -> (Result<Captured, Error>, Vec<String>) {
        with_fake(f, |conn| capture_on(conn, &AtomicBool::new(cancel), wait))
    }

    fn offers(f: Fake) -> bool {
        with_fake(f, |conn| offered_on(conn, WAIT)).0
    }

    fn ok(got: Result<Captured, Error>) -> Captured {
        match got {
            Ok(c) => c,
            Err(Error::Missing(e)) => panic!("missing: {e}"),
            Err(Error::Failed(e)) => panic!("failed: {e}"),
            Err(Error::Stopped) => panic!("stopped"),
        }
    }

    fn rgb(img: &RgbaImage, x: u32, y: u32) -> [u8; 3] {
        let [r, g, b, _] = img.get_pixel(x, y).0;
        [r, g, b]
    }

    #[test]
    fn wlr_screencopy_puts_every_monitor_where_it_is() {
        // a 200×100 monitor at scale 1, and to its right a HiDPI one (200×100 pixels at scale 2)
        // whose copy comes bottom row first, with padded rows
        let left = mon((200, 100), 1, (0, 0, 200, 100), RED);
        let right = Mon { y_invert: true, pad: 24, ..mon((200, 100), 2, (200, 0, 100, 50), BLUE) };
        for (xdg, wlr) in [(true, 3), (false, 3), (true, 2), (true, 1)] {
            let (got, seen) = shoot(Fake { xdg, wlr, ..fake(vec![left.clone(), right.clone()]) }, false, WAIT);
            let c = ok(got);
            assert_eq!((c.protocol, c.monitors, c.missed), ("wlr-screencopy", 2, 0));
            // 300×100 logical pixels at the sharper monitor's scale, 2
            assert_eq!(c.img.dimensions(), (600, 200), "xdg-output {xdg}, wlr-screencopy v{wlr}");
            assert_eq!(rgb(&c.img, 2, 2), WHITE);
            assert_eq!(rgb(&c.img, 200, 100), RED);
            assert_eq!(rgb(&c.img, 401, 1), WHITE, "the right monitor's copy the right way up");
            assert_eq!(rgb(&c.img, 500, 50), BLUE);
            assert_eq!(rgb(&c.img, 500, 150), [0, 0, 0], "no monitor there");
            assert!(seen.contains(&format!("bind zwlr_screencopy_manager_v1 {wlr}")), "{seen:?}");
            assert_eq!(seen.iter().filter(|s| s.starts_with("wlr copy")).count(), 2, "{seen:?}");
        }
    }

    #[test]
    fn ext_image_copy_capture_comes_first_and_is_turned_upright() {
        // a monitor on its side: its 100×200 copy turned a quarter clockwise, the top left corner
        // going to the top right
        let side = Mon { transform: 1, ..mon((100, 200), 1, (0, 0, 200, 100), GREEN) };
        let (got, seen) = shoot(Fake { ext: Ext::Works, ..fake(vec![side.clone()]) }, false, WAIT);
        let c = ok(got);
        assert_eq!((c.protocol, c.monitors), ("ext-image-copy-capture", 1));
        assert_eq!(c.img.dimensions(), (200, 100));
        assert_eq!(rgb(&c.img, 198, 1), WHITE);
        assert_eq!(rgb(&c.img, 1, 1), GREEN, "ABGR8888 read, NV12 passed over");
        assert!(!seen.iter().any(|s| s.starts_with("wlr ")), "{seen:?}");

        // the monitor's size changes under the first frame: a second one, at the new size
        let (got, seen) = shoot(Fake { ext: Ext::Resizes, ..fake(vec![mon((100, 50), 1, (0, 0, 100, 50), RED)]) }, false, WAIT);
        let c = ok(got);
        assert_eq!(c.img.dimensions(), (200, 100));
        assert_eq!(rgb(&c.img, 150, 80), RED);
        assert_eq!(seen.iter().filter(|s| *s == "ext capture 0").count(), 2, "{seen:?}");

        // refused: wlr-screencopy instead, where the compositor has it too
        let (got, seen) = shoot(Fake { ext: Ext::Refuses, ..fake(vec![side.clone()]) }, false, WAIT);
        assert_eq!(ok(got).protocol, "wlr-screencopy");
        assert!(seen.contains(&"ext capture 0".to_string()) && seen.contains(&"wlr copy 0".to_string()), "{seen:?}");
        let (got, _) = shoot(Fake { ext: Ext::Refuses, wlr: 0, ..fake(vec![side]) }, false, WAIT);
        assert!(matches!(got, Err(Error::Failed(e)) if e == "ext-image-copy-capture: the compositor refused the copy"));
    }

    #[test]
    fn without_screen_copy_it_says_so_and_a_silent_compositor_runs_out_of_time() {
        let one = || vec![mon((64, 48), 1, (0, 0, 64, 48), BLUE)];
        assert!(offers(fake(one())));
        assert!(offers(Fake { wlr: 0, ext: Ext::Works, ..fake(one()) }));
        assert!(!offers(Fake { wlr: 0, ..fake(one()) }), "GNOME's and KDE's case: neither protocol");
        assert!(!offers(Fake { shm: false, ..fake(one()) }));

        let (got, _) = shoot(Fake { wlr: 0, ..fake(one()) }, false, WAIT);
        assert!(matches!(got, Err(Error::Missing(e)) if e == "the compositor offers apps no screen copy"));
        let (got, _) = shoot(Fake { shm: false, ..fake(one()) }, false, WAIT);
        assert!(matches!(got, Err(Error::Missing(e)) if e == "the compositor offers no shared memory"));
        let (got, _) = shoot(fake(vec![]), false, WAIT);
        assert!(matches!(got, Err(Error::Failed(e)) if e == "the compositor shows no monitors"));

        let t = Instant::now();
        let (got, seen) = shoot(Fake { answers: false, ..fake(one()) }, false, Duration::from_millis(400));
        assert!(matches!(got, Err(Error::Failed(e)) if e == "wlr-screencopy: the compositor didn't finish the copy in time"));
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        assert!(seen.contains(&"wlr copy 0".to_string()), "{seen:?}");
        let (got, _) = shoot(fake(one()), true, WAIT);
        assert!(matches!(got, Err(Error::Stopped)));
    }
}
