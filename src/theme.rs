//! One place for the look: palette, type, radii and the few custom-painted controls.
//!
//! Rules the rest of the UI follows:
//! - two radii: `R` for controls, `R_BOX` for containers
//! - spacing in steps of 4 (4, 8, 12, 16, 24)
//! - two weights: Inter Regular and SemiBold (titles, headings, bold text)
//! - the accent (taken from the KDE colour scheme) marks only focus, links, the on-state of a toggle
//!   and the one primary action; everything else is neutral
use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Response, Sense, Shadow,
    Stroke, StrokeKind, Style, TextStyle, Ui, Vec2, vec2,
};
use std::sync::{Arc, OnceLock};

pub const R: u8 = 8;
pub const R_BOX: u8 = 12;

// Archcraft Manhattan / Lilac & Rose palette (matches Waybar & Hyprland)
pub const ROSE: Color32 = Color32::from_rgb(229, 143, 189);   // #e58fbd
pub const LILAC: Color32 = Color32::from_rgb(180, 161, 219);  // #b4a1db
pub const OK: Color32 = Color32::from_rgb(99, 200, 149);      // #63c895
pub const WARN: Color32 = Color32::from_rgb(240, 198, 116);   // #f0c674
pub const ERR: Color32 = Color32::from_rgb(231, 112, 125);    // #e7707d

pub const STRONG: Color32 = Color32::from_rgb(238, 241, 248); // #eef1f8
pub const TEXT: Color32 = Color32::from_rgb(218, 223, 234);   // #dadfea
pub const MUTED: Color32 = Color32::from_rgb(154, 163, 184);  // #9aa3b8
pub const FAINT: Color32 = Color32::from_rgb(106, 115, 138);  // #6a738a

pub const SIDE: Color32 = Color32::from_rgb(21, 24, 31);      // #15181f
pub const BG: Color32 = Color32::from_rgb(26, 30, 38);        // #1a1e26
pub const SURFACE: Color32 = Color32::from_rgb(34, 39, 50);   // #222732
pub const RAISED: Color32 = Color32::from_rgb(42, 48, 62);    // #2a303e
pub const HOVER: Color32 = Color32::from_rgb(50, 57, 74);     // #32394a
pub const BORDER: Color32 = Color32::from_rgb(44, 50, 64);    // #2c3240
pub const BORDER_STRONG: Color32 = Color32::from_rgb(58, 66, 84); // #3a4254
pub const BORDER_FOCUS: Color32 = Color32::from_rgb(180, 161, 219); // lilac focus
pub const CODE: Color32 = Color32::from_rgb(18, 21, 28);      // #12151c

pub mod icon {
    pub const PLUS: &str = "\u{E3D4}";
    pub const SEARCH: &str = "\u{E30C}";
    pub const CLIP: &str = "\u{E39A}";
    pub const TERMINAL: &str = "\u{EAE8}";
    pub const BULB: &str = "\u{E2DC}";
    pub const RETRY: &str = "\u{E036}";
    pub const EDIT: &str = "\u{E3B4}";
    pub const STOP: &str = "\u{E46C}";
    pub const DOWN: &str = "\u{E136}";
    pub const RIGHT: &str = "\u{E13A}";
    pub const COMPACT: &str = "\u{E532}";
    pub const COPY: &str = "\u{E1CA}";
    pub const CHECK: &str = "\u{E182}";
    pub const TRASH: &str = "\u{E4A6}";
    pub const CLOSE: &str = "\u{E4F6}";
    pub const GEAR: &str = "\u{E272}";
    pub const MORE: &str = "\u{E1FE}";
    pub const UP: &str = "\u{E08E}";
    pub const FILE: &str = "\u{E23A}";
    pub const PDF: &str = "\u{E702}";
    pub const FOLDER: &str = "\u{E256}";
    pub const LOG: &str = "\u{EB7A}";
    pub const PLAY: &str = "\u{E3D0}";
    pub const WARNING: &str = "\u{E4E0}";
    pub const EXPORT: &str = "\u{EAF0}";
    pub const NOTE: &str = "\u{E34C}";
    pub const SQUARE: &str = "\u{E45E}";
    pub const RENAME: &str = "\u{EBC6}";
}

