//! Muse Glimmer 1.5 30B on its own engine (`glimmer-exl3-cpp`): the second model LocalLM runs on
//! this computer, beside Basalt's.
//!
//! - **The folder**, `~/local-llm/glimmer-exl3-cpp`, is the user's or setup's (`setup::glimmer`):
//!   here it's only looked at ([`missing`]) and started, through its `start-glimmer.sh` (on Windows
//!   the engine's program itself, with the same arguments).
//! - **The profile**: a local one whose model lies in that folder ([`ModelProfile::is_glimmer`]),
//!   which an older LocalLM reads as a model file it can't start. It's put in the list when the
//!   folder is whole ([`list_in`]).
//! - **The key** is in the engine's own file and read there each time it's needed ([`key`]). It
//!   isn't kept, shown or logged, and has nothing to do with the API keys of `keys`: it opens only
//!   this model on this computer.
//! - **Presets** ([`Preset`]): Linux doesn't lend the card's programs any RAM, so what doesn't fit
//!   ends with an error. [`choose`] looks at the free memory first.
use crate::platform;
use crate::store::{ModelProfile, Settings, root};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FOLDER: &str = "glimmer-exl3-cpp";
/// The engine's program, as its command line starts.
pub const PROGRAM: &str = "glimmer-exl3-cpp";
pub const PORT: u16 = 8099;
pub const NAME: &str = "Muse Glimmer 1.5 30B";
/// The profile's id when LocalLM puts it in the list.
pub const ID: &str = "glimmer";
/// The model the start script names when it isn't told another.
pub const MODEL: &str = "models/honkware-uncensored-sc";
pub const DRAFTER: &str = "drafts/assistant";

pub fn folder() -> PathBuf {
    root().join(FOLDER)
}

/// What a model goes by over its answers: its name's first word, Glimmer's second ("Muse" is a maker's name).
pub fn short_name(name: &str) -> &str {
    let w = |n| name.split_whitespace().nth(n);
    w(1).filter(|g| *g == "Glimmer" && w(0) == Some("Muse")).or(w(0)).unwrap_or_default()
}

