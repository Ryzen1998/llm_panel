use super::*;
use image::{Rgb, RgbImage, Rgba, RgbaImage};
use serde_json::json;
use std::time::{Duration, Instant};

const MOST: u32 = 1200;

/// Lines and small shapes, so a file isn't all one colour.
fn drawn(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| if (x / 7 + y / 11) % 5 == 0 { Rgb([20, 20, 30]) } else { Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 200]) }))
}

fn file(img: &DynamicImage, f: ImageFormat) -> Vec<u8> {
    let mut b = Vec::new();
    img.write_to(&mut Cursor::new(&mut b), f).unwrap();
    b
}

fn url(kind: &str, file: &[u8]) -> String {
    format!("data:image/{kind};base64,{}", STANDARD.encode(file))
}

fn read(url: &str) -> (ImageFormat, DynamicImage) {
    let b = STANDARD.decode(data_of(url).unwrap()).unwrap();
    (image::guess_format(&b).unwrap(), image::load_from_memory(&b).unwrap())
}

fn smaller(f: Fit) -> String {
    let Fit::Smaller(s) = f else { panic!("{f:?}") };
    s.to_string()
}

/// The engine cuts them the same way (its own function's answers), with its limit and with ours.
#[test]
fn the_blocks_are_the_engines() {
    for (w, h, all) in [
        (1920, 1080, [(69, 39), (65, 36), (56, 31), (46, 26)]),
        (3840, 2160, [(85, 48), (65, 36), (56, 31), (46, 26)]),
        (1290, 2796, [(43, 94), (33, 72), (29, 62), (23, 50)]),
        (1, 1, [(1, 1); 4]),
        (28, 28, [(1, 1); 4]),
    ] {
        assert_eq!([4096, 2400, 1800, 1200].map(|m| blocks(w, h, m)), all, "{w} x {h}");
    }
    // a file of more of them, by hand: LP_BLOCKS=<w h, then across and down for each limit>
    for l in std::env::var("LP_BLOCKS").map(|p| std::fs::read_to_string(p).unwrap()).unwrap_or_default().lines() {
        let n: Vec<u32> = l.split(' ').map(|n| n.parse().unwrap()).collect();
        for (i, m) in [4096, 2400, 1800, 1200].into_iter().enumerate() {
            let (theirs, ours) = ((n[2 + 2 * i], n[3 + 2 * i]), blocks(n[0], n[1], m));
            // (where two are as near to the picture's shape, either is as good)
            let off = |(a, d): (u32, u32)| (d as f64 / a as f64 - n[1] as f64 / n[0] as f64).abs();
            assert!(theirs == ours || (off(theirs) - off(ours)).abs() < 1e-9 || theirs.0 * theirs.1 > m, "{l}: {ours:?} for {m}");
        }
    }
    // whatever its shape, one that's made smaller is within the limit, and stays the size it's given
    for w in [1, 9, 27, 40, 300, 1700, 9000, 60_000] {
        for h in [1, 13, 28, 55, 801, 2500, 40_000] {
            let (a, d) = blocks(w, h, MOST);
            assert!(a * d <= MOST && a * d > 0, "{w} x {h}: {a} x {d}");
            assert_eq!(blocks(a * BLOCK, d * BLOCK, ENGINES), (a, d));
        }
    }
}

#[test]
fn a_large_one_is_made_smaller_and_the_same_each_time() {
    let png = url("png", &file(&drawn(1920, 1080), ImageFormat::Png));
    let t0 = Instant::now();
    let one = smaller(fit(&png, MOST));
    let (first, t0) = (t0.elapsed(), Instant::now());
    fit(&png, MOST);
    println!("1920 x 1080: {first:.1?}, again {:.1?}", t0.elapsed());
    let (f, img) = read(&one);
    assert_eq!((f, img.width(), img.height()), (ImageFormat::Png, 46 * 28, 26 * 28));
    // the same bytes, not only from what was kept
    for _ in 0..2 {
        let (_, again) = shrink(&STANDARD.decode(data_of(&png).unwrap()).unwrap(), MOST).unwrap().unwrap();
        assert_eq!(url("png", &again), one);
    }
    // what came out is left alone when it comes back
    assert_eq!(fit(&one, MOST), Fit::AsItIs);
    // another setting, another size
    assert_eq!(read(&smaller(fit(&png, 1800))).1.width(), 56 * 28);
    // a photo stays one, whatever its address says it is
    let jpeg = file(&drawn(2000, 1500), ImageFormat::Jpeg);
    let (f, img) = read(&smaller(fit(&url("png", &jpeg), MOST)));
    assert!(f == ImageFormat::Jpeg && img.width() * img.height() <= MOST * BLOCK * BLOCK && img.width() > img.height());
}

