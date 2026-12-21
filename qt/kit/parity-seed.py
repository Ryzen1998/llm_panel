#!/usr/bin/env python3
"""Test only: adds to a demo home (after --demo-data) what the parity scenarios need: a chat whose
last message never got a reply, with a picture and a text file on it; a chat compacted once; a
folder with a chat in it. usage: parity-seed.py HOME"""
import base64, io, json, os, sys, time
from PIL import Image, ImageDraw

root = os.path.join(sys.argv[1], "local-llm")
assert not os.path.samefile(sys.argv[1], os.path.expanduser("~")) or sys.argv[1].count("/target/"), "a test home, please"
im = Image.new("RGB", (900, 560), "#1b2a41")
d = ImageDraw.Draw(im)
for i in range(9):
    d.rectangle([60 + i * 90, 480 - 40 * ((i * 5) % 9 + 1), 120 + i * 90, 480], fill="#6e8bff")
d.line([40, 480, 880, 480], fill="#e8e9ec", width=3)
b = io.BytesIO()
im.save(b, "JPEG", quality=85)
notes = "".join("line %d: what the build said\n" % i for i in range(1, 60))
user = lambda t, **k: {"role": "user", "content": t, **k}
reply = lambda t: {"role": "assistant", "content": t}
long = "\n\n".join("Point %d: something worth saying at some length about the plan." % i for i in range(1, 5))
chats = [
    {"id": "parity-unanswered", "title": "Chart that never got an answer", "messages": [
        user("[[short]] What does this chart say, and does it match the log?", attachments=[
            {"name": "chart.jpg", "kind": "image", "data": base64.b64encode(b.getvalue()).decode()},
            {"name": "build.log", "kind": "text", "text": notes}])]},
    {"id": "parity-compacted", "title": "Compacted once", "messages": [user("First question"), reply(long), user("Second question"), reply(long), user("And now?"), reply("Now this.")],
     "compact": {"upto": 4, "summary": "## Where we are\n\nThe user asked two questions about the plan.\n\n- They want it **short**.\n- The build uses `cargo`.\n\n```rust\nfn main() {}\n```"}},
    {"id": "parity-folder", "title": "Kept in a folder", "folder": "Work", "messages": [user("Hello"), reply("Hi.")]},
]
for i, c in enumerate(chats):
    c = {"system": "", "compact": None, "ctx_tokens": 0, "updated": time.time() - 60 * i, **c}
    json.dump(c, open(os.path.join(root, "chats", c["id"] + ".json"), "w"))
f = os.path.join(root, "panel-state.json")
s = json.load(open(f))
s["folders"] = ["Work"]
json.dump(s, open(f, "w"))