/// How it's started: its context, how the cache is kept, and whether the small drafter runs along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    /// Fast when it fits on the card, else Low memory; never a shorter context.
    #[default]
    Auto,
    Fast,
    Low,
    Safe,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Auto, Preset::Fast, Preset::Low, Preset::Safe];

    /// Its name in the settings ("" for Auto).
    pub fn key(self) -> &'static str {
        match self {
            Preset::Auto => "",
            Preset::Fast => "fast",
            Preset::Low => "low",
            Preset::Safe => "safe",
        }
    }

    /// What isn't known is Auto.
    pub fn parse(s: &str) -> Preset {
        Preset::ALL.into_iter().find(|p| p.key() == s.trim()).unwrap_or_default()
    }

    pub fn name(self) -> &'static str {
        match self {
            Preset::Auto => "Automatic",
            Preset::Fast => "Fast",
            Preset::Low => "Low memory",
            Preset::Safe => "Safe",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Preset::Auto => "Fast if it fits, else Low memory",
            Preset::Fast => "about 14 GB of the card",
            Preset::Low => "about 12.5 GB, a third of the speed",
            Preset::Safe => "about 13.5 GB, short context",
        }
    }

    pub fn ctx(self) -> u64 {
        if self == Preset::Safe { 32768 } else { 262144 }
    }

    /// The start script's variables. [`Preset::Auto`] is settled before ([`choose`]).
    pub fn env(self) -> [(&'static str, &'static str); 3] {
        match self {
            Preset::Auto | Preset::Fast => [("CTX", "262144"), ("KV", "Q4"), ("DRAFT_MAX", "7")],
            Preset::Low => [("CTX", "262144"), ("KV", "Q4"), ("DRAFT_MAX", "0")],
            Preset::Safe => [("CTX", "32768"), ("KV", "Q6"), ("DRAFT_MAX", "7")],
        }
    }

    /// The card's free memory it wants, MiB: what the engine took at most in the measured runs
    /// (long prompts and a picture: 14,323, 12,555 and 13,485) and a little room.
    pub fn needs(self) -> u64 {
        match self {
            Preset::Auto | Preset::Fast => 14_600,
            Preset::Low => 12_700,
            Preset::Safe => 13_650,
        }
    }

    /// The largest picture it's given, in blocks of 28 x 28 pixels ([`crate::pictures`]): the one place
    /// for the limit. It goes by the preset picked, never by what the card has free at the moment, so
    /// a picture stays the same through its whole conversation.
    ///
    /// Measured on 2026-12-23 on a card with 16 GB (`tests/glimmer_pictures.rs`), with an empty and with
    /// a long conversation, the least the card had free at each size: Fast 476 MiB at 2,340 blocks,
    /// 206 at 3,150, and 4,080 didn't fit; Low memory 1,446 and Safe 722 at 4,080, about the most the
    /// engine itself takes (4,096). Fast stays below what would fit, for what else is open.
    pub fn picture_blocks(self) -> u32 {
        match self {
            Preset::Auto | Preset::Fast => 2400, // 1.9 megapixels
            Preset::Low | Preset::Safe => 4000,  // 3.1
        }
    }

    /// The same limit in pixels, for a program that makes them smaller itself: a little less, because
    /// the engine may round such a picture up to whole blocks.
    pub fn picture_pixels(self) -> u32 {
        self.picture_blocks() * crate::pictures::BLOCK * crate::pictures::BLOCK / 16 * 15
    }

    /// What's said when a picture doesn't fit on the card all the same.
    pub fn no_room_for_picture(self) -> String {
        let tip = if self == Preset::Low { "Close what else uses the card, or use a smaller picture." } else { "Use a smaller picture, or start Glimmer with Low memory in LocalLM." };
        format!("This picture needs more memory on the graphics card than Glimmer has left. {tip} If it's from earlier in the conversation, start a new one without it.")
    }

    /// The preset a running engine's command line shows.
    pub fn of_args(argv: &[&[u8]]) -> Option<Preset> {
        let ctx = number(argv, b"--ctx")?;
        Some(match number(argv, b"--draft") {
            _ if ctx < 65536 => Preset::Safe,
            Some(0) => Preset::Low,
            _ => Preset::Fast,
        })
    }
}

/// The number after `flag` (or `flag=`) on a command line.
pub(crate) fn number(argv: &[&[u8]], flag: &[u8]) -> Option<u64> {
    let v = argv.windows(2).find(|w| w[0] == flag).map(|w| w[1]).or_else(|| argv.iter().find_map(|a| a.strip_prefix(flag)?.strip_prefix(b"=")))?;
    std::str::from_utf8(v).ok()?.parse().ok()
}

/// The preset to start with `free` MiB of the card free (`None`: nobody can say), or why none is.
/// One the user picked is tried as it is.
pub fn choose(pick: Preset, free: Option<u64>) -> Result<Preset, String> {
    match (pick, free) {
        (Preset::Auto, Some(f)) if f < Preset::Low.needs() => Err(no_room(Preset::Low, Some(f))),
        (Preset::Auto, Some(f)) if f < Preset::Fast.needs() => Ok(Preset::Low),
        (Preset::Auto, _) => Ok(Preset::Fast),
        (p, _) => Ok(p),
    }
}

/// Not enough memory on the card, in words.
pub fn no_room(p: Preset, free: Option<u64>) -> String {
    let gb = |mib: u64| format!("{:.1} GB", mib as f64 / 1024.0);
    let had = free.map(|f| format!(" and {} is free", gb(f))).unwrap_or_default();
    let tip = if p == Preset::Low { "Close what else uses the card." } else { "Close what else uses the card, or pick Low memory." };
    format!("Not enough memory on the graphics card: {} needs about {}{had}. {tip}", p.name(), gb(p.needs()))
}

/// The key of the engine's API, from its own file. The engine makes the file at its first start.
pub fn key() -> Option<String> {
    key_in(&folder())
}

fn key_in(dir: &Path) -> Option<String> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".work/tabby/api_tokens.yml")).ok()?).ok()?;
    v["api_key"].as_str().map(str::trim).filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic())).map(String::from)
}

