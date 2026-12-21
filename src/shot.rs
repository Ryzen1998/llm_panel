//! The agent's `screenshot` tool, on the panel's side. LLM Panel's own MCP server passes the call
//! to the panel, which waits the delay asked for, takes a screenshot of every monitor
//! (`platform::screen`), saves it in its data folder (`~/local-llm/screenshots`: the full picture,
//! and a copy at most 1568 px on its long side for the model) and keeps the newest 20.
//!
//! jcode turns an image an MCP tool returns into the text "[Image: …]", so the model would never
//! see it. The result is text with the two paths instead: the model calls `read` on the small
//! copy, and jcode's `read` sends a picture to the model as an image.
use crate::platform::{self, Shot, ShotError};
use image::RgbaImage;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use serde_json::Value;
use std::io::{BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The small copy's longest side: about what vision models take in without shrinking it again.
pub const LONG_SIDE: u32 = 1568;
/// How many screenshots are kept (a full picture and its small copy each).
pub const KEEP: usize = 20;
/// The longest delay a call may ask for, in seconds.
pub const MAX_DELAY: u64 = 30;

/// The user stopped the task while the screenshot was being taken.
pub const STOPPED: &str = "The user stopped the task before the screenshot was taken.";
/// The call ended some other way first (the turn ended, jcode moved it to the background).
pub const ENDED: &str = "The screenshot was called off before it was taken.";
/// LLM Panel quit meanwhile.
pub const CLOSED: &str = "LLM Panel closed before the screenshot was taken.";

/// Told after every refusal and failure: the model's own attempts were what went wrong before
/// this tool existed (screenshot programs, scripts, packages to install, for a quarter of an hour).
const NO_WORKAROUND: &str = "Don't try to take one another way: no screenshot programs, scripts or packages to install.";

/// Where a screenshot being taken is: what its row on the Code screen says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// The desktop may be asking the user first.
    Asking,
    /// Waiting out the delay, until then.
    Waiting(Instant),
    /// Taking it, since then (the desktop may ask now, if it didn't before).
    Taking(Instant),
}

/// The screenshots being taken, by their tool call's id.
static PHASES: Mutex<Vec<(String, Phase)>> = Mutex::new(Vec::new());

/// Where the screenshot of tool call `call` is, while it's being taken.
pub fn phase(call: &str) -> Option<Phase> {
    PHASES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(c, _)| c == call).map(|(_, p)| *p)
}

/// Keeps the phase of one call up to date, and drops it when the call is over.
struct Phases(Option<String>);

impl Phases {
    fn set(&self, p: Phase) {
        let Some(call) = &self.0 else { return };
        let mut all = PHASES.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|(c, _)| c != call);
        all.push((call.clone(), p));
    }
}

impl Drop for Phases {
    fn drop(&mut self) {
        if let Some(call) = &self.0 {
            PHASES.lock().unwrap_or_else(|e| e.into_inner()).retain(|(c, _)| c != call);
        }
    }
}

/// Where screenshots are kept.
pub fn dir() -> PathBuf {
    crate::store::root().join("screenshots")
}

/// The delay a call asks for, in seconds; `Err` says what's wrong with it.
pub fn delay(input: &Value) -> Result<u64, String> {
    match input.get("delay_seconds") {
        None | Some(Value::Null) => Ok(0),
        Some(v) => match v.as_f64() {
            Some(s) if (0.0..=MAX_DELAY as f64).contains(&s) => Ok(s.round() as u64),
            _ => Err(format!("delay_seconds must be a number of seconds from 0 to {MAX_DELAY}.")),
        },
    }
}

