//! Pictures made small enough for Glimmer before it gets them.
//!
//! Glimmer's engine reads a picture in one go on the graphics card, in blocks of 28 x 28 pixels, and
//! what that takes grows with their number. It shrinks a picture itself only to 4,096 blocks (3.2
//! megapixels), more than the card has room for beside the model. So Chat (`api`) and the forwarder
//! for other devices (`share`) shrink them here first; the Code screen's agent does it itself, told
//! the same limit (`dsh::models`). The limit is [`glimmer::Preset::picture_blocks`].
//!
//! - **The same picture gives the same bytes**, whatever else is going on: it comes with every later
//!   request of its conversation, and the engine's cache of the conversation goes by it.
//! - **One within the limit isn't touched**, nor one that can't be read here. Nothing is enlarged.
//! - **The size is one the engine takes as it is** (whole blocks), so it isn't resampled twice.
//! - **One is unpacked at a time**, and none above [`PIXELS_MOST`]: a small file can unfold to
//!   gigabytes.
//!
//! [`glimmer::Preset::picture_blocks`]: crate::glimmer::Preset::picture_blocks
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex, MutexGuard};

/// A block's side in pixels: the engine's patches of 14, two by two.
pub const BLOCK: u32 = 28;
/// The largest picture that's unpacked here (64 megapixels), and the most memory for its pixels.
pub const PIXELS_MOST: u64 = 64 << 20;
const BYTES_MOST: u64 = 400 << 20;
/// The shrunk pictures kept, so a conversation's aren't made again for each request.
const KEPT_MOST: usize = 128 << 20;

/// What becomes of a picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Fit {
    /// It goes on as it came.
    AsItIs,
    /// The `data:` address of the smaller one.
    Smaller(Arc<str>),
    /// Larger than [`PIXELS_MOST`]: width and height.
    TooLarge(u32, u32),
}

/// The blocks, across and down, the engine cuts a picture into when it may have `most`
/// (its `muse_smart_resize`).
fn blocks(w: u32, h: u32, most: u32) -> (u32, u32) {
    let (mut down, mut across) = (h as f64 / BLOCK as f64, w as f64 / BLOCK as f64);
    let ratio = across / down;
    if down * across > most as f64 {
        down = (most as f64 / ratio).sqrt();
        across = down * ratio;
    }
    let mut best: Option<(f64, (u32, u32))> = None;
    for d in [down.floor(), down.ceil()] {
        for a in [across.floor(), across.ceil()] {
            let off = (d / a - h as f64 / w as f64).abs();
            if d >= 1.0 && a >= 1.0 && d * a <= most as f64 && best.is_none_or(|(o, _)| off < o) {
                best = Some((off, (a as u32, d as u32)));
            }
        }
    }
    // (a strip thinner than a block: here the engine would go over its own limit)
    best.map_or_else(|| ((across.round() as u32).clamp(1, most), (down.round() as u32).clamp(1, most)), |(_, b)| b)
}

/// The engine's own limit, which it holds every picture to.
const ENGINES: u32 = 4096;

/// A picture's file made to fit in `most` blocks, with its type. `Ok(None)`: it does already, or it
/// can't be read here.
fn shrink(file: &[u8], most: u32) -> Result<Option<(&'static str, Vec<u8>)>, (u32, u32)> {
    let Ok(r) = ImageReader::new(Cursor::new(file)).with_guessed_format() else { return Ok(None) };
    let Some(format) = r.format() else { return Ok(None) };
    let Ok(mut d) = r.into_decoder() else { return Ok(None) };
    let (w, h) = d.dimensions();
    if w == 0 || h == 0 {
        return Ok(None);
    }
    let (a, b) = blocks(w, h, ENGINES);
    if a * b <= most {
        return Ok(None);
    }
    if w as u64 * h as u64 > PIXELS_MOST || d.total_bytes() > BYTES_MOST {
        return Err((w, h));
    }
    let up = d.orientation().unwrap_or(Orientation::NoTransforms);
    let Ok(img) = DynamicImage::from_decoder(d) else { return Ok(None) };
    let img = DynamicImage::ImageRgb8(crate::store::on_white(img));
    let (a, b) = blocks(w, h, most);
    let mut img = img.resize_exact(a * BLOCK, b * BLOCK, image::imageops::FilterType::Lanczos3);
    img.apply_orientation(up);
    let mut out = Vec::new();
    // (a photo stays one; everything else, drawings and screenshots, keeps its sharp edges)
    let (kind, done) = if format == ImageFormat::Jpeg {
        ("jpeg", image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&img))
    } else {
        ("png", img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png))
    };
    Ok(done.is_ok().then_some((kind, out)))
}

