#!/usr/bin/env python3
"""Test only: a chat in a test home with one artifact a file, in order (its place is `app art:N`).

usage: art-seed.py HOME CHAT-TITLE FILE ...   (files of qt/kit/artifact-pages by name, or paths; "block:FILE" as a code block; after `--demo-data`)
"""
import json, os, sys, time
KINDS = {"html": "html", "jsx": "react", "svg": "svg", "mmd": "mermaid", "md": "markdown"}
home, title, files = sys.argv[1], sys.argv[2], sys.argv[3:]
if not os.path.realpath(home).startswith(os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "target"))):
    sys.exit("only a home under target/")
here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "artifact-pages")
messages = []
for i, f in enumerate(files):
    block, f = f.startswith("block:"), f.removeprefix("block:")
    path = f if os.path.exists(f) else os.path.join(here, f)
    name, ext = os.path.splitext(os.path.basename(path))
    if block:  # an ordinary code block, not an artifact
        messages += [{"role": "user", "content": f"Make {name}."}, {"role": "assistant", "content": f"Here it is.\n\n```{ext[1:]}\n{open(path).read().strip()}\n```"}]
        continue
    messages += [{"role": "user", "content": f"Make {name}."},
                 {"role": "assistant", "content": f"Here it is.\n\n<artifact id=\"{name}\" type=\"{KINDS[ext[1:]]}\" title=\"{name}\">\n{open(path).read().strip()}\n</artifact>"}]
ident = "art-" + "".join(c if c.isalnum() else "-" for c in title.lower())
chats = os.path.join(home, "local-llm", "chats")
os.makedirs(chats, exist_ok=True)
json.dump({"id": ident, "title": title, "system": "", "compact": None, "ctx_tokens": 0, "updated": time.time(), "messages": messages},
          open(os.path.join(chats, ident + ".json"), "w"))
print(ident, len(files), "artifacts")
