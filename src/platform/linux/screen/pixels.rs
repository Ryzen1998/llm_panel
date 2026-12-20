//! Captured buffers into one upright picture: pixel formats, rotated or flipped monitors, and
//! several monitors put side by side as they're laid out.

use image::{Rgba, RgbaImage, imageops};

/// `wl_shm` formats: DRM fourcc codes, except 0 and 1 for the two oldest.
pub mod fmt {
    const fn cc(a: u8, b: u8, c: u8, d: u8) -> u32 {
        a as u32 | (b as u32) << 8 | (c as u32) << 16 | (d as u32) << 24
    }
    pub const ARGB8888: u32 = 0;
    pub const XRGB8888: u32 = 1;
    pub const ABGR8888: u32 = cc(b'A', b'B', b'2', b'4');
    pub const XBGR8888: u32 = cc(b'X', b'B', b'2', b'4');
    pub const RGBA8888: u32 = cc(b'R', b'A', b'2', b'4');
    pub const RGBX8888: u32 = cc(b'R', b'X', b'2', b'4');
    pub const BGRA8888: u32 = cc(b'B', b'A', b'2', b'4');
    pub const BGRX8888: u32 = cc(b'B', b'X', b'2', b'4');
    pub const RGB888: u32 = cc(b'R', b'G', b'2', b'4');
    pub const BGR888: u32 = cc(b'B', b'G', b'2', b'4');
    pub const XRGB2101010: u32 = cc(b'X', b'R', b'3', b'0');
    pub const ARGB2101010: u32 = cc(b'A', b'R', b'3', b'0');
    pub const XBGR2101010: u32 = cc(b'X', b'B', b'3', b'0');
    pub const ABGR2101010: u32 = cc(b'A', b'B', b'3', b'0');
    pub const RGB565: u32 = cc(b'R', b'G', b'1', b'6');
    /// The formats read, best first.
    pub const SUPPORTED: [u32; 15] =
        [XRGB8888, ARGB8888, XBGR8888, ABGR8888, RGBX8888, RGBA8888, BGRX8888, BGRA8888, RGB888, BGR888, XRGB2101010, ARGB2101010, XBGR2101010, ABGR2101010, RGB565];

    pub fn bytes_per_pixel(f: u32) -> Option<u32> {
        match f {
            RGB888 | BGR888 => Some(3),
            RGB565 => Some(2),
            f if super::fmt::SUPPORTED.contains(&f) => Some(4),
            _ => None,
        }
    }
}

/// A buffer of `format` (`stride` bytes a row) as RGBA, every pixel opaque. `None` for a format
/// it doesn't read or a buffer too short.
pub fn to_rgba(format: u32, w: u32, h: u32, stride: usize, data: &[u8]) -> Option<RgbaImage> {
    let bpp = fmt::bytes_per_pixel(format)? as usize;
    if stride < w as usize * bpp || data.len() < stride * (h as usize).saturating_sub(1) + w as usize * bpp {
        return None;
    }
    let mut out = RgbaImage::new(w, h);
    let ten = |v: u32, shift: u32| ((v >> shift) & 0x3ff) >> 2;
    for y in 0..h as usize {
        let row = &data[y * stride..y * stride + w as usize * bpp];
        let dst = &mut out.as_mut()[y * w as usize * 4..(y + 1) * w as usize * 4];
        for (px, d) in row.chunks_exact(bpp).zip(dst.chunks_exact_mut(4)) {
            let (r, g, b) = match format {
                fmt::XRGB8888 | fmt::ARGB8888 => (px[2], px[1], px[0]),
                fmt::XBGR8888 | fmt::ABGR8888 => (px[0], px[1], px[2]),
                fmt::RGBX8888 | fmt::RGBA8888 => (px[3], px[2], px[1]),
                fmt::BGRX8888 | fmt::BGRA8888 => (px[1], px[2], px[3]),
                fmt::RGB888 => (px[2], px[1], px[0]),
                fmt::BGR888 => (px[0], px[1], px[2]),
                fmt::XRGB2101010 | fmt::ARGB2101010 => {
                    let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
                    (ten(v, 20) as u8, ten(v, 10) as u8, ten(v, 0) as u8)
                }
                fmt::XBGR2101010 | fmt::ABGR2101010 => {
                    let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
                    (ten(v, 0) as u8, ten(v, 10) as u8, ten(v, 20) as u8)
                }
                fmt::RGB565 => {
                    let v = u16::from_le_bytes([px[0], px[1]]) as u32;
                    ((((v >> 11) & 0x1f) * 255 / 31) as u8, (((v >> 5) & 0x3f) * 255 / 63) as u8, ((v & 0x1f) * 255 / 31) as u8)
                }
                _ => return None,
            };
            d.copy_from_slice(&[r, g, b, 255]);
        }
    }
    Some(out)
}