#[test]
fn one_within_the_limit_is_not_touched() {
    for (w, h) in [(1280, 720), (1000, 900), (3, 5), (300, 2400)] {
        for f in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Gif, ImageFormat::Bmp] {
            assert_eq!(fit(&url("png", &file(&drawn(w, h), f)), MOST), Fit::AsItIs, "{w} x {h} {f:?}");
        }
    }
}

/// A photo taken with the phone upright: its file lies on its side and says so.
#[test]
fn a_photo_is_the_way_up_it_says() {
    let mut img = RgbImage::from_pixel(2000, 1500, Rgb([20, 20, 220]));
    for y in 0..1500 {
        for x in 0..200 {
            img.put_pixel(x, y, Rgb([220, 20, 20]));
        }
    }
    let plain = file(&DynamicImage::ImageRgb8(img), ImageFormat::Jpeg);
    let exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let mut turned = plain[..2].to_vec();
    turned.extend([0xff, 0xe1, 0, exif.len() as u8 + 2]);
    turned.extend_from_slice(exif);
    turned.extend_from_slice(&plain[2..]);
    let (_, img) = read(&smaller(fit(&url("jpeg", &turned), MOST)));
    let img = img.to_rgb8();
    assert!(img.height() > img.width(), "{} x {}", img.width(), img.height());
    // (its left edge is the top now)
    let (top, foot) = (img.get_pixel(img.width() / 2, 10).0, img.get_pixel(img.width() / 2, img.height() - 10).0);
    assert!(top[0] > 180 && top[2] < 80 && foot[2] > 180 && foot[0] < 80, "{top:?} {foot:?}");
}

/// The transparent parts are white, as the engine makes them itself.
#[test]
fn transparent_parts_are_white() {
    let clear = RgbaImage::from_fn(1800, 1200, |x, _| if x < 900 { Rgba([0, 0, 0, 0]) } else { Rgba([10, 120, 10, 255]) });
    for (f, kind) in [(ImageFormat::Png, "png"), (ImageFormat::WebP, "webp")] {
        let (f, img) = read(&smaller(fit(&url(kind, &file(&DynamicImage::ImageRgba8(clear.clone()), f)), MOST)));
        let img = img.to_rgb8();
        assert_eq!((f, img.get_pixel(40, 40).0), (ImageFormat::Png, [255; 3]));
        assert_eq!(img.get_pixel(img.width() - 40, 40).0, [10, 120, 10]);
    }
}

/// A moving one is its first picture, as the engine takes it.
#[test]
fn a_gif_is_its_first_picture() {
    let mut b = Vec::new();
    let mut e = image::codecs::gif::GifEncoder::new(&mut b);
    for c in [[200, 0, 0, 255], [0, 0, 200, 255]] {
        e.encode_frame(image::Frame::new(RgbaImage::from_pixel(1600, 1200, Rgba(c)))).unwrap();
    }
    drop(e);
    let (f, img) = read(&smaller(fit(&url("gif", &b), MOST)));
    let p = img.to_rgb8().get_pixel(9, 9).0;
    assert!(f == ImageFormat::Png && p[0] > 180 && p[2] < 30, "{f:?} {p:?}");
}

#[test]
fn what_cannot_be_read_goes_on_as_it_came() {
    let png = file(&drawn(1920, 1080), ImageFormat::Png);
    let half = url("png", &png[..png.len() / 2]);
    let mut wrong = png.clone();
    wrong[900..1400].fill(7);
    for u in ["", "data:", "data:image/png;base64,", "data:image/png;base64,###", "data:image/png,abc", "data:image/svg+xml;base64,PHN2Zy8+", "https://example.com/a.png", "data:video/mp4;base64,AAAA", &half, &url("png", &wrong), &url("webp", b"RIFF\x10\0\0\0WEBPVP8 junkjunk")] {
        assert_eq!(fit(u, MOST), Fit::AsItIs, "{}", &u[..u.len().min(60)]);
    }
}

