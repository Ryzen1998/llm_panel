//! The memory parts of the Chat screen: the "Remember this" dialog, the memory view (see and edit
//! the note, turn memory on or off), the on/off switch, and the line under a message that holds a
//! fact saved from it, with Undo. State and drawing only: `app.rs` shows the dialogs and acts on
//! what they return; the note itself is `memory.rs`.
use crate::api::CANCELLED;
use crate::memory;
use crate::theme;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, CornerRadius, FontId, Key, Label, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, atomic::AtomicBool, atomic::Ordering};

/// Phosphor icons used here.
pub const BRAIN: &str = "\u{E74E}";
const SPARKLE: &str = "\u{E6A2}";

/// How much of a message "Remember this" starts from; longer ones are cut at a word.
const DRAFT_CHARS: usize = 280;

fn heading(ui: &mut Ui, t: &str, size: f32) {
    ui.add(Label::new(RichText::new(t).font(theme::semibold(size + 1.5)).color(theme::STRONG)).selectable(false));
}

fn note(ui: &mut Ui, t: &str, size: f32, color: Color32) {
    ui.add(Label::new(RichText::new(t).size(size).color(color)).wrap().selectable(false));
}

fn primary(ui: &mut Ui, t: &str, size: f32, enabled: bool) -> egui::Response {
    theme::tinted_btn(ui, t, theme::accent(), size, vec2(76.0, 28.0), enabled)
}

fn plain(ui: &mut Ui, t: &str) -> egui::Response {
    ui.add(egui::Button::new(t).min_size(vec2(76.0, 28.0)))
}

/// `~/…` for a path in the home folder.
pub fn short_path(p: &std::path::Path) -> String {
    let s = p.display().to_string();
    match std::env::var("HOME") {
        Ok(h) if !h.is_empty() && s.starts_with(&h) => format!("~{}", &s[h.len()..]),
        _ => s,
    }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// ------------------------------------------------------------------ switch
/// An on/off switch. The accent marks the on state, as on the desktop.
pub fn switch(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(34.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let hot = resp.hovered();
    let track = theme::mix(if hot { theme::HOVER } else { theme::RAISED }, theme::mix(theme::SURFACE, theme::accent(), 0.62), t);
    let line = theme::mix(theme::BORDER_STRONG, theme::mix(theme::BORDER_STRONG, theme::accent(), 0.9), t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), track);
    p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, line), StrokeKind::Inside);
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 7.0, theme::mix(theme::MUTED, theme::STRONG, t));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ------------------------------------------------------------------ chips under messages
/// The facts saved from a message, one line each with Undo, right-aligned under the user's
/// messages. Returns the fact whose Undo was clicked.
pub fn remembered(ui: &mut Ui, facts: &[String], small: f32, right: bool, memory_on: bool) -> Option<String> {
    let mut undo = None;
    for (n, fact) in facts.iter().enumerate() {
        let max_w = (ui.available_width() * 0.8).max(200.0);
        let font = FontId::proportional(small);
        let icon = ui.painter().layout_no_wrap(BRAIN.to_string(), FontId::proportional(small + 1.0), theme::mix(theme::MUTED, theme::LILAC, 0.55));
        let lead = ui.painter().layout_no_wrap("Remembered".to_string(), font.clone(), theme::MUTED);
        let undo_g = ui.painter().layout_no_wrap("Undo".to_string(), font.clone(), theme::MUTED);
        let fixed = 10.0 + icon.size().x + 6.0 + lead.size().x + 8.0 + 12.0 + undo_g.size().x + 10.0;
        let fact_g = theme::elided(ui, fact, font.clone(), theme::TEXT, (max_w - fixed).max(60.0));
        let w = fixed + fact_g.size().x;
        let h = 26.0;
        let row = ui.allocate_ui_with_layout(vec2(ui.available_width(), h), Layout::left_to_right(Align::Center), |ui| {
            if right {
                ui.add_space(ui.available_width() - w);
            }
            ui.allocate_exact_size(vec2(w, h), Sense::hover())
        });
        let (rect, resp) = row.inner;
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(theme::R), theme::mix(theme::BG, theme::LILAC, 0.07));
        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, theme::mix(theme::BORDER, theme::LILAC, 0.22)), StrokeKind::Inside);
        let mut x = rect.left() + 10.0;
        let cy = rect.center().y;
        let mut put = |g: Arc<egui::Galley>, gap: f32, color: Color32| {
            let gw = g.size().x;
            p.galley(egui::pos2(x, cy - g.size().y / 2.0), g, color);
            x += gw + gap;
        };
        put(icon, 6.0, theme::mix(theme::MUTED, theme::LILAC, 0.55));
        put(lead, 8.0, theme::MUTED);
        put(fact_g, 12.0, theme::TEXT);
        let undo_rect = egui::Rect::from_min_size(egui::pos2(x - 4.0, rect.top() + 3.0), vec2(undo_g.size().x + 8.0, h - 6.0));
        let u = ui.interact(undo_rect, ui.scope_id().with(("forget", n, fact.as_str())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let hot = u.hovered();
        if hot {
            p.rect_filled(undo_rect, CornerRadius::same(6), theme::HOVER);
        }
        p.galley(egui::pos2(x, cy - undo_g.size().y / 2.0), undo_g, if hot { theme::STRONG } else { theme::MUTED });
        if u.on_hover_text("Take this fact out of memory").clicked() {
            undo = Some(fact.clone());
        }
        let tip = if memory_on { fact.clone() } else { format!("{fact}\n\nMemory is off, so chats don't use it now.") };
        resp.on_hover_text(tip);
        ui.add_space(4.0);
    }
    undo
}