/// X11 pixels (`bits` per pixel, `stride` bytes a row, the visual's channel masks) as RGBA.
pub fn from_masks(data: &[u8], w: u32, h: u32, stride: usize, bits: u32, msb_first: bool, masks: [u32; 3]) -> Option<RgbaImage> {
    let bpp = match bits {
        32 => 4,
        24 => 3,
        16 => 2,
        _ => return None,
    };
    if stride < w as usize * bpp || data.len() < stride * (h as usize).saturating_sub(1) + w as usize * bpp || masks.contains(&0) {
        return None;
    }
    // each mask's shift and the factor that takes its width to 8 bits
    let chan = masks.map(|m| (m.trailing_zeros(), (m >> m.trailing_zeros()) as u64));
    let mut out = RgbaImage::new(w, h);
    for y in 0..h as usize {
        let row = &data[y * stride..y * stride + w as usize * bpp];
        let dst = &mut out.as_mut()[y * w as usize * 4..(y + 1) * w as usize * 4];
        for (px, d) in row.chunks_exact(bpp).zip(dst.chunks_exact_mut(4)) {
            let mut v = 0u32;
            for (i, b) in px.iter().enumerate() {
                v |= (*b as u32) << if msb_first { 8 * (bpp - 1 - i) } else { 8 * i };
            }
            let c = |k: usize| {
                let (shift, max) = chan[k];
                ((((v >> shift) as u64 & max) * 255 + max / 2) / max) as u8
            };
            d.copy_from_slice(&[c(0), c(1), c(2), 255]);
        }
    }
    Some(out)
}

/// The upright picture from a monitor's buffer: `y_invert` (rows bottom to top) undone, then the
/// monitor's `wl_output.transform`. That transform is a flip followed by a counter-clockwise
/// rotation, so undoing it is the clockwise rotation followed by the flip (as grim does it).
pub fn upright(img: RgbaImage, transform: u32, y_invert: bool) -> RgbaImage {
    let img = if y_invert { imageops::flip_vertical(&img) } else { img };
    let img = match transform & 3 {
        1 => imageops::rotate90(&img),
        2 => imageops::rotate180(&img),
        3 => imageops::rotate270(&img),
        _ => img,
    };
    if transform & 4 != 0 { imageops::flip_horizontal(&img) } else { img }
}

