//! `llm-panel-qt --demo-data`: writes made-up chats into the store, for trying the app and for its
//! test runs. Only under a fake HOME: it refuses unless `LLM_PANEL_QT_DEMO=1`, HOME isn't the
//! account's real home, and the store has no chats yet. It writes settings too, with a model that
//! is no real server's and nothing started or stopped by itself, so a window in that home never
//! reaches a model server whichever way it is started.
use llm_panel_engine::store::{self, Chat, Message, ModelProfile, Settings};

pub fn run() -> i32 {
    match check().and_then(|_| write()) {
        Ok(n) => {
            println!("wrote {n} demo chats to {}", store::chat_dir().display());
            0
        }
        Err(e) => {
            eprintln!("llm-panel-qt --demo-data: {e}");
            2
        }
    }
}

fn check() -> Result<(), String> {
    if std::env::var("LLM_PANEL_QT_DEMO").as_deref() != Ok("1") {
        return Err("refusing: this writes made-up chats; set LLM_PANEL_QT_DEMO=1 and a fake HOME".into());
    }
    not_real_home()?;
    let dir = store::chat_dir();
    let has_chats = std::fs::read_dir(&dir)
        .map(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "json")))
        .unwrap_or(false);
    if has_chats {
        return Err(format!("refusing: {} already has chats", dir.display()));
    }
    Ok(())
}

/// HOME is not the account's real home (a test's or a try-out's own).
pub fn not_real_home() -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|_| "no HOME".to_string())?;
    #[cfg(unix)]
    if let Some(real) = real_home() {
        let same = |a: &str, b: &str| std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b);
        if same(&home, &real) || home.trim_end_matches('/') == real.trim_end_matches('/') {
            return Err(format!("refusing: HOME is your real home ({real}); use a fake one"));
        }
    }
    #[cfg(not(unix))]
    let _ = home;
    Ok(())
}

/// The account's home from the password database, whatever HOME says.
#[cfg(unix)]
fn real_home() -> Option<String> {
    // SAFETY: getpwuid_r writes into our buffer; the strings are read before it goes away
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut out: *mut libc::passwd = std::ptr::null_mut();
        let mut buf = vec![0 as libc::c_char; 16384];
        let r = libc::getpwuid_r(libc::getuid(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut out);
        if r != 0 || out.is_null() || pw.pw_dir.is_null() {
            return None;
        }
        Some(std::ffi::CStr::from_ptr(pw.pw_dir).to_string_lossy().into_owned())
    }
}

fn write() -> Result<usize, String> {
    std::fs::create_dir_all(store::chat_dir()).map_err(|e| e.to_string())?;
    // a model on a port nothing listens on (9, discard), never started, stopped or unloaded
    let mut s = Settings::default();
    s.profiles = vec![ModelProfile {
        name: "Demo (no server)".into(),
        is_remote: true,
        model: "scripted-demo".into(),
        base_url: "http://127.0.0.1:9/v1".into(),
        ..Default::default()
    }];
    s.active_profile = 0;
    s.auto_start = false;
    s.idle_unload_mins = 0;
    s.notify_done = false;
    s.save()?;
    let now = store::now();
    let day = 86_400.0;
    let mut chats = vec![
        chat("Artifacts: one of each kind", now - 60.0, artifacts_chat()),
        chat("Long chat (500 messages)", now - 300.0, long_chat(500)),
        chat("Fix the borrow checker error", now - 2.0 * 3600.0, short("Why does this not compile?\n\n```rust\nlet s = String::from(\"a\");\nlet r = &s;\ndrop(s);\nprintln!(\"{r}\");\n```", 0)),
        chat("Weekend hiking plan", now - day - 3600.0, short("Plan a two-day hike near the coast, with a packing list.", 1)),
        chat("SQL: latest row per user", now - day - 7200.0, short("How do I get the latest order per customer in Postgres?", 2)),
        chat("Explain TCP slow start", now - 3.0 * day, short("Explain TCP slow start like I'm a new network engineer.", 3)),
        chat("Bash: rename photos by date", now - 4.0 * day, short("Rename all JPGs in a folder to their EXIF date.", 4)),
        chat("Sourdough schedule", now - 6.0 * day, short("Give me a sourdough schedule that fits a 9-to-5.", 5)),
        chat("Regex for ISO dates", now - 12.0 * day, short("A regex that matches ISO 8601 dates, with tests.", 6)),
        chat("Compare SQLite and DuckDB", now - 20.0 * day, short("When should I pick DuckDB over SQLite?", 7)),
        chat("Vim macros cheat sheet", now - 45.0 * day, short("A cheat sheet for Vim macros.", 0)),
        chat("Rust lifetimes refresher", now - 70.0 * day, short("A refresher on lifetime elision rules.", 1)),
    ];
    for (i, c) in chats.iter_mut().enumerate() {
        c.id = format!("demo-{i:02}-{:06x}", store::hash_str(&c.title) & 0xFF_FFFF);
        c.save_keep_time()?;
    }
    Ok(chats.len())
}