#[derive(Default)]
struct Kept {
    /// Each picture seen, by its address's hash and the limit: what became of it, and when it was
    /// last asked for.
    all: HashMap<([u8; 32], u32), (Fit, u64)>,
    bytes: usize,
    clock: u64,
}

impl Kept {
    fn get(&mut self, key: &([u8; 32], u32)) -> Option<Fit> {
        self.clock += 1;
        let (fit, at) = self.all.get_mut(key)?;
        *at = self.clock;
        Some(fit.clone())
    }

    fn put(&mut self, key: ([u8; 32], u32), fit: Fit) {
        // (what an entry takes beside its picture)
        let size = |f: &Fit| 100 + if let Fit::Smaller(s) = f { s.len() } else { 0 };
        self.clock += 1;
        self.bytes += size(&fit);
        if let Some((old, _)) = self.all.insert(key, (fit, self.clock)) {
            self.bytes -= size(&old);
        }
        while self.bytes > KEPT_MOST {
            let Some(k) = self.all.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| *k) else { break };
            if let Some((f, _)) = self.all.remove(&k) {
                self.bytes -= size(&f);
            }
        }
    }
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
/// Held while a picture is unpacked.
static ONE: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The picture at a `data:` address, made to fit in `most` blocks.
pub fn fit(url: &str, most: u32) -> Fit {
    let Some(data) = data_of(url) else { return Fit::AsItIs };
    let key = (Sha256::digest(url.as_bytes()).into(), most);
    let known = || lock(&KEPT).get_or_insert_default().get(&key);
    if let Some(f) = known() {
        return f;
    }
    let _one = lock(&ONE);
    // (another request may have brought the same one meanwhile)
    if let Some(f) = known() {
        return f;
    }
    // (whatever a broken file does to its reader)
    let made = std::panic::catch_unwind(|| shrink(&STANDARD.decode(data).ok().unwrap_or_default(), most)).unwrap_or(Ok(None));
    let f = match made {
        Ok(None) => Fit::AsItIs,
        Ok(Some((kind, file))) => Fit::Smaller(format!("data:image/{kind};base64,{}", STANDARD.encode(file)).into()),
        Err((w, h)) => Fit::TooLarge(w, h),
    };
    lock(&KEPT).get_or_insert_default().put(key, f.clone());
    f
}

/// What a picture's `data:` address holds, in base64.
fn data_of(url: &str) -> Option<&str> {
    let (head, data) = url.split_once(',')?;
    let head = head.to_ascii_lowercase();
    (head.starts_with("data:image/") && head.ends_with(";base64")).then_some(data)
}

/// The addresses of the pictures in a chat completion's messages, the user's and the tools'.
pub fn of(messages: &[Value]) -> impl Iterator<Item = &str> {
    let parts = messages.iter().filter_map(|m| m["content"].as_array()).flatten();
    parts.filter(|p| p["type"] == "image_url").filter_map(|p| p["image_url"]["url"].as_str())
}

/// The messages with every picture made to fit. (Chat's own: at most 1,280 pixels a side, so none is
/// too large.)
pub fn fit_messages(messages: &mut [Value], most: u32) {
    for p in messages.iter_mut().filter_map(|m| m["content"].as_array_mut()).flatten().filter(|p| p["type"] == "image_url") {
        let f = p["image_url"]["url"].as_str().map(|u| fit(u, most));
        if let Some(Fit::Smaller(s)) = f {
            p["image_url"]["url"] = Value::String(s.to_string());
        }
    }
}

/// A request's text with some of its strings exchanged, and nothing else changed: written anew from
/// what was read of it, its keys could come in another order, and the tools' descriptions with them
/// into the prompt.
pub fn exchange(text: &[u8], by: &HashMap<&str, Arc<str>>) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let (mut i, mut done) = (0, 0);
    while let Some(from) = text[i..].iter().position(|b| *b == b'"').map(|n| i + n + 1) {
        let (mut end, mut plain) = (from, true);
        while let Some(b) = text.get(end).filter(|b| **b != b'"') {
            plain &= *b != b'\\';
            end += if *b == b'\\' { 2 } else { 1 };
        }
        let Some(inside) = text.get(from..end) else { break };
        let new = if plain {
            std::str::from_utf8(inside).ok().and_then(|s| by.get(s))
        } else {
            // (some programs write a slash as `\/`)
            text.get(from - 1..=end).and_then(|s| serde_json::from_slice::<String>(s).ok()).and_then(|s| by.get(s.as_str()))
        };
        if let Some(new) = new {
            out.extend_from_slice(&text[done..from]);
            out.extend_from_slice(new.as_bytes());
            done = end;
        }
        i = (end + 1).min(text.len());
    }
    out.extend_from_slice(&text[done..]);
    out
}

#[cfg(test)]
#[path = "pictures/tests.rs"]
mod tests;
