use crate::api::{self, Event, Sampling, Stream};
use crate::artifact::{self, Artifact, Kind};
use crate::artifact_ui::{self, CardAct};
use crate::code::{self, CodeScreen};
use crate::effort::{self, Effort};
use crate::md::Md;
use crate::platform::{self, Sig};
use crate::memory_ui::{self, MemoryDo, MemoryView, Remember, RememberDo};
use crate::{memory, search};
use crate::server::{self, CTX_CHOICES, Server, Status};
use crate::setup::{self, SetupWizard};
use crate::store::{self, Attachment, Chat, Compact, Message, ModelProfile, PromptPreset, Settings, fmt_k};
use crate::theme::{self, icon};
use crate::viewer::{self, Viewer};
use base64::Engine;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, KeyboardShortcut, Label, Layout, Margin, Modifiers,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, atomic::AtomicBool, atomic::Ordering};
use std::time::{Duration, Instant};

const COLUMN: f32 = 760.0;
const SIDE_W: f32 = 280.0;
const MAX_TEXTURES: usize = 64;

struct Live {
    chat_id: String,
    stream: Stream,
    thinking: bool,
    t0: Instant,
    t_answer: Option<Instant>,
    usage: Option<(u64, u64)>,
    speed: Option<f64>,
    streamed_chars: usize,
}

struct Compacting {
    chat_id: String,
    upto: usize,
    then_reply: bool,
    t0: Instant,
    rx: Receiver<Result<(String, u64), String>>,
    /// Setting this aborts the summary request (`api::compact` then returns `Err(api::CANCELLED)`).
    cancel: Arc<AtomicBool>,
}

struct CompareSide {
    profile_idx: usize,
    thinking: bool,
    temperature: f32,
    content: String,
    reasoning: String,
    error: Option<String>,
    tps: Option<f64>,
    elapsed: f64,
    t0: Option<Instant>,
    stream: Option<Stream>,
}

struct CompareState {
    prompt: String,
    last_prompt: String,
    sides: [CompareSide; 2],
    /// If both sides share the local single-slot server, queue side 1 to run right after side 0 finishes.
    queued_right: bool,
}

impl CompareState {
    fn new(active_profile: usize, num_profiles: usize, temp: f32) -> Self {
        let right_prof = if num_profiles > 1 { (active_profile + 1) % num_profiles } else { active_profile };
        let side = |profile_idx, thinking, temperature| CompareSide {
            profile_idx,
            thinking,
            temperature,
            content: String::new(),
            reasoning: String::new(),
            error: None,
            tps: None,
            elapsed: 0.0,
            t0: None,
            stream: None,
        };
        Self {
            prompt: String::new(),
            last_prompt: String::new(),
            sides: [
                side(active_profile, false, temp),
                side(right_prof, right_prof == active_profile, temp),
            ],
            queued_right: false,
        }
    }
    fn busy(&self) -> bool {
        self.sides.iter().any(|s| s.stream.is_some()) || self.queued_right
    }
    /// Stop both sides' generations (dropping a `Stream` alone doesn't stop its thread).
    fn cancel_all(&mut self) {
        self.queued_right = false;
        for s in &mut self.sides {
            if let Some(st) = s.stream.take() {
                st.cancel.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// Scan project folders for `@file` fuzzy picker (skips build/git dirs, caps at 600 files).
fn scan_project_files(roots: &[String]) -> Vec<(String, PathBuf)> {
    let mut dirs: Vec<PathBuf> = roots.iter().map(PathBuf::from).filter(|p| p.is_dir()).collect();
    if dirs.is_empty() {
        let fallback = store::root();
        if fallback.is_dir() {
            dirs.push(fallback);
        }
    }
    let skip = [".git", "target", "node_modules", "__pycache__", ".venv", "venv", "dist", "build", "models", "chats"];
    let mut out = Vec::new();
    for root in dirs {
        let root_name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if out.len() >= 600 || depth > 4 {
                break;
            }
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path();
                let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
                if name.starts_with('.') && name != ".env" {
                    continue;
                }
                if p.is_dir() {
                    if !skip.contains(&name.as_str()) {
                        stack.push((p, depth + 1));
                    }
                } else if p.is_file() {
                    let rel = p.strip_prefix(&root).unwrap_or(&p).to_string_lossy().into_owned();
                    let label = if root_name.is_empty() { rel } else { format!("{root_name}/{rel}") };
                    out.push((label, p));
                    if out.len() >= 600 {
                        break;
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Find trailing `@query` token at the end of composer input (returns `(byte_start, query)`).
fn at_query(input: &str) -> Option<(usize, &str)> {
    let bytes = input.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        let b = bytes[i - 1];
        if b.is_ascii_whitespace() {
            return None;
        }
        if b == b'@' {
            if i == 1 || bytes[i - 2].is_ascii_whitespace() {
                return Some((i - 1, &input[i..]));
            }
            return None;
        }
        i -= 1;
    }
    None
}

enum Dialog {
    None,
    Settings,
    Tools,
    Models {
        selected: usize,
    },
    Log,
    Rename(String, String),
    NewFolder {
        name: String,
        move_chat: Option<String>,
    },
    RenameFolder(String, String),
    Instructions(String, String),
    Delete(String),
    RemoveHermes,
    /// Asked on closing the window; holds the dialog that was open, restored on Cancel.
    Quit(Box<Dialog>),
    Image(u64, String),
    Attachment(String, String),
    Summary(String),
    Setup(Box<SetupWizard>),
    /// Startup notice that `panel-state.json` couldn't be read; `then_setup` opens the wizard after.
    LoadError { msg: String, then_setup: bool },
    /// "Remember this" on a message.
    Remember(Box<Remember>),
    /// The memory note: see, edit, turn on or off.
    Memory(Box<MemoryView>),
    /// The artifact viewer couldn't open: why, and what to do.
    Viewer(String),
}

/// Which screen the main area shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Chat,
    Code,
}

#[derive(Clone)]
enum Act {
    SetMode(Mode),
    NewChat,
    NewTempChat,
    PromoteTemp,
    OpenCompare,
    CloseCompare,
    Select(String),
    SelectAndJump(String, usize, String),
    Delete(String),
    Rename(String),
    NewFolder(Option<String>),
    RenameFolder(String),
    DeleteFolder(String),
    ToggleFolder(String),
    MoveToFolder(String, Option<String>),
    TogglePin(String),
    GenTitle(String),
    Instructions(String),
    ApplyPreset(String, String),
    Export(String),
    Retry(usize),
    /// Ask for a reply to the chat's last message, a user turn left unanswered (e.g. a stopped compaction).
    ReplyToLast,
    Edit(usize),
    SwitchBranch(usize, usize),
    Copy(String),
    Send,
    Stop,
    StartModel,
    StopModel,
    SelectProfile(usize),
    Compact,
    PickOpenCode,
    OpenCode(String),
    PickDsh,
    Dsh(String),
    PickAider,
    Aider(String),
    Attach,
    Unpend(usize),
    ToggleThought(usize),
    Prompt(String),
    OpenImage(u64, String),
    OpenAttachment(String, String),
    OpenSummary(String),
    /// "Remember this" on message `i` of the open chat.
    Remember(usize),
    /// Undo a remembered fact: out of memory and off message `i`.
    Forget(usize, String),
    OpenMemory,
    ToggleMemory,
    /// Open the artifact card at (message, segment) of the open chat in the viewer.
    OpenArtifact(usize, usize),
    /// Open a code block of an ordinary reply (HTML, SVG, Mermaid, JSX) in the viewer.
    OpenSnippet(Kind, String),
    ToggleArtifacts,
}

/// Where Send was pressed while the local model was starting. What the composer holds is sent once
/// the model is Ready, but only from there: another chat open by then (or another message being
/// edited) would get it.
#[derive(Debug)]
struct QueuedSend {
    chat: String,
    edit: Option<usize>,
}

impl QueuedSend {
    /// Why it can't be sent with chat `cur` open and message `edit` being edited, for a toast;
    /// `None` when it can.
    fn why_not_sent(&self, cur: &str, edit: Option<usize>) -> Option<&'static str> {
        if self.chat != cur {
            Some("The model is ready, but another chat is open now — your message wasn't sent (it's still in the box)")
        } else if self.edit != edit {
            Some("The model is ready, but you're not editing the same message any more — nothing was sent")
        } else {
            None
        }
    }
}

pub struct App {
    s: Settings,
    chats: Vec<Chat>,
    cur: String,
    server: Server,
    md: Md,
    input: String,
    pending: Vec<Attachment>,
    /// Ctrl+V into the composer: images and files
    paste: PasteIn,
    edit_index: Option<usize>,
    search: String,
    focus_search: bool,
    chat_search_open: bool,
    chat_search: String,
    chat_search_focus: bool,
    chat_search_hit: usize,
    scroll_to_msg: Option<usize>,
    not_at_bottom: bool,
    live: Option<Live>,
    compacting: Option<Compacting>,
    title_rx: Option<Receiver<(String, Result<String, String>)>>,
    export_rx: Option<Receiver<Result<String, String>>>,
    textures: TexCache,
    toasts: Vec<(String, Instant, bool)>,
    dialog: Dialog,
    ctx_sel: u64,
    open_thoughts: HashSet<(String, usize)>,
    files_rx: Option<Receiver<Vec<PathBuf>>>,
    atts_rx: Option<Receiver<Result<Attachment, String>>>,
    folder_rx: Option<Receiver<Option<PathBuf>>>,
    folder_target: u8, // 0 = Aider, 1 = Dsh, 2 = OpenCode
    acts: Vec<Act>,
    focus_input: bool,
    scroll_bottom: bool,
    applied_size: f32,
    raise: Arc<AtomicBool>,
    quitting: bool,
    log_cache: (String, f64),
    ctx: egui::Context,
    seed_buf: String,
    dragging_chat: Option<String>,
    last_activity: Instant,
    pending_send_after_start: Option<QueuedSend>,
    at_files: Vec<(String, PathBuf)>,
    at_files_scanned: Option<Instant>,
    at_files_rx: Option<Receiver<Vec<(String, PathBuf)>>>,
    at_dismissed_len: Option<usize>,
    compare: Option<CompareState>,
    last_win_size: Option<[f32; 2]>,
    win_size_dirty_at: Option<Instant>,
    spawned_tools: Vec<(String, std::process::Child)>,
    hermes_task: Option<(String, Receiver<Result<String, String>>)>,
    tailscale_ip: Option<String>,
    test: Option<TestHook>,
    /// Last save error shown, so a failing disk produces one toast rather than one per save.
    last_save_err: Option<String>,
    mode: Mode,
    /// The Code screen, made the first time it's opened.
    code: Option<Box<CodeScreen>>,
    /// Chat search: the index, made on the first search, and the last results with the query and
    /// the chats' fingerprint they're for.
    search_index: search::Index,
    search_hits: Option<(String, u64, Vec<search::Hit>)>,
    /// The artifact viewer window (started on the first Open).
    viewer: Viewer,
    /// An Open waiting (briefly) for the activation token that lets the viewer come to the front.
    viewer_wait: Option<ViewerWait>,
    /// Activation tokens tied to the click (Wayland); without it, winit's (eframe's) tokens.
    activator: Option<platform::desktop::Activator>,
}

struct ViewerWait {
    key: String,
    versions: Vec<Artifact>,
    index: usize,
    /// When the token was asked for, and whether `activator` was asked (or eframe).
    asked: Option<(Instant, bool)>,
    /// A version being written for it, to announce once it's open.
    writing: Option<usize>,
}

/// An activation-token maker for the window, where the windowing system has them (Wayland).
fn activator_for(cc: &eframe::CreationContext) -> Option<platform::desktop::Activator> {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    let display = match cc.display_handle().ok()?.as_raw() {
        RawDisplayHandle::Wayland(d) => d.display.as_ptr(),
        _ => return None,
    };
    let surface = match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Wayland(w) => w.surface.as_ptr(),
        _ => return None,
    };
    // SAFETY: the window's own display and surface, which live as long as the window (and the
    // app, which holds the activator, goes first)
    unsafe { platform::desktop::Activator::new(display, surface) }
}

struct TestHook {
    shot: String,
    prompts: Vec<String>,
    delay: f64,
    taken: bool,
    t_idle: Option<f64>,
    /// ART: steps: a screenshot asked for and not written yet, and the viewer's answer to one.
    art_shot: Option<Arc<AtomicBool>>,
    viewer_shot: Option<(String, bool)>,
    art_wait_until: Option<f64>,
    /// PASTE: steps: the last frame, and while an attachment was being made, the frames drawn and the longest gap
    paste_frame_at: Option<Instant>,
    paste_frames: (u32, Duration),
}

pub(crate) fn estimate_chat_tokens(s: &Settings, chat: &Chat) -> u64 {
    let mut chars: u64 = s.system.trim().len() as u64 + chat.system.trim().len() as u64;
    if s.artifacts {
        chars += api::ARTIFACTS_PROMPT.len() as u64;
    }
    if let Some(c) = &chat.compact {
        chars += c.summary.len() as u64;
    }
    let start = chat.compact.as_ref().map(|c| c.upto).unwrap_or(0).min(chat.messages.len());
    let mut toks: u64 = chars / 3 + memory::prompt_tokens(s);
    for m in &chat.messages[start..] {
        // mirrors `api::api_messages`: reasoning is never sent, and empty assistant turns are skipped
        if m.role == "assistant" && m.content.is_empty() {
            continue;
        }
        toks += 4 + m.content.len() as u64 / 3;
        for a in &m.attachments {
            toks += a.approx_tokens();
        }
    }
    toks
}

/// A chat's date in search results: the time today, else the day (with the year when it isn't this one).
fn short_date(today: chrono::NaiveDate, ts: f64) -> String {
    let Some(then) = chrono::DateTime::from_timestamp(ts as i64, 0).map(|d| d.with_timezone(&chrono::Local)) else { return String::new() };
    let day = then.date_naive();
    if day == today {
        then.format("%H:%M").to_string()
    } else if day.format("%Y").to_string() == today.format("%Y").to_string() {
        then.format("%b %-d").to_string()
    } else {
        then.format("%b %Y").to_string()
    }
}

/// A search snippet on at most two lines, the matched words marked as the in-chat finder marks them.
fn snippet_job(s: &search::Snippet, size: f32, width: f32) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let plain = TextFormat { font_id: FontId::proportional(size), color: theme::MUTED, ..Default::default() };
    let mark = TextFormat { color: theme::STRONG, background: theme::mix(theme::SURFACE, theme::WARN, 0.42), ..plain.clone() };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for &(a, b) in &s.marks {
        if a < at || b > s.text.len() || !s.text.is_char_boundary(a) || !s.text.is_char_boundary(b) {
            continue;
        }
        job.append(&s.text[at..a], 0.0, plain.clone());
        job.append(&s.text[a..b], 0.0, mark.clone());
        at = b;
    }
    job.append(&s.text[at..], 0.0, plain);
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
    job
}

fn day_group(today: chrono::NaiveDate, ts: f64) -> &'static str {
    let then = chrono::DateTime::from_timestamp(ts as i64, 0).map(|d| d.with_timezone(&chrono::Local));
    let Some(then) = then else { return "Older" };
    let days = (today - then.date_naive()).num_days();
    match days {
        ..=0 => "Today",
        1 => "Yesterday",
        2..=7 => "Previous 7 days",
        8..=30 => "Previous 30 days",
        _ => "Older",
    }
}

/// Small least-recently-used cache keyed by `u64`. Entries used in the current frame are never
/// evicted (the cache grows past `MAX_TEXTURES` instead of thrashing when more images are visible
/// at once) and the excess is trimmed once they scroll out of view.
struct Lru<T> {
    map: HashMap<u64, (T, u64)>,
    frame: u64,
    cap: usize,
}

impl<T> Default for Lru<T> {
    fn default() -> Self {
        Self { map: HashMap::new(), frame: 0, cap: MAX_TEXTURES }
    }
}

impl<T> Lru<T> {
    /// Call once per frame; trims entries over capacity that weren't used in the previous frame.
    fn begin_frame(&mut self) {
        self.frame += 1;
        if self.map.len() > self.cap {
            let frame = self.frame;
            let mut old: Vec<(u64, u64)> = self.map.iter().filter(|(_, v)| v.1 + 1 < frame).map(|(k, v)| (*k, v.1)).collect();
            old.sort_by_key(|x| x.1);
            let excess = self.map.len() - self.cap;
            for (k, _) in old.into_iter().take(excess) {
                self.map.remove(&k);
            }
        }
    }
    fn get(&mut self, key: u64) -> Option<&T> {
        let frame = self.frame;
        self.map.get_mut(&key).map(|v| {
            v.1 = frame;
            &v.0
        })
    }
    fn insert(&mut self, key: u64, val: T) {
        while self.map.len() >= self.cap {
            let Some((&k, &(_, used))) = self.map.iter().min_by_key(|(_, v)| v.1) else { break };
            if used >= self.frame {
                break; // everything is on screen right now: grow rather than thrash
            }
            self.map.remove(&k);
        }
        self.map.insert(key, (val, self.frame));
    }
}

type TexCache = Lru<TextureHandle>;

fn load_texture(textures: &mut TexCache, ctx: &egui::Context, key: u64, data: &str) -> Option<TextureHandle> {
    if let Some(t) = textures.get(key) {
        return Some(t.clone());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
    let t = ctx.load_texture(format!("img{key}"), ci, egui::TextureOptions::LINEAR);
    textures.insert(key, t.clone());
    Some(t)
}

fn detect_tailscale_ip() -> Option<String> {
    let out = platform::command("tailscale").args(["ip", "-4"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let ip = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_string();
    if ip.is_empty() { None } else { Some(ip) }
}

fn hermes_bin() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/bin/hermes")
}

fn hermes_installed() -> bool {
    hermes_bin().is_file()
}

/// The Hermes dashboard is running (what the panel starts and stops on :9119).
pub(crate) fn hermes_running() -> bool {
    !hermes_dashboard_pids().is_empty()
}

/// Hermes is using the model: the dashboard, or a `hermes gateway` (started elsewhere, e.g. by
/// systemd). Only for the idle-unload exemption — never used to decide what to stop.
pub(crate) fn hermes_in_use() -> bool {
    !find_user_procs(|comm, argv| is_hermes_dashboard(comm, argv) || is_hermes_gateway(comm, argv)).is_empty()
}

/// A Hermes process. The installed launcher runs `python3 -I -c '<script>' <args>` and Hermes names
/// its process `hermes` (so `comm` is `hermes`); other layouts run `hermes …` or `python …/hermes …`.
fn is_hermes_proc(comm: &[u8], argv: &[&[u8]]) -> bool {
    comm == b"hermes" || argv.iter().take(2).any(|a| arg_basename(a) == b"hermes")
}

/// The Hermes dashboard server (`hermes dashboard …`), not the short-lived `hermes dashboard --stop`.
fn is_hermes_dashboard(comm: &[u8], argv: &[&[u8]]) -> bool {
    is_hermes_proc(comm, argv) && argv.iter().any(|a| *a == b"dashboard") && !argv.iter().any(|a| *a == b"--stop")
}

/// The Hermes messaging gateway (`hermes gateway …`).
fn is_hermes_gateway(comm: &[u8], argv: &[&[u8]]) -> bool {
    is_hermes_proc(comm, argv) && argv.iter().any(|a| *a == b"gateway")
}

fn hermes_dashboard_pids() -> Vec<i32> {
    find_user_procs(is_hermes_dashboard)
}

/// File-name part of an argv entry (`/usr/bin/foo` → `foo`).
fn arg_basename(a: &[u8]) -> &[u8] {
    a.rsplit(|&b| b == b'/').next().unwrap_or(a)
}

/// Whether `argv` has `flag` immediately followed by exactly `value`.
fn has_flag_value(argv: &[&[u8]], flag: &str, value: &str) -> bool {
    argv.windows(2).any(|w| w[0] == flag.as_bytes() && w[1] == value.as_bytes())
}

/// The process is the tool `name` itself: run directly (`name …`) or as a script by an interpreter
/// (`python …/name …`, `node …/name …`) — not a terminal emulator whose argv merely contains it
/// (`konsole … -e …/name …`).
fn runs_tool(argv: &[&[u8]], name: &str) -> bool {
    argv.iter().take(2).any(|a| arg_basename(a) == name.as_bytes())
}

/// `argv` is a DeepSeek Harness launched by the panel (`node …/dsh … --patch <patch>`).
fn is_panel_dsh(argv: &[&[u8]], patch: &str) -> bool {
    runs_tool(argv, "dsh") && has_flag_value(argv, "--patch", patch)
}

/// `argv` is an Aider launched by the panel (`python …/aider … --model-metadata-file <meta>`).
fn is_panel_aider(argv: &[&[u8]], meta: &str) -> bool {
    runs_tool(argv, "aider") && has_flag_value(argv, "--model-metadata-file", meta)
}

/// `argv` is OpenCode's background service (`opencode serve --service`), which stays up without
/// anyone using the model.
fn is_opencode_service(argv: &[&[u8]]) -> bool {
    argv.iter().any(|a| *a == b"serve") && argv.iter().any(|a| *a == b"--service")
}

/// DeepSeek Harness instances launched by the panel (`dsh … --patch <root>/dsh-patch.yml`).
pub(crate) fn dsh_pids() -> Vec<i32> {
    let patch = store::root().join("dsh-patch.yml").to_string_lossy().into_owned();
    find_user_pids(|argv| is_panel_dsh(argv, &patch))
}

/// Aider instances launched by the panel (`aider … --model-metadata-file <root>/aider-model.json`).
pub(crate) fn aider_pids() -> Vec<i32> {
    let meta = store::root().join("aider-model.json").to_string_lossy().into_owned();
    find_user_pids(|argv| is_panel_aider(argv, &meta))
}

/// Interactive OpenCode sessions: the executable (or the script run by an interpreter) is named
/// `opencode`, excluding its background service (`opencode serve --service`), which runs without a
/// user and isn't something the panel started.
pub(crate) fn opencode_pids() -> Vec<i32> {
    find_user_pids(|argv| runs_tool(argv, "opencode") && !is_opencode_service(argv))
}

/// PIDs of the current user's processes (other than this one) whose argv satisfies `pred`.
pub(crate) fn find_user_pids(pred: impl Fn(&[&[u8]]) -> bool) -> Vec<i32> {
    find_user_procs(|_, argv| pred(argv))
}

use platform::proc::find_user_procs;

/// Wait for a spawned child on a short-lived thread so it doesn't linger as a zombie.
fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

/// Quote `s` as a YAML double-quoted scalar.
fn yaml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' || c == '\u{85}' || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

use platform::desktop::launch_in_terminal;

pub(crate) fn notify_desktop(title: &str, body: &str) {
    platform::desktop::notify(title, body);
}

impl App {
    pub fn new(cc: &eframe::CreationContext, raise: Arc<AtomicBool>) -> Self {
        let s = Settings::load();
        theme::install(&cc.egui_ctx, s.text_size);
        let mut chats = Chat::load_all();
        let fresh = Chat::default();
        let cur = fresh.id.clone();
        chats.insert(0, fresh);
        let ctx_sel = if CTX_CHOICES.iter().any(|c| c.0 == s.ctx) { s.ctx } else { 131072 };
        let profile = s.profile().clone();
        let seed_buf = s.seed.map(|v| v.to_string()).unwrap_or_default();
        let wants_setup = setup::needs_setup() && std::env::var("LLM_PANEL_SHOT").is_err();
        let dialog = if let Some(msg) = s.load_error.clone() {
            // shown first; the wizard (if needed) opens once it's acknowledged
            Dialog::LoadError { msg, then_setup: wants_setup }
        } else if wants_setup {
            Dialog::Setup(Box::new(SetupWizard::new()))
        } else {
            Dialog::None
        };
        App {
            server: Server::new(cc.egui_ctx.clone(), profile, ctx_sel),
            md: Md::new(s.text_size),
            applied_size: s.text_size,
            last_win_size: s.win_size,
            s,
            chats,
            cur,
            input: String::new(),
            pending: vec![],
            paste: PasteIn::default(),
            edit_index: None,
            search: String::new(),
            focus_search: false,
            chat_search_open: false,
            chat_search: String::new(),
            chat_search_focus: false,
            chat_search_hit: 0,
            scroll_to_msg: None,
            not_at_bottom: false,
            live: None,
            compacting: None,
            title_rx: None,
            export_rx: None,
            textures: TexCache::default(),
            toasts: vec![],
            dialog,
            ctx_sel,
            open_thoughts: HashSet::new(),
            files_rx: None,
            atts_rx: None,
            folder_rx: None,
            folder_target: 2,
            acts: vec![],
            focus_input: true,
            scroll_bottom: true,
            raise,
            quitting: false,
            log_cache: (String::new(), -10.0),
            ctx: cc.egui_ctx.clone(),
            seed_buf,
            dragging_chat: None,
            last_activity: Instant::now(),
            pending_send_after_start: None,
            at_files: vec![],
            at_files_scanned: None,
            at_files_rx: None,
            at_dismissed_len: None,
            compare: None,
            win_size_dirty_at: None,
            spawned_tools: vec![],
            hermes_task: None,
            tailscale_ip: detect_tailscale_ip(),
            last_save_err: None,
            mode: Mode::Chat,
            code: None,
            search_index: search::Index::default(),
            search_hits: None,
            viewer: Viewer::new(cc.egui_ctx.clone()),
            viewer_wait: None,
            activator: activator_for(cc),
            test: std::env::var("LLM_PANEL_SHOT").ok().map(|shot| TestHook {
                shot,
                prompts: std::env::var("LLM_PANEL_PROMPTS")
                    .map(|p| p.split("|||").filter(|x| !x.is_empty()).map(String::from).collect())
                    .unwrap_or_default(),
                delay: std::env::var("LLM_PANEL_DELAY").ok().and_then(|d| d.parse().ok()).unwrap_or(1.5),
                taken: false,
                t_idle: None,
                art_shot: None,
                viewer_shot: None,
                art_wait_until: None,
                paste_frame_at: None,
                paste_frames: (0, Duration::ZERO),
            }),
        }
    }

    // ------------------------------------------------------------ chat helpers
    fn idx(&self, id: &str) -> Option<usize> {
        self.chats.iter().position(|c| c.id == id)
    }
    fn chat(&self) -> &Chat {
        &self.chats[self.idx(&self.cur).unwrap_or(0)]
    }
    fn chat_mut(&mut self) -> &mut Chat {
        let i = self.idx(&self.cur).unwrap_or(0);
        &mut self.chats[i]
    }
    fn busy(&self) -> bool {
        self.live.is_some() || self.compacting.is_some()
    }
    fn toast(&mut self, t: impl Into<String>) {
        self.toasts.push((t.into(), Instant::now(), false));
    }
    fn toast_err(&mut self, t: impl Into<String>) {
        self.toasts.push((t.into(), Instant::now(), true));
    }
    /// Surface a save result: an error toast the first time a given failure happens (not on every
    /// retry of the same failing save). Returns whether the save succeeded.
    fn note_save(&mut self, r: Result<(), String>) -> bool {
        match r {
            Ok(()) => {
                self.last_save_err = None;
                true
            }
            Err(e) => {
                if self.last_save_err.as_deref() != Some(e.as_str()) {
                    self.toast_err(e.clone());
                    self.last_save_err = Some(e);
                }
                false
            }
        }
    }
    /// Like `note_save`, for a save the user explicitly asked for: a failure is always reported, even
    /// if the same error was shown before.
    fn note_save_explicit(&mut self, r: Result<(), String>) -> bool {
        if r.is_err() {
            self.last_save_err = None;
        }
        self.note_save(r)
    }
    fn save_settings(&mut self) -> bool {
        let r = self.s.save();
        self.note_save(r)
    }
    /// `save_settings` for an explicit Save / Done: always reports a failure.
    fn save_settings_explicit(&mut self) -> bool {
        let r = self.s.save();
        self.note_save_explicit(r)
    }
    /// Save chat `i` without bumping its `updated` time (metadata-only changes).
    fn save_chat_keep_time(&mut self, i: usize) -> bool {
        let r = self.chats[i].save_keep_time();
        self.note_save(r)
    }
    /// "Remember this": the fact goes into the memory note, and onto the message so it shows there
    /// with Undo. Nothing is saved without the user asking.
    fn remember(&mut self, chat_id: &str, idx: usize, fact: &str) -> Result<(), String> {
        match memory::add(fact)? {
            memory::Added::New(f) => {
                if let Some(ci) = self.idx(chat_id) {
                    if let Some(m) = self.chats[ci].messages.get_mut(idx) {
                        m.remembered.push(f);
                        self.save_chat_keep_time(ci);
                    }
                }
                self.toast(if self.s.memory { "Remembered" } else { "Remembered. Memory is off, so chats won't see it until you turn it on" });
            }
            memory::Added::Already => self.toast("That's already in memory"),
        }
        Ok(())
    }
    /// Undo of "Remember this" on message `idx` of the open chat.
    fn forget(&mut self, idx: usize, fact: &str) {
        match memory::remove(fact) {
            Ok(found) => {
                let ci = self.idx(&self.cur).unwrap_or(0);
                if let Some(m) = self.chats[ci].messages.get_mut(idx) {
                    m.remembered.retain(|f| f != fact);
                    self.save_chat_keep_time(ci);
                }
                self.toast(if found { "Removed from memory" } else { "That fact had already been changed or removed in memory" });
            }
            Err(e) => self.toast_err(e),
        }
    }
    /// Changes when a chat is added, removed, renamed, switched to another branch or gets a new
    /// message: search results are worked out again then, not every frame.
    fn chats_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in &self.chats {
            let branches: usize = c.messages.iter().map(|m| m.sibling_idx).sum();
            (&c.id, &c.title, c.updated.to_bits(), c.messages.len(), c.temporary, branches).hash(&mut h);
        }
        h.finish()
    }
    /// The model as "Make it one line" sees it: it serves one request at a time.
    fn model_for_memory(&self) -> memory_ui::Model {
        if self.busy() {
            memory_ui::Model::Busy
        } else if self.server.info().status == Status::Ready {
            memory_ui::Model::Ready
        } else {
            memory_ui::Model::Off
        }
    }
    /// Leave compare view, stopping its generations.
    fn close_compare(&mut self) {
        if let Some(mut cmp) = self.compare.take() {
            cmp.cancel_all();
        }
    }
    /// A local model server is loading / running / stopping for the active profile.
    fn local_running(&self) -> bool {
        !self.s.profile().is_remote && self.server.info().status.running()
    }
    /// Stop the in-flight reply (if any) right away, keeping what arrived as a stopped message, and
    /// save the chat. Used when the window is closing.
    fn stop_and_save_live(&mut self) {
        self.pump();
        let Some(live) = self.live.take() else { return };
        live.stream.cancel.store(true, Ordering::Relaxed);
        let Some(ci) = self.idx(&live.chat_id) else { return };
        let s = self.s.clone();
        let chat = &mut self.chats[ci];
        if let Some(m) = chat.messages.last_mut().filter(|m| m.role == "assistant") {
            m.stopped = true;
            m.tps = live.speed;
            if !m.reasoning.is_empty() {
                let end = live.t_answer.unwrap_or_else(Instant::now);
                m.think_secs = Some((end - live.t0).as_secs_f64());
            }
        }
        chat.ctx_tokens = estimate_chat_tokens(&s, chat);
        let r = chat.save();
        self.note_save(r);
    }
    /// Everything that must happen before the window closes: stop and save a live reply, cancel a
    /// compaction / compare / setup run, and save settings.
    fn prepare_exit(&mut self) {
        self.stop_and_save_live();
        if let Some(c) = self.code.as_mut() {
            c.shutdown();
        }
        if let Some(c) = self.compacting.take() {
            c.cancel.store(true, Ordering::Relaxed);
        }
        self.close_compare();
        let dialog = match &self.dialog {
            Dialog::Quit(prev) => prev.as_ref(),
            d => d,
        };
        if let Dialog::Setup(wiz) = dialog {
            wiz.cancel();
        }
        // while the "settings couldn't be loaded" notice is unacknowledged, saving would overwrite
        // the unreadable file (which may not have been backed up)
        if self.s.load_error.is_none() {
            self.save_settings();
        }
    }
    fn select(&mut self, id: String) {
        if self.cur != id {
            if let Some(i) = self.idx(&self.cur) {
                if (self.chats[i].messages.is_empty() || self.chats[i].temporary) && self.chats.len() > 1 {
                    self.chats.remove(i);
                }
            }
        }
        self.cur = id;
        self.edit_index = None;
        self.scroll_bottom = true;
        self.not_at_bottom = false;
        self.focus_input = true;
        self.chat_search_hit = 0;
        self.close_compare();
    }
    fn new_chat(&mut self) {
        self.close_compare();
        if let Some(c) = self.chats.iter().find(|c| c.messages.is_empty() && !c.temporary) {
            let id = c.id.clone();
            self.select(id);
            return;
        }
        let c = Chat::default();
        let id = c.id.clone();
        self.chats.insert(0, c);
        self.select(id);
    }
    fn new_temp_chat(&mut self) {
        self.close_compare();
        let mut c = Chat::default();
        c.title = "Temporary chat".into();
        c.temporary = true;
        let id = c.id.clone();
        self.chats.insert(0, c);
        self.select(id);
    }
    fn resort(&mut self) {
        // Order: empty draft first, then pinned chats, then by updated descending
        self.chats.sort_by(|a, b| {
            b.messages
                .is_empty()
                .cmp(&a.messages.is_empty())
                .then_with(|| b.pinned.cmp(&a.pinned))
                .then_with(|| b.updated.total_cmp(&a.updated))
        });
    }
    fn n_ctx(&self) -> u64 {
        self.server.info().n_ctx.max(1)
    }
    fn draft_tokens(&self) -> u64 {
        let t = self.input.trim().len() as u64 / 3;
        let a: u64 = self.pending.iter().map(|x| x.approx_tokens()).sum();
        t + a
    }

    // ------------------------------------------------------------ sending
    fn send(&mut self) {
        if self.busy() {
            return;
        }
        let text = self.input.trim().to_string();
        if text.is_empty() && self.pending.is_empty() {
            return;
        }
        let st = self.server.info().status;
        if st != Status::Ready {
            if !self.s.profile().is_remote && self.s.auto_start && matches!(st, Status::Stopped | Status::Crashed) {
                self.s.ctx = self.ctx_sel;
                self.save_settings();
                match self.server.start(self.ctx_sel) {
                    Ok(()) => {
                        self.last_activity = Instant::now();
                        self.pending_send_after_start = Some(QueuedSend { chat: self.cur.clone(), edit: self.edit_index });
                        self.toast("Starting model — will send when ready…");
                    }
                    // a server is already up or launching but the status hasn't caught up yet
                    Err(e) if e.contains("already") => self.toast("The model is already starting — send again once it shows Ready"),
                    Err(e) => self.toast_err(e),
                }
            } else if st == Status::Loading && self.s.auto_start {
                self.pending_send_after_start = Some(QueuedSend { chat: self.cur.clone(), edit: self.edit_index });
                self.toast("Model is loading — will send when ready…");
            } else {
                self.toast_err("Start the model first");
            }
            return;
        }
        self.last_activity = Instant::now();
        let atts = std::mem::take(&mut self.pending);
        let est_add: u64 = text.len() as u64 / 3 + atts.iter().map(|a| a.approx_tokens()).sum::<u64>();
        let edit_i = self.edit_index.take();
        {
            let c = self.chat_mut();
            if let Some(ei) = edit_i {
                c.branch_at(ei, Message::user(text, atts));
            } else {
                if c.messages.is_empty() {
                    let first = if text.is_empty() { atts[0].name.clone() } else { text.clone() };
                    let first = first.lines().next().unwrap_or("").to_string();
                    c.title = if first.chars().count() > 48 {
                        format!("{}…", first.chars().take(48).collect::<String>().trim_end())
                    } else {
                        first
                    };
                }
                c.messages.push(Message::user(text, atts));
            }
            c.updated = store::now();
            // on disk right away, so the prompt survives a crash or close mid-reply
            let r = c.save();
            self.note_save(r);
        }
        self.input.clear();
        self.scroll_bottom = true;
        let est = self.chat().ctx_tokens + est_add;
        let limit = self.n_ctx() * self.s.compact_at as u64 / 100;
        let chat_id = self.cur.clone();
        if self.s.auto_compact && est > limit && self.chat().messages.len() > 2 {
            self.start_compact(true);
        } else {
            self.request_reply_for(chat_id, None);
        }
    }

    /// Start streaming an assistant reply for `chat_id`.
    /// If `branch_at_idx` is `Some(i)`, non-destructively branches at message `i` instead of appending.
    fn request_reply_for(&mut self, chat_id: String, branch_at_idx: Option<usize>) {
        let Some(ci) = self.idx(&chat_id) else { return };
        let thinking = self.s.thinking;
        let sampling = Sampling::from_settings(&self.s);
        let profile = self.s.profile().clone();
        let blank = Message { role: "assistant".into(), ..Default::default() };
        if let Some(i) = branch_at_idx {
            self.chats[ci].branch_at(i, blank);
        } else {
            self.chats[ci].messages.push(blank);
        }
        let msg_count = self.chats[ci].messages.len();
        let start = self.chats[ci].compact.as_ref().map(|c| c.upto).unwrap_or(0).min(msg_count - 1);
        let memory = memory::for_prompt(&self.s);
        let msgs = api::api_messages(&self.s, &self.chats[ci], &self.chats[ci].messages[start..msg_count - 1], memory.as_deref(), self.s.artifacts);
        let stream = api::stream_reply(profile, msgs, sampling, self.ctx.clone());
        if thinking && self.s.show_thinking {
            self.open_thoughts.insert((chat_id.clone(), msg_count - 1));
        }
        self.live = Some(Live {
            chat_id,
            stream,
            thinking,
            t0: Instant::now(),
            t_answer: None,
            usage: None,
            speed: None,
            streamed_chars: 0,
        });
        self.scroll_bottom = true;
    }

    fn pump(&mut self) {
        let Some(live) = self.live.as_mut() else { return };
        let mut done: Option<Result<(), String>> = None;
        let mut reasoning = String::new();
        let mut content = String::new();
        while let Ok(ev) = live.stream.rx.try_recv() {
            match ev {
                Event::Reasoning(r) => {
                    live.streamed_chars += r.len();
                    reasoning.push_str(&r);
                }
                Event::Content(c) => {
                    if live.t_answer.is_none() {
                        live.t_answer = Some(Instant::now());
                    }
                    live.streamed_chars += c.len();
                    content.push_str(&c);
                }
                Event::Usage { prompt, completion } => live.usage = Some((prompt, completion)),
                Event::Speed(s) => live.speed = Some(s),
                Event::Done(r) => done = Some(r),
            }
        }
        let id = live.chat_id.clone();
        let Some(ci) = self.idx(&id) else {
            // the chat is gone (e.g. a temporary chat was left mid-reply): stop the generation too
            if let Some(l) = self.live.take() {
                l.stream.cancel.store(true, Ordering::Relaxed);
            }
            return;
        };
        if let Some(m) = self.chats[ci].messages.last_mut().filter(|m| m.role == "assistant") {
            m.reasoning.push_str(&reasoning);
            m.content.push_str(&content);
        }
        if self.viewer.is_open() && (!content.is_empty() || done.is_some()) {
            self.follow_in_viewer(ci, done.is_none());
        }
        if let Some(r) = done {
            self.last_activity = Instant::now();
            let live = self.live.take().unwrap();
            let cancelled = live.stream.cancel.load(Ordering::Relaxed);
            let mut auto_title_pair = None;
            let mut notify_info = None;
            let save_r = {
                let chat = &mut self.chats[ci];
                if let Some(m) = chat.messages.last_mut() {
                    if cancelled {
                        m.stopped = true;
                    }
                    if let Err(e) = &r {
                        m.error = Some(e.clone());
                    }
                    if !m.reasoning.is_empty() {
                        let end = live.t_answer.unwrap_or_else(Instant::now);
                        m.think_secs = Some((end - live.t0).as_secs_f64());
                    }
                    m.tps = live.speed;
                    if !cancelled && r.is_ok() && !m.content.is_empty() {
                        notify_info = Some((chat.title.clone(), m.content.clone()));
                    }
                }
                if let Some((p, c)) = live.usage {
                    chat.ctx_tokens = p + c;
                } else {
                    chat.ctx_tokens = estimate_chat_tokens(&self.s, chat);
                }
                if self.s.auto_title && !cancelled && r.is_ok() && chat.messages.len() == 2 {
                    let u = chat.messages[0].content.clone();
                    let a = chat.messages[1].content.clone();
                    if !a.is_empty() {
                        auto_title_pair = Some((chat.id.clone(), u, a));
                    }
                }
                chat.save()
            };
            self.note_save(save_r);
            self.resort();
            if let Some((cid, u, a)) = auto_title_pair {
                self.title_rx = Some(api::generate_title(self.s.profile().clone(), cid, u, a, self.ctx.clone()));
            }
            if self.s.notify_done {
                let focused = self.ctx.input(|i| i.viewport().focused.unwrap_or(true));
                if !focused {
                    if let Some((title, reply)) = notify_info {
                        notify_desktop(&format!("Reply ready — {title}"), &reply);
                        self.ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                            egui::UserAttentionType::Informational,
                        ));
                    }
                }
            }
        }
    }

    fn start_compact(&mut self, then_reply: bool) {
        if self.busy() || self.chat().messages.len() < 2 {
            return;
        }
        let chat = self.chat().clone();
        let upto = chat.messages.len() - if then_reply { 1 } else { 0 };
        let start = chat.compact.as_ref().map(|c| c.upto).unwrap_or(0).min(upto);
        // (the summary is of the conversation: the memory note stays out of it)
        let msgs = api::api_messages(&self.s, &chat, &chat.messages[start..upto], None, false);
        let cancel = Arc::new(AtomicBool::new(false));
        let rx = api::compact(self.s.profile().clone(), msgs, cancel.clone(), self.ctx.clone());
        self.compacting = Some(Compacting { chat_id: chat.id, upto, then_reply, t0: Instant::now(), rx, cancel });
    }

    fn pump_compact(&mut self) {
        let Some(c) = &self.compacting else { return };
        if self.idx(&c.chat_id).is_none() {
            // the chat is gone (e.g. a temporary chat was left mid-compaction): stop the request too
            if let Some(c) = self.compacting.take() {
                c.cancel.store(true, Ordering::Relaxed);
            }
            return;
        }
        let r = match c.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the summary request ended unexpectedly".into()),
        };
        let c = self.compacting.take().unwrap();
        match r {
            Ok((summary, toks)) => {
                if let Some(i) = self.idx(&c.chat_id) {
                    let chat = &mut self.chats[i];
                    chat.compact = Some(Compact { upto: c.upto, summary });
                    chat.ctx_tokens = toks + 500;
                    let r = chat.save();
                    self.note_save(r);
                }
                self.toast("Conversation compacted");
                if c.then_reply {
                    self.request_reply_for(c.chat_id, None);
                }
            }
            // stopped by the user: nothing to report, and no reply (the prompt stays saved in the chat)
            Err(_) if c.cancel.load(Ordering::Relaxed) => {}
            Err(e) if e == api::CANCELLED => {}
            Err(e) => {
                if c.then_reply {
                    // don't strand the user's message: answer it uncompacted
                    self.toast_err(format!("Compact failed: {e} — replying without compacting"));
                    self.request_reply_for(c.chat_id, None);
                } else {
                    self.toast_err(format!("Compact failed: {e}"));
                }
            }
        }
    }

