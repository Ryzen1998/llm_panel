//! Chat's artifact cards and the Artifacts switch (the blocks themselves are parsed in `artifact.rs`).
//!
//! A reply with artifact blocks is drawn as its text with a card in place of each block: the
//! kind's icon, the title, the kind and version, and Code (the source, under the card) and Open
//! (the viewer). While the block streams, the card shows a spinner, the line count and the line
//! being written. Every version keeps its card in the chat, so earlier versions stay one click away.
use crate::artifact::{self, Artifact, Kind, Seg, State};
use crate::md::Md;
use crate::store::Chat;
use crate::theme;
use egui::{Align, Align2, CornerRadius, FontId, Layout, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// Phosphor arrow-square-out: Open.
pub const OPEN: &str = "\u{E5DE}";
/// Phosphor code: the source.
pub const CODE: &str = "\u{E1BC}";
/// Phosphor shapes: the Artifacts switch.
pub const SHAPES: &str = "\u{EC5E}";

/// The icon on a card: browser, atom, pen nib, flow arrow, article.
pub fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => "\u{E0F4}",
        Kind::React => "\u{E5E4}",
        Kind::Svg => "\u{E3AC}",
        Kind::Mermaid => "\u{E6EC}",
        Kind::Markdown => "\u{E0A8}",
    }
}

/// What the user did on a card, for the panel to act on after the frame.
pub enum CardAct {
    /// Open (message, segment) in the viewer.
    Open(usize, usize),
}

/// The open chat's artifacts for one frame, and the cards' state between frames. It lives in
/// `Md` (as `md.arts`), so drawing a reply needs no more than the Markdown renderer it already has.
#[derive(Default)]
pub struct Ctx {
    /// Finished messages, split, by text.
    cache: HashMap<u64, Rc<Vec<Seg>>>,
    chat_id: String,
    /// The messages that have blocks (and the one streaming), split.
    segs: BTreeMap<usize, Rc<Vec<Seg>>>,
    /// Each artifact id's versions in order: (message, segment).
    index: HashMap<String, Vec<(usize, usize)>>,
    /// The message being streamed.
    live_msg: Option<usize>,
    /// Cards with their source open below them: (chat, message, segment).
    pub code_open: HashSet<(String, usize, usize)>,
    pub actions: Vec<CardAct>,
}

impl Ctx {
    /// Splits the chat's messages before they're drawn; `live` says its last message is streaming.
    pub fn begin(&mut self, chat: &Chat, live: bool) {
        self.chat_id = chat.id.clone();
        self.segs.clear();
        self.live_msg = live.then(|| chat.messages.len().saturating_sub(1));
        if self.cache.len() > 600 {
            self.cache.clear();
        }
        for (i, m) in chat.messages.iter().enumerate() {
            if m.role != "assistant" {
                continue;
            }
            if self.live_msg == Some(i) {
                // split fresh each frame (not cached: it changes every frame)
                self.segs.insert(i, Rc::new(artifact::split(&m.content, true)));
                continue;
            }
            if !artifact::may_have(&m.content) {
                continue;
            }
            let segs = self.split_cached(&m.content);
            if segs.iter().any(|s| matches!(s, Seg::Art(_))) {
                self.segs.insert(i, segs);
            }
        }
        self.index = artifact::index(self.segs.iter().map(|(i, s)| (*i, s.as_slice())));
    }

    /// A finished message, split (once: by its text's hash after that).
    fn split_cached(&mut self, content: &str) -> Rc<Vec<Seg>> {
        let key = crate::store::hash_str(content);
        self.cache.entry(key).or_insert_with(|| Rc::new(artifact::split(content, false))).clone()
    }

    /// All versions of the artifact `id` in a chat, oldest first, whichever chat is drawn; `live`
    /// says the chat's last message is streaming. The second value: the newest is being written.
    pub fn chat_versions(&mut self, chat: &Chat, id: &str, live: bool) -> (Vec<Artifact>, bool) {
        let last = chat.messages.len().saturating_sub(1);
        let mut out = Vec::new();
        let mut writing = false;
        for (i, m) in chat.messages.iter().enumerate() {
            if m.role != "assistant" || !artifact::may_have(&m.content) {
                continue;
            }
            let live_here = live && i == last;
            let segs = if live_here { Rc::new(artifact::split(&m.content, true)) } else { self.split_cached(&m.content) };
            for s in segs.iter() {
                if let Seg::Art(a) = s {
                    if a.id == id {
                        writing = live_here && a.state != State::Done;
                        out.push(a.clone());
                    }
                }
            }
        }
        (out, writing)
    }