// ------------------------------------------------------------------ Remember this
/// The model while "Make it one line" is offered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Ready,
    /// Busy with a reply (it serves one request at a time).
    Busy,
    Off,
}

pub enum RememberDo {
    Nothing,
    Save(String),
    Close,
    /// Ask the model for a one-line version of the message.
    OneLine,
}

/// The "Remember this" dialog for one message.
pub struct Remember {
    pub chat_id: String,
    pub idx: usize,
    pub text: String,
    /// The whole message, for "Make it one line".
    pub source: String,
    pub from_user: bool,
    writing: Option<(Receiver<Result<String, String>>, Arc<AtomicBool>)>,
    pub error: Option<String>,
    focus: bool,
}

impl Remember {
    pub fn new(chat_id: String, idx: usize, message: &str, from_user: bool) -> Self {
        Remember {
            chat_id,
            idx,
            text: memory::draft_from(message, DRAFT_CHARS),
            source: message.to_string(),
            from_user,
            writing: None,
            error: None,
            focus: true,
        }
    }

    pub fn writing(&self) -> bool {
        self.writing.is_some()
    }

    pub fn start_writing(&mut self, rx: Receiver<Result<String, String>>, cancel: Arc<AtomicBool>) {
        self.stop_writing();
        self.error = None;
        self.writing = Some((rx, cancel));
    }

    pub fn stop_writing(&mut self) {
        if let Some((_, cancel)) = self.writing.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Takes the model's line once it has come.
    pub fn poll(&mut self) {
        let Some((rx, _)) = &self.writing else { return };
        match rx.try_recv() {
            Ok(Ok(line)) => {
                self.text = line;
                self.writing = None;
                self.focus = true;
            }
            Ok(Err(e)) => {
                if e != CANCELLED {
                    self.error = Some(format!("The model couldn't write it: {e}"));
                }
                self.writing = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.writing = None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, sizes: (f32, f32, f32), model: Model) -> RememberDo {
        let (size, ui_sz, small) = sizes;
        let mut out = RememberDo::Nothing;
        ui.set_width(520.0);
        heading(ui, "Remember this", size);
        ui.add_space(2.0);
        note(ui, "Goes into your memory note. While memory is on, every chat sees it.", ui_sz, theme::MUTED);
        ui.add_space(10.0);
        let id = ui.make_persistent_id("remember-fact");
        let enter = ui.memory(|m| m.has_focus(id)) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
        let writing = self.writing.is_some();
        let te = ui.add_enabled(
            !writing,
            egui::TextEdit::multiline(&mut self.text)
                .id(id)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8))
                .hint_text(RichText::new("e.g. Prefers Rust for desktop apps").color(theme::FAINT)),
        );
        if std::mem::take(&mut self.focus) {
            te.request_focus();
            // cursor at the end, so typing adds to the draft rather than replacing it
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                let end = egui::text::CCursor::new(self.text.chars().count());
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                st.store(ui.ctx(), id);
            }
        }
        if te.changed() {
            self.error = None;
        }
        if let Some(e) = &self.error {
            ui.add_space(6.0);
            note(ui, e, small, theme::ERR);
        }
        ui.add_space(14.0);
        let can_save = !writing && !memory::one_line(&self.text).is_empty();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if writing {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED));
                ui.add(Label::new(RichText::new("Writing one line…").size(ui_sz).color(theme::MUTED)).selectable(false));
                if theme::flat_btn(ui, "Stop", ui_sz, 28.0, true, false).clicked() {
                    self.stop_writing();
                }
            } else {
                let can = model == Model::Ready && !self.source.trim().is_empty();
                let tip = match model {
                    _ if self.source.trim().is_empty() => "This message has no text",
                    Model::Ready => "Ask the model for a one-line version (one short request)",
                    Model::Busy => "Wait for the current reply to finish",
                    Model::Off => "Start the model to use this",
                };
                let b = theme::flat_btn(ui, &format!("{SPARKLE}  Make it one line"), ui_sz, 28.0, can, false);
                let b = if can { b.on_hover_text(tip) } else { b.on_disabled_hover_text(tip) };
                if b.clicked() {
                    out = RememberDo::OneLine;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, "Remember", ui_sz, can_save).clicked() || (enter && can_save) {
                    out = RememberDo::Save(memory::one_line(&self.text));
                }
                if plain(ui, "Cancel").clicked() {
                    out = RememberDo::Close;
                }
            });
        });
        out
    }
}

