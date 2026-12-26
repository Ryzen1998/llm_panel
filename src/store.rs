//! Settings, chats and attachments — backward-compatible with existing JSON files.
use crate::effort::Effort;
use crate::vendor::Vendor;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A path as the user knows it: `/home/me/x` as `~/x`, on Windows `C:\Users\me\x` as `~\x`.
pub fn tilde(p: &str) -> String {
    let Ok(home) = std::env::var("HOME") else { return p.to_string() };
    // (also the home as a canonical path is spelled: one reached through a link, or `..`)
    let real = crate::platform::fs::canonicalize(Path::new(&home)).ok().map(|r| r.to_string_lossy().into_owned());
    std::iter::once(home).chain(real).find_map(|h| under(p, &h, crate::platform::WINDOWS)).unwrap_or_else(|| p.to_string())
}

fn under(p: &str, home: &str, windows: bool) -> Option<String> {
    let sep: &[char] = if windows { &['/', '\\'] } else { &['/'] };
    let home = home.trim_end_matches(sep);
    let rest = p.strip_prefix(home).filter(|r| !home.is_empty() && (r.is_empty() || r.starts_with(sep)))?;
    Some(format!("~{rest}"))
}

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

/// Case-folds one char for search: per-char lowercase, with Greek final sigma 'ς' folded to 'σ'.
/// `str::to_lowercase` picks σ/ς by position in the word, so text and query lowered separately
/// could differ; folding both through this makes them agree.
pub fn fold_char(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase().map(|l| if l == 'ς' { 'σ' } else { l })
}

/// [`fold_char`] over a whole string.
pub fn fold_lower(s: &str) -> String {
    s.chars().flat_map(fold_char).collect()
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero(n: &usize) -> bool {
    *n == 0
}
fn default_term_height() -> f32 {
    280.0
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

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct ModelProfile {
    /// Names the profile for good (its key, and the Plan and Build choices): see `keys::ensure_ids`.
    pub id: String,
    pub name: String,
    /// Who runs the model, for a remote profile.
    #[serde(skip_serializing_if = "Vendor::is_other")]
    pub vendor: Vendor,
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
    /// What the company's own list said about the model when it was picked (`vendor`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listed: Option<crate::vendor::Model>,
    /// Remote only: optional API key. Kept in its own file (`keys`), never written here; read here
    /// from settings saved before there was one.
    #[serde(skip_serializing)]
    pub api_key: String,
    /// Context length for remote endpoints (or default for custom local models).
    pub default_ctx: u64,
    /// Local only: extra CLI args passed to llama-server.
    pub extra_args: String,
    /// Glimmer only: how it's started (`glimmer::Preset`'s key; none: Automatic).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preset: String,
}

impl Default for ModelProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: crate::server::MODEL_NAME.into(),
            vendor: Vendor::Other,
            is_remote: false,
            model: crate::server::MODEL_FILE.into(),
            mmproj: String::new(),
            use_script: true,
            port: crate::server::PORT,
            base_url: String::new(),
            listed: None,
            api_key: String::new(),
            default_ctx: 131072,
            extra_args: String::new(),
            preset: String::new(),
        }
    }
}

impl std::fmt::Debug for ModelProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key = if self.api_key.is_empty() { "none" } else { "set" };
        f.debug_struct("ModelProfile")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("vendor", &self.vendor)
            .field("is_remote", &self.is_remote)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("port", &self.port)
            .field("key", &key)
            .finish_non_exhaustive()
    }
}

