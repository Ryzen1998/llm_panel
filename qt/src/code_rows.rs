//! The Code screen's lists as the window has them: the transcript (`CodeItems`), and the changes of
//! this session's steps (the pane's Changes tab). The Code thread keeps no copy of a row: a [`List`]
//! remembers which version of which item each row was made from ([`Mark`]), so when it's woken it
//! makes only the rows that aren't of that version any more, and sends the window those ([`Op`]).
//!
//! What a row is made from is its item, whether the agent's name heads it, the project's folder and,
//! for an item that [`ticks`], the time. The first three are compared for every row at every look;
//! a row that ticks is made again at every look and compared. So no change can be missed, whatever
//! made it.
use llm_panel_engine::agent::{PermissionDecision, QuestionKind};
use llm_panel_engine::code_state::{self as cs, Item, Kind, Pic, Step, StepState};
use llm_panel_engine::transcript::{Items, Mark};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// The lines of a diff a row shows before "show all".
const DIFF_LINES: usize = 80;

/// One row, as the window has it. What can be long is apart from the rest, so a word added to a
/// message touches nothing else of its row; the pictures and the diff are the item's own, not
/// copies, and become text for QML only when a row on the screen asks (`CodeItems::data`).
#[derive(Clone, Default)]
pub struct Row {
    pub kind: &'static str,
    /// The short parts, as JSON.
    pub row: String,
    /// A message, a thought or a note; an open step's output.
    pub text: String,
    pub pics: Vec<Pic>,
    /// A diff to show, and how many of its lines.
    pub diff: Option<(Arc<cs::Diff>, usize)>,
}

/// Which parts of a row differ from another's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub row: bool,
    pub text: bool,
    pub pics: bool,
    pub diff: bool,
}

impl Parts {
    pub fn any(self) -> bool {
        self != Parts::default()
    }
}

impl Row {
    pub fn differs(&self, o: &Row) -> Parts {
        let same_diff = match (&self.diff, &o.diff) {
            (Some((a, n)), Some((b, m))) => Arc::ptr_eq(a, b) && n == m,
            (None, None) => true,
            _ => false,
        };
        Parts { row: self.row != o.row, text: self.text != o.text, pics: self.pics != o.pics, diff: !same_diff }
    }

    /// Its pictures as QML takes them: a JSON array of data URLs ("" for none).
    pub fn pics_json(&self) -> String {
        if self.pics.is_empty() { String::new() } else { pics_json(&self.pics) }
    }

    /// Its diff as `CodeDiff.qml` takes it ("" for none).
    pub fn diff_json(&self) -> String {
        self.diff.as_ref().map(|(d, n)| diff_json(d, *n).to_string()).unwrap_or_default()
    }
}

/// Pictures as data URLs, a JSON array.
pub fn pics_json(pics: &[Pic]) -> String {
    json!(pics.iter().map(|p| format!("data:{};base64,{}", p.mime, p.data)).collect::<Vec<_>>()).to_string()
}

/// A change to a list in the window. Places are those once the ones before it are made.
#[derive(Clone)]
pub enum Op {
    /// The row there is this one now.
    Set(usize, Row),
    /// Only its short parts changed (a clock).
    Short(usize, String),
    Insert(usize, Vec<Row>),
    /// So many rows from there go.
    Remove(usize, usize),
}

/// What a list has made since the program started: the tests count it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub rows: usize,
    /// Of their texts and JSON; pictures and diffs are shared, not made.
    pub bytes: usize,
}

/// What a row in the window was made from.
struct Seen {
    mark: Mark,
    head: bool,
    /// Its short parts when it was made, for a row that ticks.
    ticking: Option<String>,
}

/// One of the window's lists, as last sent.
#[derive(Default)]
pub struct List {
    seen: Vec<Seen>,
    project: Option<String>,
    pub made: Made,
}

impl List {
    /// The window's list is empty (it just opened).
    pub fn forget(&mut self) {
        self.seen.clear();
    }