/// Takes the screenshot a call asks for: (what the agent is told, is it an error). `call`: the
/// tool call's id, for [`phase`].
pub fn take(input: &Value, cancel: &AtomicBool, call: Option<&str>) -> (String, bool) {
    let secs = match delay(input) {
        Ok(s) => s,
        Err(e) => return (e, true),
    };
    let phases = Phases(call.map(String::from));
    if secs > 0 && platform::screen::would_ask() {
        phases.set(Phase::Asking);
        // the desktop asks first: ask now, while the user is still in LLM Panel (GNOME asks only
        // while its window is in front), and take the picture when the delay is over
        if let Err(e) = platform::screen::capture(cancel) {
            return (not_taken(&e), true);
        }
    }
    let until = Instant::now() + Duration::from_secs(secs);
    phases.set(Phase::Waiting(until));
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        if cancel.load(Ordering::Relaxed) {
            return (STOPPED.into(), true);
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
    }
    phases.set(Phase::Taking(Instant::now()));
    match platform::screen::capture(cancel) {
        Ok(shot) => match save(&dir(), &shot, chrono::Local::now()) {
            Ok(saved) => (taken(&shot, &saved), false),
            Err(e) => (format!("The screenshot was taken, but LLM Panel couldn't save it: {e}"), true),
        },
        Err(e) => (not_taken(&e), true),
    }
}

/// The answer for DeepSeek Harness's agent, whose `read` reads text: it sees a picture with
/// `read_image`.
pub fn for_dsh(text: &str) -> String {
    text.replace("To see it, call the read tool on the small copy.", "To see it, call read_image on the small copy.")
}

/// What the agent is told when the screenshot couldn't be taken.
pub fn not_taken(e: &ShotError) -> String {
    match e {
        ShotError::Refused { undo: None } => {
            format!("The user declined the desktop's request to let LLM Panel take screenshots, so there is no screenshot. {NO_WORKAROUND} Tell the user, and carry on without it.")
        }
        ShotError::Refused { undo: Some(undo) } => format!(
            "The desktop refused the screenshot without asking: it keeps an earlier \"Deny\" for LLM Panel taking screenshots. {NO_WORKAROUND} Tell the user that LLM Panel needs their permission for screenshots, and that this command makes the desktop ask them again on the next screenshot: {undo}. Run it only if they ask you to."
        ),
        ShotError::Unasked => format!(
            "No screenshot: the desktop asks the user once before LLM Panel may take screenshots, and it asks only while LLM Panel's window is in front, which it wasn't. {NO_WORKAROUND} Ask the user to click on LLM Panel's window and tell you when they have; then call screenshot again and the desktop will ask them. If they want another window on the screenshot, pass delay_seconds so they have time to bring it to the front after they allow it."
        ),
        ShotError::Cancelled => format!("The user closed the desktop's screenshot question without answering, so there is no screenshot. {NO_WORKAROUND} Ask the user whether they want one."),
        ShotError::Stopped => STOPPED.into(),
        ShotError::Failed(why) => format!("No screenshot could be taken on this desktop. {why} {NO_WORKAROUND} Tell the user what happened."),
    }
}

/// What the agent is told when the screenshot was saved.
fn taken(shot: &Shot, saved: &Saved) -> String {
    let (w, h) = shot.img.dimensions();
    let monitors = match shot.monitors {
        0 => String::new(),
        1 => "1 monitor, ".into(),
        n => format!("{n} monitors, "),
    };
    let missed = match shot.missed {
        0 => String::new(),
        1 => " 1 monitor couldn't be taken and is missing from it.".into(),
        n => format!(" {n} monitors couldn't be taken and are missing from it."),
    };
    let (sw, sh) = saved.small_size;
    format!(
        "Took a screenshot of the whole screen ({monitors}{w}×{h} pixels) with {}.{missed}\nFull size: {}\nSmall copy ({sw}×{sh}): {}\nTo see it, call the read tool on the small copy. Read the full-size file only if you need finer detail.",
        shot.method,
        saved.full.display(),
        saved.small.display()
    )
}

/// The files of one screenshot.
pub struct Saved {
    pub full: PathBuf,
    pub small: PathBuf,
    pub small_size: (u32, u32),
}