impl ModelProfile {
    pub fn completions_url(&self) -> String {
        if self.is_remote {
            let base = self.address();
            if base.ends_with("/chat/completions") {
                base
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
        } else if self.is_glimmer() {
            // (its folder's name, as its server lists it)
            self.model.rsplit('/').next().unwrap_or(&self.model)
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
    /// Chat's Think switch; `think_effort` is how hard the model thinks while it's on.
    pub thinking: bool,
    pub think_effort: Effort,
    pub show_thinking: bool,
    pub auto_compact: bool,
    pub compact_at: u32,
    pub text_size: f32,
    /// The Qt window's theme (`design/system/themes`): one's name, or "system" to go with the
    /// desktop's light or dark setting, with `theme_light` or `theme_dark`. A name nobody knows is
    /// Graphite to the window.
    pub theme: String,
    pub theme_light: String,
    pub theme_dark: String,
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
    /// The model of this computer opened to the user's Tailscale network ([`crate::share`]).
    pub share: bool,
    pub auto_title: bool,
    pub win_size: Option<[f32; 2]>,
    pub presets: Vec<PromptPreset>,
    pub profiles: Vec<ModelProfile>,
    pub active_profile: usize,
    pub folders: Vec<String>,
    pub collapsed_folders: Vec<String>,
    pub recent: Vec<String>,
    /// Project folders opened on the Code screen, newest first.
    pub code_projects: Vec<String>,
    /// Think on the Code screen (the agent reasons before it acts), and how hard while it's on.
    pub code_think: bool,
    pub code_effort: Effort,
    /// The Code screen's models, by profile id: for Plan mode, and for the others. Unset: the
    /// profile in use (see `code_models`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_plan_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_build_model: Option<String>,
    /// The Code screen's approval mode per project folder (`review`, `turbo` or `plan`; Ask otherwise).
    pub code_modes: std::collections::BTreeMap<String, String>,
    /// The Code screen terminal's Run command per project folder.
    #[serde(default)]
    pub code_run: std::collections::BTreeMap<String, String>,
    /// The Code screen terminal's height, in points.
    #[serde(default = "default_term_height")]
    pub term_height: f32,
    /// Long-term memory: the note in `~/local-llm/memory.md` goes into every chat (see `memory`).
    #[serde(default = "default_true")]
    pub memory: bool,
    /// The window's Artifacts switch: while it's on, its Chat replies get the artifact rule (see
    /// `Core::set_artifacts_rule`).
    #[serde(default = "default_true")]
    pub artifacts: bool,
    /// The user took Glimmer out of the list of models: it isn't put back (`glimmer::list_in`).
    #[serde(skip_serializing_if = "is_false")]
    pub glimmer_removed: bool,
    /// Set by [`Settings::load`] when `panel-state.json` exists but couldn't be read or parsed.
    /// Defaults are in use; the message says where the file was copied to, or that nothing is saved
    /// over it. Never serialized.
    #[serde(skip)]
    pub load_error: Option<String>,
    /// The API keys these settings were given (see `keys::sync`). Never serialized.
    #[serde(skip)]
    pub keys_seen: crate::keys::Seen,
    /// Set by [`Settings::load`] when the file must not be replaced: it couldn't be read, or not be
    /// copied aside. [`Settings::save`] then refuses, so the next start can read it again. Carry it
    /// over when making new settings out of these.
    #[serde(skip)]
    pub keep_file: bool,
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
            think_effort: Effort::default(),
            show_thinking: false,
            auto_compact: true,
            compact_at: 85,
            text_size: 14.5,
            theme: "graphite".into(),
            theme_light: "chalk".into(),
            theme_dark: "graphite".into(),
            sidebar_open: true,
            enter_sends: true,
            notify_done: true,
            auto_start: true,
            idle_unload_mins: 20,
            share: false,
            auto_title: false,
            win_size: None,
            presets: default_presets(),
            profiles: vec![ModelProfile::default()],
            active_profile: 0,
            folders: vec![],
            collapsed_folders: vec![],
            recent: vec![],
            code_projects: vec![],
            code_think: true,
            code_effort: Effort::default(),
            code_plan_model: None,
            code_build_model: None,
            code_modes: Default::default(),
            code_run: Default::default(),
            term_height: default_term_height(),
            memory: true,
            artifacts: true,
            glimmer_removed: false,
            load_error: None,
            keys_seen: Default::default(),
            keep_file: false,
            extra: Default::default(),
        }
    }
}

impl Settings {
    pub(crate) fn path() -> PathBuf {
        root().join("panel-state.json")
    }
    /// Loads settings, falling back to defaults; `load_error` then says why, and callers should
    /// show it to the user. A file that doesn't parse is copied to
    /// `panel-state.json.corrupt-<timestamp>` first. One that can't be read (its permissions, a
    /// disk error) or copied is never saved over (`keep_file`): the next start may read it.
    pub fn load() -> Self {
        let mut s = Self::load_from(&Self::path());
        crate::glimmer::list_in(&mut s);
        s
    }
    fn load_from(path: &Path) -> Self {
        let failed = |why: String, keep_file: bool, then: String| Self {
            load_error: Some(format!("Couldn't read {} ({why}); using default settings — {then}.", path.display())),
            keep_file,
            ..Self::default()
        };
        let not_saved = "changes to settings won't be saved, so that nothing replaces it. Once it can be read, start LocalLM again";
        let mut s = match std::fs::read(path) {
            Ok(bytes) => match std::str::from_utf8(&bytes).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Self>(t).map_err(|e| e.to_string())) {
                Ok(s) => s,
                Err(why) => match set_aside(path, &bytes) {
                    Ok(backup) => failed(why, false, format!("a copy was kept at {}", backup.display())),
                    Err(e) => failed(why, true, format!("it couldn't be backed up ({e}), so {not_saved}")),
                },
            },
            // (a link to a file that isn't there, such as one on a drive not mounted, is a file too)
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && std::fs::symlink_metadata(path).is_err() => Self::default(),
            Err(e) => failed(e.to_string(), true, not_saved.into()),
        };
        if s.profiles.is_empty() {
            s.profiles.push(ModelProfile::default());
        }
        if s.active_profile >= s.profiles.len() {
            s.active_profile = 0;
        }
        if s.presets.is_empty() {
            s.presets = default_presets();
        }
        crate::keys::fill(&mut s, path);
        s
    }
    /// Atomically writes `panel-state.json` (temp file + fsync + rename), after any API key changed
    /// in these settings went into the keys' file. Refused while the file there is one these
    /// settings were never read from (`keep_file`).
    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::path())
    }
    fn save_to(&self, path: &Path) -> Result<(), String> {
        if self.keep_file {
            return Err(format!("Settings weren't saved: {} couldn't be read when LocalLM started, and it isn't replaced. Once it can be read, start LocalLM again.", tilde(&path.to_string_lossy())));
        }
        crate::keys::sync(self).map_err(|e| format!("Couldn't save settings: {e}"))?;
        let json = serde_json::to_string_pretty(self).map_err(|e| format!("Couldn't save settings: {e}"))?;
        write_atomic(path, json.as_bytes()).map_err(|e| format!("Couldn't save settings: {e}"))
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
    /// Facts saved to memory from this message with "Remember this" (shown under it, with Undo).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remembered: Vec<String>,
    /// A reply: the name of the model that wrote it (its profile's). Empty in chats from before
    /// this was kept: nobody can say then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
}