/// The parts the folder lacks, in words; empty when Glimmer can start. (What `scripts/serve.py`
/// looks for before it loads, and every file of the weights.)
pub fn missing(dir: &Path) -> Vec<&'static str> {
    let lib = |at: PathBuf, name: &str| {
        std::fs::read_dir(at).into_iter().flatten().flatten().any(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.strip_prefix(name).is_some_and(|r| r.starts_with('.')) && (n.ends_with(".so") || n.ends_with(".pyd"))
        })
    };
    let has = |p: &str| dir.join(p).is_file();
    let backend = std::fs::read_to_string(dir.join(".work/backend")).unwrap_or_default();
    let built = has(&crate::programs::file_name(PROGRAM)) && !backend.trim().is_empty() && !backend.contains(['/', '\\']) && lib(dir.join(".work").join(backend.trim()), "exllamav3_ext") && ["glimmer_http", "glimmer_round", "glimmer_loop"].iter().all(|m| lib(dir.join("native"), m));
    let mut out = Vec::new();
    let mut want = |ok: bool, what| {
        if !ok {
            out.push(what)
        }
    };
    want(has("scripts/serve.py"), "the engine's files");
    // (Windows has no such script: LocalLM gives the engine its arguments itself)
    want(platform::WINDOWS || has("start-glimmer.sh"), "start-glimmer.sh");
    want(platform::sys::venv_python(&dir.join(".venv")).exists(), "the Python environment");
    want(has(".work/tabby/main.py") && built, "the built engine");
    let m = dir.join(MODEL);
    want(["config.json", "generation_config.json", "processor_config.json", "tokenizer.json"].iter().all(|f| m.join(f).is_file()) && weights(&m), "the model");
    let d = dir.join(DRAFTER);
    want(d.join("config.json").is_file() && weights(&d), "the drafter");
    out
}

