//! Markdown → egui: parsed once per message text (cached), rendered as selectable rich text
//! with clickable links, search highlighting, and fenced code cards with Copy + Wrap toggles.
use crate::links::{open_link, openable};
use crate::theme::{self, icon};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Frame, Id, Label, Margin, RichText, Sense, Stroke, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use crate::md_parse::pretty_math;
pub use crate::md_parse::{Block, Span, parse};
#[cfg(test)]
use crate::md_parse::MAX_NEST;

// ---------------------------------------------------------------- caches
fn hash_of(s: &str, extra: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    extra.hash(&mut h);
    h.finish()
}

/// Append `text` to `job`, highlighting case-insensitive occurrences of `query` if non-empty.
fn append_highlighted(job: &mut LayoutJob, text: &str, fmt: TextFormat, query_lower: &str) {
    if query_lower.is_empty() {
        job.append(text, 0.0, fmt);
        return;
    }
    for (i, r) in highlight_ranges(text, query_lower).into_iter().enumerate() {
        let mut f = fmt.clone();
        if i % 2 == 1 {
            f.background = theme::mix(theme::SURFACE, theme::WARN, 0.42);
            f.color = theme::STRONG;
        }
        if !r.is_empty() {
            job.append(&text[r], 0.0, f);
        }
    }
}

/// Splits `text` into alternating plain / match byte ranges (even indices plain, odd matched)
/// for a case-insensitive search of `query_lower`. Ranges always fall on char boundaries of
/// `text`, even when lowercasing changes byte lengths.
fn highlight_ranges(text: &str, query_lower: &str) -> Vec<Range<usize>> {
    // lowered text, plus for each lowered byte the byte range of the original char it came from
    let mut lower = String::with_capacity(text.len());
    let mut src: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (bi, ch) in text.char_indices() {
        let orig = (bi, bi + ch.len_utf8());
        for lc in crate::store::fold_char(ch) {
            lower.push(lc);
            src.resize(lower.len(), orig);
        }
    }
    // folded the same way as the text (`str::to_lowercase` treats a final 'Σ' differently)
    let query = crate::store::fold_lower(query_lower);
    let query_lower = query.as_str();
    let mut out = vec![];
    let (mut lpos, mut opos) = (0, 0);
    while let Some(idx) = lower[lpos..].find(query_lower) {
        let ls = lpos + idx;
        let le = ls + query_lower.len();
        let os = src[ls].0.max(opos);
        let oe = src[le - 1].1.max(os);
        out.push(opos..os);
        out.push(os..oe);
        opos = oe;
        lpos = le;
    }
    out.push(opos..text.len());
    out
}

pub struct Md {
    parsed: HashMap<u64, Rc<Vec<Block>>>,
    code: HashMap<u64, LayoutJob>,
    wrapped_blocks: HashSet<u64>,
    ss: SyntaxSet,
    theme: Theme,
    pub size: f32,
    pub highlight: String,
    /// Replies with artifact blocks (older chats have them), as Markdown with the blocks as code,
    /// by the reply's text.
    old_arts: HashMap<u64, Rc<str>>,
}

impl Md {
    pub fn new(size: f32) -> Self {
        let ts = ThemeSet::load_defaults();
        let theme = ts.themes.get("base16-ocean.dark").cloned().unwrap_or_else(|| ts.themes.values().next().unwrap().clone());
        Md {
            parsed: HashMap::new(),
            code: HashMap::new(),
            wrapped_blocks: HashSet::new(),
            ss: SyntaxSet::load_defaults_newlines(),
            theme,
            size,
            highlight: String::new(),
            old_arts: HashMap::new(),
        }
    }

    /// A reply: Markdown, with any artifact blocks in it (from chats made before artifacts were
    /// removed) shown as code (see `old_artifacts`).
    pub fn reply(&mut self, ui: &mut Ui, content: &str) {
        if !crate::old_artifacts::may_have(content) {
            self.show(ui, content, theme::TEXT);
            return;
        }
        if self.old_arts.len() > 200 {
            self.old_arts.clear();
        }
        let key = hash_of(content, "old artifacts");
        let text = self.old_arts.entry(key).or_insert_with(|| Rc::from(crate::old_artifacts::to_markdown(content).as_ref())).clone();
        self.show(ui, &text, theme::TEXT);
    }

    pub fn blocks(&mut self, text: &str) -> Rc<Vec<Block>> {
        if self.parsed.len() > 600 {
            self.parsed.clear();
        }
        self.parsed.entry(hash_of(text, "")).or_insert_with(|| Rc::new(parse(text))).clone()
    }