fn chat(title: &str, updated: f64, messages: Vec<Message>) -> Chat {
    Chat { title: title.into(), updated, messages, ..Default::default() }
}

fn user(s: &str) -> Message {
    Message::user(s.to_string(), vec![])
}

fn assistant(s: String) -> Message {
    Message { role: "assistant".into(), content: s, tps: Some(68.4), ..Default::default() }
}

fn short(question: &str, n: usize) -> Vec<Message> {
    vec![user(question), assistant(answer(n, 0))]
}

/// A reply in one of eight shapes (prose, lists, code in several languages, a table, a quote).
fn answer(n: usize, i: usize) -> String {
    match n % 8 {
        0 => format!(
            "The short answer: **ownership moved** before the last use (step {i}).\n\nWhen you call `drop(s)`, `s` is moved into \
             `drop`, so any reference to it must end first. Either use `r` before dropping, or clone:\n\n```rust\nlet s = \
             String::from(\"a\");\nlet r = s.clone();\ndrop(s);\nprintln!(\"{{r}}\");\n```\n\nThe compiler's message names both \
             places: where the borrow starts and where the move happens."
        ),
        1 => format!(
            "### Day {}\n\n- Start early, before the heat: *6:30* at the trailhead\n- 14 km along the cliffs, about 5 hours with \
             stops\n- Water: 2 litres each, refill at the halfway village\n\n### Packing list\n\n1. Light rain jacket\n2. Sun hat \
             and sunscreen\n3. Map **and** offline maps on the phone\n4. First-aid kit, blister plasters\n\n> Check the tide \
             tables: two of the beaches are only passable at low tide.",
            i % 2 + 1
        ),
        2 => format!(
            "Use `DISTINCT ON`, which Postgres has and most databases don't:\n\n```sql\nSELECT DISTINCT ON (customer_id)\n       \
             customer_id, id, total, created_at\nFROM orders\nORDER BY customer_id, created_at DESC;\n```\n\nIt keeps the first \
             row per `customer_id` in the `ORDER BY` order. With an index on `(customer_id, created_at DESC)` it stays fast on \
             large tables (query {i})."
        ),
        3 => "TCP starts **slowly** and speeds up, because it doesn't know how much the network can take.\n\n1. The sender starts \
              with a small *congestion window* (about 10 segments today).\n2. Every acknowledged segment grows the window by one \
              segment, so it **doubles every round trip**.\n3. At the first loss (or the slow-start threshold) it switches to \
              linear growth: congestion avoidance.\n\n| Phase | Growth per RTT | Ends when |\n|:--|:--:|:--|\n| Slow start | ×2 | loss \
              or ssthresh |\n| Congestion avoidance | +1 MSS | loss |\n\nSo a fresh connection needs several round trips before \
              it reaches full speed, which is why small HTTP requests are latency-bound."
            .to_string(),
        4 => "This uses `exiftool`, which reads the date the camera wrote:\n\n```bash\n#!/usr/bin/env bash\nset -euo pipefail\nshopt \
              -s nullglob nocaseglob\nfor f in *.jpg; do\n  d=$(exiftool -s3 -d '%Y-%m-%d_%H%M%S' -DateTimeOriginal \"$f\") || \
              continue\n  [[ -z $d ]] && continue\n  n=\"$d.jpg\"; i=1\n  while [[ -e $n ]]; do n=\"${d}_$((i++)).jpg\"; done\n  \
              mv -n -- \"$f\" \"$n\"\ndone\n```\n\nIt never overwrites: a second photo from the same second gets `_1`, `_2`, …"
            .to_string(),
        5 => "| Time | Step |\n|:--|:--|\n| 21:00 | Feed the starter (1:1:1) |\n| 07:30 | Mix flour and water, rest 1 h |\n| 08:30 \
              | Add starter and salt |\n| 08:30–12:30 | Stretch and fold every 30 min, then bulk on the counter |\n| 18:00 | \
              Shape, then cold-proof in the fridge overnight |\n| 08:00 | Bake: 250 °C covered 20 min, 230 °C uncovered 25 min \
              |\n\nThe fridge does the waiting for you: the dough is happy there for 12–16 hours."
            .to_string(),
        6 => "```python\nimport re\n\nISO_DATE = re.compile(\n    r\"^(?P<y>\\d{4})-(?P<m>0[1-9]|1[0-2])-(?P<d>0[1-9]|[12]\\d|3[01])\"\n    \
              r\"(?:T(?P<H>[01]\\d|2[0-3]):(?P<M>[0-5]\\d)(?::(?P<S>[0-5]\\d))?)?$\"\n)\n\nassert ISO_DATE.match(\"2026-12-21\")\nassert \
              ISO_DATE.match(\"2026-12-21T09:30\")\nassert not ISO_DATE.match(\"2026-13-01\")\n```\n\nIt checks ranges for month, day, \
              hour and minute, but not month lengths: `2026-02-31` passes. Parse with `datetime.fromisoformat` when you need \
              the real check."
            .to_string(),
        _ => "**DuckDB** is built for *analytics*: scanning, grouping and joining large tables, column by column. **SQLite** is \
              built for *transactions*: many small reads and writes, row by row.\n\n- Pick DuckDB for reports, dashboards, \
              Parquet/CSV files, and queries over millions of rows.\n- Pick SQLite for an app's own data, settings, and \
              anything with frequent small updates.\n\nThey get along: DuckDB can attach a SQLite file and query it directly \
              (`ATTACH 'app.db' (TYPE sqlite)`)."
            .to_string(),
    }
}