/// A PNG's few bytes that say it's 40,000 pixels a side, and a file of the largest size that's taken.
#[test]
fn a_huge_one_is_refused_before_it_is_unpacked() {
    let mut png = file(&DynamicImage::ImageLuma8(image::GrayImage::new(1, 1)), ImageFormat::Png);
    let crc = |b: &[u8]| !b.iter().fold(!0u32, |c, x| (0..8).fold(c ^ *x as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
    png[16..20].copy_from_slice(&40_000u32.to_be_bytes());
    png[20..24].copy_from_slice(&40_000u32.to_be_bytes());
    let sum = crc(&png[12..29]);
    png[29..33].copy_from_slice(&sum.to_be_bytes());
    let t0 = Instant::now();
    assert_eq!(fit(&url("png", &png), MOST), Fit::TooLarge(40_000, 40_000));
    assert!(t0.elapsed() < Duration::from_millis(500));
    let large = file(&DynamicImage::ImageLuma8(image::GrayImage::new(8192, 8192)), ImageFormat::Png);
    let t0 = Instant::now();
    assert!(matches!(fit(&url("png", &large), MOST), Fit::Smaller(_)));
    println!("64 megapixels ({} KB): {:.2} s", large.len() / 1024, t0.elapsed().as_secs_f64());
    assert!(t0.elapsed() < Duration::from_secs(30));
}

/// What's kept stays within its room, and the ones used last stay.
#[test]
fn what_is_kept_has_a_limit() {
    let mut k = Kept::default();
    let key = |n: u32| ([n as u8; 32], n);
    let big: Arc<str> = "x".repeat(KEPT_MOST / 4).into();
    k.put(key(1), Fit::Smaller(big.clone()));
    k.put(key(2), Fit::AsItIs);
    for n in 3..20 {
        assert!(k.get(&key(1)).is_some(), "{n}");
        k.put(key(n), Fit::Smaller(big.clone()));
    }
    assert!(k.bytes <= KEPT_MOST && k.all.len() <= 4 && k.get(&key(19)).is_some() && k.get(&key(3)).is_none());
    k.put(key(19), Fit::AsItIs);
    assert_eq!(k.bytes, k.all.values().map(|(f, _)| 100 + if let Fit::Smaller(s) = f { s.len() } else { 0 }).sum::<usize>());
}

#[test]
fn only_messages_pictures_are_touched() {
    let u = url("png", &file(&drawn(1600, 1200), ImageFormat::Png));
    let mut m = json!([
        {"role": "system", "content": "s"},
        {"role": "user", "content": [{"type": "text", "text": u}, {"type": "image_url", "image_url": {"url": u, "detail": "high"}}]},
        {"role": "tool", "tool_call_id": "1", "content": [{"type": "image_url", "image_url": {"url": u}}, {"type": "video_url", "video_url": {"url": "data:video/mp4;base64,AA"}}]},
    ]);
    let was = m.clone();
    let list = m.as_array_mut().unwrap();
    assert_eq!(of(list).count(), 2);
    fit_messages(list, MOST);
    let new = smaller(fit(&u, MOST));
    assert_eq!((&m[1]["content"][1]["image_url"]["url"], &m[2]["content"][0]["image_url"]["url"]), (&json!(new), &json!(new)));
    m[1]["content"][1]["image_url"]["url"] = json!(u);
    m[2]["content"][0]["image_url"]["url"] = json!(u);
    assert_eq!(m, was);
}

/// Everything but the strings exchanged stays byte for byte: the keys' order, the numbers, the spaces.
#[test]
fn a_requests_text_stays_as_it_was_written() {
    let by = HashMap::from([("data:image/png;base64,A/B", Arc::<str>::from("NEW"))]);
    let t = r#"{ "z":1.50, "a" : "say \"data:image/png;base64,A/B\" \\", "u":"data:image/png;base64,A/B", "v":["data:image\/png;base64,A\/B","é\u00e9"], "n":1e2 }"#;
    let want = r#"{ "z":1.50, "a" : "say \"data:image/png;base64,A/B\" \\", "u":"NEW", "v":["NEW","é\u00e9"], "n":1e2 }"#;
    assert_eq!(String::from_utf8(exchange(t.as_bytes(), &by)).unwrap(), want);
    // (never asked of text that isn't JSON; it ends all the same)
    for t in ["\"", "\"\\", "{\"a", ""] {
        assert_eq!(exchange(t.as_bytes(), &by), t.as_bytes());
    }
}