// ---------------------------------------------------------------- colour helpers
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Primary brand accent: Archcraft Lilac / Rose (#e58fbd).
pub fn accent() -> Color32 {
    ROSE
}

/// Selection background: accent sunk into the surface.
pub fn accent_dim() -> Color32 {
    mix(SURFACE, accent(), 0.42)
}

pub fn semibold(size: f32) -> FontId {
    static F: OnceLock<FontFamily> = OnceLock::new();
    FontId::new(size, F.get_or_init(|| FontFamily::Name("semibold".into())).clone())
}

// ---------------------------------------------------------------- controls
/// A filled button in the desktop's "highlighted" style: tinted fill with a 1px line of the same hue.
/// Used with the accent for the single primary action, and with `ERR` for destructive ones.
pub fn tinted_btn(ui: &mut Ui, text: &str, tint: Color32, size: f32, min: Vec2, enabled: bool) -> Response {
    let font = semibold(size);
    let fg = if enabled { STRONG } else { FAINT };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let want = vec2((galley.size().x + 26.0).max(min.x), min.y.max(34.0));
    let (rect, resp) = ui.allocate_exact_size(want, if enabled { Sense::click() } else { Sense::hover() });
    let (fill, line) = if !enabled {
        (RAISED, BORDER_STRONG)
    } else if resp.is_pointer_button_down_on() {
        (mix(SURFACE, tint, 0.14), mix(BORDER_STRONG, tint, 0.50))
    } else if resp.hovered() {
        (mix(SURFACE, tint, 0.28), mix(BORDER_STRONG, tint, 0.78))
    } else {
        (mix(SURFACE, tint, 0.18), mix(BORDER_STRONG, tint, 0.58))
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(R), fill);
    p.rect_stroke(rect, CornerRadius::same(R), Stroke::new(1.0, line), StrokeKind::Inside);
    p.galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

/// Compact pill badge with soft tinted background and crisp text.
pub fn pill(ui: &mut Ui, text: &str, tint: Color32, size: f32) {
    let fg = mix(tint, STRONG, 0.35);
    let g = ui.painter().layout_no_wrap(text.to_string(), semibold(size), fg);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 16.0, (g.size().y + 8.0).max(22.0)), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), mix(SURFACE, tint, 0.16));
    p.rect_stroke(rect, CornerRadius::same(11), Stroke::new(1.0, mix(SURFACE, tint, 0.42)), StrokeKind::Inside);
    p.galley(rect.center() - g.size() / 2.0, g, fg);
}

/// Borderless button that only shows a fill under the pointer: toolbars, footers, message actions.
/// `on` draws it in its active state (accent text on a faint accent fill).
pub fn flat_btn(ui: &mut Ui, text: &str, size: f32, height: f32, enabled: bool, on: bool) -> Response {
    let probe = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(size), MUTED);
    flat_btn_sized(ui, text, size, vec2(probe.size().x + 16.0, height), enabled, on)
}

/// `flat_btn` with a fixed box, for rows of equal-width buttons.
pub fn flat_btn_sized(ui: &mut Ui, text: &str, size: f32, box_size: Vec2, enabled: bool, on: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(box_size, sense);
    let hot = enabled && resp.hovered();
    let fg = match (enabled, on, hot) {
        (false, ..) => FAINT,
        (_, true, _) => mix(accent(), STRONG, 0.25),
        (_, _, true) => STRONG,
        _ => MUTED,
    };
    let p = ui.painter();
    if on {
        p.rect_filled(rect, CornerRadius::same(R), mix(SURFACE, accent(), if hot { 0.26 } else { 0.18 }));
    } else if hot {
        p.rect_filled(rect, CornerRadius::same(R), HOVER);
    }
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(size), fg);
    resp
}

/// Square icon-only button, same behaviour as `flat_btn`.
pub fn icon_btn(ui: &mut Ui, ic: &str, side: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let hot = resp.hovered();
    if hot {
        ui.painter().rect_filled(rect, CornerRadius::same(R), HOVER);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        ic,
        FontId::proportional((side * 0.58).round()),
        if hot { STRONG } else { MUTED },
    );
    resp
}

/// A keyboard key, for shortcut hints.
pub fn keycap(ui: &mut Ui, key: &str, size: f32) {
    let g = ui.painter().layout_no_wrap(key.to_string(), FontId::proportional(size), MUTED);
    let (rect, _) = ui.allocate_exact_size(vec2((g.size().x + 10.0).max(20.0), 20.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), SURFACE);
    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, BORDER_STRONG), StrokeKind::Inside);
    p.galley(rect.center() - g.size() / 2.0, g, MUTED);
}

/// Text cut to one line with an ellipsis, measured with the real font.
pub fn elided(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// 1px horizontal rule across the available width.
pub fn rule(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, BORDER);
}

// ---------------------------------------------------------------- colour emoji
/// The desktop's colour emoji font, mapped (not read) into memory so only the pages of the emoji
/// actually shown cost RAM. It is ~10 MB, so it is used from the system instead of being bundled.
fn system_color_emoji() -> Option<&'static [u8]> {
    use std::os::fd::AsRawFd;
    let asked = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "emoji"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| p.to_lowercase().contains("emoji"));
    let known = ["/usr/share/fonts/noto/NotoColorEmoji.ttf", "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf", "/usr/share/fonts/google-noto-color-emoji-fonts/NotoColorEmoji.ttf"];
    let path = asked.into_iter().chain(known.iter().map(|s| s.to_string())).find(|p| std::path::Path::new(p).is_file())?;
    let file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len() as usize;
    if len == 0 {
        return None;
    }
    // SAFETY: a private read-only mapping of a regular file, kept for the life of the process.
    let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
    if ptr == libc::MAP_FAILED {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr as *const u8, len) })
}

