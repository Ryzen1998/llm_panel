//! Markdown → egui: parsed once per message text (cached), rendered as selectable rich text
//! with clickable links, search highlighting, and fenced code cards with Copy + Wrap toggles.
use crate::theme::{self, icon};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Frame, Id, Label, Margin, RichText, Sense, Stroke, Ui, vec2};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;

#[derive(Clone, Default, Debug)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub math: bool,
    pub strike: bool,
    pub url: Option<String>,
}

#[derive(Debug)]
pub enum Block {
    Para(Vec<Span>),
    Heading(u8, Vec<Span>),
    Code { lang: String, code: String },
    Math(String),
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Vec<Block>> },
    Rule,
    Table { rows: Vec<Vec<Vec<Span>>>, header: bool },
}

enum F {
    Root(Vec<Block>),
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Vec<Block>>),
    Item(Vec<Block>),
    Para(Vec<Span>),
    Heading(u8, Vec<Span>),
    Code(String, String),
    Table(Vec<Vec<Vec<Span>>>, bool),
    Row(Vec<Vec<Span>>),
    Cell(Vec<Span>),
}

#[derive(Default)]
struct Style {
    bold: u32,
    italic: u32,
    strike: u32,
    urls: Vec<String>,
}

fn push_block(st: &mut [F], b: Block) {
    if let Some(F::Root(v) | F::Quote(v) | F::Item(v)) = st.last_mut() {
        v.push(b);
    }
}

fn close_para(st: &mut Vec<F>) {
    if matches!(st.last(), Some(F::Para(_))) {
        if let Some(F::Para(s)) = st.pop() {
            if s.iter().any(|x| !x.text.trim().is_empty()) {
                push_block(st, Block::Para(s));
            }
        }
    }
}

fn inline(st: &mut Vec<F>, span: Span) {
    match st.last_mut() {
        Some(F::Para(s) | F::Heading(_, s) | F::Cell(s)) => s.push(span),
        Some(F::Code(_, c)) => c.push_str(&span.text),
        Some(F::Table(..) | F::Row(_) | F::List(..)) => {}
        _ => st.push(F::Para(vec![span])),
    }
}

/// Most quote/list/item containers kept open at once (a list level is two: list + item).
/// Deeper nesting is flattened into the innermost kept container, so pathological input like
/// `- - - - …` or `>>>>…` can't recurse the renderer into a stack overflow.
const MAX_NEST: usize = 24;

fn is_container(f: &F) -> bool {
    matches!(f, F::Quote(_) | F::List(..) | F::Item(_))
}