    fn trigger_gen_title(&mut self, id: String) {
        if self.server.info().status != Status::Ready {
            self.toast_err("Start the model first");
            return;
        }
        let Some(ci) = self.idx(&id) else { return };
        let c = &self.chats[ci];
        let u = c.messages.iter().find(|m| m.role == "user").map(|m| m.content.clone()).unwrap_or_default();
        let a = c.messages.iter().find(|m| m.role == "assistant").map(|m| m.content.clone()).unwrap_or_default();
        if u.is_empty() && a.is_empty() {
            return;
        }
        self.toast("Generating title…");
        self.title_rx = Some(api::generate_title(self.s.profile().clone(), id, u, a, self.ctx.clone()));
    }

    // ------------------------------------------------------------ files
    fn pick_files(&mut self) {
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new().set_title("Attach files").pick_files().unwrap_or_default();
            let _ = tx.send(files);
            ctx.request_repaint();
        });
        self.files_rx = Some(rx);
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let tx = self.attachment_tx();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            for p in paths {
                let _ = tx.send(store::attachment_from_path(&p));
                ctx.request_repaint();
            }
        });
    }

    /// A sender whose attachments join `pending` (an error shows as a toast), beside any still on their way.
    fn attachment_tx(&mut self) -> Sender<Result<Attachment, String>> {
        let (tx, rx) = match self.atts_rx.take() {
            Some(rx) => {
                let (tx, nrx) = channel();
                let tx2 = tx.clone();
                std::thread::spawn(move || {
                    while let Ok(r) = rx.recv() {
                        let _ = tx2.send(r);
                    }
                });
                (tx, nrx)
            }
            None => channel(),
        };
        self.atts_rx = Some(rx);
        tx
    }

    /// Turns a paste into attachments on a worker thread: scaling and encoding a 4K screenshot takes a while.
    fn attach_pasted(&mut self, grab: Grab) {
        let tx = self.attachment_tx();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            paste_attachments(grab, read_clipboard, &|r| {
                let _ = tx.send(r);
                ctx.request_repaint();
            })
        });
    }

    // ------------------------------------------------------------ opencode, deepseek harness, aider & export
    fn pick_project(&mut self, target: u8) {
        self.folder_target = target;
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let start = self.s.recent.first().cloned().unwrap_or_else(|| std::env::var("HOME").unwrap_or_default());
        let title = match target {
            2 => "Choose project folder for OpenCode",
            1 => "Choose project folder for DeepSeek Harness",
            _ => "Choose project folder for Aider",
        };
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new().set_title(title).set_directory(start).pick_folder();
            let _ = tx.send(d);
            ctx.request_repaint();
        });
        self.folder_rx = Some(rx);
    }

    fn running_processes(&mut self) -> Vec<String> {
        self.spawned_tools.retain_mut(|(_, c)| matches!(c.try_wait(), Ok(None)));
        let mut items = Vec::new();
        if !self.s.profile().is_remote && self.server.info().status.running() {
            items.push(format!("Local model ({})", self.s.profile().name));
        }
        let dsh_pids = dsh_pids();
        if !dsh_pids.is_empty() {
            items.push(format!("DeepSeek Harness ({} running)", dsh_pids.len()));
        }
        if hermes_running() {
            items.push("Hermes Agent (:9119)".into());
        }
        if self.code.as_ref().is_some_and(|c| c.busy()) {
            items.push("Coding agent (its task stops when LLM Panel quits)".into());
        }
        let aider_pids = aider_pids();
        if !aider_pids.is_empty() {
            items.push(format!("Aider ({} running)", aider_pids.len()));
        }
        for (label, _) in &self.spawned_tools {
            if !label.starts_with("DeepSeek Harness") && !label.starts_with("Aider") {
                items.push(label.clone());
            }
        }
        items
    }

    fn shutdown_all_processes(&mut self) -> Vec<String> {
        let stopped = self.running_processes();
        if let Some(l) = &self.live {
            l.stream.cancel.store(true, Ordering::Relaxed);
        }
        if !self.s.profile().is_remote && self.server.info().status.running() {
            self.server.stop();
        }
        // Gracefully signal all DeepSeek Harness, Hermes & Aider processes
        for pid in dsh_pids() {
            platform::proc::signal(pid, Sig::Term);
        }
        if hermes_running() {
            self.stop_hermes();
        }
        for pid in aider_pids() {
            platform::proc::signal(pid, Sig::Int);
        }
        // Gracefully signal any spawned terminal process groups still alive
        for (_, child) in self.spawned_tools.drain(..) {
            let pid = child.id() as i32;
            platform::proc::signal_group(pid, Sig::Term);
        }
        stopped
    }

    // ------------------------------------------------------------ hermes agent
    fn start_hermes(&mut self) {
        if !hermes_installed() {
            self.toast_err("Hermes Agent is not installed");
            return;
        }
        if hermes_running() {
            return;
        }
        let log_path = store::root().join("hermes.log");
        let Ok(log) = std::fs::File::create(&log_path) else {
            self.toast_err("Couldn't create hermes.log");
            return;
        };
        let Ok(log2) = log.try_clone() else { return };
        let host = self.tailscale_ip.clone().unwrap_or_else(|| "127.0.0.1".into());
        let r = platform::proc::spawn_group(
            platform::command(hermes_bin())
                .args(["dashboard", "--port", "9119", "--host", &host, "--no-open", "--skip-build"])
                .stdin(std::process::Stdio::null())
                .stdout(log)
                .stderr(log2),
        );
        match r {
            Ok(child) => {
                reap(child);
                self.toast(format!("Hermes Agent started on {host}:9119"))
            }
            Err(e) => self.toast_err(format!("Couldn't start Hermes: {e}")),
        }
    }

    fn stop_hermes(&mut self) {
        if hermes_installed()
            && let Ok(child) = platform::command(hermes_bin())
                .args(["dashboard", "--stop"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
        {
            reap(child);
        }
        for pid in hermes_dashboard_pids() {
            platform::proc::signal(pid, Sig::Term);
        }
    }

    fn install_hermes(&mut self, reinstall: bool) {
        if self.hermes_task.is_some() {
            return;
        }
        if reinstall {
            self.stop_hermes();
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let label = if reinstall { "Reinstalling Hermes Agent…" } else { "Installing Hermes Agent…" }.to_string();
        std::thread::spawn(move || {
            let res = (|| -> Result<String, String> {
                const URL: &str = "https://raw.githubusercontent.com/NousResearch/hermes-agent/main/scripts/install.sh";
                let null = std::process::Stdio::null;
                let _ = std::fs::create_dir_all(store::root());
                let script = store::root().join(".hermes-install.sh");
                // fetch the installer to a file first: a failed download must not run a truncated
                // script, nor (on reinstall) leave the old install deleted
                let st = platform::command("curl")
                    .args(["-fsSL", "--retry", "2", "-o"])
                    .arg(&script)
                    .arg(URL)
                    .stdin(null())
                    .stdout(null())
                    .stderr(null())
                    .status()
                    .map_err(|e| format!("Couldn't run curl: {e}"))?;
                if !st.success() {
                    let _ = std::fs::remove_file(&script);
                    return Err(format!("Couldn't download the Hermes installer (curl exited with {st})"));
                }
                if reinstall {
                    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
                    let _ = std::fs::remove_dir_all(home.join(".hermes/hermes-agent"));
                }
                let st = platform::command("bash")
                    .arg(&script)
                    .arg("--non-interactive")
                    .stdin(null())
                    .stdout(null())
                    .stderr(null())
                    .status();
                let _ = std::fs::remove_file(&script);
                let st = st.map_err(|e| format!("Installer failed: {e}"))?;
                if st.success() {
                    Ok(if reinstall { "Hermes Agent reinstalled".into() } else { "Hermes Agent installed".into() })
                } else {
                    Err(format!("Hermes installer exited with {st}"))
                }
            })();
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        self.hermes_task = Some((label, rx));
    }

    fn remove_hermes(&mut self) {
        if self.hermes_task.is_some() {
            return;
        }
        self.stop_hermes();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            // don't delete files out from under a running dashboard: wait (bounded) for it to exit
            let t0 = Instant::now();
            let mut resent = false;
            let res = loop {
                let pids = hermes_dashboard_pids();
                if pids.is_empty() {
                    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
                    let _ = std::fs::remove_file(home.join(".local/bin/hermes"));
                    let _ = std::fs::remove_dir_all(home.join(".hermes"));
                    break Ok("Hermes Agent removed".to_string());
                }
                let waited = t0.elapsed();
                if waited > Duration::from_secs(15) {
                    break Err("The Hermes dashboard didn't stop, so Hermes Agent was not removed — try again".to_string());
                }
                if !resent && waited > Duration::from_secs(5) {
                    resent = true;
                    for pid in pids {
                        platform::proc::signal(pid, Sig::Term);
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            };
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        self.hermes_task = Some(("Removing Hermes Agent…".into(), rx));
    }

    fn open_hermes_tui(&mut self) {
        if !hermes_installed() {
            self.toast_err("Install Hermes Agent first");
            return;
        }
        let dir = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        match launch_in_terminal(&dir, "Hermes Agent", &hermes_bin(), &[], "OPENAI_API_KEY", "local") {
            Ok(child) => self.spawned_tools.push(("Hermes TUI".into(), child)),
            Err(e) => self.toast_err(e),
        }
    }

    fn install_dsh_bg(&mut self) {
        if self.hermes_task.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let dsh_dir = store::root().join("dsh");
            let _ = std::fs::create_dir_all(&dsh_dir);
            let res = platform::command("npm")
                .args(["install", "--prefix"])
                .arg(&dsh_dir)
                .arg("@deepseek-ai/dsh")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map_err(|e| format!("npm failed: {e}"))
                .and_then(|st| if st.success() { Ok("DeepSeek Harness installed".into()) } else { Err(format!("npm exited with {st}")) });
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        self.hermes_task = Some(("Installing DeepSeek Harness…".into(), rx));
    }

    fn remove_dsh_bg(&mut self) {
        if self.hermes_task.is_some() {
            return;
        }
        for pid in dsh_pids() {
            platform::proc::signal(pid, Sig::Term);
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = std::fs::remove_dir_all(store::root().join("dsh"));
            let _ = tx.send(Ok("DeepSeek Harness removed".into()));
            ctx.request_repaint();
        });
        self.hermes_task = Some(("Removing DeepSeek Harness…".into(), rx));
    }

    fn open_opencode(&mut self, dir: String) {
        let path = PathBuf::from(&dir);
        if !path.is_dir() {
            self.toast_err("That folder no longer exists");
            self.s.recent.retain(|r| r != &dir);
            self.save_settings();
            return;
        }
        let opencode_bin = setup::opencode_bin().unwrap_or_else(|| PathBuf::from("opencode"));
        let dir = platform::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or(dir);
        let n = self.n_ctx();
        let prof = self.s.profile().clone();
        let model_id = prof.api_model_id().to_string();
        let base_url = if prof.is_remote {
            prof.base_url.trim_end_matches('/').to_string()
        } else {
            format!("http://127.0.0.1:{}/v1", prof.port)
        };
        let api_key = if prof.api_key.trim().is_empty() { "local" } else { prof.api_key.trim() };
        if let Err(e) = setup::merge_opencode_config(&base_url, api_key, &model_id, &prof.name, n) {
            self.toast_err(e);
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match launch_in_terminal(&dir, &format!("OpenCode — {name}"), &opencode_bin, &[], "OPENAI_API_KEY", api_key) {
            Ok(child) => self.spawned_tools.push((format!("OpenCode — {name}"), child)),
            Err(e) => {
                self.toast_err(e);
                return;
            }
        }
        if self.server.info().status != Status::Ready {
            self.toast("OpenCode opened — start the model before chatting there");
        } else {
            self.toast(format!("OpenCode opened in {name}"));
        }
        self.s.recent.retain(|r| r != &dir);
        self.s.recent.insert(0, dir);
        self.s.recent.truncate(8);
        self.save_settings();
    }

    fn open_dsh(&mut self, dir: String) {
        let path = PathBuf::from(&dir);
        if !path.is_dir() {
            self.toast_err("That folder no longer exists");
            self.s.recent.retain(|r| r != &dir);
            self.save_settings();
            return;
        }
        let dsh_bin = store::root().join("dsh/node_modules/.bin/dsh");
        if !dsh_bin.is_file() {
            self.toast_err("DeepSeek Harness not installed at ~/local-llm/dsh");
            return;
        }
        let dir = platform::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or(dir);
        let n = self.n_ctx();
        let prof = self.s.profile().clone();
        let model_id = prof.api_model_id().to_string();
        let base_url = if prof.is_remote {
            prof.base_url.trim_end_matches('/').to_string()
        } else {
            format!("http://127.0.0.1:{}/v1", prof.port)
        };
        let patch = store::root().join("dsh-patch.yml");
        let yaml = format!(
            "- id: llm-pi-ai\n  config:\n    providers:\n      llamacpp:\n        displayName: {}\n        baseURL: {}\n        api: \"openai-completions\"\n        apiKeyEnv: \"LLAMACPP_API_KEY\"\n        models:\n          - id: {}\n            name: {}\n            contextWindow: {}\n            maxTokens: 16384\n\n- id: agent-default-model\n  config:\n    provider: \"llamacpp\"\n    model: {}\n",
            yaml_str(&format!("LLM Panel ({})", prof.name)),
            yaml_str(&base_url),
            yaml_str(&model_id),
            yaml_str(&prof.name),
            n,
            yaml_str(&model_id)
        );
        if let Err(e) = store::write_atomic(&patch, yaml.as_bytes()) {
            self.toast_err(format!("Couldn't write {}: {e}", patch.display()));
            return;
        }
        let patch_str = patch.to_string_lossy().into_owned();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let api_key = if prof.api_key.trim().is_empty() { "local" } else { prof.api_key.trim() };
        match launch_in_terminal(&dir, &format!("DeepSeek Harness — {name}"), &dsh_bin, &["web", "--patch", &patch_str], "LLAMACPP_API_KEY", api_key) {
            Ok(child) => self.spawned_tools.push((format!("DeepSeek Harness — {name}"), child)),
            Err(e) => {
                self.toast_err(e);
                return;
            }
        }
        if self.server.info().status != Status::Ready {
            self.toast("DeepSeek Harness opened — start the model before chatting there");
        } else {
            self.toast(format!("DeepSeek Harness opened in {name}"));
        }
        self.s.recent.retain(|r| r != &dir);
        self.s.recent.insert(0, dir);
        self.s.recent.truncate(8);
        self.save_settings();
    }

    fn open_aider(&mut self, dir: String) {
        let path = PathBuf::from(&dir);
        if !path.is_dir() {
            self.toast_err("That folder no longer exists");
            self.s.recent.retain(|r| r != &dir);
            self.save_settings();
            return;
        }
        let dir = platform::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or(dir);
        let n = self.n_ctx();
        let prof = self.s.profile().clone();
        let model_id = prof.api_model_id().to_string();
        let base_url = if prof.is_remote {
            prof.base_url.trim_end_matches('/').to_string()
        } else {
            format!("http://127.0.0.1:{}/v1", prof.port)
        };
        let meta = store::root().join("aider-model.json");
        let key_name = format!("openai/{model_id}");
        let meta_json = serde_json::json!({key_name.clone(): {"max_tokens": n, "max_input_tokens": n, "max_output_tokens": 32768,
            "input_cost_per_token": 0, "output_cost_per_token": 0, "litellm_provider": "openai", "mode": "chat"}})
        .to_string();
        if let Err(e) = store::write_atomic(&meta, meta_json.as_bytes()) {
            self.toast_err(format!("Couldn't write {}: {e}", meta.display()));
            return;
        }
        let meta_str = meta.to_string_lossy().into_owned();
        let aider = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/bin/aider");
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let api_key = if prof.api_key.trim().is_empty() { "none" } else { prof.api_key.trim() };
        let aider_args = [
            "--model",
            &key_name,
            "--openai-api-base",
            &base_url,
            "--edit-format",
            "diff",
            "--model-metadata-file",
            &meta_str,
            "--analytics-disable",
            "--no-show-model-warnings",
            "--no-check-update",
        ];
        match launch_in_terminal(&dir, &format!("Aider — {name}"), &aider, &aider_args, "OPENAI_API_KEY", api_key) {
            Ok(child) => self.spawned_tools.push((format!("Aider — {name}"), child)),
            Err(e) => {
                self.toast_err(e);
                return;
            }
        }
        if self.server.info().status != Status::Ready {
            self.toast("Aider opened — start the model before chatting there");
        }
        self.s.recent.retain(|r| r != &dir);
        self.s.recent.insert(0, dir);
        self.s.recent.truncate(8);
        self.save_settings();
    }

    fn export(&mut self, id: String) {
        let Some(i) = self.idx(&id) else { return };
        let c = &self.chats[i];
        let mut md = format!("# {}\n\n", c.title);
        // artifacts as fenced source, numbered by version
        let mut versions: HashMap<String, usize> = HashMap::new();
        for m in &c.messages {
            md.push_str(if m.role == "user" { "## You\n\n" } else { "## Assistant\n\n" });
            for a in &m.attachments {
                md.push_str(&format!("*Attached: {}*\n\n", a.name));
            }
            if m.role == "assistant" {
                md.push_str(&artifact::to_markdown(&m.content, |a| {
                    let n = versions.entry(a.id.clone()).or_insert(0);
                    *n += 1;
                    Some(*n)
                }));
            } else {
                md.push_str(&m.content);
            }
            md.push_str("\n\n");
        }
        let fname: String = c.title.chars().map(|ch| if ch.is_alphanumeric() || ch == ' ' { ch } else { '_' }).collect();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            if let Some(p) =
                rfd::FileDialog::new().set_title("Export chat").set_file_name(format!("{}.md", fname.trim())).save_file()
            {
                let res = std::fs::write(&p, md)
                    .map(|_| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "chat.md".into()))
                    .map_err(|e| format!("Export failed: {e}"));
                let _ = tx.send(res);
            }
            ctx.request_repaint();
        });
        self.export_rx = Some(rx);
    }

    // ------------------------------------------------------------ actions
    fn apply(&mut self, ctx: &egui::Context) {
        for a in std::mem::take(&mut self.acts) {
            match a {
                Act::SetMode(m) => self.set_mode(m),
                Act::NewChat => {
                    self.mode = Mode::Chat;
                    self.new_chat()
                }
                Act::NewTempChat => {
                    self.mode = Mode::Chat;
                    self.new_temp_chat()
                }
                Act::PromoteTemp => {
                    let c = self.chat_mut();
                    c.temporary = false;
                    let r = c.save();
                    if self.note_save_explicit(r) {
                        self.resort();
                        self.toast("Chat saved");
                    } else {
                        // not on disk: keep it marked temporary rather than pretend it's saved
                        self.chat_mut().temporary = true;
                    }
                }
                Act::OpenCompare => {
                    self.compare = Some(CompareState::new(self.s.active_profile, self.s.profiles.len(), self.s.temperature));
                }
                Act::CloseCompare => self.close_compare(),
                Act::Select(id) => self.select(id),
                Act::SelectAndJump(id, msg_idx, query) => {
                    self.select(id);
                    self.chat_search_open = true;
                    self.chat_search = query;
                    self.scroll_bottom = false;
                    self.scroll_to_msg = Some(msg_idx);
                }
                Act::Delete(id) => self.dialog = Dialog::Delete(id),
                Act::Rename(id) => {
                    let t = self.idx(&id).map(|i| self.chats[i].title.clone()).unwrap_or_default();
                    self.dialog = Dialog::Rename(id, t);
                }
                Act::NewFolder(move_chat) => {
                    self.dialog = Dialog::NewFolder { name: String::new(), move_chat };
                }
                Act::RenameFolder(old) => {
                    self.dialog = Dialog::RenameFolder(old.clone(), old);
                }
                Act::DeleteFolder(name) => {
                    self.s.folders.retain(|f| f != &name);
                    self.s.collapsed_folders.retain(|f| f != &name);
                    self.save_settings();
                    for i in 0..self.chats.len() {
                        if self.chats[i].folder.as_deref() == Some(name.as_str()) {
                            self.chats[i].folder = None;
                            self.save_chat_keep_time(i);
                        }
                    }
                    self.toast("Folder deleted — chats moved out");
                }
                Act::ToggleFolder(name) => {
                    if let Some(pos) = self.s.collapsed_folders.iter().position(|f| f == &name) {
                        self.s.collapsed_folders.remove(pos);
                    } else {
                        self.s.collapsed_folders.push(name);
                    }
                    self.save_settings();
                }
                Act::MoveToFolder(id, folder) => {
                    if let Some(i) = self.idx(&id) {
                        let c = &mut self.chats[i];
                        if c.folder != folder {
                            c.folder = folder.clone();
                            self.save_chat_keep_time(i);
                            if let Some(ref fname) = folder {
                                self.s.collapsed_folders.retain(|f| f != fname);
                                self.save_settings();
                                self.toast(format!("Moved to {fname}"));
                            } else {
                                self.toast("Removed from folder");
                            }
                        }
                    }
                }
                Act::TogglePin(id) => {
                    if let Some(i) = self.idx(&id) {
                        let c = &mut self.chats[i];
                        c.pinned = !c.pinned;
                        let pinned = c.pinned;
                        self.save_chat_keep_time(i);
                        self.resort();
                        self.toast(if pinned { "Chat pinned" } else { "Chat unpinned" });
                    }
                }
                Act::GenTitle(id) => self.trigger_gen_title(id),
                Act::Instructions(id) => {
                    let t = self.idx(&id).map(|i| self.chats[i].system.clone()).unwrap_or_default();
                    self.dialog = Dialog::Instructions(id, t);
                }
                Act::ApplyPreset(id, prompt) => {
                    if let Some(i) = self.idx(&id) {
                        let c = &mut self.chats[i];
                        c.system = prompt;
                        self.save_chat_keep_time(i);
                        self.toast("Preset applied to this chat");
                    }
                }
                Act::Export(id) => self.export(id),
                Act::Retry(i) => {
                    if !self.busy() {
                        if self.server.info().status == Status::Ready {
                            let cid = self.cur.clone();
                            self.request_reply_for(cid, Some(i));
                        } else {
                            self.toast_err("Start the model first");
                        }
                    }
                }
                Act::ReplyToLast => {
                    if !self.busy() && self.chat().messages.last().is_some_and(|m| m.role == "user") {
                        if self.server.info().status == Status::Ready {
                            self.last_activity = Instant::now();
                            let cid = self.cur.clone();
                            self.request_reply_for(cid, None);
                        } else {
                            self.toast_err("Start the model first");
                        }
                    }
                }
                Act::Edit(i) => {
                    if !self.busy() {
                        let m = self.chat().messages[i].clone();
                        self.input = m.content;
                        self.pending = m.attachments;
                        self.edit_index = Some(i);
                        self.focus_input = true;
                    }
                }
                Act::SwitchBranch(msg_idx, target) => {
                    if !self.busy() {
                        let s = self.s.clone();
                        let c = self.chat_mut();
                        c.switch_branch(msg_idx, target);
                        c.ctx_tokens = estimate_chat_tokens(&s, c);
                        let r = c.save_keep_time();
                        self.note_save(r);
                    }
                }
                Act::Copy(t) => {
                    ctx.copy_text(t);
                    self.toast("Copied");
                }
                Act::Send => self.send(),
                Act::Stop => {
                    if let Some(l) = &self.live {
                        l.stream.cancel.store(true, Ordering::Relaxed);
                    }
                    // pump_compact sees the flag (or api::CANCELLED) and ends quietly
                    if let Some(c) = &self.compacting {
                        c.cancel.store(true, Ordering::Relaxed);
                    }
                }
                Act::StartModel => {
                    self.s.ctx = self.ctx_sel;
                    self.save_settings();
                    self.last_activity = Instant::now();
                    match self.server.start(self.ctx_sel) {
                        Ok(()) => {}
                        // double click, or the status hasn't caught up yet: nothing to do
                        Err(e) if e.contains("already") => {}
                        Err(e) => self.toast_err(e),
                    }
                }
                Act::StopModel => {
                    if let Some(l) = &self.live {
                        l.stream.cancel.store(true, Ordering::Relaxed);
                    }
                    if let Some(c) = &self.compacting {
                        c.cancel.store(true, Ordering::Relaxed);
                    }
                    self.pending_send_after_start = None;
                    self.server.stop();
                }
                Act::SelectProfile(idx) => {
                    if self.local_running() {
                        self.toast_err("Stop the local model before switching profiles");
                    } else if idx < self.s.profiles.len() && idx != self.s.active_profile {
                        self.s.active_profile = idx;
                        let p = self.s.profile().clone();
                        self.server.set_profile(p);
                        self.save_settings();
                    }
                }
                Act::Compact => self.start_compact(false),
                Act::PickOpenCode => self.pick_project(2),
                Act::OpenCode(d) => self.open_opencode(d),
                Act::PickDsh => self.pick_project(1),
                Act::Dsh(d) => self.open_dsh(d),
                Act::PickAider => self.pick_project(0),
                Act::Aider(d) => self.open_aider(d),
                Act::Attach => self.pick_files(),
                Act::Unpend(i) => {
                    if i < self.pending.len() {
                        self.pending.remove(i);
                    }
                }
                Act::ToggleThought(i) => {
                    let k = (self.cur.clone(), i);
                    if !self.open_thoughts.remove(&k) {
                        self.open_thoughts.insert(k);
                    }
                }
                Act::Prompt(p) => {
                    self.input = p;
                    self.focus_input = true;
                }
                Act::OpenImage(key, data) => self.dialog = Dialog::Image(key, data),
                Act::OpenAttachment(name, text) => self.dialog = Dialog::Attachment(name, text),
                Act::OpenSummary(s) => self.dialog = Dialog::Summary(s),
                Act::Remember(i) => {
                    if let Some(m) = self.chat().messages.get(i) {
                        let d = Remember::new(self.cur.clone(), i, &m.content, m.role == "user");
                        self.dialog = Dialog::Remember(Box::new(d));
                    }
                }
                Act::Forget(i, fact) => self.forget(i, &fact),
                Act::OpenMemory => self.dialog = Dialog::Memory(Box::new(MemoryView::open())),
                Act::ToggleMemory => {
                    self.s.memory = !self.s.memory;
                    self.save_settings();
                }
                Act::OpenArtifact(m, seg) => self.open_artifact(m, seg),
                Act::OpenSnippet(kind, code) => {
                    let a = Artifact::from_code(kind, &code);
                    let key = format!("code/{}", a.id);
                    self.show_in_viewer(&key, std::slice::from_ref(&a), 0, None);
                }
                Act::ToggleArtifacts => {
                    self.s.artifacts = !self.s.artifacts;
                    self.save_settings();
                }
            }
        }
    }

    // ------------------------------------------------------------ artifacts
    /// Opens the card at (message, segment) of the open chat in the viewer, with the artifact's
    /// other versions a click away there.
    fn open_artifact(&mut self, msg: usize, seg: usize) {
        let Some(a) = self.md.arts.at(msg, seg).cloned() else { return };
        let mut places = self.md.arts.versions(&a.id);
        let live = self.live.as_ref().is_some_and(|l| l.chat_id == self.md.arts.chat_id());
        let last_msg = self.chat().messages.len().saturating_sub(1);
        // a version being written now isn't shown yet: the window says it's coming
        let writing = live && places.last().is_some_and(|(m, _, v)| *m == last_msg && v.state != artifact::State::Done);
        if writing {
            places.pop();
        }
        let Some(index) = places.iter().position(|(m, s, _)| (*m, *s) == (msg, seg)) else { return };
        let n = places.len();
        let versions: Vec<Artifact> = places.into_iter().map(|(_, _, v)| v).collect();
        let key = format!("{}/{}", self.md.arts.chat_id(), a.id);
        self.show_in_viewer(&key, &versions, index, writing.then_some(n + 1));
    }

    /// Opens an artifact in the viewer, in front: where the system hands out activation tokens,
    /// after asking for one (see `open_waiting`).
    fn show_in_viewer(&mut self, key: &str, versions: &[Artifact], index: usize, writing: Option<usize>) {
        let wait = ViewerWait { key: key.to_string(), versions: versions.to_vec(), index, asked: None, writing };
        if platform::desktop::ACTIVATION_TOKENS {
            self.viewer_wait = Some(wait);
        } else {
            self.open_now(wait, None);
        }
    }

    fn open_now(&mut self, w: ViewerWait, token: Option<String>) {
        match self.viewer.show(&w.key, &w.versions, w.index, true, token.as_deref()) {
            Ok(()) => {
                if let Some(n) = w.writing {
                    self.viewer.announce(n);
                }
            }
            Err(e) => self.dialog = Dialog::Viewer(e),
        }
    }

    /// An Open waiting for its activation token: ask for one, then open with it when it comes,
    /// or without it after a moment (the window may then come up behind). The token is tied to
    /// the click where that's possible (`activator`), else eframe's.
    fn open_waiting(&mut self, frame: &mut eframe::Frame) {
        if let Some(a) = self.activator.as_mut() {
            // every frame, so it has seen the click when an Open comes
            a.pump();
        }
        let Some(w) = self.viewer_wait.as_mut() else { return };
        match w.asked {
            None => {
                let ours = self.activator.as_mut().is_some_and(|a| a.request());
                if !ours {
                    let _ = frame.take_activation_token();
                    frame.request_activation_token();
                }
                w.asked = Some((Instant::now(), ours));
                self.ctx.request_repaint_after(Duration::from_millis(16));
            }
            Some((t0, ours)) => {
                let token = if ours { self.activator.as_mut().and_then(|a| a.take()) } else { frame.take_activation_token() };
                if token.is_some() || t0.elapsed() > Duration::from_millis(400) {
                    let w = self.viewer_wait.take().unwrap();
                    self.open_now(w, token);
                } else {
                    self.ctx.request_repaint_after(Duration::from_millis(16));
                }
            }
        }
    }

    /// While a reply streams in the chat `ci`, keeps the viewer on the artifact it shows: a new
    /// version of it is announced as it starts and shown when it's done. `live`: still streaming.
    fn follow_in_viewer(&mut self, ci: usize, live: bool) {
        let chat_id = self.chats[ci].id.as_str();
        let Some(id) = self.viewer.shown.as_ref().and_then(|(k, _)| k.strip_prefix(chat_id)?.strip_prefix('/')).map(str::to_string) else {
            return;
        };
        let Some(m) = self.chats[ci].messages.last().filter(|m| m.role == "assistant") else { return };
        if !artifact::may_have(&m.content) {
            return;
        }
        let (versions, writing) = self.md.arts.chat_versions(&self.chats[ci], &id, live);
        self.viewer.follow(&versions, writing);
    }

    /// Notices from the viewer: why it couldn't open, a test screenshot written.
    fn poll_viewer(&mut self) {
        for n in self.viewer.poll() {
            match n {
                viewer::Notice::Failed(why) => {
                    if matches!(self.dialog, Dialog::None) {
                        self.dialog = Dialog::Viewer(why);
                    } else {
                        self.toast_err(why);
                    }
                }
                viewer::Notice::Closed => {}
                viewer::Notice::Shot(path, ok) => {
                    if let Some(t) = self.test.as_mut() {
                        t.viewer_shot = Some((path, ok));
                    }
                }
            }
        }
        // what the cards and code blocks asked for this frame
        for a in std::mem::take(&mut self.md.arts.actions) {
            match a {
                CardAct::Open(m, seg) => self.acts.push(Act::OpenArtifact(m, seg)),
            }
        }
        for (kind, code) in std::mem::take(&mut self.md.open_requests) {
            self.acts.push(Act::OpenSnippet(kind, code));
        }
    }
}

// ======================================================================= UI helpers (split-borrow friendly)
fn att_chip(
    ui: &mut Ui,
    a: &Attachment,
    removable: Option<usize>,
    sizes: (f32, f32, f32),
    textures: &mut TexCache,
    acts: &mut Vec<Act>,
) {
    let (_, ui_sz, small) = sizes;
    if a.kind == "image" {
        let key = a.key();
        if let Some(t) = load_texture(textures, ui.ctx(), key, &a.data) {
            let h = if removable.is_some() { 48.0 } else { 160.0 };
            let sz = t.size_vec2();
            let size = vec2(sz.x * h / sz.y, h).min(vec2(h * 2.2, h));
            let resp = ui.add(egui::Image::new(&t).fit_to_exact_size(size).corner_radius(theme::R).sense(Sense::click()));
            ui.painter().rect_stroke(resp.rect, CornerRadius::same(theme::R), Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
            if removable.is_none() {
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    acts.push(Act::OpenImage(key, a.data.clone()));
                }
            } else if let Some(i) = removable {
                let br = egui::Rect::from_center_size(resp.rect.right_top() + vec2(-10.0, 10.0), vec2(16.0, 16.0));
                ui.painter().rect_filled(br, CornerRadius::same(4), Color32::from_black_alpha(190));
                ui.painter().text(br.center(), Align2::CENTER_CENTER, icon::CLOSE, FontId::proportional(10.0), Color32::WHITE);
                if ui.interact(br, Id::unique(("unpend", i)), Sense::click()).clicked() {
                    acts.push(Act::Unpend(i));
                }
            }
            return;
        }
    }
    let ic = if a.kind == "pdf" { icon::PDF } else { icon::FILE };
    let name = ui.painter().layout_no_wrap(a.name.clone(), FontId::proportional(ui_sz), theme::TEXT);
    let lines = a.text.lines().count();
    let sub = ui.painter().layout_no_wrap(
        format!("{}{} line{} · ~{} tokens", if a.kind == "pdf" { "PDF · " } else { "" }, lines, if lines == 1 { "" } else { "s" }, fmt_k(a.approx_tokens())),
        FontId::proportional(small),
        theme::FAINT,
    );
    let x_w = if removable.is_some() { 24.0 } else { 0.0 };
    let w = (name.size().x.max(sub.size().x) + 48.0 + x_w).min(360.0);
    let h = 48.0_f32.max(name.size().y + sub.size().y + 12.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let p = ui.painter();
    let bg = if resp.hovered() {
        theme::HOVER
    } else if removable.is_some() {
        theme::RAISED
    } else {
        theme::SURFACE
    };
    p.rect_filled(rect, CornerRadius::same(theme::R), bg);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
    p.text(egui::pos2(rect.left() + 20.0, rect.center().y), Align2::CENTER_CENTER, ic, FontId::proportional(18.0), theme::MUTED);
    let tx = rect.left() + 36.0;
    let ty = rect.center().y - (name.size().y + sub.size().y) / 2.0;
    let clip = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - 12.0 - x_w, rect.bottom()));
    let p2 = p.with_clip_rect(clip);
    p2.galley(egui::pos2(tx, ty), name.clone(), theme::TEXT);
    p2.galley(egui::pos2(tx, ty + name.size().y), sub, theme::FAINT);
    let mut removed = false;
    if let Some(i) = removable {
        let br = egui::Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.center().y), vec2(22.0, 22.0));
        let b = ui.interact(br, Id::unique(("unpend-file", i)), Sense::click());
        if b.hovered() {
            ui.painter().rect_filled(br, CornerRadius::same(4), theme::HOVER);
        }
        ui.painter().text(br.center(), Align2::CENTER_CENTER, icon::CLOSE, FontId::proportional(12.0), if b.hovered() { theme::STRONG } else { theme::MUTED });
        if b.clicked() {
            acts.push(Act::Unpend(i));
            removed = true;
        }
    }
    if !removed && resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click to preview text").clicked() {
        acts.push(Act::OpenAttachment(a.name.clone(), a.text.clone()));
    }
}