    fn highlighted(&mut self, code: &str, lang: &str) -> LayoutJob {
        let hl = self.highlight.trim().to_lowercase();
        let key = hash_of(code, lang) ^ (self.size.to_bits() as u64) ^ hash_of(&hl, "hl");
        if let Some(j) = self.code.get(&key) {
            return j.clone();
        }
        if self.code.len() > 300 {
            self.code.clear();
        }
        let font = FontId::monospace(self.size - 1.5);
        let mut job = LayoutJob::default();
        let syntax = self
            .ss
            .find_syntax_by_token(lang)
            .or_else(|| self.ss.find_syntax_by_first_line(code))
            .unwrap_or_else(|| self.ss.find_syntax_plain_text());
        let mut h = HighlightLines::new(syntax, &self.theme);
        for line in syntect::util::LinesWithEndings::from(code) {
            match h.highlight_line(line, &self.ss) {
                Ok(parts) => {
                    for (style, piece) in parts {
                        let c = style.foreground;
                        let mut fmt = TextFormat::simple(font.clone(), Color32::from_rgb(c.r, c.g, c.b));
                        fmt.italics = style.font_style.contains(syntect::highlighting::FontStyle::ITALIC);
                        append_highlighted(&mut job, piece, fmt, &hl);
                    }
                }
                Err(_) => append_highlighted(&mut job, line, TextFormat::simple(font.clone(), theme::TEXT), &hl),
            }
        }
        job.wrap.max_width = f32::INFINITY;
        self.code.insert(key, job.clone());
        job
    }

    // ------------------------------------------------------------ rendering
    pub fn show(&mut self, ui: &mut Ui, text: &str, color: Color32) {
        let blocks = self.blocks(text);
        self.show_blocks(ui, &blocks, color, 0);
    }

    fn show_blocks(&mut self, ui: &mut Ui, blocks: &[Block], color: Color32, depth: usize) {
        for (i, b) in blocks.iter().enumerate() {
            if i > 0 {
                ui.add_space(self.size * 0.55);
            }
            self.show_block(ui, b, color, depth);
        }
    }

    fn spans_job(&self, spans: &[Span], size: f32, color: Color32, strong: bool, width: f32) -> (LayoutJob, Vec<(Range<usize>, String)>) {
        let mut job = LayoutJob::default();
        let mut links = vec![];
        let mut char_pos = 0usize;
        let line = (size * 1.55).round();
        let hl = self.highlight.trim().to_lowercase();
        for s in spans {
            let mut fmt = TextFormat::simple(FontId::proportional(size), color);
            if s.bold || strong {
                fmt.font_id = theme::semibold(size);
                if color == theme::TEXT {
                    fmt.color = theme::STRONG;
                }
            }
            if s.italic {
                fmt.italics = true;
            }
            if s.strike {
                fmt.strikethrough = Stroke::new(1.0, color);
            }
            if let Some(url) = &s.url {
                fmt.color = theme::accent();
                fmt.underline = Stroke::new(1.0, theme::accent_dim());
                let len = s.text.chars().count();
                if len > 0 && !url.is_empty() {
                    links.push((char_pos..char_pos + len, url.clone()));
                }
            }
            if s.code {
                fmt.font_id = FontId::new(size - 1.5, FontFamily::Monospace);
                fmt.color = theme::STRONG;
                fmt.background = theme::RAISED;
            } else if s.math {
                fmt.font_id = FontId::proportional(size);
                fmt.italics = true;
                fmt.color = theme::STRONG;
                fmt.background = theme::SURFACE;
            }
            fmt.line_height = Some(line);
            append_highlighted(&mut job, &s.text, fmt, &hl);
            char_pos += s.text.chars().count();
        }
        job.wrap.max_width = width;
        job.first_row_min_height = line;
        (job, links)
    }