    /// Message `i` of the drawn chat as Markdown, for Copy: each block's source in a code fence,
    /// with its version.
    pub fn copy_text(&self, i: usize, content: &str) -> String {
        let mut seen: HashMap<String, usize> = HashMap::new();
        artifact::to_markdown(content, |a| {
            let k = seen.entry(a.id.clone()).or_insert(0);
            let places = self.index.get(&a.id)?;
            let pos = places.iter().enumerate().filter(|(_, p)| p.0 == i).nth(*k).map(|(pos, _)| pos + 1);
            *k += 1;
            pos
        })
    }

    /// The artifact at (message, segment), if there is one there.
    pub fn at(&self, msg: usize, seg: usize) -> Option<&Artifact> {
        match self.segs.get(&msg)?.get(seg)? {
            Seg::Art(a) => Some(a),
            Seg::Text(_) => None,
        }
    }

    /// All versions of the artifact `id`, oldest first, with the version at (message, segment).
    pub fn versions(&self, id: &str) -> Vec<(usize, usize, Artifact)> {
        let Some(places) = self.index.get(id) else { return vec![] };
        places.iter().filter_map(|&(m, s)| self.at(m, s).map(|a| (m, s, a.clone()))).collect()
    }

    /// (version, of how many) of the block at (message, segment), counting from 1.
    fn version_of(&self, id: &str, msg: usize, seg: usize) -> (usize, usize) {
        let places = self.index.get(id).map(Vec::as_slice).unwrap_or(&[]);
        let k = places.iter().position(|&p| p == (msg, seg)).map_or(1, |k| k + 1);
        (k, places.len().max(1))
    }

    /// The cards from the end of the chat, newest first: (message, segment).
    pub fn cards_from_end(&self) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = self
            .segs
            .iter()
            .flat_map(|(m, segs)| segs.iter().enumerate().filter(|(_, s)| matches!(s, Seg::Art(_))).map(move |(s, _)| (*m, s)))
            .collect();
        out.reverse();
        out
    }

    /// The artifact block being streamed now, if any: (id, version it will be, lines so far).
    pub fn writing(&self) -> Option<(String, usize, usize)> {
        let i = self.live_msg?;
        let segs = self.segs.get(&i)?;
        segs.iter().enumerate().rev().find_map(|(si, s)| match s {
            Seg::Art(a) if a.state != State::Done => {
                let (k, _) = self.version_of(&a.id, i, si);
                Some((a.id.clone(), k, a.lines()))
            }
            _ => None,
        })
    }

    pub fn chat_id(&self) -> &str {
        &self.chat_id
    }
}

/// Draws a reply's text: Markdown, with a card for each artifact block (message `i` of the chat
/// given to [`Ctx::begin`]).
pub fn reply(ui: &mut Ui, md: &mut Md, i: usize, content: &str) {
    let Some(segs) = md.arts.segs.get(&i).cloned() else {
        md.show(ui, content, theme::TEXT);
        return;
    };
    let live = md.arts.live_msg == Some(i);
    for (si, s) in segs.iter().enumerate() {
        if si > 0 {
            ui.add_space(md.size * 0.75);
        }
        match s {
            Seg::Text(t) => md.show(ui, t, theme::TEXT),
            Seg::Art(a) => {
                let (k, n) = md.arts.version_of(&a.id, i, si);
                let key = (md.arts.chat_id.clone(), i, si);
                let code_open = md.arts.code_open.contains(&key);
                match card(ui, a, (k, n), live, code_open, md.size) {
                    CardDo::Open => md.arts.actions.push(CardAct::Open(i, si)),
                    CardDo::Code => {
                        if !md.arts.code_open.remove(&key) {
                            md.arts.code_open.insert(key);
                        }
                    }
                    CardDo::Nothing => {}
                }
                if code_open && !a.source.is_empty() {
                    ui.add_space(8.0);
                    md.show_code(ui, a.kind.code_lang(), &a.source);
                }
            }
        }
    }
}

enum CardDo {
    Nothing,
    Open,
    Code,
}