fn branch_switcher(ui: &mut Ui, i: usize, m: &Message, small: f32, busy: bool, acts: &mut Vec<Act>) {
    if m.siblings.len() <= 1 {
        return;
    }
    let total = m.siblings.len();
    let cur = m.sibling_idx;
    if theme::flat_btn(ui, "‹", small, 22.0, !busy && cur > 0, false).on_hover_text("Previous version").clicked() {
        acts.push(Act::SwitchBranch(i, cur - 1));
    }
    ui.add(Label::new(RichText::new(format!("{}/{}", cur + 1, total)).size(small).color(theme::MUTED)).selectable(false));
    if theme::flat_btn(ui, "›", small, 22.0, !busy && cur + 1 < total, false).on_hover_text("Next version").clicked() {
        acts.push(Act::SwitchBranch(i, cur + 1));
    }
}

// ======================================================================= UI
impl App {
    /// (reading size, interface size, small size)
    fn sizes(&self) -> (f32, f32, f32) {
        let b = self.s.text_size;
        (b, b - 0.5, b - 2.0)
    }

    fn icon_btn(ui: &mut Ui, ic: &str, tip: &str) -> egui::Response {
        theme::icon_btn(ui, ic, 32.0).on_hover_text(tip)
    }

    /// The app mark: a clean chat bubble with a 4-point AI spark (matches assets/icon.svg).
    fn mark(p: &egui::Painter, r: egui::Rect) {
        let k = r.width() / 18.0;
        let at = |x: f32, y: f32| r.min + vec2(x, y) * k;
        p.rect_filled(r, CornerRadius::same(theme::R), theme::RAISED);
        p.rect_stroke(r, CornerRadius::same(theme::R), Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
        // Rounded bubble inside
        let bubble = egui::Rect::from_min_max(at(3.5, 4.0), at(14.5, 12.5));
        p.rect_stroke(bubble, CornerRadius::same((3.0 * k).round() as u8), Stroke::new(1.2 * k, theme::STRONG), StrokeKind::Inside);
        // 4-point AI spark in accent color
        let c = at(9.0, 8.2);
        let pen = Stroke::new(1.5 * k, theme::accent());
        p.line_segment([c - vec2(0.0, 2.5 * k), c + vec2(0.0, 2.5 * k)], pen);
        p.line_segment([c - vec2(2.5 * k, 0.0), c + vec2(2.5 * k, 0.0)], pen);
        p.circle_filled(at(5.8, 14.0), 1.1 * k, theme::STRONG);
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let info = self.server.info();
        let (_, ui_sz, small) = self.sizes();
        egui::Panel::bottom("side-model")
            .frame(Frame::new().fill(theme::SIDE).inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 12 }))
            .show(ui, |ui| self.model_section(ui, &info));
        egui::CentralPanel::no_frame().show(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 0 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                // as tall as the top bar, whose Show sidebar button takes this one's place when it's hidden
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 44.0), Layout::left_to_right(Align::Center), |ui| {
                    if Self::icon_btn(ui, icon::SIDEBAR, "Hide sidebar (Ctrl+B)").clicked() {
                        self.s.sidebar_open = false;
                        self.save_settings();
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    Self::mark(ui.painter(), r);
                    ui.add(Label::new(RichText::new("LLM Panel").font(theme::semibold(ui_sz + 1.0)).color(theme::STRONG)).selectable(false));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        match self.code.as_mut().filter(|_| self.mode == Mode::Code) {
                            Some(c) => {
                                if Self::icon_btn(ui, icon::PLUS, "New session (Ctrl+N)").clicked() {
                                    c.new_session();
                                }
                                if Self::icon_btn(ui, code::ic::FOLDER_PLUS, "Open folder… (Ctrl+O)").clicked() {
                                    c.pick_folder();
                                }
                            }
                            None => {
                                if Self::icon_btn(ui, icon::PLUS, "New chat (Ctrl+N)").clicked() {
                                    self.acts.push(Act::NewChat);
                                }
                                if Self::icon_btn(ui, icon::FOLDER, "New folder").clicked() {
                                    self.acts.push(Act::NewFolder(None));
                                }
                            }
                        }
                    });
                });
                ui.add_space(10.0);
                self.mode_switch(ui, ui_sz);
                ui.add_space(10.0);
                if self.mode == Mode::Code {
                    let env = self.code_env();
                    if let Some(c) = self.code.as_mut() {
                        c.sidebar(ui, &env);
                    }
                    return;
                }
                Frame::new()
                    .fill(theme::BG)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(theme::R)
                    .inner_margin(Margin::symmetric(10, 0))
                    .show(ui, |ui| {
                        ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.add(Label::new(RichText::new(icon::SEARCH).size(ui_sz).color(theme::FAINT)).selectable(false));
                            let w = ui.available_width() - if self.search.is_empty() { 0.0 } else { 22.0 };
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text(RichText::new("Search chats (Ctrl+K)").color(theme::FAINT))
                                    .frame(Frame::new())
                                    .margin(Margin::ZERO)
                                    .align(Align2::LEFT_CENTER)
                                    .desired_width(w.max(40.0)),
                            );
                            if self.focus_search {
                                r.request_focus();
                                self.focus_search = false;
                            }
                            if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                                self.search.clear();
                                self.focus_input = true;
                            }
                            if !self.search.is_empty() && theme::icon_btn(ui, icon::CLOSE, 20.0).on_hover_text("Clear search").clicked() {
                                self.search.clear();
                            }
                        });
                    });
                ui.add_space(10.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    self.chat_list(ui, ui_sz, small);
                    ui.add_space(10.0);
                });
            });
        });
    }

    fn chat_row(&mut self, ui: &mut Ui, chat_idx: usize, ui_sz: f32, indent: f32) {
        let c = &self.chats[chat_idx];
        let id = c.id.clone();
        let title_str = c.title.clone();
        let has = !c.messages.is_empty();
        let pinned = c.pinned;
        let cur_folder = c.folder.clone();
        let selected = id == self.cur;
        let streaming = self.live.as_ref().is_some_and(|l| l.chat_id == id);

        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click_and_drag());
        let hovered = ui.rect_contains_pointer(rect);
        if selected {
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::same(theme::R), theme::SURFACE);
            let bar = egui::Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(2.5, rect.height() - 16.0));
            p.rect_filled(bar, CornerRadius::same(2), theme::LILAC);
        } else if hovered {
            ui.painter().rect_filled(rect, CornerRadius::same(theme::R), theme::mix(theme::SIDE, theme::SURFACE, 0.6));
        }
        let can_delete = hovered && has && !streaming && self.dragging_chat.is_none();
        let right_pad = if can_delete || streaming { 24.0 } else if pinned { 18.0 } else { 0.0 };
        let left_pad = 12.0 + indent;
        let text_w = (rect.width() - left_pad - 8.0 - right_pad).max(20.0);
        let col = if selected { theme::STRONG } else { theme::TEXT };
        let title = theme::elided(ui, &title_str, FontId::proportional(ui_sz), col, text_w);
        ui.painter().galley(egui::pos2(rect.left() + left_pad, rect.center().y - title.size().y / 2.0), title, col);
        let mut del_clicked = false;
        if streaming {
            ui.painter().circle_filled(rect.right_center() - vec2(14.0, 0.0), 3.0, theme::accent());
        } else if can_delete {
            let br = egui::Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(22.0, 22.0));
            let b = ui.interact(br, Id::unique(("del", &id)), Sense::click());
            ui.painter().text(
                br.center(),
                Align2::CENTER_CENTER,
                icon::TRASH,
                FontId::proportional(14.0),
                if b.hovered() { theme::ERR } else { theme::FAINT },
            );
            if b.on_hover_text("Delete").clicked() {
                self.acts.push(Act::Delete(id.clone()));
                del_clicked = true;
            }
        } else if pinned {
            ui.painter().text(rect.right_center() - vec2(12.0, 0.0), Align2::CENTER_CENTER, "★", FontId::proportional(10.0), theme::FAINT);
        }
        if resp.drag_started() && has {
            self.dragging_chat = Some(id.clone());
        }
        if !del_clicked && resp.clicked() {
            self.acts.push(Act::Select(id.clone()));
        }
        let folders = self.s.folders.clone();
        resp.context_menu(|ui| {
            if has && ui.button(if pinned { "★  Unpin" } else { "☆  Pin" }).clicked() {
                self.acts.push(Act::TogglePin(id.clone()));
            }
            if has {
                ui.menu_button(format!("{}  Move to folder", icon::FOLDER), |ui| {
                    for fname in &folders {
                        let is_in = cur_folder.as_deref() == Some(fname.as_str());
                        let lbl = if is_in { format!("{}  {fname}", icon::CHECK) } else { fname.clone() };
                        if ui.button(lbl).clicked() {
                            self.acts.push(Act::MoveToFolder(id.clone(), Some(fname.clone())));
                            ui.close();
                        }
                    }
                    if cur_folder.is_some() {
                        if !folders.is_empty() {
                            ui.separator();
                        }
                        if ui.button("Remove from folder").clicked() {
                            self.acts.push(Act::MoveToFolder(id.clone(), None));
                            ui.close();
                        }
                    }
                    if !folders.is_empty() || cur_folder.is_some() {
                        ui.separator();
                    }
                    if ui.button(format!("{}  New folder…", icon::PLUS)).clicked() {
                        self.acts.push(Act::NewFolder(Some(id.clone())));
                        ui.close();
                    }
                });
            }
            if ui.button(format!("{}  Rename", icon::RENAME)).clicked() {
                self.acts.push(Act::Rename(id.clone()));
            }
            if has && ui.button(format!("{}  Generate title", icon::BULB)).clicked() {
                self.acts.push(Act::GenTitle(id.clone()));
            }
            if has && ui.button(format!("{}  Export Markdown", icon::EXPORT)).clicked() {
                self.acts.push(Act::Export(id.clone()));
            }
            if has && ui.button(RichText::new(format!("{}  Delete", icon::TRASH)).color(theme::ERR)).clicked() {
                self.acts.push(Act::Delete(id.clone()));
            }
        });
    }

    fn chat_list(&mut self, ui: &mut Ui, ui_sz: f32, small: f32) {
        let q = self.search.trim().to_lowercase();
        let today = chrono::Local::now().date_naive();
        let pointer_released = ui.input(|i| i.pointer.any_released());

        // Search mode: the chats that match, best first (a local text index, see `search.rs`), each
        // with the line that matched; a click opens the chat at that message
        if !q.is_empty() {
            let query = self.search.trim().to_string();
            let fp = self.chats_fingerprint();
            if self.search_hits.as_ref().is_none_or(|(sq, sfp, _)| *sq != query || *sfp != fp) {
                let hits = search::find(&mut self.search_index, &self.chats, &query, 60);
                self.search_hits = Some((query.clone(), fp, hits));
            }
            let hits = self.search_hits.as_ref().map(|h| h.2.clone()).unwrap_or_default();
            if hits.is_empty() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("No chats match").size(ui_sz).color(theme::FAINT));
                });
                return;
            }
            for h in hits {
                let c = &self.chats[h.chat];
                let id = c.id.clone();
                let selected = id == self.cur;
                let tw = (ui.available_width() - 16.0).max(20.0);
                let date = short_date(today, c.updated);
                let date_g = ui.painter().layout_no_wrap(date, FontId::proportional(small), theme::FAINT);
                let col = if selected { theme::STRONG } else { theme::TEXT };
                let title_g = theme::elided(ui, &c.title, FontId::proportional(ui_sz), col, tw - date_g.size().x - 8.0);
                let snip_g = ui.painter().layout_job(snippet_job(&h.snip, small, tw));
                let height = 10.0 + title_g.size().y + 3.0 + snip_g.size().y + 8.0;
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
                let hovered = ui.rect_contains_pointer(rect);
                if selected || hovered {
                    ui.painter().rect_filled(rect, CornerRadius::same(theme::R), if selected { theme::RAISED } else { theme::SURFACE });
                }
                let top = rect.top() + 7.0;
                ui.painter().galley(egui::pos2(rect.right() - 8.0 - date_g.size().x, top + (title_g.size().y - date_g.size().y) / 2.0), date_g, theme::FAINT);
                let th = title_g.size().y;
                ui.painter().galley(egui::pos2(rect.left() + 8.0, top), title_g, col);
                ui.painter().galley(egui::pos2(rect.left() + 8.0, top + th + 3.0), snip_g, theme::MUTED);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.acts.push(match h.snip.msg {
                        Some(i) => Act::SelectAndJump(id, i, h.snip.find.clone()),
                        None => Act::Select(id),
                    });
                }
            }
            return;
        }

        let mut last_group = "";
        let draw_group = |ui: &mut Ui, label: &'static str, last: &mut &'static str| {
            if label != *last {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), if last.is_empty() { 20.0 } else { 32.0 }), Sense::hover());
                ui.painter().text(r.left_bottom() + vec2(8.0, -5.0), Align2::LEFT_BOTTOM, label, FontId::proportional(small), theme::FAINT);
                *last = label;
            }
        };

        // 1. Pinned chats
        let pinned_indices: Vec<usize> = self
            .chats
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.messages.is_empty() && !c.temporary && c.pinned)
            .map(|(i, _)| i)
            .collect();
        if !pinned_indices.is_empty() {
            draw_group(ui, "Pinned", &mut last_group);
            for i in pinned_indices {
                self.chat_row(ui, i, ui_sz, 0.0);
            }
        }

        // 2. Folders
        let folders = self.s.folders.clone();
        if !folders.is_empty() {
            draw_group(ui, "Folders", &mut last_group);
            for fname in &folders {
                let collapsed = self.s.collapsed_folders.iter().any(|f| f == fname);
                let in_folder: Vec<usize> = self
                    .chats
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| !c.messages.is_empty() && !c.pinned && c.folder.as_deref() == Some(fname.as_str()))
                    .map(|(i, _)| i)
                    .collect();
                let count = in_folder.len();
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                let hovered = ui.rect_contains_pointer(rect);
                let drop_hover = self.dragging_chat.is_some() && hovered;
                if drop_hover {
                    ui.painter().rect_filled(rect, CornerRadius::same(theme::R), theme::accent_dim());
                    ui.painter().rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
                } else if hovered {
                    ui.painter().rect_filled(rect, CornerRadius::same(theme::R), theme::SURFACE);
                }
                let arrow = if collapsed { icon::RIGHT } else { icon::DOWN };
                ui.painter().text(rect.left_center() + vec2(12.0, 0.0), Align2::CENTER_CENTER, arrow, FontId::proportional(10.0), theme::FAINT);
                ui.painter().text(rect.left_center() + vec2(28.0, 0.0), Align2::CENTER_CENTER, icon::FOLDER, FontId::proportional(13.0), theme::MUTED);
                let label_w = (rect.width() - 62.0).max(20.0);
                let gal = theme::elided(ui, fname, FontId::proportional(ui_sz), if hovered || drop_hover { theme::STRONG } else { theme::TEXT }, label_w);
                ui.painter().galley(egui::pos2(rect.left() + 40.0, rect.center().y - gal.size().y / 2.0), gal, theme::TEXT);
                if count > 0 {
                    ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(small), theme::FAINT);
                }
                if drop_hover && pointer_released {
                    if let Some(cid) = self.dragging_chat.take() {
                        self.acts.push(Act::MoveToFolder(cid, Some(fname.clone())));
                    }
                } else if resp.clicked() {
                    self.acts.push(Act::ToggleFolder(fname.clone()));
                }
                let fname_menu = fname.clone();
                resp.context_menu(|ui| {
                    if ui.button(format!("{}  Rename folder", icon::RENAME)).clicked() {
                        self.acts.push(Act::RenameFolder(fname_menu.clone()));
                    }
                    if ui.button(RichText::new(format!("{}  Delete folder", icon::TRASH)).color(theme::ERR)).clicked() {
                        self.acts.push(Act::DeleteFolder(fname_menu.clone()));
                    }
                });
                if !collapsed {
                    for i in in_folder {
                        self.chat_row(ui, i, ui_sz, 14.0);
                    }
                }
            }
        }

        // Drop zone to unfile a chat currently inside a folder
        if let Some(ref drag_id) = self.dragging_chat.clone() {
            let is_filed = self.idx(drag_id).and_then(|i| self.chats[i].folder.as_ref()).is_some();
            if is_filed {
                ui.add_space(6.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                let hot = ui.rect_contains_pointer(r);
                ui.painter().rect_filled(r, CornerRadius::same(theme::R), if hot { theme::accent_dim() } else { theme::SURFACE });
                ui.painter().rect_stroke(r, CornerRadius::same(theme::R), Stroke::new(1.0, if hot { theme::accent() } else { theme::BORDER_STRONG }), StrokeKind::Inside);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, "Drop here to remove from folder", FontId::proportional(small), if hot { theme::STRONG } else { theme::MUTED });
                if hot && pointer_released {
                    if let Some(cid) = self.dragging_chat.take() {
                        self.acts.push(Act::MoveToFolder(cid, None));
                    }
                }
            }
        }

        // 3. Date-grouped unfiled chats (never show empty draft or temporary chats)
        let unfiled: Vec<(usize, &'static str)> = self
            .chats
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !c.messages.is_empty()
                    && !c.temporary
                    && !c.pinned
                    && c.folder.as_ref().is_none_or(|f| !folders.contains(f))
            })
            .map(|(i, c)| (i, day_group(today, c.updated)))
            .collect();
        for (i, g) in unfiled {
            draw_group(ui, g, &mut last_group);
            self.chat_row(ui, i, ui_sz, 0.0);
        }

        // Draw drag ghost and clear drag state on release
        if let Some(ref drag_id) = self.dragging_chat {
            if let Some(pos) = ui.ctx().pointer_latest_pos() {
                let label = self.idx(drag_id).map(|i| self.chats[i].title.clone()).unwrap_or_default();
                let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("drag-chat")));
                let gal = p.layout_no_wrap(label.chars().take(28).collect(), FontId::proportional(small), theme::STRONG);
                let r = egui::Rect::from_min_size(pos + vec2(12.0, 8.0), gal.size() + vec2(16.0, 10.0));
                p.rect_filled(r, CornerRadius::same(theme::R), theme::RAISED);
                p.rect_stroke(r, CornerRadius::same(theme::R), Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
                p.galley(r.min + vec2(8.0, 5.0), gal, theme::STRONG);
            }
            if pointer_released {
                self.dragging_chat = None;
            }
        }
    }

    fn model_section(&mut self, ui: &mut Ui, info: &server::Info) {
        let (_, ui_sz, small) = self.sizes();
        let prof = self.s.profile().clone();
        let st = info.status;
        let (dot, status_col) = match st {
            Status::Ready => (theme::OK, theme::OK),
            Status::Loading | Status::Stopping => (theme::WARN, theme::WARN),
            Status::Crashed => (theme::ERR, theme::ERR),
            Status::Stopped => (theme::FAINT, theme::MUTED),
        };
        // the status, and a shorter one without the engine for when it doesn't fit
        let (status_text, status_short) = if prof.is_remote {
            let s = format!("Remote · {}", fmt_k(prof.default_ctx));
            (s.clone(), s)
        } else if st == Status::Ready && info.mtp {
            ("Ready · Basalt · DFlash 2".to_string(), "Ready · DFlash 2".to_string())
        } else {
            (format!("{} · Basalt", st.label()), st.label().to_string())
        };
        // this machine's memory: for a local model, or a "remote" one served from here (Ollama, LM Studio…)
        let meters: Vec<(&str, (u64, u64), f32)> = if !prof.is_remote || Self::on_this_machine(&prof.base_url) {
            [("RAM", info.ram, 0.9), ("VRAM", info.vram, 0.96)].into_iter().filter_map(|(name, m, warn)| Some((name, m?, warn))).collect()
        } else {
            vec![]
        };
        // a remote model has no button: it's always ready
        let btn = !prof.is_remote;
        let start = matches!(st, Status::Stopped | Status::Crashed);
        const BTN_H: f32 = 30.0;
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        Frame::new()
            .fill(theme::BG)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(theme::R_BOX)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
                let w = ui.available_width();
                let width_of = |ui: &Ui, text: &str, font: FontId| ui.painter().layout_no_wrap(text.to_string(), font, theme::STRONG).size().x;

                // Header: the name (a menu when there are several profiles) over the status line, and
                // for a local model the Start / Stop button beside them. Start is "▷ Start", "Start" or
                // "▷", the most that fits beside the whole name; Stop is always a square.
                let switchable = self.s.profiles.len() > 1 && (prof.is_remote || !st.running());
                let caret = if switchable { 18.0 } else { 0.0 };
                let name_font = theme::semibold(ui_sz);
                let word_w = width_of(ui, "Start", theme::semibold(small));
                let full_w = (width_of(ui, icon::PLAY, FontId::proportional(small)) + 6.0 + word_w + 24.0).ceil();
                let room = w - width_of(ui, &prof.name, name_font.clone()) - caret - 8.0;
                // (width, shows the icon, shows the word)
                let (btn_w, with_icon, with_word) = if !btn {
                    (0.0, false, false)
                } else if !start {
                    (BTN_H, true, false)
                } else if full_w <= room {
                    (full_w, true, true)
                } else if (word_w + 24.0).ceil() <= room {
                    ((word_w + 24.0).ceil(), false, true)
                } else {
                    (BTN_H, true, false)
                };
                let text_w = w - if btn { btn_w + 8.0 } else { 0.0 };
                let name_g = theme::elided(ui, &prof.name, name_font, theme::STRONG, text_w - caret);
                let status_font = FontId::proportional(small);
                let fits = width_of(ui, &status_text, status_font.clone()) <= text_w - 14.0;
                let status_g = theme::elided(ui, if fits { &status_text } else { &status_short }, status_font, status_col, text_w - 14.0);
                let block_h = name_g.size().y + 4.0 + status_g.size().y;
                let head_h = if btn { block_h.max(BTN_H) } else { block_h };
                let (head, _) = ui.allocate_exact_size(vec2(w, head_h), Sense::hover());
                let top = head.center().y - block_h / 2.0;
                let name_r = egui::Rect::from_min_size(egui::pos2(head.left(), top), name_g.size() + vec2(caret, 0.0));
                if switchable {
                    let resp = ui.interact(name_r.expand2(vec2(6.0, 3.0)), Id::unique("model-card-profiles"), Sense::click());
                    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
                    let hot = resp.hovered() || open;
                    if hot {
                        ui.painter().rect_filled(resp.rect, CornerRadius::same(theme::R), theme::HOVER);
                    }
                    ui.painter().text(
                        egui::pos2(name_r.right() - 7.0, name_r.center().y),
                        Align2::CENTER_CENTER,
                        icon::DOWN,
                        FontId::proportional(12.0),
                        if hot { theme::STRONG } else { theme::MUTED },
                    );
                    let mut sel = self.s.active_profile;
                    egui::Popup::menu(&resp).show(|ui| {
                        ui.set_min_width(resp.rect.width().max(200.0));
                        for (idx, p) in self.s.profiles.iter().enumerate() {
                            ui.selectable_value(&mut sel, idx, &p.name);
                        }
                    });
                    if sel != self.s.active_profile {
                        self.acts.push(Act::SelectProfile(sel));
                    }
                    if !open {
                        resp.on_hover_text(if name_g.elided { format!("{} · switch profile", prof.name) } else { "Switch profile".to_string() });
                    }
                } else if name_g.elided {
                    ui.interact(name_r, Id::unique("model-card-name"), Sense::hover()).on_hover_text(&prof.name);
                }
                let status_tip = match st {
                    Status::Crashed if !prof.is_remote => Some("The model server stopped by itself: the log (Ctrl+L) says why".to_string()),
                    _ if !fits || status_g.elided => Some(status_text.clone()),
                    _ => None,
                };
                ui.painter().galley(name_r.min, name_g, theme::STRONG);
                // the status line: a dot, which pulses while the model loads or stops, then the status
                let sy = name_r.bottom() + 4.0;
                let dot_c = egui::pos2(head.left() + 4.0, sy + status_g.size().y / 2.0 + 0.5);
                let alpha = if matches!(st, Status::Loading | Status::Stopping) {
                    ui.ctx().request_repaint_after(Duration::from_millis(33));
                    let t = ui.ctx().input(|i| i.time);
                    0.4 + 0.6 * (0.5 + 0.5 * (t * std::f64::consts::TAU / 1.6).cos()) as f32
                } else {
                    1.0
                };
                ui.painter().circle_filled(dot_c, 3.5, dot.gamma_multiply(alpha));
                let status_r = egui::Rect::from_min_size(egui::pos2(head.left() + 14.0, sy), status_g.size());
                ui.painter().galley(status_r.min, status_g, status_col);
                if let Some(tip) = status_tip {
                    ui.interact(status_r.union(egui::Rect::from_center_size(dot_c, vec2(8.0, 8.0))), Id::unique("model-card-status"), Sense::hover())
                        .on_hover_text(tip);
                }
                if btn {
                    let r = egui::Rect::from_center_size(egui::pos2(head.right() - btn_w / 2.0, head.center().y), vec2(btn_w, BTN_H));
                    self.card_btn(ui, r, st, small, with_icon, with_word);
                }

                // the context menu: fixed while the model runs; just the size when the rest doesn't fit
                if !prof.is_remote {
                    let running = st.running();
                    let cur = CTX_CHOICES.iter().find(|c| c.0 == if running { info.n_ctx } else { self.ctx_sel });
                    let shown = match cur {
                        Some((_, size, about)) => {
                            let full = format!("{size} context · {about}");
                            if width_of(ui, &full, FontId::proportional(small)) <= w - 52.0 { full } else { format!("{size} context") }
                        }
                        None => format!("{} context", fmt_k(info.n_ctx)),
                    };
                    ui.add_enabled_ui(!running, |ui| {
                        egui::ComboBox::from_id_salt("ctx")
                            .width(w)
                            .truncate()
                            .icon(|ui, rect, vis, _open| {
                                ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::DOWN, FontId::proportional(12.0), vis.fg_stroke.color);
                            })
                            .selected_text(RichText::new(shown).size(small))
                            .show_ui(ui, |ui| {
                                for (v, a, b) in CTX_CHOICES {
                                    ui.selectable_value(&mut self.ctx_sel, v, format!("{a} context · {b}"));
                                }
                            })
                            .response
                            .on_disabled_hover_text("Stop the model to change its context");
                    });
                }

                // RAM and VRAM, side by side
                if !meters.is_empty() {
                    Self::mem_meters(ui, &meters, small);
                }
            });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let size = vec2(((ui.available_width() - 4.0) / 3.0).floor(), 32.0);
            let tools_btn = theme::flat_btn_sized(ui, &format!("{}  Tools", icon::TERMINAL), small, size, true, false)
                .on_hover_text(if platform::WINDOWS { "OpenCode & Aider" } else { "Hermes Agent, OpenCode, DeepSeek Harness & Aider" });
            if tools_btn.clicked() {
                self.tailscale_ip = detect_tailscale_ip();
                self.dialog = Dialog::Tools;
            }
            if theme::flat_btn_sized(ui, &format!("{}  Log", icon::LOG), small, size, true, false).on_hover_text("Server log (Ctrl+L)").clicked() {
                self.dialog = Dialog::Log;
            }
            if theme::flat_btn_sized(ui, &format!("{}  Settings", icon::GEAR), small, size, true, false).on_hover_text("Settings (Ctrl+,)").clicked() {
                self.dialog = Dialog::Settings;
            }
        });
    }

    /// The model card's Start / Stop button in `rect`. Start is tinted, the card's main action while
    /// the model is stopped, and shows its icon, the word "Start" or both. Stop is a quiet square,
    /// greyed out while the model stops.
    fn card_btn(&mut self, ui: &mut Ui, rect: egui::Rect, st: Status, size: f32, with_icon: bool, with_word: bool) {
        let start = matches!(st, Status::Stopped | Status::Crashed);
        let enabled = st != Status::Stopping;
        let resp = ui.interact(rect, Id::unique("model-card-button"), if enabled { Sense::click() } else { Sense::hover() });
        let down = resp.is_pointer_button_down_on();
        let hot = enabled && resp.hovered();
        let (fill, line, fg) = match st {
            _ if start => {
                let (f, l) = if down {
                    (0.14, 0.50)
                } else if hot {
                    (0.28, 0.78)
                } else {
                    (0.18, 0.58)
                };
                (theme::mix(theme::SURFACE, theme::LILAC, f), theme::mix(theme::BORDER_STRONG, theme::LILAC, l), theme::STRONG)
            }
            Status::Stopping => (theme::BG, theme::BORDER, theme::FAINT),
            _ if hot => (if down { theme::RAISED } else { theme::HOVER }, theme::BORDER_STRONG, theme::STRONG),
            _ => (theme::SURFACE, theme::BORDER_STRONG, theme::TEXT),
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(theme::R), fill);
        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
        if start && with_word {
            let ig = with_icon.then(|| p.layout_no_wrap(icon::PLAY.to_string(), FontId::proportional(size), fg));
            let lg = p.layout_no_wrap("Start".to_string(), theme::semibold(size), fg);
            let icon_w = ig.as_ref().map_or(0.0, |g| g.size().x + 6.0);
            let x = rect.center().x - (icon_w + lg.size().x) / 2.0;
            if let Some(ig) = ig {
                p.galley(egui::pos2(x, rect.center().y - ig.size().y / 2.0), ig, fg);
            }
            p.galley(egui::pos2(x + icon_w, rect.center().y - lg.size().y / 2.0), lg, fg);
        } else {
            p.text(rect.center(), Align2::CENTER_CENTER, if start { icon::PLAY } else { icon::SQUARE }, FontId::proportional(size + 1.5), fg);
        }
        let idle = (self.s.idle_unload_mins > 0 && self.server.started_by_panel()).then(|| format!("\nUnloads by itself after {} min idle", self.s.idle_unload_mins));
        let tip = match st {
            _ if start => format!("Start model ({} context)", fmt_k(self.ctx_sel)),
            Status::Loading => "Stop model (it's still loading)".to_string(),
            Status::Stopping => "Stopping the model…".to_string(),
            _ => format!("Stop model: frees its RAM and VRAM{}", idle.unwrap_or_default()),
        };
        if resp.on_hover_text(tip).clicked() {
            self.acts.push(if start { Act::StartModel } else { Act::StopModel });
        }
    }

    /// The model card's memory meters, each a name and the amount in use over a 4px bar: side by
    /// side, with the totals when there's room, else one per row. The tooltip always gives the
    /// totals. A bar turns amber once it is fuller than its `warn` fraction.
    fn mem_meters(ui: &mut Ui, meters: &[(&str, (u64, u64), f32)], small: f32) {
        let gb = |mib: u64| format!("{:.1}", mib as f64 / 1024.0);
        let amount = |(used, total): (u64, u64), totals: bool| if totals { format!("{} / {} GB", gb(used), gb(total)) } else { format!("{} GB", gb(used)) };
        let font = FontId::proportional(small);
        let text_w = |ui: &Ui, t: &str| ui.painter().layout_no_wrap(t.to_string(), font.clone(), theme::MUTED).size().x;
        let fit = |ui: &Ui, col_w: f32, totals: bool| meters.iter().all(|(name, m, _)| text_w(ui, name) + 8.0 + text_w(ui, &amount(*m, totals)) <= col_w);
        let (w, gap) = (ui.available_width(), 16.0);
        let half = ((w - gap) / 2.0).floor();
        let (per_row, col_w) = if meters.len() > 1 && fit(ui, half, false) { (meters.len(), half) } else { (1, w) };
        let totals = fit(ui, col_w, true);
        let text_h = ui.painter().layout_no_wrap("RAM".into(), font.clone(), theme::FAINT).size().y;
        ui.spacing_mut().item_spacing.y = 10.0;
        for row in meters.chunks(per_row) {
            let (row_r, _) = ui.allocate_exact_size(vec2(w, text_h + 6.0 + 4.0), Sense::hover());
            for (i, (name, (used, total), warn)) in row.iter().enumerate() {
                let r = egui::Rect::from_min_size(egui::pos2(row_r.left() + i as f32 * (col_w + gap), row_r.top()), vec2(col_w, row_r.height()));
                let p = ui.painter();
                p.text(r.left_top(), Align2::LEFT_TOP, *name, font.clone(), theme::FAINT);
                p.text(r.right_top(), Align2::RIGHT_TOP, amount((*used, *total), totals), font.clone(), theme::MUTED);
                let frac = (*used as f32 / (*total).max(1) as f32).clamp(0.0, 1.0);
                let track = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 4.0), r.right_bottom());
                p.rect_filled(track, 2.0, theme::RAISED);
                let mut fill = track;
                fill.set_width((track.width() * frac).max(4.0));
                p.rect_filled(fill, 2.0, if frac > *warn { theme::WARN } else { theme::LILAC });
                ui.interact(r, Id::unique(("model-card-meter", *name)), Sense::hover())
                    .on_hover_text(format!("{name}: {} of {} GB in use · {} GB free", gb(*used), gb(*total), gb(total.saturating_sub(*used))));
            }
        }
    }

    /// `url` is served from this machine (a loopback address), so its model uses this machine's memory.
    fn on_this_machine(url: &str) -> bool {
        let Ok(uri) = url.trim().parse::<ureq::http::Uri>() else { return false };
        let host = uri.host().unwrap_or_default().trim_start_matches('[').trim_end_matches(']');
        host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let (_, ui_sz, small) = self.sizes();
        let chat = self.chat();
        let temp = chat.temporary;
        let title = if temp {
            "Temporary chat".to_string()
        } else if chat.messages.is_empty() {
            "New chat".to_string()
        } else {
            chat.title.clone()
        };
        let id = chat.id.clone();
        let has = !chat.messages.is_empty();
        let pinned = chat.pinned;
        let used = chat.ctx_tokens;
        let compacted = chat.compact.is_some();
        let has_sys = !chat.system.trim().is_empty();
        let draft_toks = self.draft_tokens();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !self.s.sidebar_open {
                if Self::icon_btn(ui, icon::SIDEBAR, "Show sidebar (Ctrl+B)").clicked() {
                    self.s.sidebar_open = true;
                    self.save_settings();
                }
                ui.add_space(4.0);
            }
            let t = ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz)).color(theme::STRONG)).truncate().sense(Sense::click()));
            if has && !temp && t.on_hover_text("Rename").clicked() {
                self.acts.push(Act::Rename(id.clone()));
            }
            if temp {
                ui.add_space(4.0);
                ui.add(Label::new(RichText::new("not saved").size(small).color(theme::WARN)).selectable(false));
                if has && theme::flat_btn(ui, "Save", small, 22.0, true, false).on_hover_text("Save this temporary chat to history").clicked() {
                    self.acts.push(Act::PromoteTemp);
                }
            }
            if has_sys {
                if theme::flat_btn(ui, &format!("{}  Custom", icon::NOTE), small, 22.0, true, false)
                    .on_hover_text("This chat has custom instructions — click to edit")
                    .clicked()
                {
                    self.acts.push(Act::Instructions(id.clone()));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = Self::icon_btn(ui, icon::MORE, "More");
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(210.0);
                    if ui.button(format!("{}  Temporary chat (Ctrl+Shift+N)", icon::PLUS)).clicked() {
                        self.acts.push(Act::NewTempChat);
                    }
                    if ui.button(format!("{}  Side-by-side compare…", icon::COMPACT)).clicked() {
                        self.acts.push(Act::OpenCompare);
                    }
                    ui.separator();
                    if has && !temp && ui.button(if pinned { "★  Unpin chat" } else { "☆  Pin chat" }).clicked() {
                        self.acts.push(Act::TogglePin(id.clone()));
                    }
                    if has {
                        let cur_folder = self.idx(&id).and_then(|i| self.chats[i].folder.clone());
                        let folders = self.s.folders.clone();
                        ui.menu_button(format!("{}  Move to folder", icon::FOLDER), |ui| {
                            for fname in &folders {
                                let is_in = cur_folder.as_deref() == Some(fname.as_str());
                                let lbl = if is_in { format!("{}  {fname}", icon::CHECK) } else { fname.clone() };
                                if ui.button(lbl).clicked() {
                                    self.acts.push(Act::MoveToFolder(id.clone(), Some(fname.clone())));
                                    ui.close();
                                }
                            }
                            if cur_folder.is_some() {
                                if !folders.is_empty() {
                                    ui.separator();
                                }
                                if ui.button("Remove from folder").clicked() {
                                    self.acts.push(Act::MoveToFolder(id.clone(), None));
                                    ui.close();
                                }
                            }
                            if !folders.is_empty() || cur_folder.is_some() {
                                ui.separator();
                            }
                            if ui.button(format!("{}  New folder…", icon::PLUS)).clicked() {
                                self.acts.push(Act::NewFolder(Some(id.clone())));
                                ui.close();
                            }
                        });
                    }
                    if ui.add_enabled(has, egui::Button::new(format!("{}  Rename", icon::RENAME))).clicked() {
                        self.acts.push(Act::Rename(id.clone()));
                    }
                    if ui.add_enabled(has, egui::Button::new(format!("{}  Generate title", icon::BULB))).clicked() {
                        self.acts.push(Act::GenTitle(id.clone()));
                    }
                    if ui.button(format!("{}  Chat instructions…", icon::NOTE)).clicked() {
                        self.acts.push(Act::Instructions(id.clone()));
                    }
                    if ui.button(format!("{}  Memory…", memory_ui::BRAIN)).clicked() {
                        self.acts.push(Act::OpenMemory);
                    }
                    if !self.s.presets.is_empty() {
                        ui.menu_button(format!("{}  Apply preset", icon::NOTE), |ui| {
                            for p in &self.s.presets {
                                if ui.button(&p.name).clicked() {
                                    self.acts.push(Act::ApplyPreset(id.clone(), p.prompt.clone()));
                                    ui.close();
                                }
                            }
                        });
                    }
                    if ui.add_enabled(has, egui::Button::new(format!("{}  Export Markdown…", icon::EXPORT))).clicked() {
                        self.acts.push(Act::Export(id.clone()));
                    }
                    ui.separator();
                    if ui.button(format!("{}  Models & endpoints…", icon::GEAR)).clicked() {
                        self.dialog = Dialog::Models { selected: self.s.active_profile };
                    }
                    ui.separator();
                    if ui.add_enabled(has, egui::Button::new(RichText::new(format!("{}  Delete chat", icon::TRASH)).color(theme::ERR))).clicked() {
                        self.acts.push(Act::Delete(id.clone()));
                    }
                });
                if has {
                    if Self::icon_btn(ui, icon::SEARCH, "Find in chat (Ctrl+F)").clicked() {
                        self.chat_search_open = !self.chat_search_open;
                        if self.chat_search_open {
                            self.chat_search_focus = true;
                        } else {
                            self.chat_search.clear();
                        }
                    }
                }
                let can_compact = has && !self.busy() && self.server.info().status == Status::Ready;
                let label = if self.compacting.is_some() { "Compacting…".to_string() } else { format!("{}  Compact", icon::COMPACT) };
                if theme::flat_btn(ui, &label, small, 28.0, can_compact, false)
                    .on_hover_text("Summarize the conversation so far to free up context")
                    .clicked()
                {
                    self.acts.push(Act::Compact);
                }
                let n = self.n_ctx();
                let total_est = used + draft_toks;
                let frac = (total_est as f32 / n as f32).clamp(0.0, 1.0);
                let col = if frac > 0.95 {
                    theme::ERR
                } else if frac * 100.0 > self.s.compact_at as f32 {
                    theme::WARN
                } else {
                    theme::MUTED
                };
                ui.add_space(8.0);
                let tip = format!(
                    "Context used by this chat: {used} of {n} tokens{}{}",
                    if draft_toks > 0 { format!(" (+~{draft_toks} in draft)") } else { String::new() },
                    if compacted { " (compacted)" } else { "" }
                );
                let meter_txt = if draft_toks >= 50 {
                    format!("{} (+{}) / {}", fmt_k(used), fmt_k(draft_toks), fmt_k(n))
                } else {
                    format!("{} / {}", fmt_k(used), fmt_k(n))
                };
                ui.add(Label::new(RichText::new(meter_txt).size(small).color(theme::MUTED)).selectable(false))
                    .on_hover_text(&tip);
                ui.add_space(4.0);
                let (r, resp) = ui.allocate_exact_size(vec2(56.0, 4.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, theme::BORDER_STRONG);
                let mut fr = r;
                fr.set_width((r.width() * frac).max(if total_est > 0 { 3.0 } else { 0.0 }));
                ui.painter().rect_filled(fr, 2.0, col);
                resp.on_hover_text(tip);
            });
        });
    }

    fn in_chat_search_bar(&mut self, ui: &mut Ui) {
        let (_, ui_sz, small) = self.sizes();
        let q = self.chat_search.trim().to_lowercase();
        let ci = self.idx(&self.cur).unwrap_or(0);
        let hits: Vec<usize> = if q.is_empty() {
            vec![]
        } else {
            self.chats[ci]
                .messages
                .iter()
                .enumerate()
                .filter(|(_, m)| m.content.to_lowercase().contains(&q) || m.reasoning.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .collect()
        };
        if !hits.is_empty() && self.chat_search_hit >= hits.len() {
            self.chat_search_hit = 0;
        }
        Frame::new()
            .fill(theme::SURFACE)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .inner_margin(Margin::symmetric(16, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Label::new(RichText::new(icon::SEARCH).size(ui_sz).color(theme::FAINT)).selectable(false));
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.chat_search)
                            .hint_text(RichText::new("Find in conversation…").color(theme::FAINT))
                            .desired_width(240.0),
                    );
                    if self.chat_search_focus {
                        r.request_focus();
                        self.chat_search_focus = false;
                    }
                    if r.changed() && !hits.is_empty() {
                        self.chat_search_hit = 0;
                        self.scroll_to_msg = Some(hits[0]);
                    }
                    if r.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !hits.is_empty() {
                        self.chat_search_hit = (self.chat_search_hit + 1) % hits.len();
                        self.scroll_to_msg = Some(hits[self.chat_search_hit]);
                    }
                    if !q.is_empty() {
                        let lbl = if hits.is_empty() {
                            "0 matches".to_string()
                        } else {
                            format!("{} / {} messages", self.chat_search_hit + 1, hits.len())
                        };
                        ui.add(Label::new(RichText::new(lbl).size(small).color(theme::MUTED)).selectable(false));
                        if theme::flat_btn(ui, "‹", small, 22.0, !hits.is_empty(), false).on_hover_text("Previous match").clicked() {
                            self.chat_search_hit = if self.chat_search_hit == 0 { hits.len() - 1 } else { self.chat_search_hit - 1 };
                            self.scroll_to_msg = Some(hits[self.chat_search_hit]);
                        }
                        if theme::flat_btn(ui, "›", small, 22.0, !hits.is_empty(), false).on_hover_text("Next match").clicked() {
                            self.chat_search_hit = (self.chat_search_hit + 1) % hits.len();
                            self.scroll_to_msg = Some(hits[self.chat_search_hit]);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_btn(ui, icon::CLOSE, 22.0).on_hover_text("Close (Esc)").clicked() {
                            self.chat_search_open = false;
                            self.chat_search.clear();
                        }
                    });
                });
            });
    }

    fn empty_state(&mut self, ui: &mut Ui) {
        let (body, ui_sz, small) = self.sizes();
        let info = self.server.info();
        let st = info.status;
        let prof = self.s.profile().clone();
        let block = 600.0_f32.min(ui.available_width() - 56.0);
        let pad = ((ui.available_width() - block) / 2.0).max(0.0);
        ui.add_space((ui.available_height() * 0.16).max(28.0));
        ui.horizontal_top(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(block);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.add(Label::new(RichText::new(&prof.name).font(theme::semibold(body + 8.0)).color(theme::STRONG)).selectable(false));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let dot_col = match st {
                        Status::Ready => theme::OK,
                        Status::Loading | Status::Stopping => theme::WARN,
                        Status::Crashed => theme::ERR,
                        Status::Stopped => theme::FAINT,
                    };
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, dot_col);
                    let sub = if prof.is_remote {
                        format!("Remote · {} context · {}", fmt_k(info.n_ctx), prof.base_url)
                    } else {
                        match st {
                            Status::Ready => format!("Ready · {} context · Basalt local engine", fmt_k(info.n_ctx)),
                            Status::Loading => "Loading weights into VRAM & RAM…".to_string(),
                            Status::Stopping => "Stopping local engine…".to_string(),
                            Status::Crashed => "Stopped unexpectedly — check Log or restart.".to_string(),
                            Status::Stopped => format!("Stopped · {} context · Start below or send a message", fmt_k(info.n_ctx)),
                        }
                    };
                    ui.add(Label::new(RichText::new(sub).size(ui_sz).color(theme::MUTED)).wrap().selectable(false));
                });
                if !prof.is_remote && matches!(st, Status::Stopped | Status::Crashed) {
                    ui.add_space(6.0);
                    if theme::tinted_btn(ui, &format!("{}  Start model", icon::PLAY), theme::LILAC, ui_sz, vec2(146.0, 34.0), true).clicked() {
                        self.acts.push(Act::StartModel);
                    }
                }
                ui.add_space(20.0);
                let prompts = [
                    (icon::TERMINAL, "Write code", "Generate a clean script or feature", "Write a Python script that "),
                    (icon::WARNING, "Debug an error", "Paste a stack trace for a fast fix", "Explain this error and how to fix it:\n\n"),
                    (icon::SEARCH, "Review code", "Spot bugs, edge cases, and refactors", "Review this code for bugs and improvements:\n\n"),
                    (icon::BULB, "Brainstorm", "Explore architecture or ideas", "Give me 10 ideas for "),
                ];
                let gap = 10.0;
                let card_w = ((block - gap) / 2.0).floor();
                for row in prompts.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (ic, title, desc, prompt) in row {
                            let (rect, resp) = ui.allocate_exact_size(vec2(card_w, 66.0), Sense::click());
                            let hot = resp.hovered();
                            let fill = if hot { theme::SURFACE } else { theme::mix(theme::BG, theme::SURFACE, 0.55) };
                            let stroke = if hot { theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.55) } else { theme::BORDER };
                            let p = ui.painter();
                            p.rect_filled(rect, CornerRadius::same(theme::R), fill);
                            p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, stroke), StrokeKind::Inside);
                            p.text(
                                rect.min + vec2(14.0, 15.0),
                                Align2::LEFT_TOP,
                                format!("{ic}  {title}"),
                                theme::semibold(ui_sz),
                                if hot { theme::STRONG } else { theme::TEXT },
                            );
                            p.text(
                                rect.min + vec2(14.0, 38.0),
                                Align2::LEFT_TOP,
                                *desc,
                                FontId::proportional(small),
                                theme::MUTED,
                            );
                            if resp.clicked() {
                                self.acts.push(Act::Prompt((*prompt).to_string()));
                            }
                        }
                    });
                    ui.add_space(2.0);
                }
                ui.add_space(16.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
                    let send_k = if self.s.enter_sends { "Enter" } else { "Ctrl+Enter" };
                    for (k, lbl) in [(send_k, "Send"), ("Ctrl+N", "New chat"), ("Ctrl+K", "Search"), ("Ctrl+B", "Sidebar"), ("Esc", "Stop")] {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            theme::keycap(ui, k, small - 0.5);
                            ui.add(Label::new(RichText::new(lbl).size(small).color(theme::FAINT)).selectable(false));
                        });
                    }
                });
                ui.add_space(16.0);
                ui.add(
                    Label::new(RichText::new("Attach files, images or PDFs with the paperclip, or paste or drop them here.").size(small).color(theme::FAINT))
                        .selectable(false),
                );
            });
        });
    }

    fn messages(&mut self, ui: &mut Ui) {
        let ci = self.idx(&self.cur).unwrap_or(0);
        if self.chats[ci].messages.is_empty() {
            self.not_at_bottom = false;
            self.empty_state(ui);
            return;
        }
        let sizes = self.sizes();
        let busy = self.busy();
        let cur_id = self.cur.clone();
        let live_here = self
            .live
            .as_ref()
            .filter(|l| l.chat_id == cur_id)
            .map(|l| (l.t0, l.t_answer, l.thinking, l.speed, l.streamed_chars));
        let jump = std::mem::take(&mut self.scroll_bottom);
        let scroll_target = self.scroll_to_msg.take();
        self.md.highlight = if self.chat_search_open { self.chat_search.clone() } else { String::new() };

        // Split borrows: zero cloning of Chat / Messages per frame
        let chat = &self.chats[ci];
        let md = &mut self.md;
        md.arts.begin(chat, live_here.is_some());
        let textures = &mut self.textures;
        let acts = &mut self.acts;
        let open_thoughts = &self.open_thoughts;
        let memory_on = self.s.memory;

        let n = chat.messages.len();
        let scroll = egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true);
        let out = scroll.id_salt(("msgs", &chat.id)).show(ui, |ui| {
            let avail = ui.available_width();
            let w = (avail - 48.0).min(COLUMN);
            let pad = ((avail - w) / 2.0).max(0.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(24.0);
            for (i, m) in chat.messages.iter().enumerate() {
                if let Some(c) = &chat.compact {
                    if c.upto == i {
                        Self::compact_divider(ui, pad, w, &c.summary, sizes.2, acts);
                    }
                }
                let resp = ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        if m.role == "user" {
                            Self::user_msg(ui, i, m, i == n - 1, sizes, busy, textures, acts);
                        } else {
                            let live = if i == n - 1 { live_here } else { None };
                            Self::assistant_msg(ui, &cur_id, i, m, live, i == n - 1, sizes, busy, md, open_thoughts, acts);
                        }
                        if let Some(f) = memory_ui::remembered(ui, &m.remembered, sizes.2, m.role == "user", memory_on) {
                            acts.push(Act::Forget(i, f));
                        }
                    });
                });
                if scroll_target == Some(i) {
                    resp.response.scroll_to_me(Some(Align::Center));
                }
                ui.add_space(20.0);
            }
            if let Some(c) = &chat.compact {
                if c.upto >= n {
                    Self::compact_divider(ui, pad, w, &c.summary, sizes.2, acts);
                }
            }
            ui.add_space(16.0);
            if jump {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
        });
        let max_scroll = (out.content_size.y - out.inner_rect.height()).max(0.0);
        self.not_at_bottom = max_scroll > 40.0 && (max_scroll - out.state.clamped_offset().y) > 80.0;
    }

    fn compact_divider(ui: &mut Ui, pad: f32, w: f32, summary: &str, small: f32, acts: &mut Vec<Act>) {
        ui.horizontal(|ui| {
            ui.add_space(pad);
            let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let p = ui.painter();
            let col = if resp.hovered() { theme::TEXT } else { theme::FAINT };
            let galley = p.layout_no_wrap(format!("{}  Earlier messages compacted · View summary", icon::COMPACT), FontId::proportional(small), col);
            let gw = galley.size().x + 24.0;
            let y = r.center().y.round() + 0.5;
            p.line_segment([egui::pos2(r.left(), y), egui::pos2(r.center().x - gw / 2.0, y)], Stroke::new(1.0, theme::BORDER));
            p.line_segment([egui::pos2(r.center().x + gw / 2.0, y), egui::pos2(r.right(), y)], Stroke::new(1.0, theme::BORDER));
            p.galley(r.center() - galley.size() / 2.0, galley, col);
            if resp.clicked() {
                acts.push(Act::OpenSummary(summary.to_string()));
            }
        });
        ui.add_space(16.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn user_msg(
        ui: &mut Ui,
        i: usize,
        m: &Message,
        last: bool,
        sizes: (f32, f32, f32),
        busy: bool,
        textures: &mut TexCache,
        acts: &mut Vec<Act>,
    ) {
        let (body, _, small) = sizes;
        let w = ui.available_width();
        let top = ui.cursor().top();
        for a in &m.attachments {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| att_chip(ui, a, None, sizes, textures, acts));
        }
        if !m.content.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let max = w * 0.8 - 28.0;
                let g = ui.painter().layout(m.content.clone(), FontId::proportional(body), theme::TEXT, max);
                let tw = (g.size().x + 1.0).ceil().min(max);
                Frame::new()
                    .fill(theme::mix(theme::SURFACE, theme::LILAC, 0.14))
                    .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.32)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                    ui.set_width(tw);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.add(Label::new(RichText::new(&m.content).size(body).color(theme::STRONG)).wrap().selectable(true));
                    });
                });
            });
        }
        let rect = egui::Rect::from_min_max(egui::pos2(ui.min_rect().left(), top), egui::pos2(ui.min_rect().right(), ui.cursor().top() + 28.0));
        let has_branches = m.siblings.len() > 1;
        // the chat ends on this message with no reply (e.g. its compaction was stopped): offer one
        let unanswered = last && !busy;
        let show = (ui.rect_contains_pointer(rect) && !busy) || has_branches || unanswered;
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 24.0), Layout::right_to_left(Align::Center), |ui| {
            ui.set_height(24.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            if show {
                if unanswered && theme::icon_btn(ui, icon::RETRY, 24.0).on_hover_text("Get a reply to this message").clicked() {
                    acts.push(Act::ReplyToLast);
                }
                if !busy {
                    if theme::icon_btn(ui, icon::COPY, 24.0).on_hover_text("Copy").clicked() {
                        acts.push(Act::Copy(m.content.clone()));
                    }
                    if !m.content.trim().is_empty() && theme::icon_btn(ui, memory_ui::BRAIN, 24.0).on_hover_text("Remember this").clicked() {
                        acts.push(Act::Remember(i));
                    }
                    if theme::icon_btn(ui, icon::EDIT, 24.0).on_hover_text("Edit and branch").clicked() {
                        acts.push(Act::Edit(i));
                    }
                }
                if has_branches {
                    branch_switcher(ui, i, m, small, busy, acts);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn assistant_msg(
        ui: &mut Ui,
        chat_id: &str,
        i: usize,
        m: &Message,
        live: Option<(Instant, Option<Instant>, bool, Option<f64>, usize)>,
        last: bool,
        sizes: (f32, f32, f32),
        busy: bool,
        md: &mut Md,
        open_thoughts: &HashSet<(String, usize)>,
        acts: &mut Vec<Act>,
    ) {
        let (body, _, small) = sizes;
        let top = ui.cursor().top();
        let streaming = live.is_some();
        let live_thinking = live.is_some_and(|l| l.2);
        if !m.reasoning.is_empty() || (streaming && m.content.is_empty() && live_thinking) {
            let open = open_thoughts.contains(&(chat_id.to_string(), i));
            let thinking_now = streaming && live.is_some_and(|l| l.1.is_none());
            let head = if thinking_now {
                let secs = live.map(|l| l.0.elapsed().as_secs()).unwrap_or(0);
                format!("Thinking… {secs}s")
            } else {
                let s = m.think_secs.unwrap_or(0.0).max(1.0);
                format!("Thought for {s:.0} second{}", if s < 1.5 { "" } else { "s" })
            };
            let font = FontId::proportional(body - 1.5);
            ui.horizontal(|ui| {
                let g = ui.painter().layout_no_wrap(head, font.clone(), theme::MUTED);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 22.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let col = if resp.hovered() { theme::TEXT } else { theme::MUTED };
                ui.painter().text(r.left_center() + vec2(5.0, 0.0), Align2::CENTER_CENTER, if open { icon::DOWN } else { icon::RIGHT }, FontId::proportional(small), theme::FAINT);
                ui.painter().galley(egui::pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, col);
                if resp.clicked() {
                    acts.push(Act::ToggleThought(i));
                }
                if open && !m.reasoning.is_empty() {
                    if theme::icon_btn(ui, icon::COPY, 20.0).on_hover_text("Copy reasoning").clicked() {
                        acts.push(Act::Copy(m.reasoning.trim().to_string()));
                    }
                }
            });
            if open && !m.reasoning.is_empty() {
                let resp = Frame::new().inner_margin(Margin { left: 18, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
                    let mut job = egui::text::LayoutJob::single_section(
                        m.reasoning.trim().to_string(),
                        egui::text::TextFormat { font_id: font, color: theme::MUTED, line_height: Some((body - 1.5) * 1.5), ..Default::default() },
                    );
                    job.wrap.max_width = ui.available_width();
                    ui.add(Label::new(job).selectable(true));
                });
                let r = resp.response.rect;
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min + vec2(4.0, 0.0), vec2(2.0, r.height())), 1.0, theme::BORDER_STRONG);
            }
            ui.add_space(4.0);
        }
        if !m.content.is_empty() {
            artifact_ui::reply(ui, md, i, &m.content);
        } else if streaming && !live_thinking {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(13.0).color(theme::MUTED));
                ui.label(RichText::new("Working…").size(body - 1.5).color(theme::MUTED));
            });
        }
        if let Some((t0, _, _, speed, chars)) = live {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            let elapsed = t0.elapsed().as_secs_f64();
            if elapsed >= 0.5 && chars > 0 {
                let est_tps = speed.unwrap_or_else(|| (chars as f64 / 3.8) / elapsed.max(0.1));
                ui.add_space(2.0);
                ui.add(
                    Label::new(RichText::new(format!("{elapsed:.1}s · ~{est_tps:.0} tok/s")).size(small).color(theme::FAINT))
                        .selectable(false),
                );
            }
        }
        if let Some(e) = &m.error {
            Frame::new()
                .fill(theme::mix(theme::BG, theme::ERR, 0.10))
                .stroke(Stroke::new(1.0, theme::mix(theme::BG, theme::ERR, 0.35)))
                .corner_radius(theme::R)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.label(RichText::new(format!("{}  {e}", icon::WARNING)).size(body - 1.5).color(theme::ERR));
                });
        }
        let rect = egui::Rect::from_min_max(egui::pos2(ui.min_rect().left(), top), egui::pos2(ui.min_rect().right(), ui.cursor().top() + 28.0));
        let has_branches = m.siblings.len() > 1;
        let show = !streaming && (last || has_branches || ui.rect_contains_pointer(rect));
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.set_height(24.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            if show {
                ui.add_space(-5.0);
                if theme::icon_btn(ui, icon::COPY, 24.0).on_hover_text("Copy").clicked() {
                    acts.push(Act::Copy(md.arts.copy_text(i, &m.content)));
                }
                if !m.content.trim().is_empty() && theme::icon_btn(ui, memory_ui::BRAIN, 24.0).on_hover_text("Remember this").clicked() {
                    acts.push(Act::Remember(i));
                }
                if !busy && theme::icon_btn(ui, icon::RETRY, 24.0).on_hover_text("Retry (keeps previous version)").clicked() {
                    acts.push(Act::Retry(i));
                }
                if has_branches {
                    branch_switcher(ui, i, m, small, busy, acts);
                }
                let mut meta = vec![];
                if m.stopped {
                    meta.push("Stopped".to_string());
                }
                if let Some(t) = m.tps {
                    meta.push(format!("{t:.0} tokens/s"));
                }
                if !meta.is_empty() {
                    ui.add_space(6.0);
                    ui.add(Label::new(RichText::new(meta.join(" · ")).size(small).color(theme::FAINT)).selectable(false));
                }
            }
        });
    }

    fn send_btn(ui: &mut Ui, live: bool, enabled: bool) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), if enabled { Sense::click() } else { Sense::hover() });
        let hot = enabled && resp.hovered();
        let (fill, line, fg) = if !enabled {
            (theme::RAISED, theme::BORDER_STRONG, theme::FAINT)
        } else if live {
            (
                theme::mix(theme::SURFACE, theme::ERR, if hot { 0.30 } else { 0.18 }),
                theme::mix(theme::BORDER_STRONG, theme::ERR, 0.70),
                theme::ERR,
            )
        } else {
            (
                theme::mix(theme::SURFACE, theme::LILAC, if hot { 0.34 } else { 0.22 }),
                theme::mix(theme::BORDER_STRONG, theme::LILAC, if hot { 0.85 } else { 0.62 }),
                theme::STRONG,
            )
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(theme::R), fill);
        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
        p.text(rect.center(), Align2::CENTER_CENTER, if live { icon::STOP } else { icon::UP }, FontId::proportional(15.0), fg);
        resp
    }

    fn composer(&mut self, ui: &mut Ui) {
        let sizes = self.sizes();
        let (body, ui_sz, small) = sizes;
        let avail = ui.available_width();
        let w = (avail - 48.0).min(COLUMN);
        let pad = ((avail - w) / 2.0).max(0.0);
        let status = self.server.info().status;
        let busy = self.busy();
        let enter_sends = self.s.enter_sends;
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 4.0;
                if let Some(cmp) = &self.compacting {
                    let secs = cmp.t0.elapsed().as_secs();
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                    Frame::new()
                        .fill(theme::mix(theme::SURFACE, theme::accent(), 0.14))
                        .stroke(Stroke::new(1.0, theme::mix(theme::SURFACE, theme::accent(), 0.45)))
                        .corner_radius(theme::R)
                        .inner_margin(Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(13.0).color(theme::accent()));
                                ui.add(
                                    Label::new(
                                        RichText::new(format!("Compacting conversation… {secs}s — summarizing earlier messages"))
                                            .size(small)
                                            .color(theme::STRONG),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend)
                                    .selectable(false),
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
                if self.edit_index.is_some() {
                    ui.horizontal(|ui| {
                        ui.add(Label::new(RichText::new(format!("{}  Editing — sending creates a new branch here (previous branch is kept)", icon::EDIT)).size(small).color(theme::WARN)).selectable(false));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::flat_btn(ui, "Cancel", small, 22.0, true, false).clicked() {
                                self.edit_index = None;
                                self.input.clear();
                                self.pending.clear();
                            }
                        });
                    });
                }
                // @file context picker popup above the composer
                let at_match = at_query(&self.input).map(|(pos, q)| (pos, q.to_string()));
                if at_match.is_none() {
                    self.at_dismissed_len = None;
                }
                let mut at_active = false;
                if let Some((at_pos, ref q)) = at_match {
                    if self.at_dismissed_len != Some(self.input.len()) {
                        let need_scan = self.at_files_scanned.is_none_or(|t| t.elapsed().as_secs() > 15);
                        if need_scan && self.at_files_rx.is_none() {
                            let roots = self.s.recent.clone();
                            let ctx = self.ctx.clone();
                            let (tx, rx) = channel();
                            std::thread::spawn(move || {
                                let _ = tx.send(scan_project_files(&roots));
                                ctx.request_repaint();
                            });
                            self.at_files_rx = Some(rx);
                        }
                        let ql = q.to_lowercase();
                        let hits: Vec<(String, PathBuf)> = self
                            .at_files
                            .iter()
                            .filter(|(lbl, _)| ql.is_empty() || lbl.to_lowercase().contains(&ql))
                            .take(8)
                            .cloned()
                            .collect();
                        if !hits.is_empty() {
                            at_active = true;
                            let pick_first = ui.input(|i| i.key_pressed(Key::Tab));
                            let dismiss = ui.input(|i| i.key_pressed(Key::Escape));
                            if dismiss {
                                self.at_dismissed_len = Some(self.input.len());
                            } else {
                                let mut picked: Option<PathBuf> = if pick_first { Some(hits[0].1.clone()) } else { None };
                                Frame::new()
                                    .fill(theme::RAISED)
                                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                                    .corner_radius(theme::R_BOX)
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.add(Label::new(RichText::new("Attach file (Tab or click · Esc to close)").size(small).color(theme::FAINT)).selectable(false));
                                        for (lbl, path) in &hits {
                                            if theme::flat_btn(ui, &format!("{}  {lbl}", icon::FILE), small, 22.0, true, false).clicked() {
                                                picked = Some(path.clone());
                                            }
                                        }
                                    });
                                if let Some(p) = picked {
                                    self.input.truncate(at_pos);
                                    self.add_paths(vec![p]);
                                    self.focus_input = true;
                                }
                            }
                        }
                    }
                }
                let focused_id = composer_id();
                let has_focus = ui.ctx().memory(|m| m.has_focus(focused_id));
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(
                        if has_focus { 1.5 } else { 1.0 },
                        if has_focus { theme::mix(theme::BORDER_FOCUS, theme::accent(), 0.55) } else { theme::BORDER_STRONG },
                    ))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin { left: 16, right: 12, top: 14, bottom: 10 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.0;
                        if !self.pending.is_empty() {
                            let pending = &self.pending;
                            let textures = &mut self.textures;
                            let acts = &mut self.acts;
                            ui.horizontal_wrapped(|ui| {
                                for (i, a) in pending.iter().enumerate() {
                                    att_chip(ui, a, Some(i), sizes, textures, acts);
                                }
                            });
                        }
                        let hint = match status {
                            Status::Ready => "Ask anything (type @ to attach project files)",
                            Status::Loading => "The model is loading…",
                            _ if self.s.auto_start => "Ask anything — model will start automatically",
                            _ => "Start the model to chat",
                        };
                        egui::ScrollArea::vertical().max_height(240.0).id_salt("composer-scroll").show(ui, |ui| {
                            let ret_key = if enter_sends {
                                Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                            } else {
                                Some(KeyboardShortcut::new(Modifiers::NONE, Key::Enter))
                            };
                            let te = egui::TextEdit::multiline(&mut self.input)
                                .id(focused_id)
                                .frame(Frame::new())
                                .margin(Margin::symmetric(2, 2))
                                .hint_text(RichText::new(hint).color(theme::FAINT))
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(body))
                                .return_key(ret_key);
                            let r = ui.add(te);
                            if self.focus_input {
                                r.request_focus();
                                self.focus_input = false;
                            }
                            // (pasted images and files are taken in `raw_input_hook`, before this frame)
                            if r.has_focus() {
                                let (do_send, up_empty) = ui.input(|i| {
                                    let do_send = if enter_sends {
                                        i.key_pressed(Key::Enter) && !i.modifiers.shift
                                    } else {
                                        i.key_pressed(Key::Enter) && i.modifiers.command
                                    };
                                    let up_empty = i.key_pressed(Key::ArrowUp) && self.input.is_empty() && self.edit_index.is_none();
                                    (do_send, up_empty)
                                });
                                if do_send && !at_active {
                                    if self.input.ends_with('\n') {
                                        self.input.pop();
                                    }
                                    self.acts.push(Act::Send);
                                } else if up_empty && !busy {
                                    if let Some(last_u) = self.chat().messages.iter().rposition(|m| m.role == "user") {
                                        self.acts.push(Act::Edit(last_u));
                                    }
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.add_space(-4.0);
                            if Self::icon_btn(ui, icon::CLIP, "Attach files, images or PDFs (or paste / drop them)").clicked() {
                                self.acts.push(Act::Attach);
                            }
                            let level = Effort::effective(self.s.thinking, self.s.think_effort);
                            let tip = "Thinking effort: higher is slower, but better on hard problems";
                            let about = "How long the model thinks before it answers.";
                            if let Some(e) = effort::pill(ui, "chat", level, effort::Look::Flat, (ui_sz, small), tip, about) {
                                e.pick(&mut self.s.thinking, &mut self.s.think_effort);
                                self.save_settings();
                            }
                            let mem = theme::flat_btn(ui, &format!("{}  Memory", memory_ui::BRAIN), ui_sz, 28.0, true, self.s.memory).on_hover_text(
                                if self.s.memory {
                                    "Memory is on: chats see the facts you saved. Click to turn it off, right-click to see or edit them."
                                } else {
                                    "Memory is off. Click to turn it on, right-click to see or edit the facts you saved."
                                },
                            );
                            if mem.clicked() {
                                self.acts.push(Act::ToggleMemory);
                            }
                            if mem.secondary_clicked() {
                                self.acts.push(Act::OpenMemory);
                            }
                            if artifact_ui::switch(ui, self.s.artifacts, ui_sz).clicked() {
                                self.acts.push(Act::ToggleArtifacts);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // the button is Stop while a reply streams or a compaction runs
                                let live = self.live.is_some() || self.compacting.is_some();
                                let enabled = live || busy || status == Status::Ready || self.s.auto_start;
                                let tip = if live {
                                    "Stop (Esc)"
                                } else if enter_sends {
                                    "Send (Enter)"
                                } else {
                                    "Send (Ctrl+Enter)"
                                };
                                let b = Self::send_btn(ui, live, enabled).on_hover_text(tip);
                                if b.clicked() {
                                    self.acts.push(if live { Act::Stop } else { Act::Send });
                                }
                            });
                        });
                    });
            });
        });
    }

    // ------------------------------------------------------------ dialogs
    fn dialogs(&mut self, ctx: &egui::Context) {
        let modal = |id: &str| {
            egui::Modal::new(Id::unique(id)).backdrop_color(Color32::from_black_alpha(140)).frame(
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                    .corner_radius(theme::R_BOX)
                    .inner_margin(Margin::same(20))
                    .shadow(egui::Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(120) }),
            )
        };
        let (size, ui_sz, small) = self.sizes();
        let heading = |ui: &mut Ui, t: &str| {
            ui.add(Label::new(RichText::new(t).font(theme::semibold(size + 1.5)).color(theme::STRONG)).selectable(false));
            ui.add_space(4.0);
        };
        let field_label = |ui: &mut Ui, t: &str| {
            ui.add(Label::new(RichText::new(t).size(ui_sz).color(theme::MUTED)).selectable(false));
        };
        let primary = |ui: &mut Ui, t: &str| theme::tinted_btn(ui, t, theme::accent(), ui_sz, vec2(76.0, 28.0), true);
        let plain = |ui: &mut Ui, t: &str| ui.add(egui::Button::new(t).min_size(vec2(76.0, 28.0)));
        let mut close = false;
        let mut open_models = false;
        let mut open_memory = false;
        let mut open_setup = false;
        let mut confirm_hermes_remove = false;
        let mut back_to_tools = false;
        let mut setup_finished: Option<(ModelProfile, u64)> = None;
        let mut remember_save: Option<(String, usize, String)> = None;
        let mut memory_switch: Option<bool> = None;
        let mut memory_saved = false;
        let model_now = self.model_for_memory();

        match &mut self.dialog {
            Dialog::None => {}
            Dialog::Settings => {
                let r = modal("settings").show(ctx, |ui| {
                    ui.set_width(540.0);
                    heading(ui, "Settings");
                    ui.spacing_mut().interact_size.y = 22.0;
                    egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 180.0).max(320.0)).show(ui, |ui| {
                        ui.add_space(4.0);
                        field_label(ui, "System prompt, used in every chat");
                        ui.add(
                            egui::TextEdit::multiline(&mut self.s.system)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8, 6))
                                .hint_text(RichText::new("e.g. You are a concise senior engineer. Prefer Rust and Python.").color(theme::FAINT)),
                        );
                        ui.add_space(8.0);
                        egui::Grid::new("settings-grid").num_columns(2).spacing(vec2(24.0, 10.0)).min_row_height(24.0).show(ui, |ui| {
                            field_label(ui, "Temperature");
                            ui.add(egui::Slider::new(&mut self.s.temperature, 0.0..=1.5).step_by(0.05));
                            ui.end_row();
                            field_label(ui, "Auto-compact");
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.s.auto_compact, "when context is");
                                ui.add_enabled(self.s.auto_compact, egui::Slider::new(&mut self.s.compact_at, 50..=95).suffix("% full"));
                            });
                            ui.end_row();
                            field_label(ui, "Thinking");
                            ui.checkbox(&mut self.s.show_thinking, "Expand the model's reasoning while it thinks");
                            ui.end_row();
                            field_label(ui, "Memory");
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.s.memory, "Use the facts you saved in every chat");
                                if theme::flat_btn(ui, "Edit…", ui_sz, 24.0, true, false).clicked() {
                                    open_memory = true;
                                }
                            });
                            ui.end_row();
                            field_label(ui, "Artifacts");
                            ui.checkbox(&mut self.s.artifacts, "Let the model make pages, small apps, charts and diagrams that open in the viewer");
                            ui.end_row();
                            field_label(ui, "Text size");
                            ui.add(egui::Slider::new(&mut self.s.text_size, 12.0..=19.0).step_by(0.5).suffix(" px"));
                            ui.end_row();
                            field_label(ui, "Send key");
                            ui.checkbox(&mut self.s.enter_sends, "Enter sends (uncheck for Ctrl+Enter)");
                            ui.end_row();
                            field_label(ui, "Titles");
                            ui.checkbox(&mut self.s.auto_title, "Auto-generate chat title after first reply");
                            ui.end_row();
                            field_label(ui, "Notifications");
                            ui.checkbox(&mut self.s.notify_done, "Notify when a reply finishes in background");
                            ui.end_row();
                            field_label(ui, "Auto-start");
                            ui.checkbox(&mut self.s.auto_start, "Start local model automatically when sending");
                            ui.end_row();
                            field_label(ui, "Auto-unload");
                            ui.add(egui::Slider::new(&mut self.s.idle_unload_mins, 0..=120).step_by(5.0).custom_formatter(|v, _| {
                                if v < 1.0 { "Off".into() } else { format!("after {} min idle", v as u32) }
                            }));
                            ui.end_row();
                        });
                        ui.add_space(8.0);
                        egui::CollapsingHeader::new(RichText::new("Advanced sampling").size(ui_sz).color(theme::MUTED)).show(ui, |ui| {
                            egui::Grid::new("adv-grid").num_columns(2).spacing(vec2(24.0, 10.0)).min_row_height(24.0).show(ui, |ui| {
                                field_label(ui, "Top-p");
                                ui.add(egui::Slider::new(&mut self.s.top_p, 0.1..=1.0).step_by(0.05));
                                ui.end_row();
                                field_label(ui, "Min-p");
                                ui.add(egui::Slider::new(&mut self.s.min_p, 0.0..=0.5).step_by(0.01));
                                ui.end_row();
                                field_label(ui, "Repeat penalty");
                                ui.add(egui::Slider::new(&mut self.s.repeat_penalty, 1.0..=1.5).step_by(0.02));
                                ui.end_row();
                                field_label(ui, "Max tokens");
                                ui.add(egui::Slider::new(&mut self.s.max_tokens, 0..=32768).step_by(256.0).custom_formatter(|v, _| {
                                    if v < 1.0 { "Unlimited".into() } else { format!("{}", v as u32) }
                                }));
                                ui.end_row();
                                field_label(ui, "Seed");
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut self.seed_buf)
                                        .desired_width(140.0)
                                        .hint_text(RichText::new("Random").color(theme::FAINT)),
                                );
                                if r.changed() {
                                    self.s.seed = self.seed_buf.trim().parse::<i64>().ok();
                                }
                                ui.end_row();
                            });
                        });
                        ui.add_space(6.0);
                        egui::CollapsingHeader::new(RichText::new("Prompt presets").size(ui_sz).color(theme::MUTED)).show(ui, |ui| {
                            let mut remove_idx = None;
                            for (idx, p) in self.s.presets.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(160.0).hint_text("Preset name"));
                                    if theme::icon_btn(ui, icon::TRASH, 22.0).on_hover_text("Delete preset").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                });
                                ui.add(egui::TextEdit::multiline(&mut p.prompt).desired_rows(2).desired_width(f32::INFINITY));
                                ui.add_space(4.0);
                            }
                            if let Some(i) = remove_idx {
                                self.s.presets.remove(i);
                            }
                            if ui.button(format!("{}  Add preset", icon::PLUS)).clicked() {
                                self.s.presets.push(PromptPreset { name: "New preset".into(), prompt: String::new() });
                            }
                        });
                    });
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if plain(ui, "Models & endpoints…").clicked() {
                            open_models = true;
                        }
                        if plain(ui, "Setup wizard…").clicked() {
                            open_setup = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if primary(ui, "Done").clicked() {
                                close = true;
                            }
                        });
                    });
                });
                if open_models || open_memory {
                    self.save_settings();
                } else if r.should_close() || close {
                    self.save_settings_explicit();
                    close = true;
                }
            }
            Dialog::Tools => {
                let mut do_hermes_start = false;
                let mut do_hermes_stop = false;
                let mut do_hermes_tui = false;
                let mut do_hermes_install = false;
                let mut do_hermes_reinstall = false;
                let mut do_hermes_remove = false;
                let mut do_dsh_install = false;
                let mut do_dsh_remove = false;
                // (Hermes Agent and DeepSeek Harness install with bash and npm scripts: not on Windows)
                let linux_only = !platform::WINDOWS;
                let h_inst = linux_only && hermes_installed();
                let h_run = h_inst && hermes_running();
                let dsh_inst = linux_only && setup::has_dsh();
                let task_busy = self.hermes_task.is_some();
                let task_label = self.hermes_task.as_ref().map(|(l, _)| l.clone());
                let host = self.tailscale_ip.clone().unwrap_or_else(|| "127.0.0.1".into());
                let url = format!("http://{host}:9119");
                let recent = self.s.recent.clone();
                let home = std::env::var("HOME").unwrap_or_default();

                let r = modal("tools").show(ctx, |ui| {
                    ui.set_width(560.0);
                    ui.horizontal(|ui| {
                        heading(ui, "Tools & Integrations");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if Self::icon_btn(ui, icon::CLOSE, "Close (Esc)").clicked() {
                                close = true;
                            }
                        });
                    });
                    if let Some(lbl) = task_label {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                        Frame::new()
                            .fill(theme::mix(theme::BG, theme::accent(), 0.14))
                            .stroke(Stroke::new(1.0, theme::mix(theme::BG, theme::accent(), 0.45)))
                            .corner_radius(theme::R)
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.add(egui::Spinner::new().size(13.0).color(theme::accent()));
                                    ui.add(Label::new(RichText::new(lbl).size(small).color(theme::STRONG)).selectable(false));
                                });
                            });
                        ui.add_space(8.0);
                    }

                    // Card 1: Hermes Agent (iOS Hermex Server)
                    if linux_only {
                        Frame::new()
                            .fill(theme::BG)
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .corner_radius(theme::R_BOX)
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (dot_col, st_txt) = if h_run {
                                        (theme::OK, "Running · :9119")
                                    } else if h_inst {
                                        (theme::FAINT, "Stopped")
                                    } else {
                                        (theme::FAINT, "Not installed")
                                    };
                                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 3.5, dot_col);
                                    ui.add(Label::new(RichText::new("Hermes Agent").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add(Label::new(RichText::new(st_txt).size(small).color(dot_col)).selectable(false));
                                    });
                                });
                                ui.add(
                                    Label::new(RichText::new("Mobile agent server for Hermex (iOS) with personas, memory & tools.").size(small).color(theme::MUTED))
                                        .wrap()
                                        .selectable(false),
                                );
                                if h_inst {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.add(Label::new(RichText::new(format!("Hermex URL:  {url}")).monospace().size(small).color(theme::TEXT)).selectable(true));
                                        if theme::flat_btn(ui, &format!("{}  Copy", icon::COPY), small, 22.0, true, false).clicked() {
                                            self.acts.push(Act::Copy(url.clone()));
                                        }
                                    });
                                }
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    if h_inst {
                                        if h_run {
                                            if ui.add_enabled(!task_busy, egui::Button::new(format!("{}  Stop", icon::SQUARE)).min_size(vec2(84.0, 28.0))).clicked() {
                                                do_hermes_stop = true;
                                            }
                                        } else if theme::tinted_btn(ui, &format!("{}  Start", icon::PLAY), theme::accent(), ui_sz, vec2(84.0, 28.0), !task_busy).clicked() {
                                            do_hermes_start = true;
                                        }
                                        if ui.add_enabled(!task_busy, egui::Button::new(format!("{}  Terminal", icon::TERMINAL)).min_size(vec2(96.0, 28.0)))
                                            .on_hover_text("Open Hermes CLI/TUI to manage personas, profiles & dashboard password")
                                            .clicked()
                                        {
                                            do_hermes_tui = true;
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if theme::flat_btn(ui, &format!("{}  Remove", icon::TRASH), small, 26.0, !task_busy, false).clicked() {
                                                do_hermes_remove = true;
                                            }
                                            if theme::flat_btn(ui, &format!("{}  Reinstall", icon::RETRY), small, 26.0, !task_busy, false).clicked() {
                                                do_hermes_reinstall = true;
                                            }
                                        });
                                    } else if theme::tinted_btn(ui, &format!("{}  Install Hermes Agent", icon::PLUS), theme::accent(), ui_sz, vec2(170.0, 28.0), !task_busy).clicked() {
                                        do_hermes_install = true;
                                    }
                                });
                            });

                        ui.add_space(10.0);
                    }

                    // Card 2: Coding Agents (DeepSeek Harness & Aider)
                    Frame::new()
                        .fill(theme::BG)
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .corner_radius(theme::R_BOX)
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(Label::new(RichText::new("Coding Assistants").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                            ui.add(Label::new(RichText::new("Launch autonomous coding agents wired directly to your active model.").size(small).color(theme::MUTED)).selectable(false));
                            ui.add_space(10.0);

                            // OpenCode row
                            ui.horizontal(|ui| {
                                ui.add(Label::new(RichText::new("OpenCode").size(ui_sz).color(theme::TEXT)).selectable(false));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !recent.is_empty() {
                                        let rec_btn = theme::flat_btn(ui, &format!("Recent {}", icon::DOWN), small, 26.0, true, false);
                                        egui::Popup::menu(&rec_btn).show(|ui| {
                                            for d in &recent {
                                                if ui.button(d.replacen(&home, "~", 1)).clicked() {
                                                    self.acts.push(Act::OpenCode(d.clone()));
                                                    close = true;
                                                }
                                            }
                                        });
                                    }
                                    if ui.button(format!("{}  Open folder…", icon::FOLDER)).clicked() {
                                        self.acts.push(Act::PickOpenCode);
                                        close = true;
                                    }
                                });
                            });
                            ui.add_space(6.0);
                            theme::rule(ui);
                            ui.add_space(6.0);

                            // DeepSeek Harness row
                            if linux_only {
                                ui.horizontal(|ui| {
                                    ui.add(Label::new(RichText::new("DeepSeek Harness").size(ui_sz).color(theme::TEXT)).selectable(false));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if dsh_inst {
                                            if theme::flat_btn(ui, icon::TRASH, small, 26.0, !task_busy, false).on_hover_text("Remove DeepSeek Harness").clicked() {
                                                do_dsh_remove = true;
                                            }
                                            if !recent.is_empty() {
                                                let rec_btn = theme::flat_btn(ui, &format!("Recent {}", icon::DOWN), small, 26.0, true, false);
                                                egui::Popup::menu(&rec_btn).show(|ui| {
                                                    for d in &recent {
                                                        if ui.button(d.replacen(&home, "~", 1)).clicked() {
                                                            self.acts.push(Act::Dsh(d.clone()));
                                                            close = true;
                                                        }
                                                    }
                                                });
                                            }
                                            if ui.button(format!("{}  Open folder…", icon::FOLDER)).clicked() {
                                                self.acts.push(Act::PickDsh);
                                                close = true;
                                            }
                                        } else if theme::flat_btn(ui, &format!("{}  Install", icon::PLUS), small, 26.0, !task_busy, false).clicked() {
                                            do_dsh_install = true;
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                                theme::rule(ui);
                                ui.add_space(6.0);
                            }

                            // Aider row
                            ui.horizontal(|ui| {
                                ui.add(Label::new(RichText::new("Aider").size(ui_sz).color(theme::TEXT)).selectable(false));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !recent.is_empty() {
                                        let rec_btn = theme::flat_btn(ui, &format!("Recent {}", icon::DOWN), small, 26.0, true, false);
                                        egui::Popup::menu(&rec_btn).show(|ui| {
                                            for d in &recent {
                                                if ui.button(d.replacen(&home, "~", 1)).clicked() {
                                                    self.acts.push(Act::Aider(d.clone()));
                                                    close = true;
                                                }
                                            }
                                        });
                                    }
                                    if ui.button(format!("{}  Open folder…", icon::FOLDER)).clicked() {
                                        self.acts.push(Act::PickAider);
                                        close = true;
                                    }
                                });
                            });
                        });
                });
                close |= r.should_close();
                if do_hermes_start {
                    self.start_hermes();
                } else if do_hermes_stop {
                    self.stop_hermes();
                    self.toast("Hermes Agent stopped");
                } else if do_hermes_tui {
                    self.open_hermes_tui();
                } else if do_hermes_install {
                    self.install_hermes(false);
                } else if do_hermes_reinstall {
                    self.install_hermes(true);
                } else if do_hermes_remove {
                    confirm_hermes_remove = true;
                } else if do_dsh_install {
                    self.install_dsh_bg();
                } else if do_dsh_remove {
                    self.remove_dsh_bg();
                }
            }
            Dialog::Models { selected } => {
                if *selected >= self.s.profiles.len() {
                    *selected = 0;
                }
                // edits apply live; anything that changes the active profile is pushed to the server below
                let active_before = (self.s.active_profile, self.s.profile().clone());
                // a local server is up for the active profile: its settings and the profile choice are locked
                let locked = !self.s.profile().is_remote && self.server.info().status.running();
                let mut save = false;
                let r = modal("models").show(ctx, |ui| {
                    ui.set_width(580.0);
                    heading(ui, "Models & endpoints");
                    ui.horizontal(|ui| {
                        for (idx, p) in self.s.profiles.iter().enumerate() {
                            let on = *selected == idx;
                            if theme::flat_btn(ui, &p.name, ui_sz, 26.0, true, on).clicked() {
                                *selected = idx;
                            }
                        }
                        if ui.button(format!("{}  Local", icon::PLUS)).on_hover_text("Add local GGUF profile").clicked() {
                            let mut np = ModelProfile::default();
                            np.name = "Local model".into();
                            np.use_script = false;
                            np.model = server::discover_ggufs().into_iter().next().unwrap_or_default();
                            np.mmproj = String::new();
                            self.s.profiles.push(np);
                            *selected = self.s.profiles.len() - 1;
                        }
                        if ui.button(format!("{}  Remote", icon::PLUS)).on_hover_text("Add remote OpenAI-compatible endpoint").clicked() {
                            let mut np = ModelProfile::default();
                            np.name = "Remote API".into();
                            np.is_remote = true;
                            np.use_script = false;
                            np.base_url = "http://127.0.0.1:11434/v1".into();
                            np.model = "qwen3:latest".into();
                            np.default_ctx = 65536;
                            self.s.profiles.push(np);
                            *selected = self.s.profiles.len() - 1;
                        }
                    });
                    ui.add_space(8.0);
                    theme::rule(ui);
                    ui.add_space(8.0);
                    if locked {
                        ui.add(
                            Label::new(
                                RichText::new("The local model is running. Stop it to edit the active profile, switch to another profile or delete it.")
                                    .size(small)
                                    .color(theme::WARN),
                            )
                            .wrap()
                            .selectable(false),
                        );
                        ui.add_space(4.0);
                        if plain(ui, "Stop model").clicked() {
                            self.acts.push(Act::StopModel);
                        }
                        ui.add_space(8.0);
                    }
                    let is_active = *selected == self.s.active_profile;
                    let ggufs = server::discover_ggufs();
                    let p = &mut self.s.profiles[*selected];
                    ui.add_enabled_ui(!(locked && is_active), |ui| egui::Grid::new("model-prof-grid").num_columns(2).spacing(vec2(16.0, 8.0)).show(ui, |ui| {
                        field_label(ui, "Name");
                        ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(f32::INFINITY));
                        ui.end_row();
                        field_label(ui, "Mode");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut p.is_remote, false, "Local (Basalt)");
                            ui.selectable_value(&mut p.is_remote, true, "Remote (OpenAI API)");
                        });
                        ui.end_row();
                        if p.is_remote {
                            field_label(ui, "Base URL");
                            ui.add(egui::TextEdit::singleline(&mut p.base_url).desired_width(f32::INFINITY).hint_text("http://host:port/v1"));
                            ui.end_row();
                            field_label(ui, "Model ID");
                            ui.add(egui::TextEdit::singleline(&mut p.model).desired_width(f32::INFINITY).hint_text("e.g. gpt-4o or qwen3:32b"));
                            ui.end_row();
                            field_label(ui, "API key");
                            ui.add(egui::TextEdit::singleline(&mut p.api_key).password(true).desired_width(f32::INFINITY).hint_text("Optional"));
                            ui.end_row();
                            field_label(ui, "Context tokens");
                            ui.add(egui::DragValue::new(&mut p.default_ctx).range(4096..=1_000_000).speed(4096));
                            ui.end_row();
                        } else {
                            field_label(ui, "Launch via");
                            let label = if platform::WINDOWS { "Use LLM Panel's Basalt (basalt_config.json)" } else { "Use ~/local-llm/start-server.sh" };
                            ui.checkbox(&mut p.use_script, label);
                            ui.end_row();
                            field_label(ui, "GGUF file");
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut p.model).desired_width(280.0));
                                if !ggufs.is_empty() {
                                    egui::ComboBox::from_id_salt("gguf-pick").width(110.0).selected_text("Pick…").show_ui(ui, |ui| {
                                        for g in &ggufs {
                                            if ui.selectable_label(p.model == *g, g).clicked() {
                                                p.model = g.clone();
                                            }
                                        }
                                    });
                                }
                            });
                            ui.end_row();
                            if !p.use_script {
                                field_label(ui, "mmproj (vision)");
                                ui.add(egui::TextEdit::singleline(&mut p.mmproj).desired_width(f32::INFINITY).hint_text("Optional filename in models/gguf/"));
                                ui.end_row();
                                field_label(ui, "Extra args");
                                ui.add(egui::TextEdit::singleline(&mut p.extra_args).desired_width(f32::INFINITY).hint_text("e.g. --spec-type draft-mtp"));
                                ui.end_row();
                            }
                            field_label(ui, "Port");
                            ui.add(egui::DragValue::new(&mut p.port).range(1024..=65535));
                            ui.end_row();
                        }
                    }));
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if self.s.profiles.len() > 1 {
                            let can_delete = !(locked && is_active);
                            let b = theme::tinted_btn(ui, "Delete profile", theme::ERR, ui_sz, vec2(110.0, 28.0), can_delete);
                            if b.clicked() && can_delete {
                                let removed = *selected;
                                self.s.profiles.remove(removed);
                                // keep the same profile active (indices above the removed one shift down)
                                if self.s.active_profile > removed {
                                    self.s.active_profile -= 1;
                                } else if self.s.active_profile == removed {
                                    self.s.active_profile = 0;
                                }
                                if *selected >= self.s.profiles.len() {
                                    *selected = self.s.profiles.len() - 1;
                                }
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let can_use = !locked || is_active;
                            let b = theme::tinted_btn(ui, "Save & Use", theme::accent(), ui_sz, vec2(76.0, 28.0), can_use);
                            let b = if can_use { b } else { b.on_hover_text("Stop the local model first") };
                            if b.clicked() && can_use {
                                self.s.active_profile = *selected;
                                save = true;
                                close = true;
                            }
                            if plain(ui, "Close").clicked() {
                                save = true;
                                close = true;
                            }
                        });
                    });
                });
                if r.should_close() {
                    save = true;
                    close = true;
                }
                if self.s.active_profile >= self.s.profiles.len() {
                    self.s.active_profile = 0;
                }
                let changed = *self.s.profile() != active_before.1;
                if changed || self.s.active_profile != active_before.0 {
                    self.server.set_profile(self.s.profile().clone());
                }
                if save {
                    self.save_settings_explicit();
                }
            }
            Dialog::Log => {
                let now = ctx.input(|i| i.time);
                if now - self.log_cache.1 > 1.0 {
                    self.log_cache = (server::tail_log(400), now);
                }
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
                let text = self.log_cache.0.clone();
                let r = modal("log").show(ctx, |ui| {
                    let sz = ctx.content_rect().size();
                    ui.set_width((sz.x - 120.0).min(1100.0));
                    ui.horizontal(|ui| {
                        heading(ui, "Server log");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if Self::icon_btn(ui, icon::CLOSE, "Close (Esc)").clicked() {
                                close = true;
                            }
                        });
                    });
                    Frame::new()
                        .fill(theme::CODE)
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .corner_radius(theme::R)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            egui::ScrollArea::both().max_height((sz.y - 200.0).max(200.0)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                                ui.add(Label::new(RichText::new(text).monospace().size(small).color(theme::MUTED)).wrap_mode(egui::TextWrapMode::Extend).selectable(true));
                            });
                        });
                });
                close |= r.should_close();
            }
            Dialog::Rename(..) | Dialog::Instructions(..) => {
                let is_rename = matches!(self.dialog, Dialog::Rename(..));
                let (id, t) = match &mut self.dialog {
                    Dialog::Rename(id, t) | Dialog::Instructions(id, t) => (id.clone(), t),
                    _ => unreachable!(),
                };
                let mut save = false;
                let r = modal("edit").show(ctx, |ui| {
                    ui.set_width(if is_rename { 380.0 } else { 520.0 });
                    if is_rename {
                        heading(ui, "Rename chat");
                        ui.add_space(4.0);
                        let r = ui.add(egui::TextEdit::singleline(t).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
                        r.request_focus();
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            save = true;
                        }
                    } else {
                        heading(ui, "Chat instructions");
                        field_label(ui, "Extra system prompt for this chat only.");
                        if !self.s.presets.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for p in &self.s.presets {
                                    if theme::flat_btn(ui, &p.name, small, 22.0, true, false).clicked() {
                                        *t = p.prompt.clone();
                                    }
                                }
                            });
                        }
                        ui.add_space(4.0);
                        ui.add(egui::TextEdit::multiline(t).desired_rows(6).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, "Save").clicked() {
                            save = true;
                        }
                        if plain(ui, "Cancel").clicked() {
                            close = true;
                        }
                    });
                });
                close |= r.should_close();
                if save {
                    let t = t.trim().to_string();
                    if let Some(i) = self.idx(&id) {
                        let c = &mut self.chats[i];
                        if is_rename {
                            if !t.is_empty() {
                                c.title = t;
                            }
                        } else {
                            c.system = t;
                        }
                        self.save_chat_keep_time(i);
                    }
                    close = true;
                }
            }
            Dialog::Delete(id) => {
                let id = id.clone();
                let title = self.idx(&id).map(|i| self.chats[i].title.clone()).unwrap_or_default();
                let mut del = false;
                let r = modal("delete").show(ctx, |ui| {
                    ui.set_width(400.0);
                    heading(ui, "Delete this chat?");
                    ui.label(RichText::new(format!("“{title}” will be deleted for good.")).color(theme::MUTED));
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::tinted_btn(ui, "Delete", theme::ERR, ui_sz, vec2(76.0, 28.0), true).clicked() {
                            del = true;
                        }
                        if plain(ui, "Cancel").clicked() {
                            close = true;
                        }
                    });
                });
                close |= r.should_close();
                if del {
                    if let Some(i) = self.idx(&id) {
                        if self.live.as_ref().is_some_and(|l| l.chat_id == id) {
                            self.live.as_ref().unwrap().stream.cancel.store(true, Ordering::Relaxed);
                            self.live = None;
                        }
                        if let Some(c) = self.compacting.take_if(|c| c.chat_id == id) {
                            c.cancel.store(true, Ordering::Relaxed);
                        }
                        self.chats[i].delete();
                        self.chats.remove(i);
                        if self.cur == id {
                            self.chats.retain(|c| !c.messages.is_empty());
                            let c = Chat::default();
                            self.cur = c.id.clone();
                            self.chats.insert(0, c);
                        }
                    }
                    close = true;
                }
            }
            Dialog::RemoveHermes => {
                let mut remove = false;
                let r = modal("remove-hermes").show(ctx, |ui| {
                    ui.set_width(440.0);
                    heading(ui, "Remove Hermes Agent?");
                    ui.add(
                        Label::new(
                            RichText::new("This deletes ~/.hermes for good — including all profiles, personas, memories, sessions, skills and API keys — and the hermes command.")
                                .color(theme::MUTED),
                        )
                        .wrap()
                        .selectable(false),
                    );
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::tinted_btn(ui, "Remove", theme::ERR, ui_sz, vec2(76.0, 28.0), true).clicked() {
                            remove = true;
                        }
                        if plain(ui, "Cancel").clicked() {
                            back_to_tools = true;
                        }
                    });
                });
                back_to_tools |= r.should_close();
                if remove {
                    self.remove_hermes();
                    back_to_tools = true;
                }
            }
            Dialog::Quit(_) => {
                let running = self.running_processes();
                let generating = self.live.is_some();
                let mut choice = 0;
                let r = modal("quit").show(ctx, |ui| {
                    ui.set_width(460.0);
                    heading(ui, "Quit LLM Panel");
                    if generating {
                        ui.add(
                            Label::new(RichText::new("A reply is still being generated. Quitting stops it and keeps what has arrived so far.").color(theme::MUTED))
                                .wrap()
                                .selectable(false),
                        );
                        ui.add_space(6.0);
                    }
                    if !running.is_empty() {
                        ui.label(RichText::new("The following background processes started by LLM Panel are still running:").color(theme::MUTED));
                        ui.add_space(6.0);
                        Frame::new()
                            .fill(theme::BG)
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .corner_radius(theme::R)
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for item in &running {
                                    ui.add(Label::new(RichText::new(format!("•  {item}")).size(ui_sz).color(theme::STRONG)).selectable(false));
                                }
                            });
                        ui.add_space(8.0);
                        ui.label(RichText::new("Gracefully shut them all down before exiting?").size(small).color(theme::FAINT));
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if running.is_empty() {
                            if primary(ui, "Quit").clicked() {
                                choice = 2;
                            }
                        } else {
                            if primary(ui, "Stop all & quit").clicked() {
                                choice = 1;
                            }
                            if plain(ui, "Keep running").clicked() {
                                choice = 2;
                            }
                        }
                        if plain(ui, "Cancel").clicked() {
                            close = true;
                        }
                    });
                });
                close |= r.should_close();
                if choice > 0 {
                    // save the partial reply / settings first (shutdown would cancel the stream unsaved)
                    self.prepare_exit();
                    if choice == 1 {
                        let stopped = self.shutdown_all_processes();
                        if !stopped.is_empty() {
                            notify_desktop("LLM Panel closed", &format!("Gracefully stopped: {}", stopped.join(", ")));
                        }
                    }
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Dialog::Image(key, data) => {
                let key = *key;
                let data = data.clone();
                let t = load_texture(&mut self.textures, ctx, key, &data);
                let r = modal("image").show(ctx, |ui| {
                    if let Some(t) = t {
                        let max = ctx.content_rect().size() - vec2(120.0, 120.0);
                        let s = t.size_vec2();
                        let k = (max.x / s.x).min(max.y / s.y).min(1.0);
                        if ui.add(egui::Image::new(&t).fit_to_exact_size(s * k).corner_radius(theme::R).sense(Sense::click())).clicked() {
                            close = true;
                        }
                    }
                });
                close |= r.should_close();
            }
            Dialog::Attachment(name, text) => {
                let name = name.clone();
                let text = text.clone();
                let r = modal("att-preview").show(ctx, |ui| {
                    let sz = ctx.content_rect().size();
                    ui.set_width((sz.x - 160.0).min(780.0));
                    ui.horizontal(|ui| {
                        heading(ui, &name);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if Self::icon_btn(ui, icon::CLOSE, "Close (Esc)").clicked() {
                                close = true;
                            }
                            if theme::flat_btn(ui, &format!("{}  Copy", icon::COPY), small, 24.0, true, false).clicked() {
                                self.acts.push(Act::Copy(text.clone()));
                            }
                        });
                    });
                    Frame::new()
                        .fill(theme::CODE)
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .corner_radius(theme::R)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            egui::ScrollArea::both().max_height((sz.y - 220.0).max(200.0)).auto_shrink([false, false]).show(ui, |ui| {
                                ui.add(Label::new(RichText::new(&text).monospace().size(small).color(theme::TEXT)).selectable(true));
                            });
                        });
                });
                close |= r.should_close();
            }
            Dialog::NewFolder { name, move_chat } => {
                let mut save = false;
                let r = modal("new-folder").show(ctx, |ui| {
                    ui.set_width(360.0);
                    heading(ui, "New folder");
                    ui.add_space(4.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(name)
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(8, 6))
                            .hint_text(RichText::new("Folder name").color(theme::FAINT)),
                    );
                    r.request_focus();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        save = true;
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, "Create").clicked() {
                            save = true;
                        }
                        if plain(ui, "Cancel").clicked() {
                            close = true;
                        }
                    });
                });
                close |= r.should_close();
                if save {
                    let fname = name.trim().to_string();
                    let move_id = move_chat.clone();
                    if !fname.is_empty() {
                        if !self.s.folders.contains(&fname) {
                            self.s.folders.push(fname.clone());
                            self.save_settings();
                        }
                        if let Some(cid) = move_id {
                            self.acts.push(Act::MoveToFolder(cid, Some(fname)));
                        }
                    }
                    close = true;
                }
            }
            Dialog::RenameFolder(old, new_name) => {
                let old = old.clone();
                let mut save = false;
                let r = modal("rename-folder").show(ctx, |ui| {
                    ui.set_width(360.0);
                    heading(ui, "Rename folder");
                    ui.add_space(4.0);
                    let r = ui.add(egui::TextEdit::singleline(new_name).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
                    r.request_focus();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        save = true;
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, "Save").clicked() {
                            save = true;
                        }
                        if plain(ui, "Cancel").clicked() {
                            close = true;
                        }
                    });
                });
                close |= r.should_close();
                if save {
                    let target = new_name.trim().to_string();
                    if !target.is_empty() && target != old {
                        if let Some(f) = self.s.folders.iter_mut().find(|f| **f == old) {
                            *f = target.clone();
                        }
                        for f in &mut self.s.collapsed_folders {
                            if *f == old {
                                *f = target.clone();
                            }
                        }
                        self.save_settings();
                        for i in 0..self.chats.len() {
                            if self.chats[i].folder.as_deref() == Some(old.as_str()) {
                                self.chats[i].folder = Some(target.clone());
                                self.save_chat_keep_time(i);
                            }
                        }
                    }
                    close = true;
                }
            }
            Dialog::Setup(wiz) => {
                if let Some(done) = wiz.pump() {
                    setup_finished = Some(done);
                    close = true;
                } else {
                    let sizes = (size, ui_sz, small);
                    let r = modal("setup").show(ctx, |ui| {
                        ui.set_width(620.0);
                        let (skip, start) = wiz.show(ui, sizes);
                        if skip {
                            close = true;
                        }
                        if start {
                            wiz.start(ctx.clone());
                        }
                    });
                    if !wiz.running && r.should_close() {
                        close = true;
                    }
                }
            }
            Dialog::LoadError { msg, then_setup } => {
                let (msg, then_setup) = (msg.clone(), *then_setup);
                let mut ok = false;
                let r = modal("load-error").show(ctx, |ui| {
                    ui.set_width(520.0);
                    heading(ui, "Settings couldn't be loaded");
                    ui.add(Label::new(RichText::new(&msg).color(theme::MUTED)).wrap().selectable(true));
                    ui.add_space(6.0);
                    let note = if msg.contains("couldn't be backed up") {
                        "Profiles, presets and other settings are back to their defaults. The old file could not be copied aside and will be overwritten the next time settings are saved — copy it somewhere safe now if you want to keep it."
                    } else {
                        "Profiles, presets and other settings are back to their defaults for now. The old file was copied aside (see above), so you can restore it by hand."
                    };
                    ui.add(
                        Label::new(RichText::new(note).size(small).color(theme::FAINT))
                        .wrap()
                        .selectable(false),
                    );
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, "OK").clicked() {
                            ok = true;
                        }
                    });
                });
                if ok || r.should_close() {
                    // acknowledged: from here on saving over the file is fine (the original was copied aside)
                    self.s.load_error = None;
                    if then_setup {
                        open_setup = true;
                    } else {
                        close = true;
                    }
                }
            }
            Dialog::Remember(d) => {
                d.poll();
                let mut act = RememberDo::Nothing;
                let r = modal("remember").show(ctx, |ui| act = d.ui(ui, (size, ui_sz, small), model_now));
                match act {
                    RememberDo::Save(fact) => remember_save = Some((d.chat_id.clone(), d.idx, fact)),
                    RememberDo::Close => close = true,
                    RememberDo::OneLine => {
                        let cancel = Arc::new(AtomicBool::new(false));
                        let rx = api::one_line_fact(self.s.profile().clone(), d.source.clone(), d.from_user, cancel.clone(), ctx.clone());
                        d.start_writing(rx, cancel);
                    }
                    RememberDo::Nothing => close |= r.should_close(),
                }
            }
            Dialog::Memory(v) => {
                let mut act = MemoryDo::Nothing;
                let max_h = ctx.content_rect().height() - 330.0;
                let r = modal("memory").show(ctx, |ui| act = v.ui(ui, (size, ui_sz, small), self.s.memory, max_h));
                match act {
                    MemoryDo::Nothing => close |= r.should_close() && v.may_close(),
                    MemoryDo::Close => close = true,
                    MemoryDo::Reload => v.reload(),
                    MemoryDo::Switch(on) => memory_switch = Some(on),
                    MemoryDo::Save { force } => match memory::read() {
                        Ok(disk) if disk != v.loaded && !force => v.conflict = true,
                        Ok(_) => match memory::write(&memory::normalize(&v.text)) {
                            Ok(()) => memory_saved = true,
                            Err(e) => v.error = Some(e),
                        },
                        Err(e) => v.error = Some(e),
                    },
                }
            }
            Dialog::Viewer(why) => {
                let why = why.clone();
                // the explanation, then (after a blank line) commands to copy
                let (text, commands) = why.split_once("\n\n").unwrap_or((why.as_str(), ""));
                let r = modal("viewer").show(ctx, |ui| {
                    ui.set_width(520.0);
                    heading(ui, "The viewer can't open");
                    ui.add(Label::new(RichText::new(text).size(ui_sz).color(theme::MUTED)).wrap().selectable(true));
                    if !commands.is_empty() {
                        ui.add_space(10.0);
                        Frame::new()
                            .fill(theme::CODE)
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .corner_radius(theme::R)
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(Label::new(RichText::new(commands).font(FontId::monospace(small)).color(theme::TEXT)).wrap().selectable(true));
                            });
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, "OK").clicked() {
                            close = true;
                        }
                        if !commands.is_empty() && plain(ui, "Copy").clicked() {
                            ui.ctx().copy_text(commands.to_string());
                        }
                    });
                });
                close |= r.should_close();
            }
            Dialog::Summary(s) => {
                let s = s.clone();
                let r = modal("summary").show(ctx, |ui| {
                    ui.set_width(640.0);
                    heading(ui, "Summary of earlier messages");
                    field_label(ui, "The model sees this summary in place of the older messages.");
                    ui.add_space(8.0);
                    theme::rule(ui);
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() - 280.0).show(ui, |ui| {
                        self.md.show(ui, &s, theme::TEXT);
                    });
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if plain(ui, "Close").clicked() {
                            close = true;
                        }
                    });
                });
                close |= r.should_close();
            }
        }
        if let Some((chat_id, idx, fact)) = remember_save {
            match self.remember(&chat_id, idx, &fact) {
                Ok(()) => close = true,
                Err(e) => {
                    if let Dialog::Remember(d) = &mut self.dialog {
                        d.error = Some(e);
                    }
                }
            }
        }
        if let Some(on) = memory_switch {
            self.s.memory = on;
            self.save_settings();
        }
        if memory_saved {
            self.toast("Memory saved");
            close = true;
        }
        if let Some((profile, ctx_size)) = setup_finished {
            if self.s.profiles.iter().any(|p| p.name == profile.name) {
                // keep the user's edits to an existing profile; setup only owns a few of its fields
                self.s.active_profile = crate::setup::merge_setup_profile(&mut self.s.profiles, profile.clone());
            } else {
                // Replace default unused script profile on fresh install if start-server.sh doesn't exist
                if self.s.profiles.len() == 1 && self.s.profiles[0].use_script && !setup::start_script().is_file() {
                    self.s.profiles[0] = profile.clone();
                    self.s.active_profile = 0;
                } else {
                    self.s.profiles.push(profile.clone());
                    self.s.active_profile = self.s.profiles.len() - 1;
                }
            }
            self.s.ctx = ctx_size;
            self.ctx_sel = ctx_size;
            self.server.set_profile(self.s.profile().clone());
            self.save_settings();
            self.dialog = Dialog::None;
            self.toast("Setup complete — ready to chat!");
        } else if open_models {
            self.dialog = Dialog::Models { selected: self.s.active_profile };
        } else if open_memory {
            self.dialog = Dialog::Memory(Box::new(MemoryView::open()));
        } else if open_setup {
            self.dialog = Dialog::Setup(Box::new(SetupWizard::new()));
        } else if confirm_hermes_remove {
            self.dialog = Dialog::RemoveHermes;
        } else if back_to_tools {
            self.dialog = Dialog::Tools;
        } else if close {
            // cancelling the Quit dialog returns to the dialog it covered
            self.dialog = match std::mem::replace(&mut self.dialog, Dialog::None) {
                Dialog::Quit(prev) => *prev,
                _ => Dialog::None,
            };
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|t| t.1.elapsed().as_secs_f32() < 3.0);
        if self.toasts.is_empty() {
            return;
        }
        let ui_sz = self.sizes().1;
        let x_off = if self.s.sidebar_open { SIDE_W / 2.0 } else { 0.0 };
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        egui::Area::new(Id::unique("toasts")).anchor(Align2::CENTER_BOTTOM, vec2(x_off, -136.0)).interactable(false).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (t, _, err) in &self.toasts {
                Frame::new()
                    .fill(theme::RAISED)
                    .stroke(Stroke::new(1.0, theme::BORDER_FOCUS))
                    .corner_radius(theme::R)
                    .inner_margin(Margin::symmetric(12, 7))
                    .shadow(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(100) })
                    .show(ui, |ui| {
                        let (text, col) = if *err { (format!("{}  {t}", icon::WARNING), theme::ERR) } else { (t.clone(), theme::STRONG) };
                        ui.add(Label::new(RichText::new(text).size(ui_sz).color(col)).wrap_mode(egui::TextWrapMode::Extend).selectable(false));
                    });
            }
        });
    }

    fn start_compare_side(&mut self, side_idx: usize) {
        let Some(cmp) = self.compare.as_mut() else { return };
        let prompt = cmp.last_prompt.clone();
        let pidx = cmp.sides[side_idx].profile_idx.min(self.s.profiles.len() - 1);
        let prof = self.s.profiles[pidx].clone();
        let mut sampling = Sampling::from_settings(&self.s);
        sampling.thinking = cmp.sides[side_idx].thinking;
        sampling.temperature = cmp.sides[side_idx].temperature;
        let mut msgs = vec![];
        if !self.s.system.trim().is_empty() {
            msgs.push(serde_json::json!({"role": "system", "content": self.s.system.trim()}));
        }
        msgs.push(serde_json::json!({"role": "user", "content": prompt}));
        let stream = api::stream_reply(prof, msgs, sampling, self.ctx.clone());
        let s = &mut cmp.sides[side_idx];
        s.content.clear();
        s.reasoning.clear();
        s.error = None;
        s.tps = None;
        s.elapsed = 0.0;
        s.t0 = Some(Instant::now());
        s.stream = Some(stream);
        self.last_activity = Instant::now();
    }

    fn run_compare(&mut self) {
        let Some(cmp) = self.compare.as_mut() else { return };
        if cmp.busy() {
            return;
        }
        let prompt = cmp.prompt.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        let p0 = &self.s.profiles[cmp.sides[0].profile_idx.min(self.s.profiles.len() - 1)];
        let p1 = &self.s.profiles[cmp.sides[1].profile_idx.min(self.s.profiles.len() - 1)];
        let needs_local = !p0.is_remote || !p1.is_remote;
        if needs_local && self.server.info().status != Status::Ready {
            self.toast_err("Start the local model first");
            return;
        }
        cmp.last_prompt = prompt;
        cmp.prompt.clear();
        let both_local_same_port = !p0.is_remote && !p1.is_remote && p0.port == p1.port;
        cmp.queued_right = both_local_same_port;
        self.start_compare_side(0);
        if !both_local_same_port {
            self.start_compare_side(1);
        }
    }

    fn pump_compare(&mut self) {
        let mut start_right = false;
        if let Some(cmp) = self.compare.as_mut() {
            for idx in 0..2 {
                let mut done: Option<Result<(), String>> = None;
                if let Some(st) = cmp.sides[idx].stream.as_mut() {
                    while let Ok(ev) = st.rx.try_recv() {
                        match ev {
                            Event::Reasoning(r) => cmp.sides[idx].reasoning.push_str(&r),
                            Event::Content(c) => cmp.sides[idx].content.push_str(&c),
                            Event::Speed(t) => cmp.sides[idx].tps = Some(t),
                            Event::Usage { .. } => {}
                            Event::Done(r) => done = Some(r),
                        }
                    }
                }
                if let Some(r) = done {
                    cmp.sides[idx].stream = None;
                    if let Some(t0) = cmp.sides[idx].t0 {
                        cmp.sides[idx].elapsed = t0.elapsed().as_secs_f64();
                    }
                    if let Err(e) = r {
                        cmp.sides[idx].error = Some(e);
                    }
                    if idx == 0 && cmp.queued_right {
                        cmp.queued_right = false;
                        start_right = true;
                    }
                    self.last_activity = Instant::now();
                }
            }
        }
        if start_right {
            self.start_compare_side(1);
        }
    }

    fn compare_view(&mut self, ui: &mut Ui) {
        let (body, ui_sz, small) = self.sizes();
        let profiles: Vec<String> = self.s.profiles.iter().map(|p| p.name.clone()).collect();
        let mut do_run = false;
        let mut do_stop = false;
        let mut close_cmp = false;
        let mut copy_text: Option<String> = None;
        let sidebar_open = self.s.sidebar_open;
        let mut show_sidebar = false;

        egui::Panel::top("cmp-top")
            .exact_size(44.0)
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin { left: if sidebar_open { 20 } else { 12 }, right: 12, top: 0, bottom: 0 }))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if !sidebar_open {
                        // 8px after it, so the title starts where Chat's does
                        let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 8.0);
                        show_sidebar = Self::icon_btn(ui, icon::SIDEBAR, "Show sidebar (Ctrl+B)").clicked();
                        ui.spacing_mut().item_spacing.x = gap;
                    }
                    ui.add(Label::new(RichText::new("Side-by-side compare").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    if let Some(cmp) = &self.compare {
                        if !cmp.last_prompt.is_empty() {
                            ui.add_space(8.0);
                            ui.add(Label::new(RichText::new(format!("“{}”", cmp.last_prompt.chars().take(60).collect::<String>())).size(small).color(theme::FAINT)).truncate().selectable(false));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::flat_btn(ui, &format!("{}  Back to chat", icon::CLOSE), small, 26.0, true, false).clicked() {
                            close_cmp = true;
                        }
                    });
                });
            });
        if show_sidebar {
            self.s.sidebar_open = true;
            self.save_settings();
        }

        egui::Panel::bottom("cmp-composer")
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin { left: 20, right: 20, top: 6, bottom: 16 }))
            .show(ui, |ui| {
                if let Some(cmp) = self.compare.as_mut() {
                    let busy = cmp.busy();
                    Frame::new()
                        .fill(theme::SURFACE)
                        .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                        .corner_radius(theme::R_BOX)
                        .inner_margin(Margin { left: 12, right: 8, top: 8, bottom: 8 })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let te = egui::TextEdit::multiline(&mut cmp.prompt)
                                    .frame(Frame::new())
                                    .hint_text(RichText::new("Prompt to send to both sides (Enter to run)").color(theme::FAINT))
                                    .desired_rows(2)
                                    .desired_width((ui.available_width() - 40.0).max(120.0))
                                    .font(FontId::proportional(body))
                                    .return_key(Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)));
                                let r = ui.add(te);
                                if r.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift) {
                                    if cmp.prompt.ends_with('\n') {
                                        cmp.prompt.pop();
                                    }
                                    do_run = true;
                                }
                                let b = Self::send_btn(ui, busy, true);
                                if b.clicked() {
                                    if busy {
                                        do_stop = true;
                                    } else {
                                        do_run = true;
                                    }
                                }
                            });
                        });
                }
            });

        egui::CentralPanel::no_frame().show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                let total_w = ui.available_width();
                let col_w = ((total_w - 12.0) / 2.0).max(200.0);
                let col_h = ui.available_height();
                if let Some(cmp) = self.compare.as_mut() {
                    let busy = cmp.busy();
                    let md = &mut self.md;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for idx in 0..2 {
                            let side = &mut cmp.sides[idx];
                            Frame::new()
                                .fill(theme::SURFACE)
                                .stroke(Stroke::new(1.0, theme::BORDER))
                                .corner_radius(theme::R_BOX)
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(col_w - 24.0);
                                    ui.set_min_height((col_h - 24.0).max(120.0));
                                    ui.horizontal(|ui| {
                                        let cur_name = profiles.get(side.profile_idx).cloned().unwrap_or_default();
                                        ui.add_enabled_ui(!busy, |ui| {
                                            egui::ComboBox::from_id_salt(("cmp-prof", idx))
                                                .width(130.0)
                                                .selected_text(RichText::new(&cur_name).size(small))
                                                .show_ui(ui, |ui| {
                                                    for (pi, pn) in profiles.iter().enumerate() {
                                                        ui.selectable_value(&mut side.profile_idx, pi, pn);
                                                    }
                                                });
                                        });
                                        if theme::flat_btn(ui, &format!("{}  Think", icon::BULB), small, 24.0, !busy, side.thinking).clicked() {
                                            side.thinking = !side.thinking;
                                        }
                                        ui.add_enabled(
                                            !busy,
                                            egui::DragValue::new(&mut side.temperature)
                                                .range(0.0..=1.5)
                                                .speed(0.05)
                                                .prefix("T "),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if !side.content.is_empty() && theme::icon_btn(ui, icon::COPY, 22.0).on_hover_text("Copy").clicked() {
                                                copy_text = Some(side.content.clone());
                                            }
                                            let meta = if side.stream.is_some() {
                                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                                                format!("{:.1}s…", side.t0.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0))
                                            } else if idx == 1 && cmp.queued_right {
                                                "Queued…".to_string()
                                            } else if let Some(tps) = side.tps {
                                                format!("{:.1}s · {tps:.0} tok/s", side.elapsed)
                                            } else if side.elapsed > 0.0 {
                                                format!("{:.1}s", side.elapsed)
                                            } else {
                                                String::new()
                                            };
                                            if !meta.is_empty() {
                                                ui.add(Label::new(RichText::new(meta).size(small).color(theme::FAINT)).selectable(false));
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);
                                    theme::rule(ui);
                                    ui.add_space(8.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt(("cmp-scroll", idx))
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if !side.reasoning.is_empty() {
                                                egui::CollapsingHeader::new(RichText::new("Reasoning").size(small).color(theme::MUTED))
                                                    .id_salt(("cmp-think", idx))
                                                    .show(ui, |ui| {
                                                        ui.add(Label::new(RichText::new(side.reasoning.trim()).size(small).color(theme::MUTED)).wrap().selectable(true));
                                                    });
                                                ui.add_space(6.0);
                                            }
                                            if !side.content.is_empty() {
                                                md.show(ui, &side.content, theme::TEXT);
                                            } else if side.stream.is_some() {
                                                ui.horizontal(|ui| {
                                                    ui.add(egui::Spinner::new().size(13.0).color(theme::MUTED));
                                                    ui.label(RichText::new("Generating…").size(small).color(theme::MUTED));
                                                });
                                            } else if side.error.is_none() && idx == 1 && cmp.queued_right {
                                                ui.label(RichText::new("Waiting for left side to finish on local server…").size(small).color(theme::FAINT));
                                            }
                                            // under whatever text arrived, so a reply that broke off doesn't look finished
                                            if let Some(err) = &side.error {
                                                ui.label(RichText::new(format!("{}  {err}", icon::WARNING)).size(ui_sz).color(theme::ERR));
                                            }
                                        });
                                });
                        }
                    });
                }
            });
        });

        if close_cmp {
            self.acts.push(Act::CloseCompare);
        } else if do_stop {
            if let Some(cmp) = self.compare.as_mut() {
                cmp.queued_right = false;
                for s in &mut cmp.sides {
                    if let Some(st) = &s.stream {
                        st.cancel.store(true, Ordering::Relaxed);
                    }
                }
            }
        } else if do_run {
            self.run_compare();
        }
        if let Some(t) = copy_text {
            self.acts.push(Act::Copy(t));
        }
    }

    fn jump_to_bottom_btn(&mut self, ctx: &egui::Context) {
        if !self.not_at_bottom || !matches!(self.dialog, Dialog::None) {
            return;
        }
        let small = self.sizes().2;
        let x_off = if self.s.sidebar_open { SIDE_W / 2.0 } else { 0.0 };
        egui::Area::new(Id::unique("jump-bottom"))
            .anchor(Align2::CENTER_BOTTOM, vec2(x_off, -124.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::RAISED)
                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(theme::R))
                    .shadow(egui::Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(90) })
                    .show(ui, |ui| {
                        if theme::flat_btn(ui, &format!("{}  Jump to bottom", icon::DOWN), small, 24.0, true, false).clicked() {
                            self.scroll_bottom = true;
                        }
                    });
            });
    }
}

