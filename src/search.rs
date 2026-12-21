//! Search over saved chats with a local text index: an in-memory inverted index (word → chats),
//! built from the chats already loaded on the first search and kept in step with them after that.
//! No model and no embeddings are involved.
//!
//! A chat matches when every word of the query starts a word in it (its title, its messages or the
//! names of its attachments), in any order: "rust gui" finds "a GUI toolkit in Rust", and "scrip"
//! finds "script". Results are ranked with BM25; title words count three times, and holding the
//! whole query as written counts extra. Chats that hold the query only inside words ("script" in
//! "javascript") come after, as the old plain substring search found them.
use crate::old_artifacts;
use crate::store::{Chat, fold_char, fold_lower};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Bound;

const TITLE_WEIGHT: f32 = 3.0;
/// Longer "words" are mostly hashes, base64 or URLs: not worth a place in the index.
const MAX_WORD: usize = 48;
/// A one- or two-letter prefix can match thousands of words; only this many are looked at.
const MAX_EXPANSIONS: usize = 512;
const K1: f32 = 1.2;
const B: f32 = 0.75;
/// Characters of context before the first match in a snippet, and its whole length.
const BEFORE: usize = 32;
const SNIPPET_LEN: usize = 160;

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF)
}

/// The words of `text`, case-folded, with their byte ranges in `text`. A word is a run of letters
/// and digits; each CJK character is a word of its own.
pub fn words(text: &str) -> Vec<(usize, usize, String)> {
    fn flush(out: &mut Vec<(usize, usize, String)>, cur: &mut String, start: usize, end: usize) {
        if cur.len() <= MAX_WORD && !cur.is_empty() {
            out.push((start, end, std::mem::take(cur)));
        }
        cur.clear();
    }
    let mut out = vec![];
    let mut cur = String::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if is_cjk(c) {
            flush(&mut out, &mut cur, start, i);
            out.push((i, i + c.len_utf8(), c.to_string()));
        } else if c.is_alphanumeric() {
            if cur.is_empty() {
                start = i;
            }
            cur.extend(fold_char(c));
        } else {
            flush(&mut out, &mut cur, start, i);
        }
    }
    flush(&mut out, &mut cur, start, text.len());
    out
}

/// The query's distinct words. Single letters match too much, so they're dropped when the query
/// has longer words too.
fn query_words(query: &str) -> Vec<String> {
    let mut q: Vec<String> = vec![];
    for (_, _, w) in words(query) {
        if !q.contains(&w) {
            q.push(w);
        }
    }
    let long = |w: &String| w.chars().count() > 1 || w.chars().all(is_cjk);
    if q.iter().any(long) {
        q.retain(long);
    }
    q
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A cheap fingerprint of what a chat's entry in the index depends on.
pub fn stamp(c: &Chat) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    c.title.hash(&mut h);
    c.updated.to_bits().hash(&mut h);
    c.messages.len().hash(&mut h);
    for m in &c.messages {
        m.content.len().hash(&mut h);
        m.sibling_idx.hash(&mut h);
        m.attachments.len().hash(&mut h);
    }
    h.finish()
}

/// Empty drafts and temporary chats are never searched.
fn indexable(c: &Chat) -> bool {
    !c.messages.is_empty() && !c.temporary
}

#[derive(Default)]
struct Doc {
    id: String,
    /// Words, title words counted [`TITLE_WEIGHT`] times.
    len: f32,
    terms: Vec<u32>,
    stamp: u64,
}

/// The index. Start with `Index::default()`; [`find`] keeps it in step with the chats.
#[derive(Default)]
pub struct Index {
    vocab: BTreeMap<String, u32>,
    /// Per word: the chats holding it and how often (weighted).
    postings: Vec<Vec<(u32, f32)>>,
    docs: Vec<Doc>,
    slot_of: HashMap<String, u32>,
    free: Vec<u32>,
    total_len: f64,
}

