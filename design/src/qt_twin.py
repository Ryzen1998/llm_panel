#!/usr/bin/env python3
"""Chats for comparing the Qt app with the design's pictures: the same words as the pictures show.

    python3 design/src/qt_twin.py <fake HOME>

Writes into <fake HOME>/local-llm/chats/ (never the real home: the folder must already hold demo
chats written by `llm-panel-qt --demo-data`):
  twin-pomodoro   the conversation of screens/chat.png, with its artifact (a React app)
  twin-notices    the same, with an artifact that asks for a link and for a file from the internet
                  (screens/chat-artifact-notices.png); both are refused before any request is made
  twin-prose      every kind of Markdown block, for components/messages.png
  twin-error      a reply that was cut off (screens/chat-error.png)
"""
import json, pathlib, sys, time

POMODORO = r'''import { useState } from "react";

const FOCUS_MIN = 50;
const BREAK_MIN = 10;
const LONG_BREAK_MIN = 30;
const CIRC = 2 * Math.PI * 136;

const css = `
html, body { margin: 0; height: 100%; }
.pomo { min-height: 100vh; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 26px;
  background: radial-gradient(120% 90% at 50% 38%, #17181c 0%, #0e0f12 70%); color: #f3f4f6;
  font-family: "Noto Sans", sans-serif; }
.pomo-tabs { display: flex; gap: 4px; padding: 4px; border-radius: 999px; background: rgba(255,255,255,.05); font-size: 13px; color: #9aa0aa; }
.pomo-tabs span { padding: 6px 14px; border-radius: 999px; }
.pomo-tabs .on { background: rgba(255,255,255,.1); color: #fff; }
.pomo-ring { position: relative; width: 320px; height: 320px; }
.pomo-ring svg { display: block; }
.pomo-in { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; }
.pomo-phase { font-size: 12px; letter-spacing: .22em; color: #ff8a76; font-weight: 600; }
.pomo-time { font-size: 76px; line-height: 1.1; font-weight: 300; font-variant-numeric: tabular-nums; letter-spacing: -.02em; margin: 2px 0 4px; }
.pomo-sess { font-size: 13.5px; color: #9aa0aa; }
.pomo-btns { display: flex; gap: 10px; font-size: 14px; font-weight: 500; }
.pomo-btns span { padding: 10px 22px; border-radius: 999px; border: 1px solid rgba(255,255,255,.14); color: #d7dae0; }
.pomo-btns .p { background: #ff6f59; border-color: #ff6f59; color: #1b0f0c; font-weight: 600; padding: 10px 34px; }
.pomo-dots { display: flex; gap: 8px; }
.pomo-dots i { width: 8px; height: 8px; border-radius: 50%; background: rgba(255,255,255,.14); }
.pomo-dots .d { background: #ff6f59; }
.pomo-dots .n { background: transparent; box-shadow: 0 0 0 2px #ff6f59 inset; }
.pomo-foot { font-size: 12px; color: #6f7580; }
`;

function format(seconds) {
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return m + ":" + String(s).padStart(2, "0");
}

export default function PomodoroTimer() {
  const total = FOCUS_MIN * 60;
  const [left] = useState(37 * 60 + 12);
  const [session] = useState(2);
  const drawn = CIRC * (left / total);
  return (
    <div className="pomo">
      <style>{css}</style>
      <div className="pomo-tabs">
        <span className="on">Focus</span>
        <span>Short break</span>
        <span>Long break</span>
      </div>
      <div className="pomo-ring">
        <svg viewBox="0 0 320 320" width="320" height="320">
          <circle cx="160" cy="160" r="136" fill="none" stroke="rgba(255,255,255,.07)" strokeWidth="12" />
          <circle cx="160" cy="160" r="136" fill="none" stroke="#ff6f59" strokeWidth="12" strokeLinecap="round"
            strokeDasharray={drawn + " " + CIRC} strokeDashoffset={drawn - CIRC} transform="rotate(-90 160 160)" />
        </svg>
        <div className="pomo-in">
          <div className="pomo-phase">FOCUS</div>
          <div className="pomo-time">{format(left)}</div>
          <div className="pomo-sess">Session {session} of 4</div>
        </div>
      </div>
      <div className="pomo-btns">
        <span className="p">Pause</span>
        <span>Reset</span>
        <span>Skip</span>
      </div>
      <div className="pomo-dots">
        <i className="d" />
        <i className="n" />
        <i />
        <i />
      </div>
      <div className="pomo-foot">
        {FOCUS_MIN} min focus · {BREAK_MIN} min break · long break after 4
      </div>
    </div>
  );
}
'''

# the same app, and on load it asks for a link and for a file from the internet. Both names end
# in .invalid, which never resolves; the page's rules refuse them before any request is made.
NOTICES = POMODORO.replace(
    "export default function PomodoroTimer() {",
    '''function chime() {
  const a = document.createElement("a");
  a.href = "https://example.invalid/sounds/chime";
  a.textContent = "chime";
  document.body.appendChild(a);
  a.click();
  a.remove();
  new Audio("https://cdn.example.invalid/chime.mp3");
}

export default function PomodoroTimer() {
  useEffect(() => {
    const t = setTimeout(chime, 300);
    return () => clearTimeout(t);
  }, []);''').replace('import { useState } from "react";', 'import { useEffect, useState } from "react";')