impl Drop for Remember {
    fn drop(&mut self) {
        // closing the dialog ends a request still running: nothing runs behind the user's back
        self.stop_writing();
    }
}

// ------------------------------------------------------------------ memory view
pub enum MemoryDo {
    Nothing,
    Close,
    /// `force`: save even though the file changed since it was read.
    Save { force: bool },
    /// Read the file again, dropping the edits.
    Reload,
    Switch(bool),
}

/// See and edit the note, and turn memory on or off.
pub struct MemoryView {
    pub text: String,
    /// The note as last read or saved: Save checks the file still holds it.
    pub loaded: String,
    pub error: Option<String>,
    /// The file changed on disk since it was read.
    pub conflict: bool,
    /// Esc or a click outside with unsaved edits.
    nag: bool,
}

impl MemoryView {
    pub fn open() -> Self {
        let (text, error) = match memory::read() {
            Ok(t) => (t, None),
            Err(e) => (String::new(), Some(e)),
        };
        MemoryView { loaded: text.clone(), text, error, conflict: false, nag: false }
    }

    pub fn dirty(&self) -> bool {
        self.text != self.loaded
    }

    /// Asked to close: closes unless there are unsaved edits.
    pub fn may_close(&mut self) -> bool {
        self.nag = self.dirty();
        !self.nag
    }

    pub fn reload(&mut self) {
        *self = MemoryView::open();
    }