// ---------------------------------------------------------------- install
pub fn install(ctx: &egui::Context, text_size: f32) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add("inter", include_bytes!("../assets/Inter-Regular.ttf"));
    add("inter-semibold", include_bytes!("../assets/Inter-SemiBold.ttf"));
    add("jbmono", include_bytes!("../assets/JetBrainsMono.ttf"));
    add("phosphor", include_bytes!("../assets/Phosphor.ttf"));
    // full monochrome Noto Emoji: egui's bundled emoji font is an old subset (and optional)
    add("noto-emoji", include_bytes!("../assets/NotoEmoji-Regular.ttf"));
    // colour emoji come from the system font; the bundled line-drawn Noto Emoji is only the fallback
    let color = system_color_emoji();
    if let Some(bytes) = color {
        fonts.font_data.insert("color-emoji".into(), Arc::new(FontData::from_static(bytes)));
    }
    let after_first = |v: &mut Vec<String>| {
        if color.is_some() {
            v.insert(1, "color-emoji".into());
        }
    };
    // every family ends with the regular fallbacks so icons, emoji and rare glyphs still resolve
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "inter".into());
    after_first(prop);
    prop.push("noto-emoji".into());
    prop.push("phosphor".into());
    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    mono.insert(0, "jbmono".into());
    after_first(mono);
    mono.push("noto-emoji".into());
    mono.push("phosphor".into());
    let mut semi = vec!["inter-semibold".to_string(), "inter".to_string()];
    after_first(&mut semi);
    semi.extend(fallback);
    semi.push("noto-emoji".into());
    semi.push("phosphor".into());
    fonts.families.insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| apply(s, text_size));
}

/// `body` is the reading size for messages; the interface itself is set one step smaller.
pub fn apply(style: &mut Style, body: f32) {
    let ui = body - 0.5;
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(body - 2.0)),
        (TextStyle::Body, FontId::proportional(ui)),
        (TextStyle::Button, FontId::proportional(ui)),
        (TextStyle::Monospace, FontId::monospace(body - 1.5)),
        (TextStyle::Heading, semibold(body + 3.0)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = vec2(10.0, 10.0);
    s.button_padding = vec2(14.0, 6.0);
    s.interact_size = vec2(34.0, 32.0);
    s.icon_width = 16.0;
    s.icon_width_inner = 9.0;
    s.icon_spacing = 8.0;
    s.slider_width = 160.0;
    s.slider_rail_height = 5.0;
    s.combo_width = 150.0;
    s.window_margin = Margin::same(24);
    s.menu_margin = Margin::same(6);
    s.scroll.bar_width = 6.0;
    s.scroll.floating_allocated_width = 0.0;
    s.scroll.foreground_color = false;
    style.interaction.tooltip_delay = 0.4;
    style.interaction.selectable_labels = true;
    let v = &mut style.visuals;
    v.dark_mode = true;
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.window_corner_radius = CornerRadius::same(R_BOX);
    v.menu_corner_radius = CornerRadius::same(R_BOX);
    v.window_shadow = Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(90) };
    v.extreme_bg_color = SIDE;
    v.faint_bg_color = SURFACE;
    v.code_bg_color = RAISED;
    v.selection.bg_fill = accent_dim();
    v.selection.stroke = Stroke::new(1.0, accent());
    v.hyperlink_color = accent();
    v.warn_fg_color = WARN;
    v.error_fg_color = ERR;
    v.text_cursor.stroke = Stroke::new(1.5, STRONG);
    v.striped = false;
    v.indent_has_left_vline = false;
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    let r = CornerRadius::same(R);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = BG;
    w.noninteractive.weak_bg_fill = BG;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.bg_fill = HOVER;
    w.inactive.weak_bg_fill = RAISED;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.bg_fill = Color32::from_rgb(56, 63, 82);
    w.hovered.weak_bg_fill = HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, BORDER_FOCUS);
    w.hovered.fg_stroke = Stroke::new(1.0, STRONG);
    w.active.bg_fill = Color32::from_rgb(66, 74, 96);
    w.active.weak_bg_fill = Color32::from_rgb(50, 56, 74);
    w.active.bg_stroke = Stroke::new(1.0, BORDER_FOCUS);
    w.active.fg_stroke = Stroke::new(1.0, STRONG);
    w.open.bg_fill = HOVER;
    w.open.weak_bg_fill = HOVER;
    w.open.bg_stroke = Stroke::new(1.0, BORDER_FOCUS);
    w.open.fg_stroke = Stroke::new(1.0, STRONG);
    for x in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        x.corner_radius = r;
        x.expansion = 0.0;
    }
}