    /// The transcript: what changed since the last time.
    pub fn transcript(&mut self, items: &Items, project: Option<&str>) -> Vec<Op> {
        // the agent's name heads its first item after each message of yours
        let mut need_head = false;
        let want = items
            .iter()
            .zip(items.marks())
            .map(|(it, mark)| {
                let head = match it {
                    Item::User { .. } => {
                        need_head = true;
                        false
                    }
                    Item::Thinking { .. } | Item::Text { .. } | Item::Step(_) => std::mem::take(&mut need_head),
                    _ => false,
                };
                (*mark, head)
            })
            .collect();
        self.sync(want, project, &|i, head| short(&items[i], head, project), &|i, short| full(&items[i], short), &|i| ticks(&items[i]))
    }

    /// The changes of this session's steps, newest first.
    pub fn changes(&mut self, items: &Items, project: Option<&str>) -> Vec<Op> {
        let steps: Vec<(usize, &Step, &Arc<cs::Diff>)> = changed(items).collect();
        let want = steps.iter().map(|(i, ..)| (items.marks()[*i], false)).collect();
        let short = |n: usize, _| {
            let (_, s, d) = steps[n];
            let shown = d.lines.len().min(DIFF_LINES);
            json!({"path": cs::step_label(s, project).2, "added": d.added, "removed": d.removed, "lines": shown, "more": d.lines.len() - shown}).to_string()
        };
        let full = |n: usize, row| Row { kind: "change", row, diff: Some((steps[n].2.clone(), DIFF_LINES)), ..Row::default() };
        self.sync(want, project, &short, &full, &|_| false)
    }