/// The code blocks of a Markdown text, as (language, code), nested ones included.
pub fn code_blocks(text: &str) -> Vec<(String, String)> {
    fn walk(blocks: &[Block], out: &mut Vec<(String, String)>) {
        for b in blocks {
            match b {
                Block::Code { lang, code } => out.push((lang.clone(), code.clone())),
                Block::Quote(inner) => walk(inner, out),
                Block::List { items, .. } => items.iter().for_each(|item| walk(item, out)),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&parse(text), &mut out);
    out
}

pub fn parse(text: &str) -> Vec<Block> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_MATH);
    let mut st = vec![F::Root(vec![])];
    let mut sty = Style::default();
    // containers skipped because of MAX_NEST; their End events are swallowed in LIFO order
    let mut flattened = 0usize;
    let nest = |st: &[F]| st.iter().filter(|f| is_container(f)).count();
    let span = |t: &str, s: &Style, code: bool| Span {
        text: t.to_string(),
        bold: s.bold > 0,
        italic: s.italic > 0,
        strike: s.strike > 0,
        url: s.urls.last().cloned(),
        code,
        math: false,
    };
    for ev in Parser::new_ext(text, opts) {
        match ev {
            // a list is only kept with room for its items, and an item of a kept list is always kept
            Event::Start(t @ (Tag::BlockQuote(_) | Tag::List(_) | Tag::Item))
                if flattened > 0 || (!matches!(t, Tag::Item) && nest(&st) + if matches!(t, Tag::List(_)) { 2 } else { 1 } > MAX_NEST) =>
            {
                close_para(&mut st);
                flattened += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item) if flattened > 0 => {
                close_para(&mut st);
                flattened -= 1;
            }
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    close_para(&mut st);
                    st.push(F::Para(vec![]));
                }
                Tag::Heading { level, .. } => {
                    close_para(&mut st);
                    st.push(F::Heading(level as u8, vec![]));
                }
                Tag::BlockQuote(_) => {
                    close_para(&mut st);
                    st.push(F::Quote(vec![]));
                }
                Tag::CodeBlock(kind) => {
                    close_para(&mut st);
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    st.push(F::Code(lang, String::new()));
                }
                Tag::List(start) => {
                    close_para(&mut st);
                    st.push(F::List(start, vec![]));
                }
                Tag::Item => {
                    close_para(&mut st);
                    st.push(F::Item(vec![]));
                }
                Tag::Table(_) => {
                    close_para(&mut st);
                    st.push(F::Table(vec![], false));
                }
                Tag::TableHead | Tag::TableRow => st.push(F::Row(vec![])),
                Tag::TableCell => st.push(F::Cell(vec![])),
                Tag::Emphasis => sty.italic += 1,
                Tag::Strong => sty.bold += 1,
                Tag::Strikethrough => sty.strike += 1,
                Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => sty.urls.push(dest_url.to_string()),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => close_para(&mut st),
                TagEnd::Heading(_) => {
                    if let Some(F::Heading(l, s)) = st.pop() {
                        push_block(&mut st, Block::Heading(l, s));
                    }
                }
                TagEnd::BlockQuote(_) => {
                    close_para(&mut st);
                    if let Some(F::Quote(v)) = st.pop() {
                        push_block(&mut st, Block::Quote(v));
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some(F::Code(lang, mut code)) = st.pop() {
                        while code.ends_with('\n') {
                            code.pop();
                        }
                        push_block(&mut st, Block::Code { lang, code });
                    }
                }
                TagEnd::List(_) => {
                    close_para(&mut st);
                    if let Some(F::List(start, items)) = st.pop() {
                        push_block(&mut st, Block::List { start, items });
                    }
                }
                TagEnd::Item => {
                    close_para(&mut st);
                    if let Some(F::Item(v)) = st.pop() {
                        if let Some(F::List(_, items)) = st.last_mut() {
                            items.push(v);
                        }
                    }
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    if let Some(F::Row(r)) = st.pop() {
                        if let Some(F::Table(rows, header)) = st.last_mut() {
                            if matches!(tag, TagEnd::TableHead) {
                                *header = true;
                            }
                            rows.push(r);
                        }
                    }
                }
                TagEnd::TableCell => {
                    if let Some(F::Cell(c)) = st.pop() {
                        if let Some(F::Row(r)) = st.last_mut() {
                            r.push(c);
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(F::Table(rows, header)) = st.pop() {
                        push_block(&mut st, Block::Table { rows, header });
                    }
                }
                TagEnd::Emphasis => sty.italic = sty.italic.saturating_sub(1),
                TagEnd::Strong => sty.bold = sty.bold.saturating_sub(1),
                TagEnd::Strikethrough => sty.strike = sty.strike.saturating_sub(1),
                TagEnd::Link | TagEnd::Image => {
                    sty.urls.pop();
                }
                _ => {}
            },
            Event::Text(t) => inline(&mut st, span(&t, &sty, false)),
            Event::Code(t) => inline(&mut st, span(&t, &sty, true)),
            Event::InlineMath(t) => {
                let mut sp = span(&pretty_math(&t), &sty, false);
                sp.math = true;
                inline(&mut st, sp);
            }
            Event::DisplayMath(t) => {
                close_para(&mut st);
                push_block(&mut st, Block::Math(t.trim().to_string()));
            }
            Event::Html(t) | Event::InlineHtml(t) => inline(&mut st, span(&t, &sty, false)),
            Event::SoftBreak => inline(&mut st, span(" ", &sty, false)),
            Event::HardBreak => inline(&mut st, span("\n", &sty, false)),
            Event::Rule => {
                close_para(&mut st);
                push_block(&mut st, Block::Rule);
            }
            Event::TaskListMarker(done) => inline(&mut st, span(if done { "☑ " } else { "☐ " }, &sty, false)),
            _ => {}
        }
    }
    // unwind anything left open (streaming text can end mid-block)
    while st.len() > 1 {
        close_para(&mut st);
        if st.len() <= 1 {
            break;
        }
        match st.pop() {
            Some(F::Code(lang, code)) => push_block(&mut st, Block::Code { lang, code }),
            Some(F::Heading(l, s)) => push_block(&mut st, Block::Heading(l, s)),
            Some(F::Quote(v)) => push_block(&mut st, Block::Quote(v)),
            Some(F::Item(v)) => {
                if let Some(F::List(_, items)) = st.last_mut() {
                    items.push(v);
                }
            }
            Some(F::List(start, items)) => push_block(&mut st, Block::List { start, items }),
            Some(F::Cell(c)) => {
                if let Some(F::Row(r)) = st.last_mut() {
                    r.push(c);
                }
            }
            Some(F::Row(r)) => {
                if let Some(F::Table(rows, _)) = st.last_mut() {
                    rows.push(r);
                }
            }
            Some(F::Table(rows, header)) => push_block(&mut st, Block::Table { rows, header }),
            _ => {}
        }
    }
    match st.pop() {
        Some(F::Root(v)) => v,
        _ => vec![],
    }
}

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
    /// Code blocks whose Open button was clicked (HTML, SVG and Mermaid ones have one): the kind
    /// and the code, for the caller to show in the artifact viewer.
    pub open_requests: Vec<(crate::artifact::Kind, String)>,
    /// The open chat's artifact cards (see `artifact_ui::reply`).
    pub arts: crate::artifact_ui::Ctx,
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
            open_requests: Vec::new(),
            arts: Default::default(),
        }
    }

    /// A code card on its own (an artifact's source under its card).
    pub fn show_code(&mut self, ui: &mut Ui, lang: &str, code: &str) {
        self.code_block(ui, lang, code);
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
                            if let Some(kind) = crate::artifact::Kind::of_code(lang, code) {
                                if theme::flat_btn(ui, &format!("{}  Open", crate::artifact_ui::OPEN), small, 24.0, true, false)
                                    .on_hover_text("Open it in LLM Panel's viewer")
                                    .clicked()
                                {
                                    self.open_requests.push((kind, code.to_string()));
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

// ---------------------------------------------------------------- links

/// The URL a link in a reply hands to the system, or None for one that doesn't open: only http,
/// https and mailto (a reply can hold any scheme: `file:`, `javascript:`, an app's own). What
/// isn't printable ASCII (spaces, quotes, other scripts) is percent-encoded, as a browser would,
/// so the URL reaches the opener as one plain argument.
fn openable(url: &str) -> Option<String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if url.chars().any(char::is_control) || !["http://", "https://", "mailto:"].iter().any(|p| lower.starts_with(p)) {
        return None;
    }
    let mut out = String::with_capacity(url.len());
    for b in url.bytes() {
        if b.is_ascii_graphic() && b != b'"' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

/// The command that opens `url` with the system's default program (the browser; the mail program
/// for `mailto:`), or None for a link that doesn't open. Linux: `xdg-open`. Windows: `rundll32
/// url.dll,FileProtocolHandler`, Windows' own lookup of the default program, with no shell in
/// between (so `&` and `%` in a URL are only characters).
fn link_command(url: &str) -> Option<std::process::Command> {
    let url = openable(url)?;
    let mut cmd = if crate::platform::WINDOWS {
        let mut c = crate::platform::command("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        crate::platform::command("xdg-open")
    };
    cmd.arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    Some(cmd)
}

/// Opens a link from a reply (see [`link_command`]). True if the opener started.
fn open_link(url: &str) -> bool {
    link_command(url).is_some_and(run_opener)
}

/// Starts the opener in a session of its own, so a browser it starts outlives LLM Panel and the
/// terminal it runs in, and reaps it off the UI thread (`xdg-open` can wait for that browser).
fn run_opener(mut cmd: std::process::Command) -> bool {
    crate::platform::desktop::allow_raise();
    match crate::platform::proc::spawn_session(&mut cmd) {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

/// Convert common LaTeX math notation into clean readable Unicode.
fn pretty_math(input: &str) -> String {
    fn take_group(chars: &[char], i: &mut usize) -> String {
        while *i < chars.len() && chars[*i].is_whitespace() {
            *i += 1;
        }
        if *i >= chars.len() {
            return String::new();
        }
        if chars[*i] == '{' {
            *i += 1;
            let start = *i;
            let mut depth = 1usize;
            while *i < chars.len() && depth > 0 {
                if chars[*i] == '{' {
                    depth += 1;
                } else if chars[*i] == '}' {
                    depth -= 1;
                    if depth == 0 {
                        let s: String = chars[start..*i].iter().collect();
                        *i += 1;
                        return s;
                    }
                }
                *i += 1;
            }
            chars[start..].iter().collect()
        } else {
            let c = chars[*i];
            *i += 1;
            c.to_string()
        }
    }
    fn to_sup(s: &str) -> Option<String> {
        let mut out = String::new();
        for c in s.chars() {
            let mapped = match c {
                '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴',
                '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸', '9' => '⁹',
                '+' => '⁺', '-' => '⁻', '=' => '⁼', '(' => '⁽', ')' => '⁾',
                'n' => 'ⁿ', 'i' => 'ⁱ', 'x' => 'ˣ', 'y' => 'ʸ', 'k' => 'ᵏ', 'T' => 'ᵀ',
                ' ' => ' ',
                _ => return None,
            };
            out.push(mapped);
        }
        Some(out)
    }
    fn to_sub(s: &str) -> Option<String> {
        let mut out = String::new();
        for c in s.chars() {
            let mapped = match c {
                '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄',
                '5' => '₅', '6' => '₆', '7' => '₇', '8' => '₈', '9' => '₉',
                '+' => '₊', '-' => '₋', '=' => '₌', '(' => '₍', ')' => '₎',
                'a' => 'ₐ', 'e' => 'ₑ', 'h' => 'ₕ', 'i' => 'ᵢ', 'j' => 'ⱼ',
                'k' => 'ₖ', 'l' => 'ₗ', 'm' => 'ₘ', 'n' => 'ₙ', 'o' => 'ₒ',
                'p' => 'ₚ', 'r' => 'ᵣ', 's' => 'ₛ', 't' => 'ₜ', 'u' => 'ᵤ',
                'v' => 'ᵥ', 'x' => 'ₓ', ' ' => ' ',
                _ => return None,
            };
            out.push(mapped);
        }
        Some(out)
    }

    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut out = String::new();
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                i += 1;
                if i >= chars.len() {
                    break;
                }
                if !chars[i].is_alphabetic() {
                    match chars[i] {
                        ',' | ';' | ':' | '!' => out.push(' '),
                        '{' | '}' | '%' | '$' | '_' => out.push(chars[i]),
                        '\\' => out.push('\n'),
                        _ => {}
                    }
                    i += 1;
                    continue;
                }
                let start = i;
                while i < chars.len() && chars[i].is_alphabetic() {
                    i += 1;
                }
                let cmd: String = chars[start..i].iter().collect();
                match cmd.as_str() {
                    "frac" | "dfrac" | "tfrac" => {
                        let a = pretty_math(&take_group(&chars, &mut i));
                        let b = pretty_math(&take_group(&chars, &mut i));
                        let a_wrap = if a.contains(' ') { format!("({a})") } else { a };
                        let b_wrap = if b.contains(' ') { format!("({b})") } else { b };
                        out.push_str(&format!("{a_wrap}/{b_wrap}"));
                    }
                    "sqrt" => {
                        let g = pretty_math(&take_group(&chars, &mut i));
                        if g.chars().count() == 1 {
                            out.push_str(&format!("√{g}"));
                        } else {
                            out.push_str(&format!("√({g})"));
                        }
                    }
                    "text" | "mathrm" | "mathbf" | "mathit" | "operatorname" | "mathcal" | "boldsymbol" => {
                        out.push_str(&pretty_math(&take_group(&chars, &mut i)));
                    }
                    "mathbb" => {
                        let g = take_group(&chars, &mut i);
                        match g.as_str() {
                            "R" => out.push('ℝ'), "N" => out.push('ℕ'), "Z" => out.push('ℤ'),
                            "Q" => out.push('ℚ'), "C" => out.push('ℂ'), "E" => out.push('𝔼'),
                            "P" => out.push('ℙ'),
                            _ => out.push_str(&g),
                        }
                    }
                    "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "displaystyle" => {}
                    "quad" | "qquad" => out.push_str("  "),
                    "alpha" => out.push('α'), "beta" => out.push('β'), "gamma" => out.push('γ'),
                    "delta" => out.push('δ'), "epsilon" | "varepsilon" => out.push('ε'),
                    "zeta" => out.push('ζ'), "eta" => out.push('η'), "theta" | "vartheta" => out.push('θ'),
                    "iota" => out.push('ι'), "kappa" => out.push('κ'), "lambda" => out.push('λ'),
                    "mu" => out.push('μ'), "nu" => out.push('ν'), "xi" => out.push('ξ'),
                    "pi" => out.push('π'), "rho" => out.push('ρ'), "sigma" => out.push('σ'),
                    "tau" => out.push('τ'), "upsilon" => out.push('υ'), "phi" | "varphi" => out.push('φ'),
                    "chi" => out.push('χ'), "psi" => out.push('ψ'), "omega" => out.push('ω'),
                    "Gamma" => out.push('Γ'), "Delta" => out.push('Δ'), "Theta" => out.push('Θ'),
                    "Lambda" => out.push('Λ'), "Xi" => out.push('Ξ'), "Pi" => out.push('Π'),
                    "Sigma" => out.push('Σ'), "Phi" => out.push('Φ'), "Psi" => out.push('Ψ'),
                    "Omega" => out.push('Ω'),
                    "times" => out.push('×'), "cdot" => out.push('·'), "pm" => out.push('±'),
                    "mp" => out.push('∓'), "div" => out.push('÷'), "approx" => out.push('≈'),
                    "neq" | "ne" => out.push('≠'), "le" | "leq" => out.push('≤'),
                    "ge" | "geq" => out.push('≥'), "equiv" => out.push('≡'), "sim" => out.push('∼'),
                    "propto" => out.push('∝'), "infty" => out.push('∞'), "partial" => out.push('∂'),
                    "nabla" => out.push('∇'), "sum" => out.push('∑'), "prod" => out.push('∏'),
                    "int" => out.push('∫'), "iint" => out.push('∬'), "oint" => out.push('∮'),
                    "to" | "rightarrow" => out.push('→'), "leftarrow" => out.push('←'),
                    "Rightarrow" => out.push('⇒'), "Leftarrow" => out.push('⇐'),
                    "iff" | "Leftrightarrow" => out.push('⇔'), "mapsto" => out.push('↦'),
                    "in" => out.push('∈'), "notin" => out.push('∉'), "subset" => out.push('⊂'),
                    "subseteq" => out.push('⊆'), "supset" => out.push('⊃'), "supseteq" => out.push('⊇'),
                    "cup" => out.push('∪'), "cap" => out.push('∩'), "forall" => out.push('∀'),
                    "exists" => out.push('∃'), "emptyset" | "varnothing" => out.push('∅'),
                    "therefore" => out.push('∴'), "because" => out.push('∵'),
                    "dots" | "ldots" => out.push('…'), "cdots" => out.push('⋯'),
                    "circ" => out.push('∘'), "oplus" => out.push('⊕'), "otimes" => out.push('⊗'),
                    "land" | "wedge" => out.push('∧'), "lor" | "vee" => out.push('∨'),
                    "neg" | "lnot" => out.push('¬'), "degree" => out.push('°'),
                    "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "lim" | "max" | "min" | "arg" | "det" | "mod" => {
                        out.push_str(&cmd);
                    }
                    _ => {
                        out.push('\\');
                        out.push_str(&cmd);
                    }
                }
            }
            '^' => {
                i += 1;
                let g = pretty_math(&take_group(&chars, &mut i));
                if let Some(sup) = to_sup(&g) {
                    out.push_str(&sup);
                } else {
                    out.push_str(&format!("^({g})"));
                }
            }
            '_' => {
                i += 1;
                let g = pretty_math(&take_group(&chars, &mut i));
                if let Some(sub) = to_sub(&g) {
                    out.push_str(&sub);
                } else {
                    out.push_str(&format!("_({g})"));
                }
            }
            '{' | '}' => {
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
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

    const NOT_OPENED: [&str; 21] = [
        "file:///etc/passwd",
        "FILE:///C:/Windows/System32/calc.exe",
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:msgbox(1)",
        "ms-msdt:/id PCWDiagnostic",
        "steam://run/10",
        "ftp://example.com/",
        "about:blank",
        "\\\\server\\share\\x.exe",
        "C:\\Windows\\notepad.exe",
        "/etc/passwd",
        "relative/page.html",
        "#anchor",
        "",
        "https:example.com",
        "http:/\\evil.example",
        "mailto",
        "https://example.com/\nfile:///etc/passwd",
        "java\tscript:alert(1)",
    ];

    #[test]
    fn only_http_https_and_mailto_links_open() {
        for url in ["https://example.com/a?b=1&c=%20d#e", "http://localhost:8080/", "HTTPS://EXAMPLE.COM", "mailto:someone@example.com?subject=Hi"] {
            assert_eq!(openable(url).as_deref(), Some(url), "{url}");
        }
        for url in NOT_OPENED {
            assert_eq!(openable(url), None, "{url:?}");
            assert!(link_command(url).is_none(), "{url:?}");
            // nothing is started for it
            assert!(!open_link(url), "{url:?}");
        }
    }

    #[test]
    fn a_link_reaches_the_opener_as_one_plain_argument() {
        assert_eq!(openable("https://de.wikipedia.org/wiki/Köln").as_deref(), Some("https://de.wikipedia.org/wiki/K%C3%B6ln"));
        assert_eq!(openable(" https://a.example/x y\"z ").as_deref(), Some("https://a.example/x%20y%22z"));
        let cmd = link_command("https://example.com/?a=1&b=2,3").unwrap();
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        if crate::platform::WINDOWS {
            assert_eq!(cmd.get_program(), "rundll32");
            assert_eq!(args, ["url.dll,FileProtocolHandler", "https://example.com/?a=1&b=2,3"]);
        } else {
            assert_eq!(cmd.get_program(), "xdg-open");
            assert_eq!(args, ["https://example.com/?a=1&b=2,3"]);
        }
    }

    /// The real opener command, started the way a click starts it, with a stub `xdg-open` first on
    /// its PATH: the stub gets the URL as its only argument. Nothing opens on screen.
    #[cfg(unix)]
    #[test]
    fn a_click_hands_the_url_to_the_opener() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("lp-open-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("args");
        let stub = dir.join("xdg-open");
        std::fs::write(&stub, format!("#!/bin/sh\nprintf '%s\\n' \"$#\" \"$@\" end > '{}'\n", out.display())).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut cmd = link_command("mailto:a@example.com?subject=Hello World").unwrap();
        cmd.env("PATH", &dir);
        let started = run_opener(cmd);
        let t0 = std::time::Instant::now();
        let mut got = String::new();
        while !got.ends_with("end\n") && t0.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            got = std::fs::read_to_string(&out).unwrap_or_default();
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(started);
        assert_eq!(got, "1\nmailto:a@example.com?subject=Hello%20World\nend\n");
    }
}
