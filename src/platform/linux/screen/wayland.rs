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
    let Ok(conn) = Connection::connect_to_env() else { return false };
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let mut state = State::default();
    let _registry = conn.display().get_registry(&qh, ());
    let ok = sync(&conn, &mut queue, &mut state, Instant::now() + wait, &AtomicBool::new(false)).is_ok();
    ok && ((state.ext_sources.is_some() && state.ext_copy.is_some()) || state.wlr.is_some()) && state.shm.is_some()
}

/// Copies every monitor. `wait` bounds the whole exchange; `cancel` ends it early.
pub fn capture(cancel: &AtomicBool, wait: Duration) -> Result<Captured, Error> {
    let conn = Connection::connect_to_env().map_err(|e| Error::Missing(format!("no Wayland compositor to ask ({e})")))?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let mut state = State::default();
    let deadline = Instant::now() + wait;
    let _registry = conn.display().get_registry(&qh, ());
    // the globals (bound as they're announced), then the monitors' own details
    sync(&conn, &mut queue, &mut state, deadline, cancel)?;
    sync(&conn, &mut queue, &mut state, deadline, cancel)?;
    if let Some(xdg) = state.xdg.clone() {
        for (i, out) in state.outs.iter().enumerate() {
            xdg.get_xdg_output(&out.output, &qh, i);
        }
        sync(&conn, &mut queue, &mut state, deadline, cancel)?;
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
    match grab(&conn, &mut queue, &mut state, first, deadline, cancel) {
        // the newer protocol didn't work at all here: the older one may
        Err(Error::Failed(_)) if first == How::Ext && state.wlr.is_some() => grab(&conn, &mut queue, &mut state, How::Wlr, deadline, cancel),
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
