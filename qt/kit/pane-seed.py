#!/usr/bin/env python3
"""Test only: chats for pane-fix.txt and pane-long.txt in a test home (after `--demo-data`): "Pane" (an artifact in
three versions, one that never ends, code blocks that are whole pages and drawings, two versions of 6,000 lines)
and "Pane long" (500 messages, every tenth reply with an artifact or a code block).

usage: pane-seed.py HOME
"""
import json, os, sys, time

home = sys.argv[1]
if not os.path.realpath(home).startswith(os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "target"))):
    sys.exit("only a home under target/")
here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "artifact-pages")


def art(ident, title, source, kind="html"):
    return f'<artifact id="{ident}" type="{kind}" title="{title}">\n{source.strip()}\n</artifact>'


def fence(lang, source):
    return f"```{lang}\n{source.strip()}\n```"


def timer(words, step, more=""):
    return f"""<!DOCTYPE html>
<html>
<head>
<title>Timer</title>
<style>
  body {{ font: 16px sans-serif; background: #fff; color: #222; padding: 24px; }}
  button {{ padding: 6px 14px; }}
</style>
</head>
<body>
<h1>{words}</h1>
<p id="left">25:00</p>
<button id="go">Start</button>
<div style="height: 1600px"></div>
<script>
let left = 25 * 60;
document.getElementById("go").onclick = () => {{
  left -= {step};{more}
  document.getElementById("left").textContent = left;
}};
</script>
</body>
</html>"""


broken = timer("Timer", 5).replace("let left", "stratTimer();\nlet left")
lines = [f'  <li class="row-{i}">Row {i}</li>' for i in range(6000)]
page = lambda rows: "<!DOCTYPE html>\n<html>\n<body>\n<ul>\n" + "\n".join(rows) + "\n</ul>\n</body>\n</html>"
changed = [r.replace("Row", "Line") if i % 500 == 7 else r for i, r in enumerate(lines) if i % 700 != 3]
flow = "flowchart LR\n  A[Write] --> B{Works?}\n  B -->|yes| C[Ship]\n  B -->|no| A"
dot = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 120">\n  <title>Sun</title>\n  <circle cx="100" cy="60" r="40" fill="#e8a13a"/>\n</svg>'
replies = [
    "Here it is.\n\n" + art("timer", "Timer", timer("Timer", 1)),
    "Bigger steps, and a second line.\n\n" + art("timer", "Timer", timer("Tea timer", 60, '\n  document.title = left + " s left";')),
    "And started by itself.\n\n" + art("timer", "Timer", broken),
    "This one runs on.\n\n" + art("hang", "Runs on", open(os.path.join(here, "hang.html")).read()),
    "A page:\n\n" + fence("html", timer("Page timer", 1).replace("<title>Timer", "<title>Page timer")) + "\n\nOnly the button:\n\n" + fence("html", '<button id="go">Start</button>'),
    "The steps:\n\n" + fence("mermaid", flow) + "\n\nand the sun:\n\n" + fence("svg", dot),
    "The page again, with a longer step:\n\n" + fence("html", timer("Page timer", 30).replace("<title>Timer", "<title>Page timer")),
    "A long one.\n\n" + art("rows", "Rows", page(lines)),
    "And changed.\n\n" + art("rows", "Rows", page(changed)),
]


def write(title, replies):
    messages = []
    for i, r in enumerate(replies):
        messages += [{"role": "user", "content": f"Question {i + 1}"}, {"role": "assistant", "content": r}]
    ident = "pane-" + "".join(c if c.isalnum() else "-" for c in title.lower())
    chats = os.path.join(home, "local-llm", "chats")
    os.makedirs(chats, exist_ok=True)
    json.dump({"id": ident, "title": title, "system": "", "compact": None, "ctx_tokens": 0, "updated": time.time(), "messages": messages},
              open(os.path.join(chats, ident + ".json"), "w"))
    print(ident, len(messages), "messages")


write("Pane", replies)
long = []
for i in range(250):
    words = f"Answer {i + 1}. " + "It goes on for a few lines, as replies do, with **some** words in bold and `code` in between. " * 4
    if i % 10 == 9:
        words += "\n\n" + (art("timer", "Timer", timer(f"Timer {i}", i)) if i % 20 == 9 else fence("html", timer(f"Page {i}", i).replace("<title>Timer", "<title>Page timer")))
    long.append(words)
write("Pane long", long)