/// Saves a screenshot in `dir` (made private to the user) as `screenshot-<time>.png` and
/// `…-small.png`, then keeps only the newest [`KEEP`].
pub fn save(dir: &Path, shot: &Shot, at: chrono::DateTime<chrono::Local>) -> Result<Saved, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    let _ = platform::fs::set_mode(dir, 0o700);
    let stamp = at.format("%Y%m%d-%H%M%S");
    let small_img = shrink(&shot.img, LONG_SIDE);
    // a name nobody has taken (two in the same second, or from two sessions)
    for n in 1..100 {
        let base = if n == 1 { format!("screenshot-{stamp}") } else { format!("screenshot-{stamp}-{n}") };
        let (full, small) = (dir.join(format!("{base}.png")), dir.join(format!("{base}-small.png")));
        match write_png(&full, &shot.img, CompressionType::Fast) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("couldn't write {}: {e}", full.display())),
            Ok(()) => {}
        }
        if let Err(e) = write_png(&small, &small_img, CompressionType::Default) {
            let _ = std::fs::remove_file(&full);
            return Err(format!("couldn't write {}: {e}", small.display()));
        }
        prune(dir, KEEP);
        return Ok(Saved { full, small, small_size: small_img.dimensions() });
    }
    Err(format!("too many screenshots named screenshot-{stamp} in {}", dir.display()))
}

/// Writes a new PNG only the user can read (never over a file that's there).
fn write_png(path: &Path, img: &RgbaImage, compression: CompressionType) -> std::io::Result<()> {
    let mut opts = std::fs::File::options();
    opts.write(true).create_new(true);
    platform::fs::with_mode(&mut opts, 0o600);
    let f = opts.open(path)?;
    let encoder = PngEncoder::new_with_quality(BufWriter::new(f), compression, FilterType::Adaptive);
    img.write_with_encoder(encoder).map_err(std::io::Error::other)
}

/// The picture scaled down so its longest side is at most `long` (as it is if it already is).
pub fn shrink(img: &RgbaImage, long: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= long {
        return img.clone();
    }
    let f = long as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * f).round() as u32).max(1), ((h as f64 * f).round() as u32).max(1));
    image::imageops::resize(img, nw, nh, image::imageops::FilterType::CatmullRom)
}