impl Index {
    /// Chats in the index.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.slot_of.len()
    }

    /// Index chats that are new or changed and drop the ones that are gone.
    pub fn sync(&mut self, chats: &[Chat]) {
        let mut seen: HashSet<&str> = HashSet::new();
        for c in chats.iter().filter(|c| indexable(c)) {
            seen.insert(&c.id);
            let st = stamp(c);
            match self.slot_of.get(&c.id).copied() {
                Some(s) if self.docs[s as usize].stamp == st => {}
                Some(s) => {
                    self.remove_slot(s);
                    self.add(c, st);
                }
                None => self.add(c, st),
            }
        }
        let gone: Vec<u32> = self.slot_of.iter().filter(|(id, _)| !seen.contains(id.as_str())).map(|(_, &s)| s).collect();
        for s in gone {
            self.remove_slot(s);
        }
    }

    fn add(&mut self, c: &Chat, stamp: u64) {
        let mut tf: HashMap<String, f32> = HashMap::new();
        let mut len = 0.0;
        let mut count = |text: &str, w: f32| {
            for (_, _, word) in words(text) {
                *tf.entry(word).or_default() += w;
                len += w;
            }
        };
        count(&c.title, TITLE_WEIGHT);
        for m in &c.messages {
            count(&m.content, 1.0);
            for a in &m.attachments {
                count(&a.name, 1.0);
            }
        }
        let slot = match self.free.pop() {
            Some(s) => s,
            None => {
                self.docs.push(Doc::default());
                (self.docs.len() - 1) as u32
            }
        };
        let mut terms = Vec::with_capacity(tf.len());
        for (word, f) in tf {
            let next = self.postings.len() as u32;
            let tid = *self.vocab.entry(word).or_insert(next);
            if tid == next {
                self.postings.push(vec![]);
            }
            self.postings[tid as usize].push((slot, f));
            terms.push(tid);
        }
        self.total_len += len as f64;
        self.docs[slot as usize] = Doc { id: c.id.clone(), len, terms, stamp };
        self.slot_of.insert(c.id.clone(), slot);
    }

    fn remove_slot(&mut self, slot: u32) {
        let doc = std::mem::take(&mut self.docs[slot as usize]);
        for &t in &doc.terms {
            self.postings[t as usize].retain(|p| p.0 != slot);
        }
        self.total_len -= doc.len as f64;
        self.slot_of.remove(&doc.id);
        self.free.push(slot);
    }

    /// Chats holding every word of `query` (each as the start of some word), best first, with
    /// their scores. Empty when the query has no words.
    pub fn search(&self, query: &str) -> Vec<(String, f32)> {
        let q = query_words(query);
        let n = self.slot_of.len();
        if q.is_empty() || n == 0 {
            return vec![];
        }
        let avg = (self.total_len / n as f64).max(1.0) as f32;
        let mut hits: HashMap<u32, Vec<f32>> = HashMap::new();
        for (qi, term) in q.iter().enumerate() {
            let range = self.vocab.range::<str, _>((Bound::Included(term.as_str()), Bound::Unbounded));
            for (word, &tid) in range.take_while(|(w, _)| w.starts_with(term.as_str())).take(MAX_EXPANSIONS) {
                // a whole-word match counts more than the start of a longer word
                let weight = if word == term { 1.0 } else { 0.7 };
                for &(slot, f) in &self.postings[tid as usize] {
                    hits.entry(slot).or_insert_with(|| vec![0.0; q.len()])[qi] += weight * f;
                }
            }
        }
        let df: Vec<f32> = (0..q.len()).map(|qi| hits.values().filter(|v| v[qi] > 0.0).count() as f32).collect();
        let n = n as f32;
        let mut out: Vec<(String, f32)> = hits
            .into_iter()
            .filter(|(_, v)| v.iter().all(|&t| t > 0.0))
            .map(|(slot, v)| {
                let d = &self.docs[slot as usize];
                let norm = K1 * (1.0 - B + B * d.len / avg);
                let score = v.iter().zip(&df).map(|(&tf, &df)| ((n - df + 0.5) / (df + 0.5) + 1.0).ln() * tf * (K1 + 1.0) / (tf + norm)).sum();
                (d.id.clone(), score)
            })
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }
}

/// A line of a chat to show under its title in the results.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snippet {
    /// The message it comes from; `None` when only the title matched.
    pub msg: Option<usize>,
    pub text: String,
    /// Byte ranges of `text` to highlight.
    pub marks: Vec<(usize, usize)>,
    /// What to look for once the chat is open: the whole query if the message has it as written,
    /// else the first query word found there.
    pub find: String,
    /// The message holds the whole query as written.
    pub phrase: bool,
}