TICK = """function tick() {
  const left = Math.max(0, deadline - Date.now());
  ring.style.strokeDashoffset = CIRC * (1 - left / total);
  label.textContent = format(left);
  if (left === 0) return nextPhase();
  requestAnimationFrame(tick);
}"""

CONSTS = """const FOCUS_MIN = 50;  // was 25
const BREAK_MIN = 10;"""


def artifact(source):
    return f'<artifact id="pomodoro" type="react" title="Pomodoro Timer">\n{source}</artifact>'


def pomodoro(source):
    return [
        {"role": "user", "content": "Build me a Pomodoro timer I can keep open while I work: 25 minute sessions, a ring that shows the time, and a long break after four."},
        {"role": "assistant", "tps": 71.0,
         "content": "Here it is. Space starts and pauses it, and it keeps time with a deadline, so it stays right in the background.\n\n"
         + artifact(POMODORO.replace("FOCUS_MIN = 50", "FOCUS_MIN = 25").replace("BREAK_MIN = 10", "BREAK_MIN = 5").replace("LONG_BREAK_MIN = 30", "LONG_BREAK_MIN = 15"))},
        {"role": "user", "content": "Make the focus sessions 50 minutes, and have the ring drain instead of fill."},
        {"role": "assistant", "tps": 74.0,
         "content": "Done. Focus sessions now run **50 minutes**, and the ring starts full and drains as the time runs out.\n\n"
         + artifact(source)
         + "\n\nThe timekeeping didn't need to change. It compares against a deadline instead of counting ticks, so it stays right while the window is in the background:\n\n"
         + f"```javascript\n{TICK}\n```\n\nFor other lengths, change the two constants at the top:\n\n```javascript\n{CONSTS}\n```"},
    ]


PROSE = """# Token buckets

A token bucket lets a burst through and then holds the rate. It has two numbers: the **capacity** and the *refill rate*. The call that matters is `try_take()`, and the idea is older than it looks: see [the leaky bucket](https://en.wikipedia.org/wiki/Leaky_bucket).

## How it refills

Each call first adds what the clock allows, then takes:

1. Work out the time since the last refill.
2. Add `elapsed * rate` tokens, up to the capacity.
3. Take one, or refuse.

### What can go wrong

- A clock that jumps back gives a negative `elapsed`: clamp it.
- Tokens as a float drift over days:
  - keep whole tokens and carry the remainder;
  - or count in nanoseconds.
- Two threads refilling at once count the same time twice.

#### Checklist

- [x] Refill is monotonic
- [ ] Take is atomic
- [ ] Capacity can change while running

> A bucket never holds more than its capacity, so a long idle period buys one burst and no more.

---

| Limiter | Burst | Memory per key | Good for |
|:--|:-:|--:|:--|
| Token bucket | yes | 16 bytes | APIs with short bursts |
| Leaky bucket | no | 16 bytes | Smoothing a queue |
| Sliding window | partly | 8 bytes a slot | Exact counts per minute |

The refill, in Rust:

```rust
fn refill(&mut self, now: Instant) {
    let elapsed = now.saturating_duration_since(self.last);
    let add = (elapsed.as_nanos() * self.rate as u128 / 1_000_000_000) as u64;
    if add > 0 {
        self.tokens = (self.tokens + add).min(self.capacity);
        self.last = now;
    }
}
```

Ask if you want the atomic version.
"""


def write(folder, name, title, age, messages):
    chat = {"id": name, "title": title, "system": "", "messages": messages, "compact": None, "ctx_tokens": 0, "updated": time.time() - age}
    (folder / f"{name}.json").write_text(json.dumps(chat, indent=1))


def main():
    home = pathlib.Path(sys.argv[1]).resolve()
    folder = home / "local-llm" / "chats"
    if home == pathlib.Path.home().resolve() or not any(folder.glob("demo-*.json")):
        sys.exit(f"{folder} isn't a demo home: nothing written")
    write(folder, "twin-pomodoro", "Pomodoro timer for deep work", 20, pomodoro(POMODORO))
    write(folder, "twin-notices", "Pomodoro timer: a chime", 30, pomodoro(NOTICES))
    write(folder, "twin-prose", "How a token bucket works", 40,
          [{"role": "user", "content": "How does a token bucket work, and what goes wrong with it?"}, {"role": "assistant", "content": PROSE, "tps": 74.0}])
    cut = pomodoro(POMODORO)[:3] + [{"role": "assistant", "content": "Done. Focus sessions now run **50 minutes**, and the ring starts full and drains as the",
                                     "error": "The reply was cut off. The model server stopped answering after 312 tokens. What arrived is kept above."}]
    write(folder, "twin-error", "Pomodoro timer: cut off", 50, cut)
    print(f"4 chats -> {folder}")


main()