impl App {
    // ------------------------------------------------------------ code screen
    fn set_mode(&mut self, m: Mode) {
        if m == Mode::Code {
            let ctx = self.ctx.clone();
            let projects = self.s.code_projects.clone();
            let env = self.code_env();
            let (modes, runs) = (&self.s.code_modes, &self.s.code_run);
            self.code.get_or_insert_with(|| Box::new(CodeScreen::new(ctx, projects, modes, runs))).ensure_engine(&env);
        }
        if self.mode != m {
            self.mode = m;
            self.focus_input = true;
        }
    }

    fn code_env(&self) -> code::Env {
        let info = self.server.info();
        let p = self.s.profile();
        code::Env {
            status: info.status,
            n_ctx: if info.n_ctx > 0 { info.n_ctx } else { self.ctx_sel },
            model_name: p.name.clone(),
            model_id: p.api_model_id().to_string(),
            sizes: self.sizes(),
            sidebar_open: self.s.sidebar_open,
            port: p.port,
            remote: p.is_remote,
            think: Effort::effective(self.s.code_think, self.s.code_effort),
            memory: self.s.memory,
        }
    }

    /// Takes in the coding engine's events, shown or not, and what the screen asks of the app.
    fn pump_code(&mut self) {
        if self.code.is_none() {
            return;
        }
        let env = self.code_env();
        let Some(c) = self.code.as_mut() else { return };
        c.visible = self.mode == Mode::Code;
        c.pump(&env);
        if c.busy() {
            // a coding task counts as activity: the model isn't unloaded under it
            self.last_activity = Instant::now();
        }
        self.code_outs();
    }

