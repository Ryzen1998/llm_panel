//! A scripted stand-in for the model: an OpenAI-style streaming endpoint on 127.0.0.1 (a free
//! port of its own), started on the first reply, that streams one of a few written replies in
//! small pieces. The app never talks to a real model server.
use llm_panel_engine::store::ModelProfile;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// A profile that points the engine at this server.
pub fn profile() -> ModelProfile {
    ModelProfile {
        name: "Scripted replies".into(),
        is_remote: true,
        model: "scripted".into(),
        base_url: format!("http://127.0.0.1:{}/v1", port()),
        ..Default::default()
    }
}

fn port() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        let l = TcpListener::bind("127.0.0.1:0").expect("a local port for the scripted replies");
        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
        std::thread::spawn(move || {
            static N: AtomicUsize = AtomicUsize::new(0);
            for s in l.incoming().flatten() {
                let n = N.fetch_add(1, Ordering::Relaxed);
                std::thread::spawn(move || serve(s, n));
            }
        });
        port
    })
}

/// Milliseconds between pieces (`LLM_PANEL_QT_FAKE_MS`, default 14: about 70 pieces a second).
fn pace() -> u64 {
    std::env::var("LLM_PANEL_QT_FAKE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(14)
}

fn serve(mut s: TcpStream, n: usize) {
    if read_request(&s).is_err() {
        return;
    }
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if s.write_all(head.as_bytes()).is_err() {
        return;
    }
    let reply = REPLIES[n % REPLIES.len()];
    let pace = pace();
    let mut pieces = 0u64;
    for piece in pieces_of(reply) {
        let chunk = serde_json::json!({"choices": [{"index": 0, "delta": {"content": piece}, "finish_reason": null}]});
        if s.write_all(format!("data: {chunk}\n\n").as_bytes()).is_err() {
            return; // stopped: the client closed the connection
        }
        pieces += 1;
        std::thread::sleep(Duration::from_millis(pace));
    }
    let tps = if pace == 0 { 0.0 } else { 1000.0 / pace as f64 };
    let last = serde_json::json!({
        "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 512, "completion_tokens": pieces},
        "timings": {"predicted_per_second": tps},
    });
    let _ = s.write_all(format!("data: {last}\n\ndata: [DONE]\n\n").as_bytes());
}

/// Reads one whole request (headers and body), so closing the socket ends the answer cleanly.
fn read_request(s: &TcpStream) -> std::io::Result<()> {
    let mut r = BufReader::new(s);
    let (mut line, mut len) = (String::new(), 0usize);
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    r.read_exact(&mut vec![0; len])
}

/// Token-sized pieces: up to four characters, ending after a space when there is one.
fn pieces_of(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        cur.push(c);
        if c == ' ' || c == '\n' || cur.chars().count() >= 4 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

const REPLIES: &[&str] = &[
    r#"## Reading a file line by line in Rust

The simplest way is `BufReader::lines`, which hands you one `String` per line and handles the
buffering for you:

```rust
use std::fs::File;
use std::io::{self, BufRead, BufReader};

fn main() -> io::Result<()> {
    let file = File::open("notes.txt")?;
    for (n, line) in BufReader::new(file).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        println!("{:>4}: {}", n + 1, line);
    }
    Ok(())
}
```

A few things worth knowing:

1. **Errors per line.** Each item is an `io::Result<String>`, so a bad UTF-8 sequence stops you
   at that line instead of panicking.
2. **Allocation.** `lines()` allocates a new `String` for every line. For big files, reuse one
   buffer with `read_line`:

   ```rust
   let mut buf = String::new();
   while reader.read_line(&mut buf)? > 0 {
       handle(&buf);
       buf.clear();
   }
   ```

3. **Line endings.** `lines()` strips `\n` and `\r\n`; `read_line` keeps them.

| Approach | Allocates per line | Keeps line ending |
|:--|:--:|:--:|
| `lines()` | yes | no |
| `read_line` | no (reused buffer) | yes |
| `split(b'\n')` | yes (`Vec<u8>`) | no |

> If the file might not be UTF-8 at all, read bytes with `split(b'\n')` and decode with
> `String::from_utf8_lossy` where you need text.

See the [`BufRead` docs](https://doc.rust-lang.org/std/io/trait.BufRead.html) for the rest.
"#,
    r#"Here's a small Python script that watches a folder and prints new files as they appear.
It only uses the standard library, so there's nothing to install:

```python
import os
import time
from pathlib import Path

def watch(folder: str, every: float = 1.0) -> None:
    seen = set(os.listdir(folder))
    print(f"Watching {folder} ({len(seen)} files already there)")
    while True:
        time.sleep(every)
        now = set(os.listdir(folder))
        for name in sorted(now - seen):
            size = Path(folder, name).stat().st_size
            print(f"+ {name}  ({size:,} bytes)")
        for name in sorted(seen - now):
            print(f"- {name}")
        seen = now

if __name__ == "__main__":
    watch(os.path.expanduser("~/Downloads"))
```

### How it works

- It keeps the set of names it has **already seen**, and every second compares it with what's
  in the folder now.
- *New* names are printed with a `+` and their size; names that disappeared get a `-`.
- It polls, so it's simple and works everywhere, but a file that appears and disappears within
  one interval is missed.

If you need events instead of polling, `watchdog` gives you `on_created` / `on_deleted`
callbacks on Linux (inotify), macOS (FSEvents) and Windows:

```bash
pip install watchdog
watchmedo log --patterns="*" --recursive ~/Downloads
```

- [x] standard library only
- [x] works on Linux, macOS and Windows
- [ ] catches files that live less than a second
"#,
    r#"Sure — here's a small interactive page: a pomodoro timer with start, pause and reset.

<artifact id="pomodoro" type="html" title="Pomodoro timer">
<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<style>
  body { font-family: system-ui, sans-serif; background: #1d1d22; color: #eee; display: grid; place-items: center; height: 100vh; margin: 0; }
  .t { font-size: 72px; font-variant-numeric: tabular-nums; letter-spacing: 2px; }
  button { font-size: 16px; margin: 6px; padding: 8px 18px; border-radius: 8px; border: 0; background: #e58fbd; color: #1d1d22; cursor: pointer; }
</style>
</head>
<body>
<div>
  <div class="t" id="t">25:00</div>
  <div><button id="go">Start</button><button id="reset">Reset</button></div>
</div>
<script>
  let left = 25 * 60, timer = null;
  const show = () => t.textContent = String(Math.floor(left / 60)).padStart(2, "0") + ":" + String(left % 60).padStart(2, "0");
  go.onclick = () => {
    if (timer) { clearInterval(timer); timer = null; go.textContent = "Start"; return; }
    timer = setInterval(() => { left = Math.max(0, left - 1); show(); }, 1000);
    go.textContent = "Pause";
  };
  reset.onclick = () => { left = 25 * 60; show(); };
</script>
</body>
</html>
</artifact>

Click **Start** to count down from 25 minutes; **Reset** puts it back. The timer keeps
running while the page is open, and it doesn't need the network.
"#,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_put_the_reply_back_together_on_char_boundaries() {
        for r in REPLIES {
            let p = pieces_of(r);
            assert_eq!(p.concat(), *r);
            assert!(p.iter().all(|s| s.chars().count() <= 4));
        }
        assert_eq!(pieces_of("héllo wörld"), ["héll", "o ", "wörl", "d"]);
    }
}