const QUESTIONS: &[&str] = &[
    "Can you explain how this works?",
    "What would you change in this approach?",
    "Show me an example with code.",
    "Can you put that in a table?",
    "What are the trade-offs here?",
    "How would I test this?",
    "Make it shorter, please.",
    "Is there a faster way?",
];

fn long_chat(n: usize) -> Vec<Message> {
    let mut rng = fastrand::Rng::with_seed(7);
    let mut out = Vec::with_capacity(n);
    let arts = artifact_blocks();
    for i in 0..n / 2 {
        out.push(user(&format!("{} ({})", QUESTIONS[rng.usize(..QUESTIONS.len())], i + 1)));
        let mut a = answer(rng.usize(..8), i);
        // an artifact every 40 exchanges, and one of each kind near the end
        if i % 40 == 20 || i + arts.len() >= n / 2 {
            let k = if i % 40 == 20 { (i / 40) % arts.len() } else { i + arts.len() - n / 2 };
            a = format!("{a}\n\n{}", arts[k]);
        }
        out.push(assistant(a));
    }
    out
}

fn artifacts_chat() -> Vec<Message> {
    let arts = artifact_blocks();
    let mut out = Vec::new();
    for (q, a) in [
        "Make me a small web page with a long list I can scroll.",
        "A React component: a to-do list with a counter.",
        "Draw the porting plan as a Mermaid diagram.",
        "Write the README as a Markdown document.",
        "An SVG badge for the project.",
    ]
    .into_iter()
    .zip(arts)
    {
        out.push(user(q));
        out.push(assistant(format!("Here it is.\n\n{a}\n\nOpen it to see it next to the chat.")));
    }
    out
}