    fn code_outs(&mut self) {
        let Some(c) = self.code.as_mut() else { return };
        for out in c.take_out() {
            match out {
                code::Out::StartModel => self.acts.push(Act::StartModel),
                code::Out::Toast(t) => self.toast(t),
                code::Out::ToastErr(t) => self.toast_err(t),
                code::Out::Projects(v) => {
                    self.s.code_projects = v;
                    self.save_settings();
                }
                code::Out::RunCommands(m) => {
                    self.s.code_run = m;
                    self.save_settings();
                }
                code::Out::ShowSidebar => {
                    self.s.sidebar_open = true;
                    self.save_settings();
                }
                code::Out::Think(e) => {
                    e.pick(&mut self.s.code_think, &mut self.s.code_effort);
                    self.save_settings();
                }
                code::Out::Modes(m) => {
                    self.s.code_modes = m;
                    self.save_settings();
                }
                code::Out::ToggleMemory => self.acts.push(Act::ToggleMemory),
                code::Out::OpenMemory => self.acts.push(Act::OpenMemory),
                code::Out::OpenImage(key, data) => self.acts.push(Act::OpenImage(key, data)),
            }
        }
    }

    /// The Chat / Code switch at the top of the sidebar.
    fn mode_switch(&mut self, ui: &mut Ui, ui_sz: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(rect, CornerRadius::same(theme::R), theme::BG);
        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
        let half = rect.width() / 2.0;
        let r_in = CornerRadius::same(theme::R - 3);
        for (i, (m, ic, label, key)) in [(Mode::Chat, code::ic::CHAT, "Chat", "Ctrl+1"), (Mode::Code, code::ic::CODE, "Code", "Ctrl+2")].into_iter().enumerate() {
            let r = egui::Rect::from_min_size(rect.min + vec2(half * i as f32, 0.0), vec2(half, rect.height())).shrink(3.0);
            let resp = ui.interact(r, Id::unique(("mode-switch", i)), Sense::click()).on_hover_text(key);
            let on = self.mode == m;
            if on {
                p.rect_filled(r, r_in, theme::SURFACE);
                p.rect_stroke(r, r_in, Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
            } else if resp.hovered() {
                p.rect_filled(r, r_in, theme::mix(theme::BG, theme::SURFACE, 0.5));
            }
            let col = if on { theme::STRONG } else if resp.hovered() { theme::TEXT } else { theme::MUTED };
            let font = if on { theme::semibold(ui_sz) } else { FontId::proportional(ui_sz) };
            let g = p.layout_no_wrap(format!("{ic}  {label}"), font, col);
            p.galley(r.center() - g.size() / 2.0, g, col);
            if resp.clicked() {
                self.acts.push(Act::SetMode(m));
            }
        }
    }

    /// One `CODE…` step of the screenshot hook; false while it waits for something.
    fn code_test_step(&mut self, p: &str) -> bool {
        match p {
            "CODE" => self.set_mode(Mode::Code),
            "CODE:CHAT" => self.set_mode(Mode::Chat),
            // as the sidebar's Stop model / Start model buttons do
            "CODE:STOPMODEL" => self.acts.push(Act::StopModel),
            "CODE:STARTMODEL" => self.acts.push(Act::StartModel),
            "CODE:DEMO" => {
                let dir = std::env::var_os("LLM_PANEL_CODE_DEMO").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("llm-panel-demo"));
                if let Err(e) = crate::agent::write_demo_project(&dir) {
                    self.toast_err(e);
                    return true;
                }
                self.set_mode(Mode::Code);
                if let Some(c) = self.code.as_mut() {
                    c.open_project(dir.to_string_lossy().into_owned());
                }
            }
            _ => {
                self.set_mode(Mode::Code);
                let env = self.code_env();
                let Some(c) = self.code.as_mut() else { return true };
                return c.test_step(p.strip_prefix("CODE:").unwrap_or(p), &env);
            }
        }
        true
    }