    pub fn ui(&mut self, ui: &mut Ui, sizes: (f32, f32, f32), memory_on: bool, max_h: f32) -> MemoryDo {
        let (size, ui_sz, small) = sizes;
        let mut out = MemoryDo::Nothing;
        ui.set_width(600.0);
        ui.horizontal(|ui| {
            heading(ui, "Memory", size);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut on = memory_on;
                if switch(ui, &mut on).on_hover_text(if on { "Turn memory off" } else { "Turn memory on" }).changed() {
                    out = MemoryDo::Switch(on);
                }
                ui.add_space(4.0);
                ui.add(Label::new(RichText::new(if memory_on { "On" } else { "Off" }).size(ui_sz).color(theme::MUTED)).selectable(false));
            });
        });
        ui.add_space(2.0);
        note(
            ui,
            "Facts about you that every chat sees while memory is on, one per line. Only you add them: with Remember this on a message, or here.",
            ui_sz,
            theme::MUTED,
        );
        ui.add_space(10.0);
        let fit = memory::fit(&self.text);
        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
            let job = note_job(buf.as_str(), size, wrap);
            ui.painter().layout_job(job)
        };
        let edit = egui::ScrollArea::vertical().id_salt("memory-note").max_height(max_h.clamp(160.0, 420.0)).show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.text)
                    .desired_rows(12)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(12, 10))
                    .hint_text(RichText::new("- Prefers Rust for desktop apps\n- Lives in Lisbon").color(theme::FAINT))
                    .layouter(&mut layouter),
            )
        });
        if edit.inner.changed() {
            self.nag = false;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let summary = match fit.facts {
                0 => "No facts yet".to_string(),
                n => format!("{n} fact{} · about {} of {} tokens", if n == 1 { "" } else { "s" }, thousands(fit.tokens), thousands(memory::BUDGET_TOKENS)),
            };
            ui.add(Label::new(RichText::new(summary).size(small).color(theme::FAINT)).selectable(false));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(short_path(&memory::path())).size(small).color(theme::FAINT).family(egui::FontFamily::Monospace)).selectable(true));
            });
        });
        if !fit.left_out.is_empty() {
            let n = fit.left_out.len();
            ui.add_space(4.0);
            note(
                ui,
                &format!("{n} older fact{} don't fit in the budget and are left out of chats (dimmed). Shorten or remove some to bring them back.", if n == 1 { "" } else { "s" }),
                small,
                theme::WARN,
            );
        }
        if !memory_on {
            ui.add_space(4.0);
            note(ui, "Memory is off: chats don't see this note until you turn it on.", small, theme::MUTED);
        }
        if let Some(e) = &self.error {
            ui.add_space(4.0);
            note(ui, e, small, theme::ERR);
        }
        if self.conflict {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(theme::mix(theme::BG, theme::WARN, 0.10))
                .stroke(Stroke::new(1.0, theme::mix(theme::BG, theme::WARN, 0.40)))
                .corner_radius(theme::R)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    note(ui, "The note changed on disk since you opened it, maybe a fact saved from the terminal or the Code screen.", small, theme::TEXT);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if theme::flat_btn(ui, "Reload it (drops your edits)", small, 24.0, true, false).clicked() {
                            out = MemoryDo::Reload;
                        }
                        if theme::flat_btn(ui, "Save mine anyway", small, 24.0, true, false).clicked() {
                            out = MemoryDo::Save { force: true };
                        }
                    });
                });
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if self.nag {
                note(ui, "Save or cancel your changes first.", small, theme::WARN);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, "Save", ui_sz, self.dirty()).clicked() {
                    out = MemoryDo::Save { force: false };
                }
                if plain(ui, if self.dirty() { "Cancel" } else { "Close" }).clicked() {
                    out = MemoryDo::Close;
                }
            });
        });
        out
    }
}

/// The note laid out for its editor: list markers faint, headings muted, and the facts that don't
/// fit in the budget dimmed, so it's plain what the chats see.
fn note_job(text: &str, size: f32, wrap: f32) -> LayoutJob {
    let fit = memory::fit(text);
    let mut job = LayoutJob::default();
    let fmt = |color: Color32| TextFormat { font_id: FontId::proportional(size), color, line_height: Some(size * 1.55), ..Default::default() };
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let body = line.trim_end_matches(['\n', '\r']);
        let t = body.trim_start();
        if t.starts_with('#') {
            job.append(line, 0.0, TextFormat { font_id: theme::semibold(size), ..fmt(theme::MUTED) });
            continue;
        }
        let Some(fact) = memory::fact_of(body) else {
            job.append(line, 0.0, fmt(theme::FAINT));
            continue;
        };
        // everything before the fact (indent and marker), the fact, then whatever follows it
        let start = body.find(fact).unwrap_or(0);
        let end = start + fact.len();
        let color = if fit.left_out.contains(&i) { theme::FAINT } else { theme::TEXT };
        job.append(&line[..start], 0.0, fmt(theme::FAINT));
        job.append(&line[start..end], 0.0, fmt(color));
        job.append(&line[end..], 0.0, fmt(color));
    }
    if job.sections.is_empty() {
        // an empty note still needs a line's height for the cursor
        job.append("", 0.0, fmt(theme::TEXT));
    }
    job.wrap.max_width = wrap;
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_layout_keeps_every_byte() {
        // the editor's galley must hold exactly the text, or the cursor drifts
        let text = "# About me\n- Prefers Rust\n  * Lives in Lisbon \r\n\n-\nplain fact";
        let job = note_job(text, 14.0, 300.0);
        assert_eq!(job.text, text);
        // the marker is faint, the fact is not
        // (sections of the same format are merged: look for the one a piece starts)
        let sec = |s: &str| job.sections.iter().find(|x| job.text[x.byte_range.start.0..x.byte_range.end.0].starts_with(s)).map(|x| x.format.color);
        assert_eq!(sec("- "), Some(theme::FAINT));
        assert_eq!(sec("Prefers Rust"), Some(theme::TEXT));
        assert_eq!(sec("  * "), Some(theme::FAINT));
    }

    #[test]
    fn numbers_and_paths_read_well() {
        assert_eq!(thousands(2048), "2,048");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1234567), "1,234,567");
    }
}