/// One artifact of each kind: HTML, React, Mermaid, Markdown, SVG. All but the SVG are long
/// enough to scroll in a pane beside the chat (an SVG page fits the picture to its window).
fn artifact_blocks() -> Vec<String> {
    let rows: String = (1..=80).map(|i| format!("<li>Row {i}: <b>{}</b> — scroll down to see more</li>\n", i * 37 % 101)).collect();
    let html = format!(
        "<artifact id=\"scroll-list\" type=\"html\" title=\"Scrolling list\">\n<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <style>body {{ font-family: system-ui, sans-serif; margin: 24px; background: #fafafa; color: #222; }}\nli {{ padding: 6px 0; \
         border-bottom: 1px solid #e5e5e5; }}\nh1 {{ color: #b0306f; }}</style>\n</head>\n<body>\n<h1>A long list</h1>\n<p>Turn the \
         mouse wheel once: the list should move right away.</p>\n<ol>\n{rows}</ol>\n<button onclick=\"this.textContent = 'Clicked ' + \
         (++window.n || (window.n = 1)) + ' times'\">Click me</button>\n</body>\n</html>\n</artifact>"
    );
    let react = "<artifact id=\"todo\" type=\"react\" title=\"To-do list\">\nimport { useState } from \"react\";\n\nexport default function \
         Todo() {\n  const first = [\"Write the notes\", \"Port the chat screen\", \"Measure memory\"];\n  const [items, setItems] = \
         useState(() => [...first, ...Array.from({ length: 27 }, (_, i) => \"Task \" + (i + 4))]);\n  const \
         [text, setText] = useState(\"\");\n  const add = () => { if (text.trim()) { setItems([...items, text.trim()]); setText(\"\"); } \
         };\n  return (\n    <div className=\"p-6 max-w-md mx-auto font-sans\">\n      <h1 className=\"text-2xl font-semibold mb-4 \
         text-pink-700\">To-do ({items.length})</h1>\n      <div className=\"flex gap-2 mb-4\">\n        <input className=\"flex-1 border \
         rounded px-3 py-2\" value={text} onChange={e => setText(e.target.value)} placeholder=\"Add a task\" />\n        <button \
         className=\"bg-pink-600 text-white rounded px-4\" onClick={add}>Add</button>\n      </div>\n      <ul className=\"space-y-2\">\n        \
         {items.map((t, i) => (\n          <li key={i} className=\"border rounded px-3 py-2 flex justify-between\">\n            <span>{t}</span>\n            \
         <button className=\"text-gray-500\" onClick={() => setItems(items.filter((_, j) => j !== i))}>✕</button>\n          </li>\n        \
         ))}\n      </ul>\n    </div>\n  );\n}\n</artifact>"
        .to_string();
    let mermaid = "<artifact id=\"plan\" type=\"mermaid\" title=\"Porting plan\">\nflowchart TD\n  A[Foundation: window, chat slice] --> \
         B[Artifacts in Qt WebEngine]\n  B --> C[Design tokens in Theme.qml]\n  C --> D[Chat for real]\n  D --> E[Settings and the model \
         server]\n  E --> F[Artifacts in full]\n  F --> G[MCP page]\n  G --> H[Code screen: transcript]\n  H --> I[Code screen: \
         approvals]\n  I --> J[Code screen: terminal]\n  J --> K[Setup wizard]\n  K --> L{Ready to ship?}\n  L -->|yes| M[llm-panel \
         becomes the Qt app]\n  L -->|not yet| D\n</artifact>"
        .to_string();
    let sections: String = (1..=14)
        .map(|i| {
            format!(
                "## Section {i}\n\nThis paragraph is here so the document is long enough to scroll. It has *emphasis*, **strong \
                 text** and `inline code`.\n\n- point one of section {i}\n- point two, with a [link](https://example.com/{i})\n\n"
            )
        })
        .collect();
    let markdown = format!(
        "<artifact id=\"readme\" type=\"markdown\" title=\"README\">\n# LLM Panel\n\nA desktop app for a local model.\n\n| Part | Language \
         |\n|:--|:--|\n| Engine | Rust |\n| Screens | QML |\n\n```rust\nfn main() {{\n    println!(\"hello\");\n}}\n```\n\n{sections}</artifact>"
    );
    let svg = "<artifact id=\"badge\" type=\"svg\" title=\"Badge\">\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"240\" height=\"60\" \
         viewBox=\"0 0 240 60\">\n  <rect width=\"240\" height=\"60\" rx=\"12\" fill=\"#2a2a31\"/>\n  <rect width=\"92\" height=\"60\" rx=\"12\" \
         fill=\"#e58fbd\"/>\n  <text x=\"46\" y=\"37\" font-family=\"sans-serif\" font-size=\"18\" text-anchor=\"middle\" \
         fill=\"#1d1d22\">LLM</text>\n  <text x=\"166\" y=\"37\" font-family=\"sans-serif\" font-size=\"18\" text-anchor=\"middle\" \
         fill=\"#eee\">Panel</text>\n</svg>\n</artifact>"
        .to_string();
    vec![html, react, mermaid, markdown, svg]
}

#[cfg(test)]
mod tests {
    use super::*;
    use llm_panel_engine::old_artifacts::{self as artifact, Seg};

    #[test]
    fn the_long_chat_has_500_messages_and_every_artifact_parses_whole() {
        let c = long_chat(500);
        assert_eq!(c.len(), 500);
        let arts: Vec<_> = c
            .iter()
            .flat_map(|m| artifact::split(&m.content, false))
            .filter_map(|s| if let Seg::Art(a) = s { Some(a) } else { None })
            .collect();
        assert!(arts.len() >= 5, "{}", arts.len());
        assert!(arts.iter().all(|a| a.state == artifact::State::Done));
        let kinds: std::collections::HashSet<_> = artifacts_chat()
            .iter()
            .flat_map(|m| artifact::split(&m.content, false))
            .filter_map(|s| if let Seg::Art(a) = s { Some(crate::markdown::kind_key(a.kind)) } else { None })
            .collect();
        assert_eq!(kinds.len(), 5, "{kinds:?}");
    }

    #[test]
    fn it_refuses_without_the_switch() {
        // SAFETY: tests in this binary don't read LLM_PANEL_QT_DEMO concurrently
        unsafe { std::env::remove_var("LLM_PANEL_QT_DEMO") };
        assert!(check().unwrap_err().contains("LLM_PANEL_QT_DEMO=1"));
    }
}