    /// Paste steps, for a real Ctrl+V pressed from outside (a private display's virtual keyboard), on the composer of the
    /// screen shown. True when done.
    fn paste_test_step(&mut self, p: &str, ctx: &egui::Context) -> bool {
        let rest = p.strip_prefix("PASTE:").unwrap_or(p);
        let (step, arg) = rest.split_once(':').unwrap_or((rest, ""));
        if self.mode == Mode::Code {
            let env = self.code_env();
            let Some(c) = self.code.as_mut() else { return true };
            if step != "REPORT" {
                return c.paste_step(step, arg, ctx, &env);
            }
            let (text, pics) = c.composer_summary();
            let (frames, gap) = self.test.as_ref().map_or((0, Duration::ZERO), |t| t.paste_frames);
            let at = self.paste.at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
            eprintln!(
                "PASTE:REPORT {arg}: text {text:?}, pictures {pics:?}, last paste: {:?} at {at:.3}; while it was made: {frames} frames, longest gap {} ms",
                self.paste.route,
                gap.as_millis()
            );
            if let Some(t) = self.test.as_mut() {
                t.paste_frames = (0, Duration::ZERO);
            }
            return true;
        }
        match step {
            // the window and the composer have focus: say so on stderr, for the driver to press the keys
            "READY" => {
                // (asking for the composer's focus every frame keeps an X11 window from ever getting focus)
                if !ctx.memory(|m| m.has_focus(composer_id())) {
                    self.focus_input = true;
                    return false;
                }
                if !ctx.input(|i| i.focused) {
                    return false;
                }
                eprintln!("PASTE:READY {arg}");
            }
            // this many attachments in the composer, none still on its way
            "WAIT" => {
                let done = self.atts_rx.is_none() && self.pending.len() >= arg.parse().unwrap_or(1);
                if done {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
                    eprintln!("PASTE:WAIT done at {now:.3}");
                }
                return done;
            }
            // the composer holds this text
            "TEXT" => return self.input.contains(arg),
            // what the composer holds, to stderr
            "REPORT" => {
                let atts: Vec<String> = self.pending.iter().map(|a| format!("{} ({}, {} base64 bytes)", a.name, a.kind, a.data.len())).collect();
                let (frames, gap) = self.test.as_ref().map_or((0, Duration::ZERO), |t| t.paste_frames);
                let at = self.paste.at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
                eprintln!(
                    "PASTE:REPORT {arg}: text {:?}, attachments {atts:?}, last paste: {:?} at {at:.3}; while it was made: {frames} frames, longest gap {} ms",
                    self.input,
                    self.paste.route,
                    gap.as_millis()
                );
                if let Some(t) = self.test.as_mut() {
                    t.paste_frames = (0, Duration::ZERO);
                }
            }
            // send what the composer holds
            "SEND" => {
                if self.live.is_some() || self.server.info().status != Status::Ready {
                    return false;
                }
                self.send();
            }
            _ => {}
        }
        true
    }