/// Where `q` (already case-folded) first appears in `text`, compared case-folded: a byte range of `text`.
fn find_folded(text: &str, q: &str) -> Option<(usize, usize)> {
    if q.is_empty() {
        return None;
    }
    let mut low = String::with_capacity(text.len());
    // for each byte of `low`, the original character it came from
    let mut src: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        low.extend(fold_char(c));
        src.resize(low.len(), (i, i + c.len_utf8()));
    }
    let p = low.find(q)?;
    Some((src[p].0, src[p + q.len() - 1].1))
}

/// A message as a snippet shows it: an artifact block as its title and source, not its tags.
fn shown(content: &str) -> Cow<'_, str> {
    old_artifacts::to_markdown(content)
}

/// `s` starts with a code fence's line (```` ```rust ````, `~~~`).
fn is_fence(s: &str) -> bool {
    let t = s.trim_start_matches(' ');
    s.len() - t.len() <= 3 && (t.starts_with("```") || t.starts_with("~~~"))
}

/// About [`SNIPPET_LEN`] characters of `text` on one line, starting a little before `focus` (a byte
/// offset), with `ranges` moved into it.
fn excerpt(text: &str, ranges: &[(usize, usize)], focus: usize) -> (String, Vec<(usize, usize)>) {
    let mut start = focus;
    for (n, (i, _)) in text[..focus].char_indices().rev().enumerate() {
        if n == BEFORE {
            break;
        }
        start = i;
    }
    // begin on a word
    if start > 0 {
        if let Some(sp) = text[start..focus].find(char::is_whitespace) {
            start += sp;
        }
    }
    let end = text[start..].char_indices().nth(SNIPPET_LEN).map(|(i, _)| start + i).unwrap_or(text.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    // byte offset in `text` (from `start`) → byte offset in `out`, at character boundaries
    let mut map = vec![usize::MAX; end - start + 1];
    let mut space = false;
    let mut line_start = start == 0 || text[..start].ends_with('\n');
    let mut fence = false;
    for (i, c) in text[start..end].char_indices() {
        if std::mem::replace(&mut line_start, c == '\n') {
            fence = is_fence(&text[start + i..]);
        }
        if fence && c != '\n' {
            // a code fence and its language: noise, as the marks below are
            map[i] = out.len();
            continue;
        }
        if c.is_whitespace() {
            // a run of whitespace becomes one space, written before the next word: a mark ending
            // here ends before it
            space = !out.is_empty() && !out.ends_with('…');
            map[i] = out.len();
            continue;
        }
        if matches!(c, '*' | '`') {
            // Markdown emphasis and code marks: noise in a one-line excerpt
            map[i] = out.len();
            continue;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
        }
        map[i] = out.len();
        out.push(c);
    }
    map[end - start] = out.len();
    let marks = ranges
        .iter()
        .filter_map(|&(s, e)| {
            let (s, e) = (s.max(start), e.min(end));
            if s >= e {
                return None;
            }
            let (os, oe) = (map[s - start].min(out.len()), map[e - start].min(out.len()));
            (os < oe).then_some((os, oe))
        })
        .collect();
    if end < text.len() {
        out.push('…');
    }
    (out, marks)
}

/// The start of the chat's first message, for a chat found by its title only.
fn opening(chat: &Chat) -> Snippet {
    let text = chat.messages.iter().map(|m| m.content.as_str()).find(|t| !t.trim().is_empty()).unwrap_or("");
    Snippet { text: excerpt(&shown(text), &[], 0).0, ..Default::default() }
}

/// The message of `chat` that best matches `query` (most query words, then the whole query as
/// written, then most matches; the earliest on a tie), as a snippet.
pub fn snippet(chat: &Chat, query: &str) -> Snippet {
    let q = query_words(query);
    let phrase_q = fold_lower(&one_line(query));
    let multi = phrase_q.contains(' ');
    // (message, words found, has the phrase, matches, ranges)
    let mut best: Option<(usize, usize, bool, usize, Vec<(usize, usize)>)> = None;
    for (i, m) in chat.messages.iter().enumerate() {
        let text = shown(&m.content);
        let mut found = vec![false; q.len()];
        let mut ranges = vec![];
        for (s, e, w) in words(&text) {
            let mut hit = false;
            for (qi, t) in q.iter().enumerate() {
                if w.starts_with(t.as_str()) {
                    found[qi] = true;
                    hit = true;
                }
            }
            if hit {
                ranges.push((s, e));
            }
        }
        let distinct = found.iter().filter(|f| **f).count();
        if distinct == 0 {
            continue;
        }
        let phrase = multi && find_folded(&text, &phrase_q).is_some();
        if best.as_ref().is_none_or(|b| (distinct, phrase, ranges.len()) > (b.1, b.2, b.3)) {
            best = Some((i, distinct, phrase, ranges.len(), ranges));
        }
    }
    let Some((i, _, phrase, _, ranges)) = best else { return opening(chat) };
    let content = shown(&chat.messages[i].content);
    let focus = ranges.first().map(|r| r.0).unwrap_or(0);
    let (text, marks) = excerpt(&content, &ranges, focus);
    let find = if phrase {
        phrase_q
    } else {
        let first = words(&content[ranges[0].0..ranges[0].1]).into_iter().next().map(|w| w.2).unwrap_or_default();
        q.iter().find(|t| first.starts_with(t.as_str())).cloned().unwrap_or(first)
    };
    Snippet { msg: Some(i), text, marks, find, phrase }
}

/// For a chat holding `query` only inside a word or across punctuation: its first message with it.
fn substring_snippet(chat: &Chat, query: &str) -> Snippet {
    let q = fold_lower(query.trim());
    for (i, m) in chat.messages.iter().enumerate() {
        let shown = shown(&m.content);
        if let Some((s, e)) = find_folded(&shown, &q) {
            let (text, marks) = excerpt(&shown, &[(s, e)], s);
            return Snippet { msg: Some(i), text, marks, find: q, phrase: true };
        }
    }
    opening(chat)
}

/// One search result.
#[derive(Clone, Debug)]
pub struct Hit {
    /// Index into the `chats` given to [`find`].
    pub chat: usize,
    pub snip: Snippet,
}

/// The chats that match `query`, best first, at most `limit`: index matches, then the chats that
/// hold the query only inside words. Brings the index up to date first.
pub fn find(index: &mut Index, chats: &[Chat], query: &str, limit: usize) -> Vec<Hit> {
    let query = query.trim();
    if query.is_empty() {
        return vec![];
    }
    index.sync(chats);
    let pos: HashMap<&str, usize> = chats.iter().enumerate().map(|(i, c)| (c.id.as_str(), i)).collect();
    let phrase_q = fold_lower(&one_line(query));
    let mut ranked: Vec<(Hit, f32, f64)> = vec![];
    for (id, score) in index.search(query) {
        let Some(&ci) = pos.get(id.as_str()) else { continue };
        let c = &chats[ci];
        let snip = snippet(c, query);
        let title_has = phrase_q.contains(' ') && fold_lower(&c.title).contains(&phrase_q);
        let score = if snip.phrase || title_has { score * 1.5 } else { score };
        ranked.push((Hit { chat: ci, snip }, score, c.updated));
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.total_cmp(&a.2)));
    let mut hits: Vec<Hit> = ranked.into_iter().take(limit).map(|r| r.0).collect();
    let have: HashSet<usize> = hits.iter().map(|h| h.chat).collect();
    for (i, c) in chats.iter().enumerate() {
        if hits.len() >= limit {
            break;
        }
        if !have.contains(&i) && indexable(c) && c.matches(query) {
            hits.push(Hit { chat: i, snip: substring_snippet(c, query) });
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Attachment, Message};

    fn chat(id: &str, title: &str, msgs: &[&str]) -> Chat {
        let messages = msgs
            .iter()
            .enumerate()
            .map(|(i, t)| if i % 2 == 0 { Message::user(t.to_string(), vec![]) } else { Message { role: "assistant".into(), content: t.to_string(), ..Default::default() } })
            .collect();
        Chat { id: id.into(), title: title.into(), messages, ..Default::default() }
    }

    fn ids(index: &mut Index, chats: &[Chat], q: &str) -> Vec<String> {
        find(index, chats, q, 50).into_iter().map(|h| chats[h.chat].id.clone()).collect()
    }

    #[test]
    fn words_are_folded_with_their_places() {
        let w = words("Hello, WORLD-wide 42x ΟΔΟΣ 日本語");
        let texts: Vec<&str> = w.iter().map(|x| x.2.as_str()).collect();
        assert_eq!(texts, vec!["hello", "world", "wide", "42x", "οδοσ", "日", "本", "語"]);
        assert_eq!(&"Hello, WORLD-wide"[w[1].0..w[1].1], "WORLD");
        // hashes and base64 aren't words worth keeping
        assert!(words(&"a".repeat(60)).is_empty());
    }

    #[test]
    fn every_query_word_must_start_a_word_in_any_order() {
        let chats = vec![
            chat("a", "Desktop apps", &["Which GUI toolkit should I use in Rust?", "egui is a good pick."]),
            chat("b", "Rust errors", &["What does E0502 mean in Rust?", "A borrow conflict."]),
            chat("c", "Lunch", &["Ideas for a vegetarian lunch", "Try a lentil soup."]),
        ];
        let mut ix = Index::default();
        assert_eq!(ids(&mut ix, &chats, "rust gui"), vec!["a"]);
        assert_eq!(ids(&mut ix, &chats, "GUI   RUST"), vec!["a"]);
        // word starts: "veget" → vegetarian, "borr" → borrow
        assert_eq!(ids(&mut ix, &chats, "veget"), vec!["c"]);
        assert_eq!(ids(&mut ix, &chats, "borr"), vec!["b"]);
        let both = ids(&mut ix, &chats, "rust");
        assert_eq!(both.len(), 2);
        assert!(ids(&mut ix, &chats, "python").is_empty());
        assert!(ids(&mut ix, &chats, "   ").is_empty());
    }

    #[test]
    fn titles_and_phrases_rank_higher() {
        let chats = vec![
            chat("body", "Misc", &["we talked about the borrow checker for a while", "ok"]),
            chat("title", "Borrow checker", &["a question", "an answer"]),
        ];
        let mut ix = Index::default();
        assert_eq!(ids(&mut ix, &chats, "borrow"), vec!["title", "body"]);
        let chats = vec![
            chat("apart", "One", &["checker games, and later someone may borrow it", "fine"]),
            chat("phrase", "Two", &["the borrow checker again", "fine"]),
        ];
        let mut ix = Index::default();
        assert_eq!(ids(&mut ix, &chats, "borrow checker")[0], "phrase");
    }

    #[test]
    fn inside_words_still_found_after_the_index_hits() {
        let chats = vec![chat("js", "Web", &["I write javascript all day", "ok"]), chat("py", "Py", &["a script in python", "ok"])];
        let mut ix = Index::default();
        assert_eq!(ids(&mut ix, &chats, "script"), vec!["py", "js"]);
        let hits = find(&mut ix, &chats, "script", 50);
        let js = &hits[1].snip;
        assert_eq!(js.msg, Some(0));
        assert_eq!(&js.text[js.marks[0].0..js.marks[0].1], "script");
        // punctuation inside the query: no index words, the substring search alone finds it
        let chats = vec![chat("arrow", "Ops", &["use a->b here", "ok"])];
        assert_eq!(ids(&mut Index::default(), &chats, "->"), vec!["arrow"]);
    }

    #[test]
    fn the_index_follows_changes() {
        let mut chats = vec![chat("a", "First", &["apples", "ok"]), chat("b", "Second", &["pears", "ok"])];
        let mut ix = Index::default();
        assert_eq!(ids(&mut ix, &chats, "apples"), vec!["a"]);
        assert_eq!(ix.len(), 2);
        // a new message
        chats[1].messages.push(Message::user("and apples too".into(), vec![]));
        assert_eq!(ids(&mut ix, &chats, "apples").len(), 2);
        // renamed
        chats[0].title = "Orchard".into();
        assert_eq!(ids(&mut ix, &chats, "orchard"), vec!["a"]);
        assert!(ids(&mut ix, &chats, "first").is_empty());
        // deleted, temporary, empty
        chats.remove(0);
        chats.push(Chat { temporary: true, ..chat("t", "Temp", &["apples"]) });
        chats.push(chat("e", "Empty", &[]));
        assert_eq!(ids(&mut ix, &chats, "apples"), vec!["b"]);
        assert_eq!(ix.len(), 1);
        // an attachment's name is searchable
        chats[0].messages[0].attachments.push(Attachment { name: "invoice-2026.pdf".into(), kind: "pdf".into(), ..Default::default() });
        assert_eq!(ids(&mut ix, &chats, "invoice"), vec!["b"]);
    }

    #[test]
    fn snippets_mark_the_matched_words() {
        let long = format!("{} The borrow checker rejected   this.\nIt was a Rust lifetime issue. {}", "Intro words here. ".repeat(6), "More text. ".repeat(20));
        let c = chat("x", "Talk", &["hello", &long]);
        let s = snippet(&c, "rust borrow");
        assert_eq!(s.msg, Some(1));
        assert!(s.text.starts_with('…') && s.text.ends_with('…'), "{}", s.text);
        assert!(!s.text.contains('\n') && !s.text.contains("  "), "{}", s.text);
        let marked: Vec<&str> = s.marks.iter().map(|&(a, b)| &s.text[a..b]).collect();
        assert_eq!(marked, vec!["borrow", "Rust"]);
        assert_eq!(s.find, "borrow");
        assert!(!s.phrase);
        // Markdown marks are left out, and the marks still land on the words
        let md = chat("m", "Md", &["Try **Fushimi Inari** at `7am`, before the crowds"]);
        let s = snippet(&md, "inari");
        assert_eq!(s.text, "Try Fushimi Inari at 7am, before the crowds");
        assert_eq!(&s.text[s.marks[0].0..s.marks[0].1], "Inari");
        // the whole phrase as written: that's what the chat's finder looks for
        let s = snippet(&c, "borrow checker");
        assert!(s.phrase);
        assert_eq!(s.find, "borrow checker");
        // the title alone matched: the chat's opening line, nothing marked
        let s = snippet(&c, "talk");
        assert_eq!((s.msg, s.text.as_str(), s.marks.len()), (None, "hello", 0));
    }

    #[test]
    fn snippets_show_an_artifact_as_its_title_and_source() {
        let reply = "Here it is:\n\n<artifact id=\"pomodoro\" type=\"html\" title=\"Pomodoro timer\">\n<p>Start the timer</p>\n</artifact>\n\nEnjoy!";
        let c = chat("a", "Timers", &["make a timer", reply]);
        for s in [snippet(&c, "pomodoro"), snippet(&c, "start timer"), substring_snippet(&c, "the tim")] {
            assert_eq!(s.msg, Some(1), "{s:?}");
            assert!(!s.text.contains("artifact") && !s.text.contains("```") && !s.text.contains(" html "), "{}", s.text);
            assert!(s.text.contains("timer <p>Start the timer</p> Enjoy!"), "{}", s.text);
            assert!(!s.marks.is_empty(), "{s:?}");
        }
        let s = snippet(&c, "pomodoro");
        assert!(s.text.starts_with("Here it is: Pomodoro timer <p>"), "{}", s.text);
        assert_eq!(&s.text[s.marks[0].0..s.marks[0].1], "Pomodoro");
        // a code block's fence and language are left out as well
        let c = chat("b", "Code", &["```rust\nfn main() {}\n```"]);
        assert_eq!(snippet(&c, "main").text, "fn main() {}");
    }

    #[test]
    fn substring_snippets_survive_lowercase_expansion() {
        // lowercasing 'İ' gives two characters: the snippet must still cut the original text right
        let c = chat("t", "T", &[&("İstanbul ".repeat(30) + "son")]);
        let s = substring_snippet(&c, "son");
        assert_eq!(s.msg, Some(0));
        assert!(s.text.ends_with("son"), "{}", s.text);
        assert_eq!(&s.text[s.marks[0].0..s.marks[0].1], "son");
        let c = chat("k", "K", &["İİ\u{212A} k"]);
        assert_eq!(substring_snippet(&c, "k").msg, Some(0));
        assert_eq!(substring_snippet(&c, "i̇").msg, Some(0));
        // Greek final sigma, by the substring search and by the index
        let c = chat("g", "G", &["Η ΟΔΟΣ ΕΙΝΑΙ ΜΑΚΡΙΑ"]);
        let q = "ΟΔΟΣ".to_lowercase(); // "οδος"
        assert!(substring_snippet(&c, &q).text.contains("ΟΔΟΣ"));
        assert_eq!(ids(&mut Index::default(), &[c], &q), vec!["g"]);
    }

    #[test]
    fn folded_find_maps_back_to_the_original() {
        let t = "x ΟΔΟΣ y";
        let (a, b) = find_folded(t, "οδοσ").unwrap();
        assert_eq!(&t[a..b], "ΟΔΟΣ");
        // lowercasing 'İ' adds a character: the range still covers the original text
        let t = "go to İzmir";
        let (a, b) = find_folded(t, "zmir").unwrap();
        assert_eq!(&t[a..b], "zmir");
        assert_eq!(find_folded(t, ""), None);
    }
}
