//! The key other devices send: `~/local-llm/.keys/share-key`, one line, 0600, in the API keys' folder,
//! so whatever keeps the coding agent from those keeps it from this one too.
//!
//! It's a file of its own, not an entry in `keys.json`: a key saved there puts the agent behind the
//! wall, where its `sudo` can't work ([`crate::keys::any`]). This key isn't worth that: all it opens
//! is the local model, which the agent and every program here reach on 127.0.0.1 without it, and only
//! to a device already in the user's tailnet. The calls that name the folder are refused either way
//! ([`crate::keys::named_by`]), and with the wall up it can't be read at all.
use crate::{keys, platform};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub fn path() -> PathBuf {
    keys::dir().join("share-key")
}

/// The key saved, or a new one when there's none. A file that can't be used is an error: it isn't
/// written over until the user asks for a new key.
pub fn load_or_make() -> Result<String, String> {
    let p = path();
    let m = match std::fs::metadata(&p) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return make(),
        Err(e) => return Err(format!("Couldn't read the key in {}: {e}", p.display())),
    };
    if !platform::WINDOWS && platform::fs::mode(&m) & 0o077 != 0 {
        platform::fs::set_mode(&p, 0o600).map_err(|e| format!("Others can read {} and that couldn't be changed: {e}", p.display()))?;
    }
    let text = std::fs::read_to_string(&p).map_err(|e| format!("Couldn't read the key in {}: {e}", p.display()))?;
    let k = text.trim();
    if k.len() < 32 || !k.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("The saved key can't be used. Make a new one.".into());
    }
    Ok(k.to_string())
}

/// A new key, saved over the one before.
pub fn make() -> Result<String, String> {
    let mut b = [0u8; 32];
    platform::sys::random(&mut b).map_err(|e| format!("Couldn't make a key: {e}"))?;
    let k = format!("sk-local-{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b));
    keys::make_dir()?;
    crate::mcp::write_private(&path(), format!("{k}\n").as_bytes())?;
    Ok(k)
}

/// Whether `given` is the key, in the same time wherever they differ.
pub fn matches(given: &str, key: &str) -> bool {
    let (a, b) = (Sha256::digest(given.as_bytes()), Sha256::digest(key.as_bytes()));
    std::hint::black_box(a.iter().zip(b.iter()).fold(0u8, |d, (x, y)| d | (x ^ y))) == 0
}
