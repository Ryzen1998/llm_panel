//! The Think pill of a composer and its menu of levels (egui). The levels are the engine's
//! (`effort::Effort`).
use crate::effort::Effort;
use crate::theme::{self, icon};
use egui::{Align2, Color32, CornerRadius, FontId, Id, Label, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// How the pill is drawn: like the Chat composer's flat buttons, or like the Code composer's chips.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Flat,
    Chip,
}

/// The menu of a screen's pill (`chat` or `code`).
fn menu_id(screen: &str) -> Id {
    Id::unique("think-effort-menu").with(screen)
}

/// Opens a screen's menu (the screenshot hooks).
pub fn open_menu(ctx: &egui::Context, screen: &str) {
    egui::Popup::open_id(ctx, menu_id(screen));
}

/// The Think pill of a composer, "Think · High" and a caret, and its menu of levels. Returns the level picked.
/// `sizes` is (interface size, small size); `about` is the menu's line under its title.
pub fn pill(ui: &mut Ui, screen: &str, level: Effort, look: Look, sizes: (f32, f32), tip: &str, about: &str) -> Option<Effort> {
    let (ui_sz, small) = sizes;
    let resp = draw_pill(ui, level, look, if look == Look::Flat { ui_sz } else { small }).on_hover_text(tip);
    let mut picked = None;
    egui::Popup::menu(&resp).id(menu_id(screen)).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(300.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(Label::new(RichText::new("Thinking effort").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                ui.add(Label::new(RichText::new(about).size(small).color(theme::FAINT)).selectable(false));
            });
        });
        ui.add_space(6.0);
        for e in Effort::ALL {
            let on = e == level;
            let text_w = ui.available_width() - 64.0;
            let lg = ui.painter().layout(e.line().to_string(), FontId::proportional(small), theme::MUTED, text_w);
            let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0 + lg.size().y), Sense::click());
            if r.hovered() || on {
                let f = if on { theme::mix(theme::SURFACE, theme::accent(), if r.hovered() { 0.22 } else { 0.14 }) } else { theme::HOVER };
                ui.painter().rect_filled(row, CornerRadius::same(theme::R), f);
            }
            let p = ui.painter();
            meter(p, pos2(row.left() + 18.0, row.top() + 17.0), e.bars());
            p.text(pos2(row.left() + 38.0, row.top() + 17.0), Align2::LEFT_CENTER, e.name(), theme::semibold(ui_sz), theme::STRONG);
            p.galley(pos2(row.left() + 38.0, row.top() + 27.0), lg, theme::MUTED);
            if on {
                p.text(pos2(row.right() - 16.0, row.top() + 17.0), Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(14.0), theme::mix(theme::STRONG, theme::accent(), 0.4));
            }
            if r.clicked() {
                picked = Some(e);
                ui.close();
            }
        }
        ui.add_space(4.0);
    });
    picked
}

/// The pill itself. Tinted with the accent while the model thinks, neutral when Think is off.
fn draw_pill(ui: &mut Ui, level: Effort, look: Look, size: f32) -> Response {
    let text = format!("{}  Think · {}", icon::BULB, level.name());
    let g = ui.painter().layout_no_wrap(text.clone(), FontId::proportional(size), theme::TEXT);
    let caret = ui.painter().layout_no_wrap(icon::DOWN.to_string(), FontId::proportional(size - 3.0), theme::FAINT);
    let (pad, h, radius) = match look {
        Look::Flat => (8.0, 28.0, theme::R),
        Look::Chip => (9.0, 24.0, 12),
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(pad + g.size().x + 6.0 + caret.size().x + pad, h), Sense::click());
    let hot = resp.hovered();
    let acc = theme::accent();
    let on = level.thinks();
    // (fill, outline, text, caret)
    let (fill, line, fg, cfg): (Option<Color32>, Option<Color32>, Color32, Color32) = match (look, on) {
        (Look::Flat, true) => {
            let fg = theme::mix(acc, theme::STRONG, 0.25);
            (Some(theme::mix(theme::SURFACE, acc, if hot { 0.26 } else { 0.18 })), None, fg, fg)
        }
        (Look::Flat, false) => (hot.then_some(theme::HOVER), None, if hot { theme::STRONG } else { theme::MUTED }, theme::FAINT),
        (Look::Chip, true) => {
            let fg = theme::mix(theme::STRONG, acc, 0.35);
            (Some(theme::mix(theme::SURFACE, acc, if hot { 0.30 } else { 0.20 })), Some(theme::mix(theme::BORDER_STRONG, acc, 0.6)), fg, fg)
        }
        (Look::Chip, false) => {
            let fill = if hot { theme::mix(theme::SURFACE, theme::BORDER_STRONG, 0.4) } else { theme::SURFACE };
            (Some(fill), Some(theme::BORDER_STRONG), if hot { theme::TEXT } else { theme::FAINT }, theme::FAINT)
        }
    };
    let p = ui.painter();
    if let Some(f) = fill {
        p.rect_filled(rect, CornerRadius::same(radius), f);
    }
    if let Some(l) = line {
        p.rect_stroke(rect, CornerRadius::same(radius), Stroke::new(1.0, l), StrokeKind::Inside);
    }
    let y = rect.center().y;
    p.text(pos2(rect.left() + pad, y), Align2::LEFT_CENTER, text, FontId::proportional(size), fg);
    p.text(pos2(rect.right() - pad, y + 1.0), Align2::RIGHT_CENTER, icon::DOWN, FontId::proportional(size - 3.0), cfg);
    resp
}

/// Three bars of rising height centred on `c`, the first `lit` in the accent.
fn meter(p: &egui::Painter, c: Pos2, lit: usize) {
    let (w, gap, base) = (3.5, 2.5, c.y + 6.5);
    let left = c.x - (3.0 * w + 2.0 * gap) / 2.0;
    for (i, h) in [5.0, 9.0, 13.0].into_iter().enumerate() {
        let x = left + i as f32 * (w + gap);
        let r = Rect::from_min_max(pos2(x, base - h), pos2(x + w, base));
        let col = if i < lit { theme::accent() } else { theme::BORDER_STRONG };
        p.rect_filled(r, CornerRadius::same(1), col);
    }
}