/// One card: `(version, of)` counts from 1; `live` says its reply is still streaming.
fn card(ui: &mut Ui, a: &Artifact, (version, of): (usize, usize), live: bool, code_open: bool, size: f32) -> CardDo {
    let ui_sz = size - 0.5;
    let small = size - 2.0;
    let writing = live && a.state != State::Done;
    let openable = !writing && a.state != State::Opening && !a.source.trim().is_empty();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 64.0), if openable { Sense::click() } else { Sense::hover() });
    let hot = openable && resp.hovered();
    let p = ui.painter().clone();
    let radius = CornerRadius::same(theme::R_BOX);
    p.rect_filled(rect, radius, if hot { theme::mix(theme::SURFACE, theme::HOVER, 0.55) } else { theme::SURFACE });
    p.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, if hot { theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.55) } else { theme::BORDER_STRONG }),
        StrokeKind::Inside,
    );
    // the kind's tile
    let tile = Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(40.0, 40.0));
    p.rect_filled(tile, CornerRadius::same(theme::R), theme::mix(theme::SURFACE, theme::LILAC, 0.16));
    p.rect_stroke(tile, CornerRadius::same(theme::R), Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.40)), StrokeKind::Inside);
    if writing {
        ui.put(tile.shrink(11.0), egui::Spinner::new().size(18.0).color(theme::LILAC));
    } else {
        p.text(tile.center(), Align2::CENTER_CENTER, kind_icon(a.kind), FontId::proportional(20.0), theme::mix(theme::LILAC, theme::STRONG, 0.2));
    }
    // the buttons, from the right
    let mut act = CardDo::Nothing;
    let buttons = Rect::from_min_max(pos2(tile.right() + 12.0, rect.top()), pos2(rect.right() - 12.0, rect.bottom()));
    let used = ui
        .scope_builder(UiBuilder::new().max_rect(buttons).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !writing && a.state != State::Opening {
                let open = theme::tinted_btn(ui, &format!("{OPEN}  Open"), theme::accent(), ui_sz, vec2(84.0, 32.0), openable)
                    .on_hover_text("Open it in LLM Panel's viewer");
                if open.clicked() {
                    act = CardDo::Open;
                }
            }
            if !a.source.is_empty() {
                let code = theme::flat_btn(ui, &format!("{CODE}  Code"), ui_sz, 30.0, true, code_open)
                    .on_hover_text(if code_open { "Hide the source" } else { "Show the source" });
                if code.clicked() {
                    act = CardDo::Code;
                }
            }
            ui.min_rect().width()
        })
        .inner;
    // title and what it is
    let text_left = tile.right() + 12.0;
    let text_w = (buttons.right() - used - 12.0 - text_left).max(40.0);
    let title = if a.title.is_empty() { "New artifact" } else { a.title.as_str() };
    let title_g = theme::elided(ui, title, theme::semibold(size), theme::STRONG, text_w);
    let sub = subtitle(a, (version, of), live, small, text_w);
    let sub_g = ui.painter().layout_job(sub);
    let total = title_g.size().y + 3.0 + sub_g.size().y;
    let top = rect.center().y - total / 2.0;
    p.galley(pos2(text_left, top), title_g.clone(), theme::STRONG);
    p.galley(pos2(text_left, top + title_g.size().y + 3.0), sub_g, theme::MUTED);
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if matches!(act, CardDo::Nothing) && openable && resp.clicked() {
        act = CardDo::Open;
    }
    act
}

/// The line under the title: what it is and which version, or how far the writing has come.
fn subtitle(a: &Artifact, (version, of): (usize, usize), live: bool, small: f32, width: f32) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat, TextWrapping};
    let mut job = LayoutJob::default();
    let plain = TextFormat::simple(FontId::proportional(small), theme::MUTED);
    let n = a.lines();
    let lines = format!("{n} line{}", if n == 1 { "" } else { "s" });
    match (a.state, live) {
        (State::Opening, _) => job.append("Starting…", 0.0, plain),
        (State::Writing, true) => {
            job.append(&format!("Writing · {lines}"), 0.0, plain);
            if let Some(last) = a.source.lines().map(str::trim).rfind(|l| !l.is_empty()) {
                let mono = TextFormat::simple(FontId::monospace(small - 0.5), theme::FAINT);
                job.append("   ", 0.0, mono.clone());
                job.append(last, 0.0, mono);
            }
        }
        (State::Writing, false) => {
            job.append("Unfinished", 0.0, TextFormat::simple(FontId::proportional(small), theme::WARN));
            job.append(&format!(" · {} · {lines}", a.kind.label()), 0.0, plain);
        }
        (State::Done, _) => {
            let v = if of > 1 { format!("Version {version} of {of}") } else { format!("Version {version}") };
            job.append(&format!("{} · {v}", a.kind.label()), 0.0, plain);
        }
    }
    job.wrap = TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    job
}

/// The Artifacts switch in the composer, after Think and Memory.
pub fn switch(ui: &mut Ui, on: bool, size: f32) -> egui::Response {
    theme::flat_btn(ui, &format!("{SHAPES}  Artifacts"), size, 28.0, true, on).on_hover_text(if on {
        "Artifacts are on: the model can make pages, small apps, charts, diagrams and documents that open in LLM Panel's viewer. Click to turn them off."
    } else {
        "Artifacts are off: the model answers in plain text and code blocks. Click to turn them on."
    })
}