    /// Screenshot-hook steps for artifacts (see CLAUDE.md, "Test hooks"). They run while a reply
    /// streams too; `true` when the step is done.
    fn artifact_test_step(&mut self, p: &str, ctx: &egui::Context, now: f64) -> bool {
        let rest = p.strip_prefix("ART:").unwrap_or(p);
        let (step, arg) = rest.split_once(':').unwrap_or((rest, ""));
        let nth = |arg: &str| arg.trim().parse::<usize>().unwrap_or(0);
        match step {
            "ON" | "OFF" => self.s.artifacts = step == "ON",
            // a reply streamed from a file, without the model: the user's line, "---", the reply
            "FAKE" => {
                let text = match std::fs::read_to_string(arg) {
                    Ok(t) => t,
                    Err(e) => {
                        self.toast_err(format!("ART:FAKE {arg}: {e}"));
                        return true;
                    }
                };
                let (user, reply) = text.split_once("\n---\n").unwrap_or(("Make it", text.as_str()));
                let reply = reply.to_string();
                let c = self.chat_mut();
                c.messages.push(Message::user(user.trim().to_string(), vec![]));
                c.messages.push(Message { role: "assistant".into(), ..Default::default() });
                let (tx, rx) = channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let (stop, repaint) = (cancel.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let chars: Vec<char> = reply.chars().collect();
                    for chunk in chars.chunks(12) {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let _ = tx.send(Event::Content(chunk.iter().collect()));
                        repaint.request_repaint();
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    let _ = tx.send(Event::Done(Ok(())));
                    repaint.request_repaint();
                });
                self.live = Some(Live {
                    chat_id: self.cur.clone(),
                    stream: Stream { rx, cancel },
                    thinking: false,
                    t0: Instant::now(),
                    t_answer: None,
                    usage: None,
                    speed: None,
                    streamed_chars: 0,
                });
                self.scroll_bottom = true;
            }
            "WAIT" => {
                let (what, n) = arg.split_once(':').unwrap_or((arg, ""));
                return match what {
                    "idle" => self.live.is_none(),
                    // the block being written has this many lines
                    "lines" => self.md.arts.writing().is_some_and(|(_, _, lines)| lines >= nth(n)),
                    "viewer" => self.viewer.is_open(),
                    _ => true,
                };
            }
            "SLEEP" => {
                let t = self.test.as_mut().unwrap();
                let until = *t.art_wait_until.get_or_insert(now + arg.parse::<f64>().unwrap_or(1.0));
                if now < until {
                    return false;
                }
                t.art_wait_until = None;
            }
            "OPEN" => {
                if let Some(&(m, seg)) = self.md.arts.cards_from_end().get(nth(arg)) {
                    self.acts.push(Act::OpenArtifact(m, seg));
                }
            }
            "CODE" => {
                if let Some(&(m, seg)) = self.md.arts.cards_from_end().get(nth(arg)) {
                    let key = (self.md.arts.chat_id().to_string(), m, seg);
                    if !self.md.arts.code_open.remove(&key) {
                        self.md.arts.code_open.insert(key);
                    }
                }
            }
            // the first code block in the chat that has an Open button
            "SNIPPET" => {
                let found = self.chat().messages.iter().filter(|m| m.role == "assistant").find_map(|m| {
                    crate::md::code_blocks(&m.content).into_iter().find_map(|(lang, code)| Kind::of_code(&lang, &code).map(|k| (k, code)))
                });
                if let Some((kind, code)) = found {
                    self.acts.push(Act::OpenSnippet(kind, code));
                }
            }
            // a screenshot of this window, now (mid-stream too)
            "SHOT" => {
                let t = self.test.as_mut().unwrap();
                if let Some(done) = &t.art_shot {
                    if !done.load(Ordering::Relaxed) {
                        return false;
                    }
                    t.art_shot = None;
                    return true;
                }
                let done = Arc::new(AtomicBool::new(false));
                t.art_shot = Some(done.clone());
                let path = arg.to_string();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    let [w, h] = img.size;
                    let buf: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    if let Some(im) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                        let _ = im.save(&path);
                    }
                    done.store(true, Ordering::Relaxed);
                })));
                return false;
            }
            // this window's focus, size and pointer, to stderr
            "STATE" => {
                let (focused, pos, rect) = ctx.input(|i| (i.focused, i.pointer.latest_pos(), i.content_rect()));
                eprintln!("ART:STATE {arg}: focused {focused}, pointer {pos:?}, size {:?}", rect.size());
            }
            // what the viewer wrote to stderr, to a file
            "VLOG" => {
                let _ = std::fs::write(arg, self.viewer.log_text());
            }
            // a screenshot of the viewer's page
            "VSHOT" => {
                if !self.viewer.is_open() {
                    self.toast_err("ART:VSHOT: the viewer isn't open");
                    return true;
                }
                let t = self.test.as_mut().unwrap();
                if t.viewer_shot.take().is_some() {
                    t.art_shot = None;
                    return true;
                }
                if t.art_shot.is_none() {
                    t.art_shot = Some(Arc::new(AtomicBool::new(false)));
                    self.viewer.screenshot(arg);
                }
                return false;
            }
            _ => {}
        }
        true
    }

    /// Screenshot-hook steps for memory and search (see CLAUDE.md, "Test hooks").
    fn is_memory_step(p: &str) -> bool {
        const PREFIXES: [&str; 4] = ["REMEMBER:", "FACT:", "MEMTEXT:", "SEARCH:"];
        PREFIXES.iter().any(|x| p.starts_with(x))
            || matches!(p, "ONELINE" | "SAVEFACT" | "UNDO" | "MEMORY" | "MEMSAVE" | "MEMON" | "MEMOFF" | "NEW" | "CLOSE" | "OPENHIT")
    }

    fn memory_test_step(&mut self, p: &str) {
        if let Some(n) = p.strip_prefix("REMEMBER:") {
            // a message index; negative counts from the end
            let len = self.chat().messages.len() as i64;
            let n: i64 = n.trim().parse().unwrap_or(-1);
            let i = if n < 0 { len + n } else { n };
            if (0..len).contains(&i) {
                self.acts.push(Act::Remember(i as usize));
            }
        } else if let Some(t) = p.strip_prefix("FACT:") {
            if let Dialog::Remember(d) = &mut self.dialog {
                d.text = t.to_string();
            }
        } else if let Some(t) = p.strip_prefix("MEMTEXT:") {
            if let Dialog::Memory(v) = &mut self.dialog {
                v.text = t.replace("\\n", "\n");
            }
        } else if let Some(q) = p.strip_prefix("SEARCH:") {
            self.search = q.to_string();
        } else {
            match p {
                "ONELINE" => {
                    if let Dialog::Remember(d) = &mut self.dialog {
                        let cancel = Arc::new(AtomicBool::new(false));
                        let rx = api::one_line_fact(self.s.profile().clone(), d.source.clone(), d.from_user, cancel.clone(), self.ctx.clone());
                        d.start_writing(rx, cancel);
                    }
                }
                "SAVEFACT" => {
                    if let Dialog::Remember(d) = &self.dialog {
                        let (id, idx, fact) = (d.chat_id.clone(), d.idx, d.text.clone());
                        self.dialog = Dialog::None;
                        if let Err(e) = self.remember(&id, idx, &fact) {
                            self.toast_err(e);
                        }
                    }
                }
                "UNDO" => {
                    let last = self.chat().messages.iter().enumerate().rev().find_map(|(i, m)| m.remembered.last().map(|f| (i, f.clone())));
                    if let Some((i, f)) = last {
                        self.forget(i, &f);
                    }
                }
                "MEMORY" => self.dialog = Dialog::Memory(Box::new(MemoryView::open())),
                "MEMSAVE" => {
                    if let Dialog::Memory(v) = &self.dialog {
                        let r = memory::write(&memory::normalize(&v.text));
                        self.dialog = Dialog::None;
                        match r {
                            Ok(()) => self.toast("Memory saved"),
                            Err(e) => self.toast_err(e),
                        }
                    }
                }
                "MEMON" | "MEMOFF" => {
                    self.s.memory = p == "MEMON";
                    self.save_settings();
                }
                "NEW" => self.new_chat(),
                "CLOSE" => self.dialog = Dialog::None,
                // as a click on the first search result
                "OPENHIT" => {
                    if let Some(h) = self.search_hits.as_ref().and_then(|(_, _, hits)| hits.first()) {
                        let id = self.chats[h.chat].id.clone();
                        self.acts.push(match h.snip.msg {
                            Some(i) => Act::SelectAndJump(id, i, h.snip.find.clone()),
                            None => Act::Select(id),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn test_hook(&mut self, ctx: &egui::Context) {
        let Some(t) = self.test.as_mut() else { return };
        let now = ctx.input(|i| i.time);
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        let frame_at = Instant::now();
        let making = self.atts_rx.is_some() || self.code.as_ref().is_some_and(|c| c.making_pictures());
        if let Some(prev) = t.paste_frame_at.replace(frame_at).filter(|_| making) {
            t.paste_frames = (t.paste_frames.0 + 1, t.paste_frames.1.max(frame_at - prev));
        }
        if let Some(p) = t.prompts.first().filter(|p| p.starts_with("CODE")).cloned() {
            t.t_idle = None;
            if self.code_test_step(&p) {
                if let Some(t) = self.test.as_mut() {
                    t.prompts.remove(0);
                }
            }
            return;
        }
        // Chat's Think level and its menu, with or without the model
        if let Some(p) = t.prompts.first().filter(|p| p.starts_with("THINK:") || *p == "THINKMENU").cloned() {
            t.prompts.remove(0);
            t.t_idle = None;
            if p == "THINKMENU" {
                effort::open_menu(ctx, "chat");
            } else if let Some(e) = p.strip_prefix("THINK:").and_then(Effort::parse) {
                e.pick(&mut self.s.thinking, &mut self.s.think_effort);
            }
            return;
        }
        if let Some(p) = t.prompts.first().filter(|p| p.starts_with("PASTE:")).cloned() {
            t.t_idle = None;
            if self.paste_test_step(&p, ctx) {
                if let Some(t) = self.test.as_mut() {
                    t.prompts.remove(0);
                }
            }
            return;
        }
        if let Some(p) = t.prompts.first().filter(|p| p.starts_with("ART:")).cloned() {
            t.t_idle = None;
            if self.artifact_test_step(&p, ctx, now) {
                if let Some(t) = self.test.as_mut() {
                    t.prompts.remove(0);
                }
            }
            return;
        }
        let writing = matches!(&self.dialog, Dialog::Remember(d) if d.writing());
        let idle = self.live.is_none() && self.compacting.is_none() && self.atts_rx.is_none() && !writing;
        let ui_only = t.prompts.first().is_some_and(|p| {
            p.starts_with("ATTACH:") || matches!(p.as_str(), "SETTINGS" | "THINK" | "EXPAND" | "LOG") || (Self::is_memory_step(p) && p != "ONELINE")
        });
        if idle && !t.prompts.is_empty() && (ui_only || self.server.info().status == Status::Ready) {
            let p = t.prompts.remove(0);
            t.t_idle = None;
            if Self::is_memory_step(&p) {
                self.memory_test_step(&p);
            } else if let Some(rest) = p.strip_prefix("ATTACH:") {
                let paths: Vec<PathBuf> = rest.split(',').map(PathBuf::from).collect();
                self.add_paths(paths);
            } else if p == "COMPACT" {
                self.start_compact(false);
            } else if p == "SETTINGS" {
                self.dialog = Dialog::Settings;
            } else if p == "LOG" {
                self.dialog = Dialog::Log;
            } else if p == "EXPAND" {
                let n = self.chat().messages.len();
                for i in 0..n {
                    self.open_thoughts.insert((self.cur.clone(), i));
                }
            } else if p == "THINK" {
                self.s.thinking = !self.s.thinking;
            } else {
                self.input = p;
                self.send();
            }
            return;
        }
        let t = self.test.as_mut().unwrap();
        if idle && t.prompts.is_empty() {
            let since = *t.t_idle.get_or_insert(now);
            if !t.taken && now - since > t.delay {
                t.taken = true;
                let path = t.shot.clone();
                let done = self.raise.clone();
                let c2 = ctx.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    let [w, h] = img.size;
                    let buf: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    if let Some(im) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                        let _ = im.save(&path);
                    }
                    let _ = std::fs::write(format!("{path}.done"), "");
                    done.store(false, Ordering::Relaxed);
                    c2.request_repaint();
                })));
            }
        } else {
            t.t_idle = None;
        }
        let t = self.test.as_ref().unwrap();
        if t.taken && std::path::Path::new(&format!("{}.done", t.shot)).exists() {
            let _ = std::fs::remove_file(format!("{}.done", t.shot));
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.textures.begin_frame();
        if self.raise.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        // Track window size changes (debounced save)
        let cur_sz = ctx.content_rect().size();
        if cur_sz.x >= 760.0 && cur_sz.y >= 520.0 {
            let arr = [cur_sz.x.round(), cur_sz.y.round()];
            if self.last_win_size != Some(arr) {
                self.last_win_size = Some(arr);
                self.s.win_size = Some(arr);
                self.win_size_dirty_at = Some(Instant::now());
            }
        }
        // (not while the "settings couldn't be read" notice is still unacknowledged)
        if let Some(t) = self.win_size_dirty_at.filter(|_| self.s.load_error.is_none()) {
            if t.elapsed().as_secs_f32() > 0.8 {
                self.win_size_dirty_at = None;
                self.save_settings();
            }
        }

        if (self.s.text_size - self.applied_size).abs() > 0.01 {
            self.applied_size = self.s.text_size;
            self.md.size = self.s.text_size;
            ctx.all_styles_mut(|s| theme::apply(s, self.applied_size));
        }
        if let Some(id) = std::env::var("LLM_PANEL_OPEN").ok().filter(|_| self.test.as_ref().is_some_and(|t| !t.taken && t.t_idle.is_none())) {
            if self.cur != id && self.idx(&id).is_some() {
                self.select(id);
            }
        }
        self.pump();
        self.pump_compact();
        self.pump_compare();
        self.pump_code();

        // Auto-send queued prompt once auto-started local model becomes Ready
        if let Some(queued) = &self.pending_send_after_start {
            match self.server.info().status {
                Status::Ready => {
                    let why_not = queued.why_not_sent(&self.cur, self.edit_index);
                    self.pending_send_after_start = None;
                    match why_not {
                        None => self.send(),
                        Some(why) => self.toast_err(why),
                    }
                }
                // the launch is over (status stays Loading while the launched process lives)
                Status::Stopped | Status::Crashed => {
                    self.pending_send_after_start = None;
                    self.toast_err("The model stopped before it was ready — your message wasn't sent (it's still in the box)");
                }
                _ => {}
            }
        }
        // Auto-unload local model after configured idle timeout (paused while Hermes / OpenCode / DeepSeek Harness / Aider are in use).
        // Only a server LLM Panel launched (this run or an earlier one) is unloaded: one started
        // elsewhere may be serving other clients.
        if self.s.idle_unload_mins > 0
            && !self.s.profile().is_remote
            && self.server.info().status == Status::Ready
            && !self.busy()
            && !self.compare.as_ref().is_some_and(|c| c.busy())
            && !self.code.as_ref().is_some_and(|c| c.busy())
        {
            if self.last_activity.elapsed().as_secs() >= self.s.idle_unload_mins as u64 * 60 {
                // checked here, once per timeout, rather than every frame
                let keep_loaded = !self.server.started_by_panel()
                    || hermes_in_use()
                    || !opencode_pids().is_empty()
                    || !dsh_pids().is_empty()
                    || !aider_pids().is_empty();
                if keep_loaded {
                    self.last_activity = Instant::now();
                } else {
                    self.server.stop();
                    self.toast(format!("Model unloaded after {} min idle", self.s.idle_unload_mins));
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs(30));
            }
        }

        if let Some((_, rx)) = &self.hermes_task {
            if let Ok(res) = rx.try_recv() {
                self.hermes_task = None;
                match res {
                    Ok(msg) => self.toast(msg),
                    Err(e) => self.toast_err(e),
                }
            }
        }
        if let Some(rx) = &self.at_files_rx {
            if let Ok(files) = rx.try_recv() {
                self.at_files_rx = None;
                self.at_files = files;
                self.at_files_scanned = Some(Instant::now());
            }
        }
        if let Some(rx) = &self.title_rx {
            if let Ok((cid, res)) = rx.try_recv() {
                self.title_rx = None;
                match res {
                    Ok(title) => {
                        if let Some(i) = self.idx(&cid) {
                            let c = &mut self.chats[i];
                            c.title = title;
                            self.save_chat_keep_time(i);
                        }
                    }
                    Err(e) => self.toast_err(format!("Title failed: {e}")),
                }
            }
        }
        if let Some(rx) = &self.export_rx {
            if let Ok(res) = rx.try_recv() {
                self.export_rx = None;
                match res {
                    Ok(name) => self.toast(format!("Exported {name}")),
                    Err(e) => self.toast_err(e),
                }
            }
        }
        if let Some(rx) = &self.files_rx {
            if let Ok(files) = rx.try_recv() {
                self.files_rx = None;
                self.add_paths(files);
            }
        }
        if let Some(rx) = &self.atts_rx {
            let mut got = vec![];
            loop {
                match rx.try_recv() {
                    Ok(r) => got.push(r),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.atts_rx = None;
                        break;
                    }
                }
            }
            for r in got {
                match r {
                    Ok(a) => self.pending.push(a),
                    Err(e) => self.toast_err(e),
                }
            }
        }
        if let Some(rx) = &self.folder_rx {
            if let Ok(d) = rx.try_recv() {
                self.folder_rx = None;
                if let Some(d) = d {
                    let s = d.to_string_lossy().into_owned();
                    match self.folder_target {
                        2 => self.open_opencode(s),
                        1 => self.open_dsh(s),
                        _ => self.open_aider(s),
                    }
                }
            }
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            if self.mode == Mode::Code {
                match self.code.as_mut() {
                    Some(c) => c.dropped(dropped),
                    None => self.toast_err("Drop a folder to open it as the project"),
                }
            } else {
                self.add_paths(dropped);
            }
        }

        // Global shortcuts (only when no modal is open)
        if matches!(self.dialog, Dialog::None) {
            let code_mode = self.mode == Mode::Code;
            let menu_open = egui::Popup::is_any_open(&ctx);
            // the terminal has the keyboard: keys are the shell's, but for Ctrl+1/2 and Ctrl+`
            let shell_keys = code_mode && self.code.as_ref().is_some_and(|c| c.terminal_has_focus());
            ctx.input(|i| {
                if i.modifiers.command && !i.modifiers.shift && i.key_pressed(Key::Num1) {
                    self.acts.push(Act::SetMode(Mode::Chat));
                } else if i.modifiers.command && !i.modifiers.shift && i.key_pressed(Key::Num2) {
                    self.acts.push(Act::SetMode(Mode::Code));
                }
                if code_mode && i.modifiers.command && !i.modifiers.shift && i.key_pressed(Key::Backtick) {
                    if let Some(c) = self.code.as_mut() {
                        c.toggle_terminal();
                    }
                    return;
                }
                if shell_keys {
                    return;
                }
                if code_mode {
                    // Esc, Ctrl+N and Ctrl+O act on the Code screen; the chat-only shortcuts do nothing
                    let plain_cmd = i.modifiers.command && !i.modifiers.shift;
                    if let Some(c) = self.code.as_mut() {
                        // (Esc that closes a menu doesn't also stop the task)
                        if i.key_pressed(Key::Escape) && !menu_open {
                            c.cancel();
                        } else if plain_cmd && i.key_pressed(Key::N) {
                            c.new_session();
                        } else if plain_cmd && i.key_pressed(Key::O) {
                            c.pick_folder();
                        }
                    }
                    let chat_only = i.key_pressed(Key::Escape)
                        || (plain_cmd && (i.key_pressed(Key::N) || i.key_pressed(Key::F)))
                        || (i.modifiers.command && i.modifiers.shift && i.key_pressed(Key::C));
                    if chat_only {
                        return;
                    }
                }
                if i.key_pressed(Key::Escape) {
                    if self.chat_search_open {
                        self.chat_search_open = false;
                        self.chat_search.clear();
                    } else if self.live.is_some() || self.compacting.is_some() {
                        self.acts.push(Act::Stop);
                    }
                }
                if i.modifiers.command && !i.modifiers.shift {
                    if i.key_pressed(Key::N) {
                        self.acts.push(Act::NewChat);
                    } else if i.key_pressed(Key::K) {
                        self.mode = Mode::Chat;
                        self.s.sidebar_open = true;
                        self.focus_search = true;
                    } else if i.key_pressed(Key::F) && !self.chat().messages.is_empty() {
                        self.chat_search_open = true;
                        self.chat_search_focus = true;
                    } else if i.key_pressed(Key::B) {
                        self.s.sidebar_open = !self.s.sidebar_open;
                        self.save_settings();
                    } else if i.key_pressed(Key::Comma) {
                        self.dialog = Dialog::Settings;
                    } else if i.key_pressed(Key::L) {
                        self.dialog = Dialog::Log;
                    } else if i.key_pressed(Key::Equals) || i.key_pressed(Key::Plus) {
                        self.s.text_size = (self.s.text_size + 0.5).min(19.0);
                        self.save_settings();
                    } else if i.key_pressed(Key::Minus) {
                        self.s.text_size = (self.s.text_size - 0.5).max(12.0);
                        self.save_settings();
                    } else if i.key_pressed(Key::Num0) {
                        self.s.text_size = 14.5;
                        self.save_settings();
                    }
                } else if i.modifiers.command && i.modifiers.shift {
                    if i.key_pressed(Key::C) {
                        if let Some(i) = self.chat().messages.iter().rposition(|m| m.role == "assistant" && !m.content.is_empty()) {
                            let text = self.md.arts.copy_text(i, &self.chat().messages[i].content);
                            self.acts.push(Act::Copy(text));
                        }
                    } else if i.key_pressed(Key::N) {
                        self.acts.push(Act::NewTempChat);
                    }
                }
            });
        }

        if self.mode == Mode::Code && matches!(self.dialog, Dialog::None) {
            if let Some(c) = self.code.as_mut() {
                c.keys(&ctx);
            }
        }

        // close: ask about any running local model, spawned tools (DeepSeek Harness, Aider) or a reply in progress
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.live.is_some() || !self.running_processes().is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                // keep the open dialog (a running setup keeps going): Cancel brings it back
                if !matches!(self.dialog, Dialog::Quit(_)) {
                    let prev = std::mem::replace(&mut self.dialog, Dialog::None);
                    self.dialog = Dialog::Quit(Box::new(prev));
                }
            } else {
                self.prepare_exit();
            }
        }

        if self.s.sidebar_open {
            egui::Panel::left("side")
                .exact_size(SIDE_W)
                .resizable(false)
                .frame(Frame::new().fill(theme::SIDE))
                .show(ui, |ui| self.sidebar(ui));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, theme::BG);
            // with the sidebar hidden, the top bar's Show sidebar button sits where the sidebar's own button was
            let top_left = if self.s.sidebar_open { 20 } else { 12 };
            if self.mode == Mode::Code && self.code.is_some() {
                let env = self.code_env();
                egui::Panel::top("code-top")
                    .exact_size(44.0)
                    .frame(Frame::new().fill(theme::BG).inner_margin(Margin { left: top_left, right: 8, top: 0, bottom: 0 }))
                    .show(ui, |ui| {
                        if let Some(c) = self.code.as_mut() {
                            c.top_bar(ui, &env);
                        }
                    });
                if self.code.as_ref().is_some_and(|c| c.terminal_open()) {
                    let max = (full.height() - 260.0).max(140.0);
                    let shown = egui::Panel::bottom("code-terminal")
                        .resizable(true)
                        .show_separator_line(false)
                        .default_size(self.s.term_height.clamp(140.0, max))
                        .size_range(140.0..=max)
                        .frame(Frame::new().fill(theme::BG))
                        .show(ui, |ui| {
                            if let Some(c) = self.code.as_mut() {
                                c.terminal_ui(ui, &env);
                            }
                        });
                    // its height is remembered once a drag ends
                    let h = shown.response.rect.height().round();
                    if (h - self.s.term_height).abs() >= 1.0 && !ui.input(|i| i.pointer.any_down()) {
                        self.s.term_height = h;
                        self.save_settings();
                    }
                }
                if self.code.as_ref().is_some_and(|c| c.page_open()) {
                    // the MCP page takes the place of the conversation and the composer
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        if let Some(c) = self.code.as_mut() {
                            c.mcp_page_ui(ui, &env);
                        }
                    });
                } else {
                    egui::Panel::bottom("code-composer")
                        .show_separator_line(false)
                        .frame(Frame::new().fill(theme::BG).inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 16 }))
                        .show(ui, |ui| {
                            if let Some(c) = self.code.as_mut() {
                                c.composer(ui, &env);
                            }
                        });
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        if let Some(c) = self.code.as_mut() {
                            c.conversation(ui, &env, &mut self.md);
                        }
                    });
                }
            } else if self.compare.is_some() {
                self.compare_view(ui);
            } else {
                egui::Panel::top("top")
                    .exact_size(44.0)
                    .frame(Frame::new().fill(theme::BG).inner_margin(Margin { left: top_left, right: 8, top: 0, bottom: 0 }))
                    .show(ui, |ui| self.top_bar(ui));
                if self.chat_search_open && !self.chat().messages.is_empty() {
                    egui::Panel::top("chat-search")
                        .show_separator_line(false)
                        .frame(Frame::new().fill(theme::BG))
                        .show(ui, |ui| self.in_chat_search_bar(ui));
                }
                egui::Panel::bottom("composer")
                    .show_separator_line(false)
                    .frame(Frame::new().fill(theme::BG).inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 16 }))
                    .show(ui, |ui| self.composer(ui));
                egui::CentralPanel::no_frame().show(ui, |ui| self.messages(ui));
            }
        });
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let r = ctx.content_rect();
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("drop")));
            p.rect_filled(r, 0.0, Color32::from_black_alpha(160));
            p.rect_stroke(r.shrink(16.0), CornerRadius::same(theme::R_BOX), Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
            let label = if self.mode != Mode::Code {
                format!("{}  Drop files to attach", icon::CLIP)
            } else if self.code.as_ref().is_some_and(|c| c.takes_pictures()) {
                format!("{}  Drop pictures to attach, or a folder to open it", icon::CLIP)
            } else {
                format!("{}  Drop a folder to open it", icon::FOLDER)
            };
            p.text(r.center(), Align2::CENTER_CENTER, label, theme::semibold(self.s.text_size + 1.5), theme::STRONG);
        }
        if self.mode == Mode::Chat {
            self.jump_to_bottom_btn(&ctx);
        }
        self.test_hook(&ctx);
        self.dialogs(&ctx);
        self.code_outs();
        self.poll_viewer();
        self.toasts(&ctx);
        self.apply(&ctx);
        self.open_waiting(frame);
    }

    /// Pastes into Chat's composer, or the Code screen's: images and files are taken out of the frame's events here,
    /// before any widget sees them (see `PasteIn`).
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let shown = if self.mode == Mode::Chat && self.compare.is_none() {
            Some(To::Chat)
        } else if self.mode == Mode::Code && self.code.as_ref().is_some_and(|c| c.takes_pictures()) {
            Some(To::Code)
        } else {
            None
        };
        for grab in take_pastes(&mut self.paste, ctx, shown, raw, &mut read_clipboard) {
            match (shown, grab) {
                (Some(To::Code), grab) => {
                    if let Some(c) = self.code.as_mut() {
                        let tx = c.pic_tx();
                        std::thread::spawn(move || code_paste(grab, read_clipboard, tx));
                    }
                }
                (_, Grab::Clip(Clip::Files(paths))) => self.add_paths(paths),
                (_, grab) => self.attach_pasted(grab),
            }
        }
    }

    /// Every way out of the app ends here: jcode, and the commands it runs, stop with it.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(c) = self.code.as_mut() {
            c.shutdown();
        }
        self.viewer.close();
    }
}