impl Message {
    /// Whose words a reply is, as its head and an export say it: the model's short name.
    pub fn by(&self) -> &str {
        match crate::glimmer::short_name(&self.model) {
            "" => "Assistant",
            n => n,
        }
    }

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

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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
    /// Saves the chat and bumps `updated` to now. A no-op (`Ok`) for empty or temporary chats.
    pub fn save(&mut self) -> Result<(), String> {
        if self.messages.is_empty() || self.temporary {
            return Ok(());
        }
        self.updated = now();
        self.save_keep_time()
    }
    /// Saves the chat without touching `updated` (for metadata-only changes such as pin, folder,
    /// rename or branch switch). A no-op (`Ok`) for empty or temporary chats.
    pub fn save_keep_time(&self) -> Result<(), String> {
        if self.messages.is_empty() || self.temporary {
            return Ok(());
        }
        let json = serde_json::to_string(self).map_err(|e| format!("Couldn't save chat: {e}"))?;
        write_atomic(&self.path(), json.as_bytes()).map_err(|e| format!("Couldn't save chat \"{}\": {e}", self.title))
    }
    /// Deletes the chat's file; one that never had any is deleted already.
    pub fn delete(&self) -> Result<(), String> {
        match std::fs::remove_file(self.path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't delete chat \"{}\": {e}", self.title)),
            _ => Ok(()),
        }
    }
    /// Whether the title or a message contains `q`, compared case-folded (the search's fallback for
    /// text inside words: see `search::find`).
    pub fn matches(&self, q: &str) -> bool {
        let q = fold_lower(q);
        fold_lower(&self.title).contains(&q) || self.messages.iter().any(|m| fold_lower(&m.content).contains(&q))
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

/// Keeps `bytes`, what the unusable file `path` holds, in `<name>.corrupt-<timestamp>` beside it,
/// so that `path` may be replaced. A copy there already with the same bytes will do.
pub fn set_aside(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    let base = format!("{}.corrupt-", path.file_name().unwrap_or_default().to_string_lossy());
    for e in std::fs::read_dir(dir)?.flatten() {
        if e.file_name().to_string_lossy().starts_with(&base) && std::fs::read(e.path()).is_ok_and(|b| b == bytes) {
            return Ok(e.path());
        }
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut n = 1;
    loop {
        let copy = dir.join(if n == 1 { format!("{base}{stamp}") } else { format!("{base}{stamp}-{n}") });
        // (owner-only: settings hold API keys)
        match crate::platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&copy) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(e),
            Ok(mut f) => {
                return match f.write_all(bytes).and_then(|()| f.sync_all()) {
                    Ok(()) => Ok(copy),
                    Err(e) => {
                        let _ = std::fs::remove_file(&copy);
                        Err(e)
                    }
                };
            }
        }
    }
}

/// Before `path`, which was ignored because it couldn't be used, is replaced: [`set_aside`]s what it
/// holds. An error (it can't be read or copied) means it must stay.
pub fn keep_copy(path: &Path) -> Result<(), String> {
    std::fs::read(path)
        .and_then(|b| set_aside(path, &b))
        .map(|_| ())
        .map_err(|e| format!("{} isn't replaced, because it couldn't be read or copied: {e}", tilde(&path.to_string_lossy())))
}

/// Write `bytes` to `path` atomically: a sibling temp file (of its own, so two writers at once
/// never mix) is written and fsynced, then renamed over `path`, then the directory is fsynced. The temp file is removed on failure. On Windows the
/// rename is retried for up to 3 s: antivirus, an indexer or an open editor can hold the file for
/// a moment.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let dir = path.parent().ok_or("invalid path")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut tmp_name = path.file_name().ok_or("invalid path")?.to_os_string();
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    tmp_name.push(format!(".{}-{}.tmp", std::process::id(), WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let tmp = dir.join(tmp_name);
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        let t0 = std::time::Instant::now();
        loop {
            match std::fs::rename(&tmp, path) {
                Err(e) if crate::platform::WINDOWS && e.kind() == std::io::ErrorKind::PermissionDenied && t0.elapsed() < std::time::Duration::from_secs(3) => {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                r => return r,
            }
        }
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

// ---------------------------------------------------------------- attachments
const TEXT_LIMIT: u64 = 2_000_000;
const IMAGE_MAX_SIDE: u32 = 1280;
/// The picture files LocalLM attaches as pictures, by extension.
pub const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// Whether this file is attached as a picture (by its extension).
pub fn is_image_path(p: &Path) -> bool {
    p.extension().is_some_and(|e| IMAGE_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

pub fn attachment_from_path(p: &Path) -> Result<Attachment, String> {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !p.is_file() {
        return Err(format!("{name}: not a file"));
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        e if IMAGE_EXTS.contains(&e) => {
            let img = image::open(p).map_err(|e| format!("{name}: {e}"))?;
            image_attachment(img, name)
        }
        "pdf" => {
            let out = crate::platform::command("pdftotext")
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

/// A picture given as the bytes of an image file (a pasted PNG) as an attachment. Slow for big
/// images: call it off the UI thread.
pub fn image_attachment_from_bytes(bytes: &[u8], name: String) -> Result<Attachment, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("{name}: {e}"))?;
    image_attachment(img, name)
}

/// An image as an attachment: at most `IMAGE_MAX_SIDE` pixels a side, JPEG. Slow for big images (a 4K screenshot):
/// call it off the UI thread.
pub fn image_attachment(img: image::DynamicImage, name: String) -> Result<Attachment, String> {
    let img = image::DynamicImage::ImageRgb8(on_white(img));
    let img = if img.width().max(img.height()) > IMAGE_MAX_SIDE {
        img.resize(IMAGE_MAX_SIDE, IMAGE_MAX_SIDE, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgb = img.into_rgb8();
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

/// The image's colours with its transparent parts on white, as a browser shows them. (Dropping the alpha channel
/// would leave the colour transparent pixels happen to hold, often black: a copied logo or diagram goes dark.)
pub(crate) fn on_white(img: image::DynamicImage) -> image::RgbImage {
    if !img.color().has_alpha() {
        return img.into_rgb8();
    }
    let rgba = img.into_rgba8();
    let mut out = image::RgbImage::new(rgba.width(), rgba.height());
    for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
        let [r, g, b, a] = p.0;
        let a = a as u32;
        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        *o = image::Rgb([mix(r), mix(g), mix(b)]);
    }
    out
}

pub fn fmt_k(n: u64) -> String {
    // (the companies count in thousands: "1M", "400K")
    if n >= 1_000_000 && n.is_multiple_of(10_000) {
        return format!("{}M", n as f64 / 1e6);
    }
    if n >= 100_000 && n.is_multiple_of(1000) && !n.is_multiple_of(1024) {
        return format!("{}K", n / 1000);
    }
    if n >= 10_240 {
        format!("{:.0}K", n as f64 / 1024.0)
    } else if n >= 1024 {
        format!("{:.1}K", n as f64 / 1024.0)
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_home_folder_reads_as_a_tilde() {
        for (p, home, windows, want) in [
            ("/home/me/x", "/home/me", false, Some("~/x")),
            ("/home/me", "/home/me/", false, Some("~")),
            ("/home/mei/x", "/home/me", false, None),
            ("/home/me\\x", "/home/me", false, None),
            ("C:\\Users\\me\\proj", "C:\\Users\\me", true, Some("~\\proj")),
            ("C:\\Users\\me/proj", "C:\\Users\\me\\", true, Some("~/proj")),
            ("C:\\Users\\mei", "C:\\Users\\me", true, None),
            ("/x", "", false, None),
        ] {
            assert_eq!(super::under(p, home, windows).as_deref(), want, "{p} in {home}");
        }
    }

    use super::*;

    fn chat_with(text: &str) -> Chat {
        Chat { messages: vec![Message::user(text.into(), vec![])], ..Default::default() }
    }

    #[test]
    fn greek_final_sigma_matches() {
        let c = chat_with("Η ΟΔΟΣ ΕΙΝΑΙ ΜΑΚΡΙΑ");
        let q = "ΟΔΟΣ".to_lowercase(); // "οδος", final sigma
        assert!(c.matches(&q));
        assert!(c.matches("οδοσ"));
    }

    /// An attached or pasted image is a JPEG at most 1280 px a side, with its transparent parts on white.
    #[test]
    fn image_attachments_are_capped_jpegs_on_white() {
        let mut img = image::RgbaImage::from_pixel(2000, 1000, image::Rgba([0, 0, 0, 0]));
        for y in 0..500 {
            for x in 0..2000 {
                img.put_pixel(x, y, image::Rgba([200, 30, 30, 255]));
            }
        }
        let a = image_attachment(image::DynamicImage::ImageRgba8(img), "x.png".into()).unwrap();
        assert_eq!((a.name.as_str(), a.kind.as_str(), a.data_hash), ("x.png", "image", hash_str(&a.data)));
        let jpeg = base64::engine::general_purpose::STANDARD.decode(&a.data).unwrap();
        let back = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap().to_rgb8();
        assert_eq!(back.dimensions(), (1280, 640));
        let near = |p: &image::Rgb<u8>, q: [u8; 3]| p.0.iter().zip(q).all(|(a, b)| a.abs_diff(b) <= 8);
        assert!(near(back.get_pixel(640, 600), [255, 255, 255]), "transparent → white: {:?}", back.get_pixel(640, 600));
        assert!(near(back.get_pixel(640, 100), [200, 30, 30]), "opaque stays: {:?}", back.get_pixel(640, 100));
        // half-transparent black is mid grey; images without alpha are left as they are
        let half = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 128]));
        assert_eq!(on_white(image::DynamicImage::ImageRgba8(half)).get_pixel(1, 1).0, [127, 127, 127]);
        let rgb = image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3]));
        assert_eq!(on_white(image::DynamicImage::ImageRgb8(rgb)).get_pixel(1, 1).0, [1, 2, 3]);
    }

    #[test]
    fn settings_from_before_effort_levels_think_at_high() {
        let s: Settings = serde_json::from_str(r#"{"thinking": true, "code_think": false}"#).unwrap();
        assert!(s.thinking && !s.code_think);
        assert_eq!((s.think_effort, s.code_effort), (Effort::High, Effort::High));
        let s = Settings { think_effort: Effort::Low, code_effort: Effort::Max, ..s };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!((v["think_effort"].as_str(), v["code_effort"].as_str()), (Some("low"), Some("max")));
        let back: Settings = serde_json::from_value(v).unwrap();
        assert_eq!((back.think_effort, back.code_effort), (Effort::Low, Effort::Max));
    }

    #[test]
    fn settings_from_before_the_themes_stay_graphite() {
        let s: Settings = serde_json::from_str(r#"{"thinking": true}"#).unwrap();
        assert_eq!((s.theme.as_str(), s.theme_light.as_str(), s.theme_dark.as_str()), ("graphite", "chalk", "graphite"));
        // a name this version doesn't know is kept for the one that does (the window shows Graphite)
        let s: Settings = serde_json::from_str(r#"{"theme": "system", "theme_light": "fog", "theme_dark": "later"}"#).unwrap();
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!((v["theme"].as_str(), v["theme_light"].as_str(), v["theme_dark"].as_str()), (Some("system"), Some("fog"), Some("later")));
    }
}

#[cfg(test)]
mod audit_data {
    use super::*;

    #[cfg(unix)]
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lp-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    const MINE: &str = r#"{"profiles":[{"name":"My remote","is_remote":true,"api_key":"sk-secret","model":"m"}],"system":"be brief"}"#;

    /// A file that can't be read is never replaced, and is used again once it can be.
    #[test]
    #[cfg(unix)]
    fn settings_that_cant_be_read_stay_and_come_back() {
        let _alone = crate::keys::TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let d = dir("unreadable");
        // (its key goes to the keys' file)
        std::fs::create_dir_all(root()).unwrap();
        let _ = std::fs::remove_file(crate::keys::path());
        let path = d.join("panel-state.json");
        std::fs::write(&path, MINE).unwrap();
        crate::platform::fs::set_mode(&path, 0o000).unwrap();
        let mut s = Settings::load_from(&path);
        assert!(s.load_error.as_ref().unwrap().contains("won't be saved"), "{:?}", s.load_error);
        // (the message is cleared once it's been read)
        s.load_error = None;
        assert!(s.save_to(&path).unwrap_err().contains("weren't saved"));
        crate::platform::fs::set_mode(&path, 0o600).unwrap();
        // still refused: these settings are the defaults
        assert!(s.save_to(&path).is_err());
        let back = Settings::load_from(&path);
        assert_eq!((back.load_error.as_deref(), back.profile().api_key.as_str(), back.system.as_str()), (None, "sk-secret", "be brief"));
        back.save_to(&path).unwrap();
        // a link to nothing (its drive isn't mounted) stays a link
        let link = d.join("linked.json");
        std::os::unix::fs::symlink(d.join("not-here.json"), &link).unwrap();
        let s = Settings::load_from(&link);
        assert!(s.load_error.is_some() && s.save_to(&link).is_err());
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A file that doesn't parse is copied aside, then may be replaced; if it can't be copied, it
    /// may not.
    #[test]
    #[cfg(unix)]
    fn settings_that_dont_parse_are_replaced_only_once_copied() {
        let _alone = crate::keys::TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let d = dir("corrupt");
        let path = d.join("panel-state.json");
        std::fs::write(&path, &MINE[..60]).unwrap();
        crate::platform::fs::set_mode(&d, 0o500).unwrap();
        let s = Settings::load_from(&path);
        crate::platform::fs::set_mode(&d, 0o700).unwrap();
        assert!(s.keep_file && s.save_to(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), &MINE[..60]);
        let copies = || std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".corrupt-")).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect::<Vec<_>>();
        assert_eq!(copies().len(), 0);
        for _ in 0..2 {
            let s = Settings::load_from(&path);
            assert!(s.load_error.as_ref().unwrap().contains("a copy was kept"));
            assert!(!s.keep_file);
        }
        assert_eq!(copies(), [&MINE[..60]]);
        // another unreadable file in the same second gets a copy of its own
        std::fs::write(&path, "{").unwrap();
        Settings::load_from(&path).save_to(&path).unwrap();
        assert_eq!(copies().len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Two writers saving the same file at once (the Qt window's GUI thread and its chat thread
    /// both write `memory.md`): whatever happens, the file must end up as one writer's whole text,
    /// never a mix. `write_atomic` uses one fixed temp name (`<file>.tmp`), so both open, truncate
    /// and write the same temp inode.
    #[test]
    fn two_writers_never_leave_a_mixed_file() {
        let home = std::env::var("HOME").unwrap();
        let dir = PathBuf::from(home).join("audit-data-atomic");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.md");
        let a = "a".repeat(200_000);
        let b = "b".repeat(2_000);
        let mut bad = Vec::new();
        for round in 0..300 {
            let (pa, pb) = (path.clone(), path.clone());
            let (ta, tb) = (a.clone(), b.clone());
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let (b1, b2) = (barrier.clone(), barrier.clone());
            let h1 = std::thread::spawn(move || {
                b1.wait();
                write_atomic(&pa, ta.as_bytes())
            });
            let h2 = std::thread::spawn(move || {
                b2.wait();
                write_atomic(&pb, tb.as_bytes())
            });
            let (r1, r2) = (h1.join().unwrap(), h2.join().unwrap());
            let now = std::fs::read_to_string(&path).unwrap_or_default();
            if now != a && now != b {
                bad.push(format!("round {round}: {} bytes, starts {:?}…, a-ok {:?}, b-ok {:?}", now.len(), &now[..now.len().min(8)], r1.is_ok(), r2.is_ok()));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(bad.is_empty(), "{} of 300 rounds left a mixed or empty file, e.g. {:?}", bad.len(), &bad[..bad.len().min(3)]);
    }
}