/// One monitor's upright picture and where it is in the desktop's layout (logical pixels).
pub struct Part {
    pub img: RgbaImage,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The largest picture put together (a sanity limit, about 32 times a 4K screen).
const MAX_PIXELS: u64 = 256 << 20;

/// All monitors in one picture, laid out as on the desktop, at the scale of the sharpest one.
/// Space no monitor covers is black.
pub fn compose(mut parts: Vec<Part>) -> Option<RgbaImage> {
    parts.retain(|p| p.w > 0 && p.h > 0 && p.img.width() > 0);
    if parts.len() <= 1 {
        return parts.pop().map(|p| p.img);
    }
    let scale = parts.iter().map(|p| p.img.width() as f64 / p.w as f64).fold(0.0, f64::max).clamp(0.25, 8.0);
    let (x0, y0) = (parts.iter().map(|p| p.x).min()?, parts.iter().map(|p| p.y).min()?);
    let (x1, y1) = (parts.iter().map(|p| p.x + p.w).max()?, parts.iter().map(|p| p.y + p.h).max()?);
    let at = |v: i32| (v as f64 * scale).round() as i64;
    let (cw, ch) = (at(x1 - x0).max(1) as u64, at(y1 - y0).max(1) as u64);
    if cw * ch > MAX_PIXELS {
        return None;
    }
    let mut canvas = RgbaImage::from_pixel(cw as u32, ch as u32, Rgba([0, 0, 0, 255]));
    for p in parts {
        let (tx, ty) = (at(p.x - x0), at(p.y - y0));
        let (tw, th) = (at(p.w).max(1) as u32, at(p.h).max(1) as u32);
        let img = if (p.img.width(), p.img.height()) == (tw, th) { p.img } else { imageops::resize(&p.img, tw, th, imageops::FilterType::Triangle) };
        imageops::replace(&mut canvas, &img, tx, ty);
    }
    Some(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(img: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        img.get_pixel(x, y).0
    }

    #[test]
    fn formats_come_out_as_rgba() {
        // one pure red pixel in each format, a row padded to 8 bytes
        let red: [(u32, &[u8]); 9] = [
            (fmt::XRGB8888, &[0, 0, 255, 9]),
            (fmt::ARGB8888, &[0, 0, 255, 0]),
            (fmt::XBGR8888, &[255, 0, 0, 9]),
            (fmt::RGBX8888, &[9, 0, 0, 255]),
            (fmt::BGRA8888, &[9, 255, 0, 0]),
            (fmt::RGB888, &[0, 0, 255]),
            (fmt::BGR888, &[255, 0, 0]),
            (fmt::XRGB2101010, &(0x3ffu32 << 20).to_le_bytes()),
            (fmt::XBGR2101010, &0x3ffu32.to_le_bytes()),
        ];
        for (f, bytes) in red {
            let mut row = bytes.to_vec();
            row.resize(8, 0x77);
            let img = to_rgba(f, 1, 1, 8, &row).unwrap_or_else(|| panic!("format {f:x}"));
            assert_eq!(px(&img, 0, 0), [255, 0, 0, 255], "format {f:x}");
        }
        let green565 = (0x3fu16 << 5).to_le_bytes();
        assert_eq!(px(&to_rgba(fmt::RGB565, 1, 1, 2, &green565).unwrap(), 0, 0), [0, 255, 0, 255]);
        // too short, unknown format
        assert!(to_rgba(fmt::XRGB8888, 2, 2, 8, &[0; 12]).is_none());
        assert!(to_rgba(0x1234_5678, 1, 1, 4, &[0; 4]).is_none());
    }

    #[test]
    fn x11_masks_are_read() {
        // BGRX in memory (the usual 24-bit visual), and the same pixel in MSB-first order
        let masks = [0xff0000, 0xff00, 0xff];
        let img = from_masks(&[10, 20, 30, 0, 1, 2, 3, 0], 2, 1, 8, 32, false, masks).unwrap();
        assert_eq!((px(&img, 0, 0), px(&img, 1, 0)), ([30, 20, 10, 255], [3, 2, 1, 255]));
        let img = from_masks(&[0, 30, 20, 10], 1, 1, 4, 32, true, masks).unwrap();
        assert_eq!(px(&img, 0, 0), [30, 20, 10, 255]);
        // 30-bit colour and 16-bit 565
        let img = from_masks(&(0x3ffu32 << 20).to_le_bytes(), 1, 1, 4, 32, false, [0x3ff00000, 0xffc00, 0x3ff]).unwrap();
        assert_eq!(px(&img, 0, 0), [255, 0, 0, 255]);
        let img = from_masks(&0x001fu16.to_le_bytes(), 1, 1, 2, 16, false, [0xf800, 0x7e0, 0x1f]).unwrap();
        assert_eq!(px(&img, 0, 0), [0, 0, 255, 255]);
        assert!(from_masks(&[0; 4], 1, 1, 4, 8, false, masks).is_none());
    }

    /// A 3×2 picture whose pixels are numbered 1..6 in their red channel, row by row.
    fn numbered() -> RgbaImage {
        RgbaImage::from_fn(3, 2, |x, y| Rgba([(1 + x + 3 * y) as u8, 0, 0, 255]))
    }

    fn reds(img: &RgbaImage) -> Vec<Vec<u8>> {
        (0..img.height()).map(|y| (0..img.width()).map(|x| px(img, x, y)[0]).collect()).collect()
    }

    #[test]
    fn rotated_and_flipped_monitors_come_out_upright() {
        assert_eq!(reds(&upright(numbered(), 0, false)), [[1, 2, 3], [4, 5, 6]]);
        assert_eq!(reds(&upright(numbered(), 0, true)), [[4, 5, 6], [1, 2, 3]]);
        // 90: the buffer holds the picture turned a quarter left; a quarter right brings it back
        assert_eq!(reds(&upright(numbered(), 1, false)), [[4, 1], [5, 2], [6, 3]]);
        assert_eq!(reds(&upright(numbered(), 2, false)), [[6, 5, 4], [3, 2, 1]]);
        assert_eq!(reds(&upright(numbered(), 3, false)), [[3, 6], [2, 5], [1, 4]]);
        // every transform, as wayland.xml defines it (a flip around the vertical axis, then a
        // counter-clockwise turn), comes back to the picture it was made from
        for t in 0..8 {
            let flipped = if t & 4 != 0 { imageops::flip_horizontal(&numbered()) } else { numbered() };
            let buffer = match t & 3 {
                1 => imageops::rotate270(&flipped),
                2 => imageops::rotate180(&flipped),
                3 => imageops::rotate90(&flipped),
                _ => flipped,
            };
            assert_eq!(reds(&upright(buffer.clone(), t, false)), [[1, 2, 3], [4, 5, 6]], "transform {t}");
            assert_eq!(reds(&upright(imageops::flip_vertical(&buffer), t, true)), [[1, 2, 3], [4, 5, 6]], "transform {t}, y_invert");
        }
    }

    #[test]
    fn monitors_are_laid_out_at_the_sharpest_scale() {
        // a 4×2 monitor at scale 2 (logical 2×1 at 0,0) and a 2×1 one at scale 1 to its right,
        // one row lower
        let a = RgbaImage::from_pixel(4, 2, Rgba([200, 0, 0, 255]));
        let b = RgbaImage::from_pixel(2, 1, Rgba([0, 200, 0, 255]));
        let img = compose(vec![Part { img: a, x: 0, y: 0, w: 2, h: 1 }, Part { img: b, x: 2, y: 1, w: 2, h: 1 }]).unwrap();
        assert_eq!((img.width(), img.height()), (8, 4));
        assert_eq!(px(&img, 0, 0), [200, 0, 0, 255]);
        assert_eq!(px(&img, 5, 3), [0, 200, 0, 255]);
        // nothing covers the bottom left or the top right: black
        assert_eq!(px(&img, 0, 3), [0, 0, 0, 255]);
        assert_eq!(px(&img, 7, 0), [0, 0, 0, 255]);
        // one monitor is its own picture
        let one = compose(vec![Part { img: numbered(), x: 100, y: 50, w: 3, h: 2 }]).unwrap();
        assert_eq!(reds(&one), [[1, 2, 3], [4, 5, 6]]);
        assert!(compose(vec![]).is_none());
    }
}