// ------------------------------------------------------------ paste
/// Chat's composer: `raw_input_hook` asks whether it has focus.
fn composer_id() -> Id {
    Id::unique("composer")
}

/// The composer a paste goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum To {
    Chat,
    /// The Code screen's, which takes pictures only: other copied files paste as their paths.
    Code,
}

/// The name a pasted image gets.
const PASTED_IMAGE: &str = "pasted image.jpg";

/// Ctrl+V into Chat's composer or the Code screen's, for images and files (text stays egui's).
///
/// egui-winit handles Ctrl+V itself and never passes the key press on: it reads the clipboard and sends
/// `Event::Paste(text)`, or `Event::PasteImage` when the clipboard has no text (Print Screen on GNOME, Snipping Tool,
/// Chrome's Copy image). That image is attached. Two cases need the clipboard read here, through arboard:
/// - text that only names what was copied, links or paths (Firefox's Copy image puts the image's address beside it,
///   GNOME Files' Copy the files' paths): the files or the image are attached instead, and with neither the text is
///   pasted as before;
/// - a Ctrl+V that brought no event at all, seen as V goes up: files copied in Explorer (no text, no image), or an
///   image from an X11 app that answers egui's request for text with empty text (GTK 4 apps do).
#[derive(Default)]
struct PasteIn {
    /// a paste event came since V last went up
    seen: bool,
    /// how and when the last paste was taken, for the test hook's report
    route: &'static str,
    at: Option<std::time::SystemTime>,
}

/// What the clipboard holds besides text.
#[derive(Debug)]
enum Clip {
    Files(Vec<PathBuf>),
    Image(image::RgbaImage),
    None,
}

/// A paste to attach.
#[derive(Debug)]
enum Grab {
    /// the image egui-winit read
    Image(Arc<egui::ColorImage>),
    /// what the clipboard held beside text that names it
    Clip(Clip),
    /// read the clipboard (on the worker thread: no text waits on it)
    Look,
}

impl PasteIn {
    /// Takes this frame's pastes for the composer out of `events`; `to`: the composer that has focus, if any. `read`
    /// reads the clipboard there and then, so that text it doesn't replace keeps its place among the keys typed around
    /// it.
    fn take(&mut self, events: &mut Vec<egui::Event>, to: Option<To>, read: &mut dyn FnMut() -> Clip) -> Vec<Grab> {
        let mut grabs = Vec::new();
        let mut i = 0;
        while i < events.len() {
            let taken = match &events[i] {
                egui::Event::PasteImage(img) => {
                    self.seen = true;
                    to.map(|_| Grab::Image(img.clone()))
                }
                egui::Event::Paste(text) => {
                    self.seen = true;
                    match to {
                        Some(to) if names_copied_thing(text) => match read() {
                            Clip::None => None,
                            // the Code screen takes pictures (and puts the other files' paths on lines of their
                            // own, as a drop does): with no picture among the files, their paths paste as text
                            Clip::Files(files) if to == To::Code && !files.iter().any(|p| store::is_image_path(p)) => None,
                            found => Some(Grab::Clip(found)),
                        },
                        _ => None,
                    }
                }
                // A press comes through only when egui-winit doesn't take it for a paste (Ctrl+Shift+V). A release
                // always does, so a Ctrl+V that brought nothing shows here.
                egui::Event::Key { key: Key::V, pressed, modifiers, .. } => {
                    if modifiers.command && to.is_some() && !self.seen {
                        grabs.push(Grab::Look);
                    }
                    self.seen = *pressed && (self.seen || modifiers.command);
                    None
                }
                egui::Event::WindowFocused(false) => {
                    self.seen = false;
                    None
                }
                _ => None,
            };
            match taken {
                Some(g) => {
                    grabs.push(g);
                    events.remove(i);
                }
                None => i += 1,
            }
        }
        if let Some(g) = grabs.last() {
            self.at = Some(std::time::SystemTime::now());
            self.route = match g {
                Grab::Image(_) => "image event",
                Grab::Clip(_) => "clipboard read beside text",
                Grab::Look => "clipboard read after a Ctrl+V that brought nothing",
            };
        }
        grabs
    }
}

/// `raw_input_hook`'s work, apart from the app: tests run it on a bare egui context. `shown`: the composer on screen,
/// if any; pastes go to it while it has focus.
fn take_pastes(paste: &mut PasteIn, ctx: &egui::Context, shown: Option<To>, raw: &mut egui::RawInput, read: &mut dyn FnMut() -> Clip) -> Vec<Grab> {
    let to = shown.filter(|to| {
        let id = match to {
            To::Chat => composer_id(),
            To::Code => code::composer_id(),
        };
        ctx.memory(|m| m.has_focus(id))
    });
    paste.take(&mut raw.events, to, read)
}

/// Whether pasted text only names what was copied: links, `file://` URIs or absolute paths, one per line.
fn names_copied_thing(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).take(257).collect();
    (1..=256).contains(&lines.len())
        && lines.iter().all(|l| {
            let head = l.chars().take(11).collect::<String>().to_ascii_lowercase();
            let link = ["http://", "https://", "data:image/"].iter().any(|p| head.starts_with(p)) && !l.contains(char::is_whitespace);
            let b = l.as_bytes();
            let windows = (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')) || l.starts_with(r"\\");
            link || head.starts_with("file://") || l.starts_with('/') || windows
        })
}

/// The clipboard's files, or else its image, through arboard. On GNOME that's the X11 clipboard (Xwayland), since
/// mutter has no data-control protocol; other Wayland desktops have data-control; Windows its own clipboard.
fn read_clipboard() -> Clip {
    let Ok(mut cb) = arboard::Clipboard::new() else { return Clip::None };
    if let Ok(paths) = cb.get().file_list() {
        let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if !files.is_empty() {
            return Clip::Files(files);
        }
    }
    match cb.get_image() {
        Ok(img) => image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned()).map_or(Clip::None, Clip::Image),
        Err(_) => Clip::None,
    }
}

/// What a paste holds: the image egui-winit read, what the clipboard held beside text, or what `read` finds there now.
fn clip_of(grab: Grab, read: impl FnOnce() -> Clip) -> Clip {
    match grab {
        Grab::Image(img) => rgba_of(&img).map_or(Clip::None, Clip::Image),
        Grab::Clip(clip) => clip,
        Grab::Look => read(),
    }
}

/// The attachments a paste gives, each handed to `send` when it's ready; runs on a worker thread. `read` reads the
/// clipboard, for `Grab::Look`.
fn paste_attachments(grab: Grab, read: impl FnOnce() -> Clip, send: &dyn Fn(Result<Attachment, String>)) {
    match clip_of(grab, read) {
        Clip::Image(img) => send(store::image_attachment(image::DynamicImage::ImageRgba8(img), PASTED_IMAGE.into())),
        Clip::Files(paths) => paths.iter().for_each(|p| send(store::attachment_from_path(p))),
        Clip::None => {}
    }
}

/// A paste into the Code screen's composer, on a worker thread: pictures attached, other files as their paths.
fn code_paste(grab: Grab, read: impl FnOnce() -> Clip, tx: code::PicTx) {
    match clip_of(grab, read) {
        Clip::Image(img) => tx.send(code::PicIn::made(store::image_attachment(image::DynamicImage::ImageRgba8(img), PASTED_IMAGE.into()))),
        Clip::Files(paths) => code::pics_from_files(paths, tx),
        Clip::None => {}
    }
}

/// egui's image (premultiplied alpha) as straight RGBA.
fn rgba_of(img: &egui::ColorImage) -> Option<image::RgbaImage> {
    let [w, h] = img.size;
    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    image::RgbaImage::from_raw(w as u32, h as u32, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Send queued while the model starts goes out only from where it was pressed: once the model
    /// is Ready, another open chat (or another message being edited) would have got it.
    #[test]
    fn a_send_queued_while_the_model_starts_stays_with_its_chat() {
        let queued = QueuedSend { chat: "a".into(), edit: None };
        assert_eq!(queued.why_not_sent("a", None), None);
        assert!(queued.why_not_sent("b", None).is_some_and(|why| why.contains("another chat")));
        assert!(queued.why_not_sent("a", Some(2)).is_some());
        let editing = QueuedSend { chat: "a".into(), edit: Some(2) };
        assert_eq!(editing.why_not_sent("a", Some(2)), None);
        assert!(editing.why_not_sent("a", None).is_some());
        assert!(editing.why_not_sent("a", Some(1)).is_some());
        assert!(editing.why_not_sent("b", Some(2)).is_some());
    }

    #[test]
    fn estimate_ignores_reasoning_and_empty_assistant_turns() {
        let mut s = Settings::default();
        s.system.clear();
        s.memory = false;
        s.artifacts = false;
        let mut chat = Chat::default();
        chat.messages.push(Message::user("x".repeat(300), vec![]));
        let base = estimate_chat_tokens(&s, &chat);
        assert_eq!(base, 4 + 100);
        chat.messages.push(Message { role: "assistant".into(), content: "y".repeat(30), reasoning: "z".repeat(9000), ..Default::default() });
        assert_eq!(estimate_chat_tokens(&s, &chat), base + 4 + 10);
        chat.messages.push(Message { role: "assistant".into(), reasoning: "z".repeat(9000), ..Default::default() });
        assert_eq!(estimate_chat_tokens(&s, &chat), base + 4 + 10);
    }

    #[test]
    fn yaml_quoting() {
        assert_eq!(yaml_str("plain"), "\"plain\"");
        assert_eq!(yaml_str(r#"a "b" \c"#), r#""a \"b\" \\c""#);
        assert_eq!(yaml_str("l1\nl2\t\u{1}"), "\"l1\\nl2\\t\\u0001\"");
        assert_eq!(yaml_str("qwen3:32b #x"), "\"qwen3:32b #x\"");
    }

    #[test]
    fn argv_matching() {
        // OpenCode: interactive sessions count, the background service doesn't
        let oc_tui: Vec<&[u8]> = vec![b"opencode"];
        let oc_node: Vec<&[u8]> = vec![b"/usr/bin/node", b"/home/u/.local/bin/opencode", b"run"];
        let oc_svc: Vec<&[u8]> = vec![b"/home/u/.opencode/bin/opencode", b"serve", b"--service"];
        let oc_pty: Vec<&[u8]> = vec![b"/home/u/.cache/opencode/bin/opencode-pty/0.6/opencode-pty", b"daemon"];
        assert!(runs_tool(&oc_tui, "opencode") && !is_opencode_service(&oc_tui));
        assert!(runs_tool(&oc_node, "opencode") && !is_opencode_service(&oc_node));
        assert!(runs_tool(&oc_svc, "opencode") && is_opencode_service(&oc_svc));
        assert!(!runs_tool(&oc_pty, "opencode"));

        // DeepSeek Harness: `node …/.bin/dsh web --patch <file>`, not an editor or the terminal that launched it
        let patch = "/r/dsh-patch.yml";
        let dsh: Vec<&[u8]> = vec![b"node", b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml"];
        let dsh_direct: Vec<&[u8]> = vec![b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml"];
        assert!(is_panel_dsh(&dsh, patch) && is_panel_dsh(&dsh_direct, patch));
        assert!(!is_panel_dsh(&dsh, "/r/dsh-patch.yml.bak"));
        let vim: Vec<&[u8]> = vec![b"vim", b"/r/dsh-patch.yml"];
        assert!(!is_panel_dsh(&vim, patch));
        let konsole: Vec<&[u8]> = vec![
            b"konsole", b"--workdir", b"/p", b"-p", b"tabtitle=DeepSeek Harness", b"-e",
            b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml",
        ];
        let kitty: Vec<&[u8]> = vec![b"kitty", b"--directory", b"/p", b"--title", b"t", b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml"];
        assert!(!is_panel_dsh(&konsole, patch) && !is_panel_dsh(&kitty, patch));

        // Aider: `~/.local/bin/aider` is a uv script, so the process is `python …/aider …`
        let meta = "/r/aider-model.json";
        let aider: Vec<&[u8]> = vec![
            b"/home/u/.local/share/uv/tools/aider-chat/bin/python", b"/home/u/.local/bin/aider",
            b"--model", b"openai/local", b"--model-metadata-file", b"/r/aider-model.json",
        ];
        let aider_plain: Vec<&[u8]> = vec![b"aider", b"--model-metadata-file", b"/r/aider-model.json"];
        assert!(is_panel_aider(&aider, meta) && is_panel_aider(&aider_plain, meta));
        let term: Vec<&[u8]> = vec![b"/usr/bin/konsole", b"-e", b"/home/u/.local/bin/aider", b"--model-metadata-file", b"/r/aider-model.json"];
        assert!(!is_panel_aider(&term, meta));
        let other_aider: Vec<&[u8]> = vec![b"aider", b"--model-metadata-file", b"/elsewhere/aider-model.json"];
        assert!(!is_panel_aider(&other_aider, meta));

        // Hermes: the installed launcher runs `python3 -I -c '<script>' …` and names the process `hermes`
        let script: &[u8] = b"import os, re, sys\nsys.path.insert(0, '/home/u/.hermes/hermes-agent')\n# dashboard gateway hermes\n";
        let py: &[u8] = b"/home/u/.hermes/tools/python-3.14/bin/python3";
        let dash: Vec<&[u8]> = vec![py, b"-I", b"-c", script, b"dashboard", b"--port", b"9119", b"--host", b"127.0.0.1", b"--no-open", b"--skip-build"];
        let gateway: Vec<&[u8]> = vec![py, b"-I", b"-c", script, b"gateway", b"run"];
        let stopper: Vec<&[u8]> = vec![py, b"-I", b"-c", script, b"dashboard", b"--stop"];
        let tui: Vec<&[u8]> = vec![py, b"-I", b"-c", script];
        assert!(is_hermes_dashboard(b"hermes", &dash));
        assert!(!is_hermes_dashboard(b"hermes", &gateway) && is_hermes_gateway(b"hermes", &gateway));
        assert!(!is_hermes_gateway(b"hermes", &dash));
        assert!(!is_hermes_dashboard(b"hermes", &stopper));
        assert!(!is_hermes_dashboard(b"hermes", &tui) && !is_hermes_gateway(b"hermes", &tui));
        // some other python3 whose argv happens to say `dashboard` is not Hermes
        let other_py: Vec<&[u8]> = vec![py, b"-I", b"-c", b"print(1)", b"dashboard"];
        assert!(!is_hermes_dashboard(b"python3", &other_py));
        // other install layouts: `hermes dashboard`, `python …/hermes dashboard` (comm is then the interpreter)
        let venv: Vec<&[u8]> = vec![b"/home/u/.hermes/venv/bin/python", b"/home/u/.local/bin/hermes", b"dashboard", b"--port", b"9119"];
        let direct: Vec<&[u8]> = vec![b"hermes", b"dashboard"];
        assert!(is_hermes_dashboard(b"python", &venv) && is_hermes_dashboard(b"hermes", &direct));
        let notes: Vec<&[u8]> = vec![b"less", b"hermes-dashboard-notes.txt"];
        assert!(!is_hermes_dashboard(b"less", &notes));
    }

    #[test]
    fn lru_evicts_least_recent_but_never_this_frames() {
        let mut c: Lru<u32> = Lru { cap: 2, ..Default::default() };
        c.begin_frame();
        c.insert(1, 1);
        c.begin_frame();
        c.insert(2, 2);
        c.begin_frame();
        assert!(c.get(1).is_some()); // 1 is now the most recent
        c.insert(3, 3); // evicts 2
        assert!(c.map.contains_key(&1) && c.map.contains_key(&3) && !c.map.contains_key(&2));
        // more entries in use this frame than capacity: grow instead of thrashing
        c.begin_frame();
        c.get(1);
        c.get(3);
        c.insert(4, 4);
        assert_eq!(c.map.len(), 3);
        // once they're off screen the excess is trimmed, keeping the most recent
        c.begin_frame();
        c.get(4);
        c.begin_frame();
        c.begin_frame();
        assert_eq!(c.map.len(), 2);
        assert!(c.map.contains_key(&4));
    }

    // ---- paste
    const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

    fn key_v(pressed: bool, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key { key: Key::V, physical_key: Some(Key::V), pressed, repeat: false, modifiers }
    }

    /// One frame of a bare egui context holding Chat's composer, focused. Its events go through `take_pastes` first,
    /// as `raw_input_hook` sends them; the pastes it took come back.
    fn composer_frame(ctx: &egui::Context, paste: &mut PasteIn, text: &mut String, events: Vec<egui::Event>, read: &mut dyn FnMut() -> Clip) -> Vec<Grab> {
        composer_frame_of(To::Chat, ctx, paste, text, events, read)
    }

    /// The same with the composer of Chat or the Code screen.
    fn composer_frame_of(to: To, ctx: &egui::Context, paste: &mut PasteIn, text: &mut String, events: Vec<egui::Event>, read: &mut dyn FnMut() -> Clip) -> Vec<Grab> {
        let mut raw = egui::RawInput { events, ..Default::default() };
        let grabs = take_pastes(paste, ctx, Some(to), &mut raw, read);
        let id = if to == To::Chat { composer_id() } else { code::composer_id() };
        let _ = ctx.run_ui(raw, |ui| {
            let r = ui.add(egui::TextEdit::multiline(text).id(id));
            if !r.has_focus() {
                r.request_focus();
            }
        });
        grabs
    }

    /// What the worker thread makes of the pastes.
    fn attachments_of(grabs: Vec<Grab>, read: fn() -> Clip) -> Vec<Result<Attachment, String>> {
        let got = std::cell::RefCell::new(vec![]);
        for g in grabs {
            paste_attachments(g, read, &|r| got.borrow_mut().push(r));
        }
        got.into_inner()
    }

    fn no_clipboard() -> Clip {
        panic!("this paste must not read the clipboard")
    }

    /// A screenshot (Print Screen, Snipping Tool) reaches the composer as `Event::PasteImage`: it becomes an
    /// attachment, scaled to the size images are sent at, and no text goes in.
    #[test]
    fn a_pasted_screenshot_becomes_an_attachment() {
        let ctx = egui::Context::default();
        let (mut paste, mut text) = (PasteIn::default(), String::new());
        composer_frame(&ctx, &mut paste, &mut text, vec![], &mut no_clipboard);
        let shot = Arc::new(egui::ColorImage::filled([3840, 2160], Color32::from_rgb(40, 120, 200)));
        let grabs = composer_frame(&ctx, &mut paste, &mut text, vec![egui::Event::PasteImage(shot)], &mut no_clipboard);
        assert!(text.is_empty());
        assert!(matches!(grabs.as_slice(), [Grab::Image(_)]), "{grabs:?}");
        let got = attachments_of(grabs, no_clipboard);
        let [Ok(a)] = got.as_slice() else { panic!("{got:?}") };
        assert_eq!((a.name.as_str(), a.kind.as_str()), (PASTED_IMAGE, "image"));
        let jpeg = base64::engine::general_purpose::STANDARD.decode(&a.data).unwrap();
        let img = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (1280, 720));
        assert!(img.get_pixel(640, 360).0.iter().zip([40u8, 120, 200]).all(|(a, b)| a.abs_diff(b) <= 6), "{:?}", img.get_pixel(640, 360));
        // Ctrl+V going up asks nothing more
        assert!(composer_frame(&ctx, &mut paste, &mut text, vec![key_v(false, CTRL)], &mut no_clipboard).is_empty());
    }

    /// Text pastes as it always did, and never makes the clipboard be read again.
    #[test]
    fn text_still_pastes_as_text() {
        let ctx = egui::Context::default();
        let (mut paste, mut text) = (PasteIn::default(), String::new());
        composer_frame(&ctx, &mut paste, &mut text, vec![], &mut no_clipboard);
        let events = vec![egui::Event::Paste("Look at this:\nhttps://example.com/cat.png".into()), key_v(false, CTRL)];
        assert!(composer_frame(&ctx, &mut paste, &mut text, events, &mut no_clipboard).is_empty());
        assert_eq!(text, "Look at this:\nhttps://example.com/cat.png");
    }

    /// Firefox's Copy image puts the image's address beside the image: the image is attached instead of the address.
    /// An address copied on its own still pastes as text.
    #[test]
    fn a_link_with_an_image_beside_it_attaches_the_image() {
        let ctx = egui::Context::default();
        let (mut paste, mut text) = (PasteIn::default(), String::new());
        composer_frame(&ctx, &mut paste, &mut text, vec![], &mut no_clipboard);
        let url = "https://example.com/cat.png";
        let mut reads = 0;
        let grabs = composer_frame(&ctx, &mut paste, &mut text, vec![egui::Event::Paste(url.into())], &mut || {
            reads += 1;
            Clip::Image(image::RgbaImage::from_pixel(64, 48, image::Rgba([200, 10, 10, 255])))
        });
        assert_eq!((reads, text.as_str()), (1, ""));
        let got = attachments_of(grabs, no_clipboard);
        assert!(matches!(got.as_slice(), [Ok(a)] if a.kind == "image" && a.name == PASTED_IMAGE), "{got:?}");
        let grabs = composer_frame(&ctx, &mut paste, &mut text, vec![egui::Event::Paste(url.into())], &mut || Clip::None);
        assert!(grabs.is_empty());
        assert_eq!(text, url);
    }

    /// GNOME Files' Copy puts the file beside its path: the file is attached, as a drop would. The same path copied as
    /// text (from a terminal, say) stays text.
    #[test]
    fn copied_files_are_attached() {
        let dir = std::env::temp_dir().join(format!("llm-panel-paste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("diagram.png");
        image::RgbaImage::from_pixel(300, 200, image::Rgba([10, 200, 10, 255])).save(&png).unwrap();
        let path_text = png.to_string_lossy().into_owned();

        let ctx = egui::Context::default();
        let (mut paste, mut text) = (PasteIn::default(), String::new());
        composer_frame(&ctx, &mut paste, &mut text, vec![], &mut no_clipboard);
        let grabs = composer_frame(&ctx, &mut paste, &mut text, vec![egui::Event::Paste(path_text.clone())], &mut || Clip::Files(vec![png.clone()]));
        assert!(text.is_empty());
        let [Grab::Clip(Clip::Files(files))] = grabs.as_slice() else { panic!("{grabs:?}") };
        assert_eq!(files, &vec![png.clone()]);
        // the app hands them to add_paths, which makes each one with attachment_from_path
        let got = attachments_of(grabs, no_clipboard);
        assert!(matches!(got.as_slice(), [Ok(a)] if a.kind == "image" && a.name == "diagram.png"), "{got:?}");

        let grabs = composer_frame(&ctx, &mut paste, &mut text, vec![egui::Event::Paste(path_text.clone())], &mut || Clip::None);
        assert!(grabs.is_empty());
        assert_eq!(text, path_text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Ctrl+V that brought no event (Explorer's copied files: no text, no image) reads the clipboard once, as V goes
    /// up; so does Ctrl+Shift+V. Nothing is taken while the composer doesn't have focus.
    #[test]
    fn a_ctrl_v_that_brought_nothing_reads_the_clipboard_once() {
        let mut p = PasteIn::default();
        let ctrl_shift = Modifiers { shift: true, ..CTRL };
        let mut read = no_clipboard;
        let mut ev = vec![key_v(false, CTRL)];
        assert!(matches!(p.take(&mut ev, Some(To::Chat), &mut read).as_slice(), [Grab::Look]));
        assert_eq!(ev.len(), 1, "the key event stays");
        let mut ev = vec![egui::Event::Paste("hi".into())];
        assert!(p.take(&mut ev, Some(To::Chat), &mut read).is_empty());
        let mut ev = vec![key_v(false, CTRL)];
        assert!(p.take(&mut ev, Some(To::Chat), &mut read).is_empty(), "a paste came: nothing more");
        let mut ev = vec![key_v(true, ctrl_shift), key_v(true, ctrl_shift), key_v(false, ctrl_shift)];
        assert!(matches!(p.take(&mut ev, Some(To::Chat), &mut read).as_slice(), [Grab::Look]), "once, however long it's held");
        let mut ev = vec![key_v(true, Modifiers::NONE), key_v(false, Modifiers::NONE)];
        assert!(p.take(&mut ev, Some(To::Chat), &mut read).is_empty(), "typing v");
        let img = Arc::new(egui::ColorImage::filled([2, 2], Color32::RED));
        let mut ev = vec![egui::Event::PasteImage(img), egui::Event::Paste("https://example.com/a.png".into()), key_v(false, CTRL)];
        assert!(p.take(&mut ev, None, &mut read).is_empty());
        assert_eq!(ev.len(), 3, "events for other widgets stay");
    }

    /// The Code screen's composer takes copied pictures, with the other files copied beside them as their paths (as a
    /// drop does); files with no picture among them paste as their paths, as before. Pastes go to the composer that
    /// has focus.
    #[test]
    fn the_code_composer_takes_copied_pictures_and_keeps_other_files_as_paths() {
        let dir = std::env::temp_dir().join(format!("lp-code-paste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("shot.png");
        image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255])).save(&png).unwrap();
        let txt = dir.join("notes.txt");
        std::fs::write(&txt, "hi").unwrap();
        let (png_s, txt_s) = (png.to_string_lossy().into_owned(), txt.to_string_lossy().into_owned());
        let ctx = egui::Context::default();
        let mut paste = PasteIn::default();
        let mut text = String::new();
        let frame = |paste: &mut PasteIn, text: &mut String, t: &str, files: Vec<PathBuf>| {
            composer_frame_of(To::Code, &ctx, paste, text, vec![egui::Event::Paste(t.into())], &mut || Clip::Files(files.clone()))
        };
        // (the first frame gives the composer focus)
        assert!(composer_frame_of(To::Code, &ctx, &mut paste, &mut text, vec![], &mut no_clipboard).is_empty());
        let grabs = frame(&mut paste, &mut text, &format!("{png_s}\n{txt_s}"), vec![png.clone(), txt.clone()]);
        assert!(matches!(grabs.as_slice(), [Grab::Clip(Clip::Files(f))] if f == &[png.clone(), txt.clone()]));
        assert!(text.is_empty(), "the worker hands the composer the other file's path");
        assert!(frame(&mut paste, &mut text, &txt_s, vec![txt.clone()]).is_empty());
        assert_eq!(text, txt_s, "no picture: the text stays");
        text.clear();
        assert_eq!(frame(&mut paste, &mut text, &png_s, vec![png.clone()]).len(), 1);
        assert!(text.is_empty(), "only a picture: nothing typed");
        // Chat's composer has focus: the Code screen takes nothing
        composer_frame(&ctx, &mut paste, &mut String::new(), vec![], &mut no_clipboard);
        let mut raw = egui::RawInput { events: vec![egui::Event::Paste(png_s.clone())], ..Default::default() };
        assert!(take_pastes(&mut paste, &ctx, Some(To::Code), &mut raw, &mut || Clip::Files(vec![png.clone()])).is_empty());
        assert_eq!(raw.events.len(), 1);
        // the worker: a picture of the one, the path of the other, then done
        let (tx, rx) = code::PicTx::for_test();
        code_paste(Grab::Clip(Clip::Files(vec![png.clone(), txt.clone()])), no_clipboard, tx);
        let got: Vec<code::PicIn> = rx.try_iter().collect();
        assert!(matches!(got.as_slice(), [code::PicIn::Pic(p), code::PicIn::Path(t), code::PicIn::Done] if p.mime == "image/jpeg" && t == &txt));
        // a copied image (a screenshot), and a Ctrl+V that found one on the clipboard
        let (tx, rx) = code::PicTx::for_test();
        code_paste(Grab::Image(Arc::new(egui::ColorImage::filled([4, 3], Color32::RED))), no_clipboard, tx);
        assert!(matches!(rx.try_iter().collect::<Vec<_>>().as_slice(), [code::PicIn::Pic(p), code::PicIn::Done] if p.mime == "image/jpeg"));
        let (tx, rx) = code::PicTx::for_test();
        code_paste(Grab::Look, || Clip::Image(image::RgbaImage::new(2, 2)), tx);
        assert!(matches!(rx.try_iter().collect::<Vec<_>>().as_slice(), [code::PicIn::Pic(_), code::PicIn::Done]));
        let (tx, rx) = code::PicTx::for_test();
        code_paste(Grab::Look, || Clip::None, tx);
        assert!(matches!(rx.try_iter().collect::<Vec<_>>().as_slice(), [code::PicIn::Done]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_that_names_a_copied_thing() {
        for t in [
            "https://example.com/cat.png",
            "  http://x.org/a?b=c  ",
            "file:///home/u/a.png",
            "/home/u/Pictures/My shot.png",
            "/home/u/a.png\n/home/u/b.png\n",
            "C:\\Users\\u\\a.png",
            "\\\\server\\share\\a.png",
            "data:image/png;base64,iVBORw0KGgo=",
        ] {
            assert!(names_copied_thing(t), "{t:?}");
        }
        let many = "/a\n".repeat(300);
        for t in ["", "  \n ", "hello", "see https://example.com/cat.png", "https://example.com/a b.png", "~/a.png", "a.png", "https://a.org\nand words", &many] {
            assert!(!names_copied_thing(t), "{t:?}");
        }
    }

    /// A "remote" profile shows this machine's RAM and VRAM only when it's served from here.
    #[test]
    fn loopback_endpoints_are_on_this_machine() {
        for url in ["http://127.0.0.1:11434/v1", "http://localhost:1234/v1", "http://LOCALHOST:8080", "http://[::1]:8000/v1", " http://127.0.0.2:9000/v1 "] {
            assert!(App::on_this_machine(url), "{url}");
        }
        for url in ["https://openrouter.ai/api/v1", "http://192.168.1.20:11434/v1", "http://100.64.0.7:8080/v1", "http://localhost.example.com/v1", "", "not a url"] {
            assert!(!App::on_this_machine(url), "{url}");
        }
    }
}