/// Every file of the weights is there, as long as its own header says.
fn weights(dir: &Path) -> bool {
    let index = std::fs::read_to_string(dir.join("model.safetensors.index.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let files: std::collections::BTreeSet<String> = match index.as_ref().and_then(|v| v["weight_map"].as_object()) {
        Some(m) => m.values().filter_map(|v| v.as_str()).map(String::from).collect(),
        None => ["model.safetensors".to_string()].into(),
    };
    !files.is_empty() && files.iter().all(|f| whole_weights(&dir.join(f)))
}

fn whole_weights(file: &Path) -> bool {
    use std::io::Read;
    let read = || -> Option<bool> {
        let mut f = std::fs::File::open(file).ok()?;
        let len = f.metadata().ok()?.len();
        let mut n = [0u8; 8];
        f.read_exact(&mut n).ok()?;
        let head = u64::from_le_bytes(n);
        if head > len.min(64 << 20) {
            return None;
        }
        let mut b = vec![0u8; head as usize];
        f.read_exact(&mut b).ok()?;
        let v: Value = serde_json::from_slice(&b).ok()?;
        let end = v.as_object()?.values().filter_map(|t| t["data_offsets"][1].as_u64()).max()?;
        Some(len == 8 + head + end)
    };
    read().unwrap_or(false)
}

/// "a, b and c are missing in …".
pub fn missing_words(parts: &[&str]) -> String {
    let (list, are) = match parts {
        [one] => (one.to_string(), "is"),
        [first @ .., last] => (format!("{} and {last}", first.join(", ")), "are"),
        [] => return String::new(),
    };
    format!("Glimmer's folder isn't complete: {list} {are} missing in ~/local-llm/{FOLDER}")
}

/// The profile LocalLM puts in the list.
pub fn profile() -> ModelProfile {
    ModelProfile { id: ID.into(), name: NAME.into(), model: format!("{FOLDER}/{MODEL}"), use_script: false, port: PORT, default_ctx: Preset::Auto.ctx(), ..Default::default() }
}

/// Puts Glimmer in the list of models when its folder is whole, unless it's there or the user took it
/// out. The model in use stays. (After the others: `active_profile` is a place in the list.)
pub fn list_in(s: &mut Settings) {
    for p in s.profiles.iter_mut().filter(|p| p.is_glimmer()) {
        p.default_ctx = p.preset().ctx();
    }
    if s.glimmer_removed || s.profiles.iter().any(ModelProfile::is_glimmer) || !missing(&folder()).is_empty() {
        return;
    }
    s.profiles.push(profile());
    crate::keys::ensure_ids(&mut s.profiles);
}

impl ModelProfile {
    /// Its engine is Glimmer's: the model lies in Glimmer's folder.
    pub fn is_glimmer(&self) -> bool {
        !self.is_remote && !self.use_script && (self.model == FOLDER || self.model.strip_prefix(FOLDER).is_some_and(|r| r.starts_with('/')))
    }

    pub fn preset(&self) -> Preset {
        Preset::parse(&self.preset)
    }

    /// The preset whose limit its pictures are held to; `None`: they go as they are.
    pub fn picture_preset(&self) -> Option<Preset> {
        self.is_glimmer().then(|| self.preset())
    }

    /// The key its requests carry: the profile's own, or the one in Glimmer's file as it is now.
    pub fn request_key(&self) -> String {
        if self.is_glimmer() { key().unwrap_or_default() } else { self.api_key.trim().to_string() }
    }

    /// The context it runs with when it's started, when `ctx` is the size picked for the others.
    pub fn start_ctx(&self, ctx: u64) -> u64 {
        if self.is_glimmer() { self.preset().ctx() } else { ctx }
    }

    /// [`Self::start_ctx`] where it's sure before the start. Glimmer's Automatic is: Fast and Low
    /// memory, all it chooses from, have the same. llama.cpp isn't: it gives no more than the model
    /// was made for, and the profile's own arguments may say something else.
    pub fn sure_ctx(&self, ctx: u64) -> Option<u64> {
        (self.is_glimmer() || self.use_script).then(|| self.start_ctx(ctx))
    }
}

/// Whether a command line is Glimmer's engine on `port`.
pub fn is_server(argv: &[&[u8]], port: u16) -> bool {
    is_engine(argv) && number(argv, b"--port").unwrap_or(PORT as u64) == port as u64
}

/// The engine itself, not something that only names it: its program comes first.
pub fn is_engine(argv: &[&[u8]]) -> bool {
    let is = |a: &[u8]| {
        let name = a.rsplit(|b| *b == b'/' || platform::WINDOWS && *b == b'\\').next().unwrap_or(a);
        name == PROGRAM.as_bytes() || platform::WINDOWS && name.eq_ignore_ascii_case(crate::programs::file_name(PROGRAM).as_bytes())
    };
    argv.first().is_some_and(|a| is(a)) && argv.iter().any(|a| *a == b"-m" || *a == b"--model")
}

/// The command that starts it with a settled preset.
pub fn command(p: Preset, port: u16) -> std::process::Command {
    let dir = folder();
    let mut c = if platform::WINDOWS {
        // what the start script does, without a cmd.exe between LocalLM and the engine
        let mut c = platform::command(dir.join(crate::programs::file_name(PROGRAM)));
        let [ctx, kv, draft] = p.env().map(|(_, v)| v);
        c.arg("-m").arg(dir.join(MODEL));
        if draft != "0" {
            c.arg("--draft-model").arg(dir.join(DRAFTER));
        }
        c.args(["--draft", draft, "--ctx", ctx, "--chunk", "256", "--kv", kv, "--cache-ram", "8192", "--vision", "ram", "--effort", "low"]);
        c.args(["--engine", "native", "--http", "cpp", "--port", &port.to_string()]);
        // (its log is UTF-8, whatever the computer's language)
        c.env("PYTHONUTF8", "1").env_remove("GLIMMER_VENV");
        c
    } else {
        let mut c = platform::command(dir.join("start-glimmer.sh"));
        c.env("PORT", port.to_string()).envs(p.env());
        c
    };
    c.current_dir(&dir);
    // (only the folder's own model and settings: whatever LocalLM was started with)
    for k in ["GLIMMER_MODEL", "GLIMMER_DRAFT", "CHUNK", "CACHE_RAM", "EFFORT"] {
        c.env_remove(k);
    }
    c
}

/// Why the engine ended while it loaded, from what it wrote.
#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    NoRoom,
    Port,
    Said(String),
}