/// Keeps the newest `keep` screenshots in `dir` (their names sort by time).
fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut bases: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("screenshot-") && !n.ends_with("-small.png"))
        .filter_map(|n| n.strip_suffix(".png").map(String::from))
        .collect();
    bases.sort();
    for base in &bases[..bases.len().saturating_sub(keep)] {
        let _ = std::fs::remove_file(dir.join(format!("{base}.png")));
        let _ = std::fs::remove_file(dir.join(format!("{base}-small.png")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn shot(w: u32, h: u32) -> Shot {
        Shot { img: RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 7, 255])), monitors: 2, missed: 0, method: "a test".into() }
    }

    #[test]
    fn a_calls_phase_is_kept_until_it_ends() {
        let p = Phases(Some("call-shot-1".into()));
        p.set(Phase::Asking);
        assert_eq!(phase("call-shot-1"), Some(Phase::Asking));
        let t = Instant::now();
        p.set(Phase::Waiting(t));
        assert_eq!(phase("call-shot-1"), Some(Phase::Waiting(t)));
        assert_eq!(phase("call-shot-2"), None);
        drop(p);
        assert_eq!(phase("call-shot-1"), None);
        // without a call id nothing is kept
        Phases(None).set(Phase::Asking);
        assert!(PHASES.lock().unwrap().iter().all(|(c, _)| !c.is_empty()));
    }

    #[test]
    fn delays_are_checked() {
        assert_eq!(delay(&json!({})), Ok(0));
        assert_eq!(delay(&json!({"delay_seconds": null})), Ok(0));
        assert_eq!(delay(&json!({"delay_seconds": 3})), Ok(3));
        assert_eq!(delay(&json!({"delay_seconds": 2.6})), Ok(3));
        assert_eq!(delay(&json!({"delay_seconds": 30})), Ok(30));
        for bad in [json!(31), json!(-1), json!("5"), json!(true)] {
            assert!(delay(&json!({ "delay_seconds": bad })).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_small_copy_fits_the_long_side() {
        assert_eq!(shrink(&shot(3840, 2160).img, LONG_SIDE).dimensions(), (1568, 882));
        assert_eq!(shrink(&shot(1080, 1920).img, LONG_SIDE).dimensions(), (882, 1568));
        // two 4K monitors side by side
        assert_eq!(shrink(&shot(7680, 2160).img, LONG_SIDE).dimensions(), (1568, 441));
        assert_eq!(shrink(&shot(1280, 800).img, LONG_SIDE).dimensions(), (1280, 800));
    }

    #[test]
    fn screenshots_are_saved_private_and_the_newest_kept() {
        let dir = std::env::temp_dir().join(format!("lp-shots-{}-{}", std::process::id(), fastrand::u32(..)));
        let at = chrono::Local.with_ymd_and_hms(2026, 12, 20, 9, 30, 0).unwrap();
        let s = shot(2000, 1000);
        let a = save(&dir, &s, at).unwrap();
        assert_eq!(a.full, dir.join("screenshot-20261220-093000.png"));
        assert_eq!(a.small, dir.join("screenshot-20261220-093000-small.png"));
        assert_eq!(a.small_size, (1568, 784));
        // the same second again: a name of its own
        let b = save(&dir, &s, at).unwrap();
        assert_eq!(b.full, dir.join("screenshot-20261220-093000-2.png"));
        // PNGs that read back as they were, private to the user
        let back = image::open(&a.full).unwrap().to_rgba8();
        assert_eq!(back, s.img);
        assert_eq!(image::open(&a.small).unwrap().to_rgba8().dimensions(), (1568, 784));
        let mode = |p: &Path| platform::fs::mode(&std::fs::metadata(p).unwrap()) & 0o777;
        if !platform::WINDOWS {
            assert_eq!((mode(&dir), mode(&a.full), mode(&a.small)), (0o700, 0o600, 0o600));
        }
        // more than KEEP: the oldest go, their small copies with them; other files stay
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        let small = shot(10, 10);
        for minute in 31..31 + KEEP as u32 {
            save(&dir, &small, chrono::Local.with_ymd_and_hms(2026, 12, 20, 9, minute, 0).unwrap()).unwrap();
        }
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names.len(), 2 * KEEP + 1, "{names:?}");
        assert!(!names.iter().any(|n| n.contains("093000")), "{names:?}");
        assert!(names.contains(&"notes.txt".to_string()));
        assert!(names.contains(&"screenshot-20261220-095000-small.png".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_agent_is_told_where_it_is_and_not_to_work_around_a_no() {
        let saved = Saved { full: "/h/local-llm/screenshots/screenshot-1.png".into(), small: "/h/local-llm/screenshots/screenshot-1-small.png".into(), small_size: (1568, 441) };
        let text = taken(&Shot { missed: 1, ..shot(7680, 2160) }, &saved);
        assert!(text.starts_with("Took a screenshot of the whole screen (2 monitors, 7680×2160 pixels) with a test. 1 monitor couldn't be taken"), "{text}");
        assert!(text.contains("Small copy (1568×441): /h/local-llm/screenshots/screenshot-1-small.png\nTo see it, call the read tool on the small copy."), "{text}");
        let undo = "busctl --user call a b c DeletePermission sss screenshot screenshot 'llm-panel'";
        for e in [ShotError::Refused { undo: None }, ShotError::Refused { undo: Some(undo.into()) }, ShotError::Unasked, ShotError::Cancelled, ShotError::Failed("No portal.".into())] {
            assert!(not_taken(&e).contains(NO_WORKAROUND), "{e:?}");
        }
        assert!(not_taken(&ShotError::Refused { undo: Some(undo.into()) }).contains(undo));
        assert!(!not_taken(&ShotError::Refused { undo: None }).contains("busctl"));
        assert!(not_taken(&ShotError::Unasked).contains("delay_seconds"));
        assert_eq!(not_taken(&ShotError::Stopped), STOPPED);
    }
}