    fn show_spans(&self, ui: &mut Ui, spans: &[Span], size: f32, color: Color32, strong: bool, width: f32) {
        let (job, links) = self.spans_job(spans, size, color, strong, width);
        if links.is_empty() {
            ui.add(Label::new(job).selectable(true));
            return;
        }
        let galley = ui.painter().layout_job(job);
        let resp = ui.add(Label::new(galley.clone()).selectable(true).sense(Sense::click()));
        if let Some(pos) = resp.hover_pos() {
            let cursor = galley.cursor_from_pos(pos - resp.rect.min);
            let idx: usize = cursor.index.into();
            if let Some((_, url)) = links.iter().find(|(r, _)| r.contains(&idx)) {
                // only http, https and mailto open; another link shows its URL and stays text
                if openable(url).is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    resp.clone().on_hover_text(url);
                    if resp.clicked() {
                        open_link(url);
                    }
                } else {
                    resp.clone().on_hover_text(format!("{url}\nOnly http, https and mailto links open."));
                }
            }
        }
    }

    fn show_block(&mut self, ui: &mut Ui, b: &Block, color: Color32, depth: usize) {
        let width = ui.available_width();
        match b {
            Block::Para(spans) => self.show_spans(ui, spans, self.size, color, false, width),
            Block::Heading(level, spans) => {
                let size = self.size + match level { 1 => 5.5, 2 => 3.0, 3 => 1.5, _ => 0.0 };
                ui.add_space(8.0);
                self.show_spans(ui, spans, size, color, true, width);
            }
            Block::Rule => {
                ui.add_space(4.0);
                let r = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover()).0;
                ui.painter().rect_filled(r, 0.0, theme::BORDER);
                ui.add_space(4.0);
            }
            Block::Quote(inner) => {
                let resp = Frame::new().inner_margin(Margin { left: 16, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
                    self.show_blocks(ui, inner, theme::MUTED, depth + 1);
                });
                let r = resp.response.rect;
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(2.0, r.height())), 1.0, theme::BORDER_FOCUS);
            }
            Block::List { start, items } => {
                let line = (self.size * 1.55).round();
                let marker_w = if start.is_some() { self.size * 1.9 } else { self.size * 1.3 };
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(self.size * 0.25);
                    }
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(marker_w, line), Sense::hover());
                        match start {
                            Some(n) => {
                                ui.painter().text(
                                    rect.right_center() - vec2(8.0, 0.0),
                                    egui::Align2::RIGHT_CENTER,
                                    format!("{}.", n + i as u64),
                                    FontId::proportional(self.size),
                                    theme::MUTED,
                                );
                            }
                            None => {
                                let c = egui::pos2(rect.right() - 11.0, rect.center().y);
                                if depth % 2 == 0 {
                                    ui.painter().circle_filled(c, 2.0, theme::MUTED);
                                } else {
                                    ui.painter().circle_stroke(c, 2.0, Stroke::new(1.0, theme::MUTED));
                                }
                            }
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            self.show_blocks(ui, item, color, depth + 1);
                        });
                    });
                }
            }
            Block::Code { lang, code } => self.code_block(ui, lang, code),
            Block::Math(raw) => self.math_block(ui, raw),
            Block::Table { rows, header } => {
                const GAP: f32 = 13.0;
                let mut row_tops: Vec<f32> = vec![];
                let frame = Frame::new()
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(CornerRadius::same(theme::R_BOX))
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        egui::ScrollArea::horizontal().id_salt(ui.next_auto_id()).show(ui, |ui| {
                            egui::Grid::new(ui.next_auto_id()).spacing(vec2(24.0, GAP)).show(ui, |ui| {
                                for (ri, row) in rows.iter().enumerate() {
                                    row_tops.push(ui.cursor().top());
                                    for cell in row {
                                        let strong = *header && ri == 0;
                                        self.show_spans(ui, cell, self.size - 0.5, color, strong, 420.0);
                                    }
                                    ui.end_row();
                                }
                            });
                        });
                    });
                let r = frame.response.rect;
                for (ri, y) in row_tops.iter().enumerate().skip(1) {
                    let y = (y - GAP / 2.0).round() + 0.5;
                    let col = if *header && ri == 1 { theme::BORDER_STRONG } else { theme::BORDER };
                    ui.painter().line_segment([egui::pos2(r.left() + 1.0, y), egui::pos2(r.right() - 1.0, y)], Stroke::new(1.0, col));
                }
            }
        }
    }

    fn code_block(&mut self, ui: &mut Ui, lang: &str, code: &str) {
        let mut job = self.highlighted(code, lang);
        let code_hash = hash_of(code, lang);
        let id = Id::unique(("code", code_hash));
        let small = self.size - 3.0;
        let wrapped = self.wrapped_blocks.contains(&code_hash);
        Frame::new()
            .fill(theme::CODE)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(theme::R_BOX))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                Frame::new().inner_margin(Margin { left: 12, right: 4, top: 2, bottom: 2 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let shown = if lang.is_empty() { "text" } else { lang };
                        ui.add(Label::new(RichText::new(shown).font(FontId::monospace(small)).color(theme::FAINT)).selectable(false));
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            let copied_at: Option<f64> = ui.ctx().data(|d| d.get_temp(id));
                            let now = ui.input(|i| i.time);
                            let fresh = copied_at.is_some_and(|t| now - t < 1.6);
                            let label = if fresh { format!("{}  Copied", icon::CHECK) } else { format!("{}  Copy", icon::COPY) };
                            if theme::flat_btn(ui, &label, small, 24.0, true, false).clicked() {
                                ui.ctx().copy_text(code.to_string());
                                ui.ctx().data_mut(|d| d.insert_temp(id, now));
                            }
                            if fresh {
                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(400));
                            }
                            if theme::flat_btn(ui, "Wrap", small, 24.0, true, wrapped)
                                .on_hover_text("Toggle line wrapping")
                                .clicked()
                            {
                                if wrapped {
                                    self.wrapped_blocks.remove(&code_hash);
                                } else {
                                    self.wrapped_blocks.insert(code_hash);
                                }
                            }
                        });
                    });
                });
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(line, 0.0, theme::BORDER);
                Frame::new().inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 12 }).show(ui, |ui| {
                    if wrapped {
                        job.wrap.max_width = ui.available_width();
                        ui.add(Label::new(job).selectable(true).wrap());
                    } else {
                        egui::ScrollArea::horizontal().id_salt(id.with("h")).show(ui, |ui| {
                            ui.add(Label::new(job).selectable(true).wrap_mode(egui::TextWrapMode::Extend));
                        });
                    }
                });
            });
    }

    fn math_block(&mut self, ui: &mut Ui, raw: &str) {
        let rendered = pretty_math(raw);
        let id = Id::unique(("math", hash_of(raw, "m")));
        let small = self.size - 3.0;
        let resp = Frame::new()
            .fill(theme::SURFACE)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(theme::R_BOX))
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(
                        Label::new(RichText::new(&rendered).size(self.size + 1.0).italics().color(theme::STRONG))
                            .wrap()
                            .selectable(true),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let copied_at: Option<f64> = ui.ctx().data(|d| d.get_temp(id));
                        let now = ui.input(|i| i.time);
                        let fresh = copied_at.is_some_and(|t| now - t < 1.6);
                        let lbl = if fresh { format!("{}  Copied", icon::CHECK) } else { format!("{}  LaTeX", icon::COPY) };
                        if theme::flat_btn(ui, &lbl, small, 22.0, true, false)
                            .on_hover_text("Copy raw LaTeX")
                            .clicked()
                        {
                            ui.ctx().copy_text(raw.to_string());
                            ui.ctx().data_mut(|d| d.insert_temp(id, now));
                        }
                        if fresh {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(400));
                        }
                    });
                });
            });
        let _ = resp;
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn depth(blocks: &[Block]) -> usize {
        blocks
            .iter()
            .map(|b| match b {
                Block::Quote(v) => 1 + depth(v),
                Block::List { items, .. } => 1 + items.iter().map(|i| depth(i)).max().unwrap_or(0),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn nesting_is_capped() {
        let lists = parse(&"- ".repeat(20_000));
        assert!(depth(&lists) <= MAX_NEST, "{}", depth(&lists));
        let quotes = parse(&format!("{}deep", ">".repeat(20_000)));
        assert!(depth(&quotes) <= MAX_NEST, "{}", depth(&quotes));
        // shallow nesting is untouched
        let b = parse("- a\n  - b\n    - c\n\n> q\n>> r");
        assert_eq!(depth(&b[..1]), 3);
        assert_eq!(depth(&b[1..]), 2);
    }

    #[test]
    fn highlight_ranges_stay_on_char_boundaries() {
        for (text, q) in [("İİ\u{212A}", "k"), ("İstanbul İzmir", "i"), ("abc ABC", "bc"), ("ẞ straße", "ß"), ("Η ΟΔΟΣ", "οδος")] {
            let r = highlight_ranges(text, q);
            assert_eq!(r.first().unwrap().start, 0);
            assert_eq!(r.last().unwrap().end, text.len());
            for w in r.windows(2) {
                assert_eq!(w[0].end, w[1].start);
            }
            for x in &r {
                assert!(text.is_char_boundary(x.start) && text.is_char_boundary(x.end));
            }
            assert!(r.len() >= 3, "{text} / {q}: no match");
        }
    }
}