    /// Brings the list to `want` (each row's item and head), making only the rows it must.
    /// `short` makes a row's short parts, `full` the row around them.
    fn sync(&mut self, want: Vec<(Mark, bool)>, project: Option<&str>, short: &dyn Fn(usize, bool) -> String, full: &dyn Fn(usize, String) -> Row, ticks: &dyn Fn(usize) -> bool) -> Vec<Op> {
        if self.project.as_deref() != project {
            // paths are shown from the project's folder: every row is another
            self.project = project.map(String::from);
            for s in &mut self.seen {
                s.mark.rev = 0;
            }
        }
        let mut old = std::mem::take(&mut self.seen);
        let mut now: Vec<Seen> = want.into_iter().map(|(mark, head)| Seen { mark, head, ticking: None }).collect();
        let same = |a: &Seen, b: &Seen| a.mark == b.mark && a.head == b.head;
        let start = old.iter().zip(&now).take_while(|(a, b)| same(a, b)).count();
        let end = old[start..].iter().rev().zip(now[start..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
        let (old_end, now_end) = (old.len() - end, now.len() - end);

        let mut ops = Vec::new();
        let mut made = self.made;
        let mut make = |s: &mut Seen, i: usize| {
            let row = full(i, short(i, s.head));
            made.rows += 1;
            made.bytes += row.row.len() + row.text.len();
            s.ticking = ticks(i).then(|| row.row.clone());
            row
        };
        // a row that stays as it was, but for its clock
        let mut clocks = Vec::new();
        let mut keep = |s: &mut Seen, n: usize, was: Option<String>| {
            let Some(was) = was else { return };
            let row = short(n, s.head);
            if row != was {
                clocks.push(Op::Short(n, row.clone()));
            }
            s.ticking = Some(row);
        };
        for n in 0..start {
            keep(&mut now[n], n, old[n].ticking.take());
        }
        // Rows whose item is in both lists stay where they are; between two of them, rows that
        // went and rows that came share their places first (a transcript read again changes the
        // rows on the screen, it doesn't take them away), and the rest go or come.
        let at_old: HashMap<u64, usize> = (start..old_end).map(|i| (old[i].mark.id, i)).collect();
        let (mut i, mut j) = (start, start);
        while i < old_end || j < now_end {
            let stays = (j..now_end).find_map(|n| at_old.get(&now[n].mark.id).filter(|o| **o >= i).map(|o| (*o, n)));
            let (oi, nj) = stays.unwrap_or((old_end, now_end));
            let shared = (oi - i).min(nj - j);
            for n in j..j + shared {
                ops.push(Op::Set(n, make(&mut now[n], n)));
            }
            if oi - i > shared {
                ops.push(Op::Remove(j + shared, oi - i - shared));
            }
            if nj - j > shared {
                ops.push(Op::Insert(j + shared, (j + shared..nj).map(|n| make(&mut now[n], n)).collect()));
            }
            (i, j) = (oi, nj);
            if stays.is_some() {
                if same(&old[i], &now[j]) {
                    keep(&mut now[j], j, old[i].ticking.take());
                } else {
                    ops.push(Op::Set(j, make(&mut now[j], j)));
                }
                (i, j) = (i + 1, j + 1);
            }
        }
        for n in 0..end {
            keep(&mut now[now_end + n], now_end + n, old[old_end + n].ticking.take());
        }
        ops.extend(clocks);
        self.seen = now;
        self.made = made;
        ops
    }
}

/// Whether a row shows something that changes without its item changing: how long a thought or a
/// call has been going, a screenshot's countdown (`shot::phase`).
pub fn ticks(it: &Item) -> bool {
    match it {
        Item::Thinking { secs, .. } => secs.is_none(),
        Item::Step(s) => !s.finished(),
        _ => false,
    }
}

/// The steps whose changes the Changes tab lists, newest first.
pub fn changed(items: &Items) -> impl Iterator<Item = (usize, &Step, &Arc<cs::Diff>)> {
    items.iter().enumerate().rev().filter_map(|(i, it)| match it {
        Item::Step(s) if s.state == StepState::Done => s.diff.as_ref().map(|d| (i, s.as_ref(), d)),
        _ => None,
    })
}

/// A row's short parts. `head`: the agent's name is over it.
fn short(it: &Item, head: bool, project: Option<&str>) -> String {
    let mut r = match it {
        Item::User { steer, queued, .. } => json!({"steer": steer, "queued": queued}),
        Item::Thinking { secs, live, t0, open, .. } => json!({"live": live, "open": open, "secs": secs.unwrap_or_else(|| t0.elapsed().as_secs_f64()).round() as u64}),
        Item::Text { .. } => json!({}),
        Item::Note { icon, tone, .. } => json!({"icon": icon.key(), "tone": tone.key()}),
        Item::End { .. } => json!({}),
        Item::Step(s) => step_json(s, project),
    };
    if head {
        r["head"] = json!(true);
    }
    r.to_string()
}

/// A row, around its short parts.
fn full(it: &Item, row: String) -> Row {
    let plain = |kind, text: String| Row { kind, text, ..Row::default() };
    let made = match it {
        Item::User { text, pics, .. } => Row { pics: pics.clone(), ..plain("user", text.clone()) },
        // (a folded thought shows none of its words)
        Item::Thinking { text, open, .. } => plain("think", if *open { text.clone() } else { String::new() }),
        Item::Text { text, .. } => plain("text", text.clone()),
        Item::Note { text, .. } => plain("note", text.clone()),
        Item::End { secs, ok, steps } => plain(
            "end",
            format!("{} in {}{}", if *ok { "Done" } else { "Stopped" }, secs_label(*secs), if *steps > 0 { format!(" · {steps} step{}", if *steps == 1 { "" } else { "s" }) } else { String::new() }),
        ),
        Item::Step(s) if s.open => Row {
            diff: s.diff.clone().map(|d| (d, if s.all { usize::MAX } else { DIFF_LINES })),
            ..plain("step", s.output.chars().take(if s.all { 200_000 } else { 4000 }).collect())
        },
        Item::Step(_) => plain("step", String::new()),
    };
    Row { row, ..made }
}

pub fn secs_label(s: f64) -> String {
    if s < 10.0 {
        format!("{s:.1} s")
    } else if s < 60.0 {
        format!("{} s", s.round() as u64)
    } else {
        let s = s.round() as u64;
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn verb(s: &Step) -> &'static str {
    if cs::panel_kind(s).is_some() {
        return if cs::panel_kind(s) == Some(QuestionKind::Plan) { "plan" } else { "ask" };
    }
    match s.kind() {
        Kind::Read => "read",
        Kind::Edit => "edit",
        Kind::Write => {
            if s.diff.as_ref().is_some_and(|d| d.created) {
                "create"
            } else {
                "write"
            }
        }
        Kind::Patch => "patch",
        Kind::Run => "run",
        Kind::Search => "find",
        Kind::Todo => "plan",
        Kind::Web => "web",
        Kind::Mcp => "mcp",
        Kind::Other => {
            if s.name.contains("screenshot") {
                "shot"
            } else {
                "tool"
            }
        }
    }
}

/// The first lines of a diff, as a card or a review row shows it (all of them if asked).
pub fn diff_value(d: &cs::Diff, all: bool) -> Value {
    diff_json(d, if all { usize::MAX } else { DIFF_LINES })
}

/// A diff as `CodeDiff.qml` takes it, its first `cap` lines.
fn diff_json(d: &cs::Diff, cap: usize) -> Value {
    let lines: Vec<Value> = d
        .lines
        .iter()
        .take(cap)
        .map(|l| {
            json!({
                "k": match l.kind { cs::DKind::Hunk => "h", cs::DKind::Ctx => "c", cs::DKind::Add => "a", cs::DKind::Del => "d" },
                "o": l.old.map(|n| n as i64).unwrap_or(-1),
                "n": l.new.map(|n| n as i64).unwrap_or(-1),
                "t": l.text,
            })
        })
        .collect();
    json!({"lines": lines, "added": d.added, "removed": d.removed, "created": d.created, "more": d.lines.len().saturating_sub(lines.len())})
}

fn step_json(s: &Step, project: Option<&str>) -> Value {
    let (_, label, target) = cs::step_label(s, project);
    let mut right = String::new();
    let mut tone = "";
    match s.state {
        StepState::Waiting => {
            right = "needs your OK".into();
            tone = "warn";
        }
        StepState::Denied => {
            right = if s.decision == Some(PermissionDecision::Deny) { "denied".into() } else { "not run".into() };
            tone = "faint";
        }
        StepState::Stopped => {
            right = if s.unfinished { "not finished".into() } else { "stopped".into() };
            tone = "faint";
        }
        StepState::Failed if s.kind() == Kind::Todo => tone = "faint",
        StepState::Failed => {
            let e = s.error.as_deref().unwrap_or("failed");
            right = e.strip_prefix("exit status: ").map(|c| format!("exit {c}")).unwrap_or_else(|| e.lines().next().unwrap_or("").chars().take(40).collect());
            tone = "err";
        }
        StepState::Running | StepState::Preparing => {
            right = s.t0.map(|t| secs_label(t.elapsed().as_secs_f64())).unwrap_or_default();
        }
        StepState::Done => {
            let mut parts = Vec::new();
            match s.kind() {
                Kind::Read => {
                    let n = s.output.lines().count();
                    if n > 0 {
                        parts.push(format!("{n} line{}", if n == 1 { "" } else { "s" }));
                    }
                }
                Kind::Todo => {
                    if let Some(t) = s.todos.as_ref().filter(|t| !t.is_empty()) {
                        let done = t.iter().filter(|x| matches!(x.status.as_str(), "completed" | "done")).count();
                        parts.push(format!("{done} of {} done", t.len()));
                    }
                }
                Kind::Run => {
                    if s.background.is_none() {
                        parts.push("exit 0".into());
                    }
                }
                _ => {}
            }
            if let Some(secs) = s.secs.filter(|v| *v >= 1.0) {
                parts.push(secs_label(secs));
            }
            right = parts.join(" · ");
        }
    }
    let quiet = matches!(s.state, StepState::Denied | StepState::Stopped);
    let diff = s.diff.as_ref().filter(|_| !quiet);
    json!({
        "verb": verb(s),
        "label": label,
        "target": target,
        "state": format!("{:?}", s.state).to_lowercase(),
        "right": right,
        "tone": tone,
        "open": s.open,
        "all": s.all,
        "details": cs::has_details(s) && s.state != StepState::Waiting,
        "added": diff.map(|d| d.added).unwrap_or(0),
        "removed": diff.map(|d| d.removed).unwrap_or(0),
        "dropped": s.dropped,
        "error": s.error,
        "todos": s.todos.as_ref().map(|t| t.iter().map(|x| json!({"text": x.content, "status": x.status})).collect::<Vec<_>>()),
        "bgRow": s.background.as_ref().map(|b| b.row_id.clone()).unwrap_or_default(),
        "bgText": s.background.as_ref().map(|b| b.text.clone()).unwrap_or_default(),
        "bgStatus": s.background.as_ref().map(|b| b.status.clone()).unwrap_or_default(),
        "reply": s.reply,
        "ask": s.ask.is_some(),
    })
}
