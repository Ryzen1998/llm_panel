//! Settings, chats and attachments — backward-compatible with existing JSON files.
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn root() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join("local-llm")
}
pub fn chat_dir() -> PathBuf {
    root().join("chats")
}
pub fn models_dir() -> PathBuf {
    root().join("models").join("gguf")
}
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero(n: &usize) -> bool {
    *n == 0
}
fn default_true() -> bool {
    true
}
fn default_idle_mins() -> u32 {
    20
}
fn default_top_p() -> f32 {
    0.95
}
fn default_min_p() -> f32 {
    0.05
}
fn default_repeat_penalty() -> f32 {
    1.0
}

pub fn hash_str(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PromptPreset {
    pub name: String,
    pub prompt: String,
}

pub fn default_presets() -> Vec<PromptPreset> {
    vec![
        PromptPreset {
            name: "Concise Engineer".into(),
            prompt: "Be concise and direct. Prefer clean, idiomatic code with minimal boilerplate.".into(),
        },
        PromptPreset {
            name: "Code Reviewer".into(),
            prompt: "Review the code critically for bugs, edge cases, performance issues, and maintainability. Cite exact lines.".into(),
        },
        PromptPreset {
            name: "Deep Debugger".into(),
            prompt: "Diagnose the root cause systematically. List hypotheses, explain why each fits or doesn't, and propose the minimal fix.".into(),
        },
        PromptPreset {
            name: "Writer / Editor".into(),
            prompt: "Write clearly and naturally. Avoid filler, clichés, and unnecessary hedging.".into(),
        },
    ]
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ModelProfile {
    pub name: String,
    pub is_remote: bool,
    /// Local: filename or path to GGUF. Remote: model ID sent in the API request.
    pub model: String,
    /// Local only: optional mmproj filename/path.
    pub mmproj: String,
    /// Local only: use `~/local-llm/start-server.sh` instead of launching `llama-server` directly.
    pub use_script: bool,
    /// Local: port (default 8080). Ignored for remote.
    pub port: u16,
    /// Remote only: OpenAI-compatible base URL, e.g. `http://127.0.0.1:11434/v1`.
    pub base_url: String,
    /// Remote only: optional Bearer API key.
    pub api_key: String,
    /// Context length for remote endpoints (or default for custom local models).
    pub default_ctx: u64,
    /// Local only: extra CLI args passed to llama-server.
    pub extra_args: String,
}

impl Default for ModelProfile {
    fn default() -> Self {
        Self {
            name: crate::server::MODEL_NAME.into(),
            is_remote: false,
            model: crate::server::MODEL_FILE.into(),
            mmproj: String::new(),
            use_script: true,
            port: crate::server::PORT,
            base_url: String::new(),
            api_key: String::new(),
            default_ctx: 131072,
            extra_args: String::new(),
        }
    }
}

impl ModelProfile {
    pub fn completions_url(&self) -> String {
        if self.is_remote {
            let base = self.base_url.trim_end_matches('/');
            if base.ends_with("/chat/completions") {
                base.to_string()
            } else if base.ends_with("/v1") {
                format!("{base}/chat/completions")
            } else {
                format!("{base}/v1/chat/completions")
            }
        } else {
            format!("http://127.0.0.1:{}/v1/chat/completions", self.port)
        }
    }

    pub fn api_model_id(&self) -> &str {
        if self.is_remote {
            if self.model.is_empty() { "default" } else { &self.model }
        } else if self.use_script {
            "qwen4-unbound"
        } else if self.model.is_empty() {
            "local-model"
        } else {
            &self.model
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub ctx: u64,
    pub temperature: f32,
    #[serde(default = "default_top_p")]
    pub top_p: f32,
    #[serde(default = "default_min_p")]
    pub min_p: f32,
    #[serde(default = "default_repeat_penalty")]
    pub repeat_penalty: f32,
    pub max_tokens: u32,
    pub seed: Option<i64>,
    pub system: String,
    pub thinking: bool,
    pub show_thinking: bool,
    pub auto_compact: bool,
    pub compact_at: u32,
    pub text_size: f32,
    #[serde(default = "default_true")]
    pub sidebar_open: bool,
    #[serde(default = "default_true")]
    pub enter_sends: bool,
    #[serde(default = "default_true")]
    pub notify_done: bool,
    #[serde(default = "default_true")]
    pub auto_start: bool,
    #[serde(default = "default_idle_mins")]
    pub idle_unload_mins: u32,
    pub auto_title: bool,
    pub win_size: Option<[f32; 2]>,
    pub presets: Vec<PromptPreset>,
    pub profiles: Vec<ModelProfile>,
    pub active_profile: usize,
    pub folders: Vec<String>,
    pub collapsed_folders: Vec<String>,
    pub recent: Vec<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ctx: 131072,
            temperature: 0.7,
            top_p: 0.95,
            min_p: 0.05,
            repeat_penalty: 1.0,
            max_tokens: 0,
            seed: None,
            system: String::new(),
            thinking: false,
            show_thinking: false,
            auto_compact: true,
            compact_at: 85,
            text_size: 14.5,
            sidebar_open: true,
            enter_sends: true,
            notify_done: true,
            auto_start: true,
            idle_unload_mins: 20,
            auto_title: false,
            win_size: None,
            presets: default_presets(),
            profiles: vec![ModelProfile::default()],
            active_profile: 0,
            folders: vec![],
            collapsed_folders: vec![],
            recent: vec![],
            extra: Default::default(),
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        root().join("panel-state.json")
    }
    pub fn load() -> Self {
        let mut s: Self = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if s.profiles.is_empty() {
            s.profiles.push(ModelProfile::default());
        }
        if s.active_profile >= s.profiles.len() {
            s.active_profile = 0;
        }
        if s.presets.is_empty() {
            s.presets = default_presets();
        }
        s
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(root());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = Self::path().with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, Self::path());
            }
        }
    }
    pub fn profile(&self) -> &ModelProfile {
        &self.profiles[self.active_profile.min(self.profiles.len() - 1)]
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Attachment {
    pub name: String,
    pub kind: String, // "text" | "pdf" | "image"
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String, // base64 JPEG for images
    #[serde(skip)]
    pub data_hash: u64,
}

impl Attachment {
    pub fn approx_tokens(&self) -> u64 {
        if self.kind == "image" { 800 } else { self.text.len() as u64 / 3 }
    }
    pub fn compute_hash(&mut self) {
        if self.data_hash == 0 && !self.data.is_empty() {
            self.data_hash = hash_str(&self.data);
        }
    }
    pub fn key(&self) -> u64 {
        if self.data_hash != 0 { self.data_hash } else { hash_str(&self.data) }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Message {
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reasoning: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub think_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tps: Option<f64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub stopped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Non-destructive branches rooted at this message index. Each entry is a full tail starting at this message.
    /// The slot at `sibling_idx` is empty while that branch is currently active in `Chat::messages`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub siblings: Vec<Vec<Message>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sibling_idx: usize,
}

impl Message {
    pub fn user(content: String, attachments: Vec<Attachment>) -> Self {
        Self { role: "user".into(), content, attachments, ..Default::default() }
    }
    fn hydrate_hashes(&mut self) {
        for a in &mut self.attachments {
            a.compute_hash();
        }
        for branch in &mut self.siblings {
            for m in branch {
                m.hydrate_hashes();
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Compact {
    pub upto: usize,
    pub summary: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub compact: Option<Compact>,
    pub ctx_tokens: u64,
    pub updated: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(skip)]
    pub temporary: bool,
}

impl Default for Chat {
    fn default() -> Self {
        let id = format!("{}-{:06x}", chrono::Local::now().format("%Y%m%d-%H%M%S"), fastrand::u32(..0xFFFFFF));
        Self {
            id,
            title: "New chat".into(),
            system: String::new(),
            messages: vec![],
            compact: None,
            ctx_tokens: 0,
            updated: now(),
            pinned: false,
            folder: None,
            temporary: false,
        }
    }
}

impl Chat {
    pub fn path(&self) -> PathBuf {
        chat_dir().join(format!("{}.json", self.id))
    }
    pub fn save(&mut self) {
        if self.messages.is_empty() || self.temporary {
            return;
        }
        self.updated = now();
        let _ = std::fs::create_dir_all(chat_dir());
        if let Ok(s) = serde_json::to_string(self) {
            let tmp = self.path().with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, self.path());
            }
        }
    }
    pub fn delete(&self) {
        let _ = std::fs::remove_file(self.path());
    }
    pub fn matches(&self, q: &str) -> bool {
        self.title.to_lowercase().contains(q) || self.messages.iter().any(|m| m.content.to_lowercase().contains(q))
    }
    /// Returns `(message_index, snippet)` for the first message matching `q` (lowercase).
    pub fn first_match(&self, q: &str) -> Option<(usize, String)> {
        for (i, m) in self.messages.iter().enumerate() {
            let low = m.content.to_lowercase();
            if let Some(byte_pos) = low.find(q) {
                // Find char index safely
                let char_pos = low[..byte_pos].chars().count();
                let chars: Vec<char> = m.content.chars().collect();
                let start = char_pos.saturating_sub(24);
                let end = (char_pos + q.chars().count() + 48).min(chars.len());
                let mut snip: String = chars[start..end].iter().collect();
                snip = snip.replace('\n', " ");
                if start > 0 {
                    snip = format!("…{snip}");
                }
                if end < chars.len() {
                    snip.push('…');
                }
                return Some((i, snip));
            }
        }
        None
    }
    /// Non-destructively branch at message index `i`, replacing `messages[i..]` with `replacement`.
    pub fn branch_at(&mut self, i: usize, mut replacement: Message) {
        if i >= self.messages.len() {
            self.messages.push(replacement);
            return;
        }
        let mut old_tail = self.messages.split_off(i);
        let mut siblings = std::mem::take(&mut old_tail[0].siblings);
        let old_idx = old_tail[0].sibling_idx;
        old_tail[0].sibling_idx = 0;
        if siblings.is_empty() {
            siblings.push(old_tail);
        } else if old_idx < siblings.len() {
            siblings[old_idx] = old_tail;
        } else {
            siblings.push(old_tail);
        }
        let new_idx = siblings.len();
        siblings.push(Vec::new()); // placeholder for the now-active replacement branch
        replacement.siblings = siblings;
        replacement.sibling_idx = new_idx;
        self.messages.push(replacement);
        if self.compact.as_ref().is_some_and(|k| k.upto > i) {
            self.compact = None;
        }
    }
    /// Switch to sibling branch `target` at message index `i`.
    pub fn switch_branch(&mut self, i: usize, target: usize) {
        if i >= self.messages.len() {
            return;
        }
        let count = self.messages[i].siblings.len();
        let cur_idx = self.messages[i].sibling_idx;
        if count <= 1 || target >= count || target == cur_idx {
            return;
        }
        let mut cur_tail = self.messages.split_off(i);
        let mut siblings = std::mem::take(&mut cur_tail[0].siblings);
        cur_tail[0].sibling_idx = 0;
        siblings[cur_idx] = cur_tail;
        let mut next_tail = std::mem::take(&mut siblings[target]);
        if !next_tail.is_empty() {
            next_tail[0].siblings = siblings;
            next_tail[0].sibling_idx = target;
            self.messages.extend(next_tail);
        }
        if self.compact.as_ref().is_some_and(|k| k.upto > i) {
            self.compact = None;
        }
    }
    pub fn load_all() -> Vec<Chat> {
        let mut out: Vec<Chat> = std::fs::read_dir(chat_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .filter_map(|s| serde_json::from_str::<Chat>(&s).ok())
            .map(|mut c| {
                for m in &mut c.messages {
                    m.hydrate_hashes();
                }
                c
            })
            .collect();
        out.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated.total_cmp(&a.updated)));
        out
    }
}

// ---------------------------------------------------------------- attachments
const TEXT_LIMIT: u64 = 2_000_000;
const IMAGE_MAX_SIDE: u32 = 1280;

pub fn attachment_from_path(p: &Path) -> Result<Attachment, String> {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !p.is_file() {
        return Err(format!("{name}: not a file"));
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" => {
            let img = image::open(p).map_err(|e| format!("{name}: {e}"))?;
            image_attachment(img, name)
        }
        "pdf" => {
            let out = std::process::Command::new("pdftotext")
                .args(["-layout"])
                .arg(p)
                .arg("-")
                .output()
                .map_err(|e| format!("{name}: pdftotext failed: {e}"))?;
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if text.is_empty() {
                return Err(format!("{name}: no text found (scanned PDF?)"));
            }
            Ok(Attachment { name, kind: "pdf".into(), text, data: String::new(), data_hash: 0 })
        }
        _ => {
            let len = p.metadata().map(|m| m.len()).unwrap_or(0);
            if len > TEXT_LIMIT {
                return Err(format!("{name}: too large (max 2 MB of text)"));
            }
            let raw = std::fs::read(p).map_err(|e| format!("{name}: {e}"))?;
            if raw.iter().take(8192).any(|&b| b == 0) {
                return Err(format!("{name}: binary files aren't supported"));
            }
            Ok(Attachment { name, kind: "text".into(), text: String::from_utf8_lossy(&raw).into_owned(), data: String::new(), data_hash: 0 })
        }
    }
}

pub fn image_attachment(img: image::DynamicImage, name: String) -> Result<Attachment, String> {
    let img = if img.width().max(img.height()) > IMAGE_MAX_SIDE {
        img.resize(IMAGE_MAX_SIDE, IMAGE_MAX_SIDE, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgb = img.to_rgb8();
    let mut buf = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88)
        .encode_image(&rgb)
        .map_err(|e| format!("{name}: {e}"))?;
    let data = base64::engine::general_purpose::STANDARD.encode(buf.into_inner());
    let data_hash = hash_str(&data);
    Ok(Attachment {
        name,
        kind: "image".into(),
        text: String::new(),
        data,
        data_hash,
    })
}

pub fn fmt_k(n: u64) -> String {
    if n >= 10_240 {
        format!("{:.0}K", n as f64 / 1024.0)
    } else if n >= 1024 {
        format!("{:.1}K", n as f64 / 1024.0)
    } else {
        n.to_string()
    }
}
