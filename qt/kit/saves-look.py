#!/usr/bin/env python3
"""Test only: what artifacts left in a test home.

usage: saves-look.py HOME present|absent WORDS   (in artifact-data/)
       saves-look.py HOME only                   (nothing of a page's anywhere but artifact-data/<host>.json: no cookie,
                                                  no IndexedDB, no web profile; folder 0700, files 0600)
"""
import os, re, sys
home, what, words = sys.argv[1], sys.argv[2], " ".join(sys.argv[3:]).encode()
data = os.path.join(home, "local-llm", "artifact-data")
files = [os.path.join(data, f) for f in os.listdir(data)] if os.path.isdir(data) else []
if what != "only":
    has = any(words in open(f, "rb").read() for f in files)
    print(what, words, "in", len(files), "files:", has)
    sys.exit(has != (what == "present"))
bad = []
for d, _, names in os.walk(home):
    if os.path.basename(d) in ("IndexedDB", "Local Storage", "Session Storage", "Service Worker", "QtWebEngine"):
        bad.append(d)
    for n in names:
        p = os.path.join(d, n)
        if n in ("Cookies", "History", "Visited Links"):
            bad.append(p)
        if not os.path.isfile(p) or p.startswith(os.path.join(home, "local-llm", "chats")):
            continue
        b = open(p, "rb").read()
        if b"canary-cookie" in b or b"canary-db" in b:
            bad.append(p)
if files and os.stat(data).st_mode & 0o777 != 0o700:
    bad.append("folder mode")
for f in files:
    if not re.fullmatch(r"a[0-9a-f]{48}\.json", os.path.basename(f)) or os.stat(f).st_mode & 0o777 != 0o600:
        bad.append(f)
print("artifact-data:", len(files), "files;", "WRONG " + str(bad) if bad else "nothing else of a page's in the home")
sys.exit(bool(bad))