pub fn fault(log: &str) -> Fault {
    let has = |w: &str| log.contains(w);
    if has("OutOfMemoryError") || has("CUDA out of memory") || has("CUDA_ERROR_OUT_OF_MEMORY") || has("Insufficient VRAM") {
        Fault::NoRoom
    } else if has("Address already in use") || has("WinError 10048") {
        Fault::Port
    } else if has("lock_instance") && (has("BlockingIOError") || has("PermissionError")) {
        Fault::Said("Glimmer is already running from its folder, on another port. Stop that one first.".into())
    } else if let Some(e) = log.lines().rev().find_map(|l| l.strip_prefix("glimmer-exl3-cpp: error: ")) {
        Fault::Said(format!("Glimmer didn't start: {}", e.trim().chars().take(200).collect::<String>()))
    } else if has("No CUDA GPUs are available") || has("libcuda.so") || has("NVIDIA driver") {
        Fault::Said("Glimmer didn't find the graphics card. Is the NVIDIA driver working?".into())
    } else {
        Fault::Said("Glimmer stopped while it was loading. The log says why.".into())
    }
}

/// What the engine's list of models says: the context it runs with.
pub fn context_in(list: &str) -> Option<u64> {
    let v: Value = serde_json::from_str(list).ok()?;
    let m = v["data"].as_array()?.first()?;
    Some(m["meta"]["n_ctx"].as_u64().or_else(|| m["max_model_len"].as_u64()).unwrap_or(0))
}

/// Where the engine's log ends now, for [`picture_didnt_fit`] later.
pub fn log_end() -> u64 {
    std::fs::metadata(crate::server::log_file()).map_or(0, |m| m.len())
}

/// Whether a picture (or a film) ran out of the card's memory since the log ended at `from`. The
/// engine answers only "Internal Server Error" and writes why to its log, a moment after: that's
/// waited for, 1.5 s at most.
pub fn picture_didnt_fit(from: u64) -> bool {
    let t0 = std::time::Instant::now();
    loop {
        if says_picture_didnt_fit(&log_since(from)) {
            return true;
        }
        if t0.elapsed() > Duration::from_millis(1500) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn log_since(from: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(crate::server::log_file())?;
        let len = f.metadata()?.len();
        // (a shorter one is a new start's)
        let from = if len < from { 0 } else { from };
        f.seek(SeekFrom::Start(from.max(len.saturating_sub(1 << 20))))?;
        let mut b = Vec::new();
        f.take(1 << 20).read_to_end(&mut b)?;
        Ok(b)
    };
    String::from_utf8_lossy(&read().unwrap_or_default()).into_owned()
}

/// An out of memory whose own trace goes through the engine's picture code: one while it writes an
/// answer is something else.
fn says_picture_didnt_fit(log: &str) -> bool {
    let parts: Vec<&str> = log.split("OutOfMemoryError").collect();
    parts[..parts.len() - 1].iter().any(|p| {
        let trace = p.rfind("Traceback (most recent call last)").map_or("", |i| &p[i..]);
        ["in get_image_embeddings", "in video_pair"].iter().any(|f| trace.contains(f))
    })
}

/// Who uses the engine on `port`: it has no page that tells, so its connections do. One held through
/// two looks is a request on its way (LocalLM's own looks take a few ms), and the last request its
/// log names tells of those in between. Takes 0.4 s.
pub fn usage(port: u16) -> crate::server::Usage {
    let open = || platform::net::connections_to(port) > 0;
    let busy = open() && {
        std::thread::sleep(Duration::from_millis(400));
        open()
    };
    crate::server::Usage { busy, ended: None, mark: last_request(&folder().join(".work/tabby/logs")).unwrap_or(0) }
}

/// A number for the last request in the newest of the engine's logs.
fn last_request(logs: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let newest = std::fs::read_dir(logs).ok()?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "log")).max_by_key(|e| e.file_name())?;
    let mut f = std::fs::File::open(newest.path()).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(64 << 10))).ok()?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    let text = String::from_utf8_lossy(&b);
    let line = text.lines().rev().find(|l| l.contains(" | #") && l.contains("completions"))?;
    Some(line.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)))
}

#[cfg(test)]
#[path = "glimmer/tests.rs"]
mod tests;
