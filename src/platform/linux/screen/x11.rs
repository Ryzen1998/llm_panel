//! X11: the root window, which spans every monitor, read with GetImage (as scrot and maim do).
//! Any X client may read the screen, so nobody is asked.

use image::RgbaImage;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder};

use super::pixels;

pub struct Captured {
    pub img: RgbaImage,
    pub monitors: usize,
}

/// The X server answers (so a screenshot asks nobody).
pub fn reachable() -> bool {
    x11rb::connect(None).is_ok()
}

/// Reads the whole root window of the X server `DISPLAY` names.
pub fn capture() -> Result<Captured, String> {
    let (conn, n) = x11rb::connect(None).map_err(|e| format!("couldn't reach the X server ({e})"))?;
    let setup = conn.setup();
    let screen = setup.roots.get(n).ok_or("the X server has no such screen")?;
    let (w, h) = (screen.width_in_pixels, screen.height_in_pixels);
    let visual = screen.allowed_depths.iter().flat_map(|d| &d.visuals).find(|v| v.visual_id == screen.root_visual).ok_or("the root window's visual is unknown")?;
    let masks = [visual.red_mask, visual.green_mask, visual.blue_mask];
    let format = setup.pixmap_formats.iter().find(|f| f.depth == screen.root_depth).ok_or("the root window's pixel format is unknown")?;
    let (bits, pad) = (format.bits_per_pixel as usize, (format.scanline_pad as usize).max(8));
    let stride = (w as usize * bits).div_ceil(pad) * pad / 8;
    let msb_first = setup.image_byte_order == ImageOrder::MSB_FIRST;
    if w == 0 || h == 0 || stride == 0 {
        return Err("the X server's screen is empty".into());
    }
    // in strips of about 16 MiB, so no one reply is huge
    let rows = ((16usize << 20) / stride).clamp(1, h as usize) as u16;
    let mut data = Vec::with_capacity(stride * h as usize);
    let mut y = 0u16;
    while y < h {
        let n = rows.min(h - y);
        let reply = conn
            .get_image(ImageFormat::Z_PIXMAP, screen.root, 0, y as i16, w, n, !0)
            .map_err(|e| format!("the X server refused GetImage ({e})"))?
            .reply()
            .map_err(|e| format!("the X server refused GetImage ({e})"))?;
        let want = stride * n as usize;
        if reply.data.len() < want {
            return Err("the X server sent less of the screen than asked".into());
        }
        data.extend_from_slice(&reply.data[..want]);
        y += n;
    }
    let img = pixels::from_masks(&data, w as u32, h as u32, stride, bits as u32, msb_first, masks)
        .ok_or_else(|| format!("the X server's pixel format ({bits} bits, depth {}) isn't one LLM Panel reads", screen.root_depth))?;
    Ok(Captured { img, monitors: monitors(&conn, screen.root).unwrap_or(1) })
}

/// How many monitors the root window spans (RandR 1.5).
fn monitors(conn: &impl Connection, root: u32) -> Option<usize> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let reply = conn.randr_get_monitors(root, true).ok()?.reply().ok()?;
    Some(reply.monitors.len().max(1))
}
