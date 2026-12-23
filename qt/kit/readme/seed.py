#!/usr/bin/env python3
"""Test only: what the README's pictures show (qt/kit/readme/shots.sh): invented chats and a small invented project,
in a test home.

usage: seed.py HOME
"""
import json, os, shutil, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
HOME = os.path.realpath(sys.argv[1])
if not HOME.startswith(os.path.realpath(os.path.join(HERE, "..", "..", "..", "target")) + "/"):
    sys.exit("only a home under target/")

MODEL = "Qwen4 35B Unbound"
DAY = 86400
CALENDAR = open(os.path.join(HERE, "calendar.html")).read().strip()

BALCONY = [
    ("My balcony faces south and I only have pots. What can I grow, and when do I start? Make me a calendar I can click through.",
     "Plenty, as long as the pots are deep enough: a south-facing balcony is warm enough for tomatoes and peppers.\n\n"
     "- **Easy to start with:** radishes, lettuce, basil\n"
     "- **Needs a big pot (20 litres):** tomatoes, peppers\n"
     "- **For autumn:** chard and lamb's lettuce\n\n"
     f'<artifact id="planting-calendar" type="html" title="Balcony planting calendar">\n{CALENDAR}\n</artifact>\n\n'
     "Move the slider to a month to see what there is to do. I assumed the last frost is around mid-May: tell me if it's earlier "
     "where you live, and I'll shift the dates."),
]
INTEREST = [
    ("How long does it take for savings to double at 4 % a year? Show me the formula too.",
     "About **17.7 years**. With yearly compounding, the balance after $n$ years is\n\n$$B_n = B_0 \\cdot (1 + r)^n$$\n\n"
     "Set $B_n = 2 B_0$ and solve for $n$. A quick check in Python:\n\n"
     "```python\nfrom math import log\n\ndef years_to_double(rate):\n    return log(2) / log(1 + rate)\n\nprint(round(years_to_double(0.04), 1))  # 17.7\n```\n\n"
     "| Rate | Years to double |\n|:--|--:|\n| 2 % | 35.0 |\n| 4 % | 17.7 |\n| 6 % | 11.9 |\n\n"
     "The *rule of 72* gets close without a calculator: 72 / 4 = 18."),
]
SHORT = [("Can you help me with this?", "Yes. Tell me what you have so far.")]
# title, age in seconds, folder, pinned, messages
CHATS = [
    ("Balcony planting calendar", 60, None, True, BALCONY),
    ("How long until savings double", 2 * 3600, None, False, INTEREST),
    ("Reply to the landlord", 5 * 3600, None, False, SHORT),
    ("Latest order per customer", 1 * DAY + 3600, "Work", False, SHORT),
    ("Release notes for 2.4", 2 * DAY, "Work", False, SHORT),
    ("Photos sorted by date", 1 * DAY, None, False, SHORT),
    ("Two days on the coast path", 1 * DAY + 7200, None, False, SHORT),
    ("Sourdough around a day job", 3 * DAY, None, False, SHORT),
    ("What a hash table does", 4 * DAY, None, False, SHORT),
    ("Birthday quiz, ten questions", 6 * DAY, None, False, SHORT),
    ("Old laptop as a home server", 12 * DAY, None, False, SHORT),
]

FILES = {
    "README.md": "# shelf\n\nA reading list for the terminal.\n\n    python3 -m shelf list\n",
    "books.json": json.dumps([{"title": "The Left Hand of Darkness", "author": "Ursula K. Le Guin", "read": True},
                              {"title": "Piranesi", "author": "Susanna Clarke", "read": False}], indent=2) + "\n",
    "shelf/__init__.py": "",
    "shelf/__main__.py": "from shelf.cli import main\n\nmain()\n",
    "shelf/cli.py": '''import argparse

from shelf.store import load


def show(books):
    for book in books:
        mark = "x" if book["read"] else " "
        print(f"[{mark}] {book['title']}, {book['author']}")


def main(argv=None):
    parser = argparse.ArgumentParser(prog="shelf")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("list", help="show every book")
    args = parser.parse_args(argv)
    if args.command == "list":
        show(load())
''',
    "shelf/store.py": '''import json
from pathlib import Path


def load(path="books.json"):
    return json.loads(Path(path).read_text())
''',
    "tests/__init__.py": "",
    "tests/test_cli.py": '''import io
import unittest
from contextlib import redirect_stdout

from shelf.cli import main


def run(*args):
    out = io.StringIO()
    with redirect_stdout(out):
        main(list(args))
    return out.getvalue()


class ListTest(unittest.TestCase):
    def test_lists_every_book(self):
        self.assertEqual(len(run("list").splitlines()), 2)
''',
}


def messages(pairs):
    out = []
    for q, a in pairs:
        out += [{"role": "user", "content": q}, {"role": "assistant", "content": a, "model": MODEL}]
    return out


def main():
    chats = os.path.join(HOME, "local-llm", "chats")
    shutil.rmtree(chats, ignore_errors=True)
    os.makedirs(chats)
    now = time.time()
    for i, (title, age, folder, pinned, pairs) in enumerate(CHATS):
        c = {"id": f"readme-{i:02}", "title": title, "system": "", "compact": None, "ctx_tokens": 0 if pairs is SHORT else 4210, "updated": now - age,
             "pinned": pinned, "messages": messages(pairs)}
        if folder:
            c["folder"] = folder
        json.dump(c, open(os.path.join(chats, c["id"] + ".json"), "w"))
    json.dump({"Self": {"DNSName": "desk.example.ts.net."}, "Peer": {}}, open(os.path.join(HOME, "ts.json"), "w"))

    # the folder of the list, and Think on
    json.dump({"folders": ["Work"], "thinking": True, "think_effort": "high", "code_think": True, "code_effort": "high"},
              open(os.path.join(HOME, "local-llm", "panel-state.json"), "w"))

    p = os.path.join(HOME, "projects", "shelf")
    shutil.rmtree(p, ignore_errors=True)
    for name, text in FILES.items():
        os.makedirs(os.path.dirname(os.path.join(p, name)), exist_ok=True)
        open(os.path.join(p, name), "w").write(text)
    git = ["git", "-C", p, "-c", "user.name=Demo", "-c", "user.email=demo@example.com", "-c", "init.defaultBranch=main"]
    for args in (["init", "-q"], ["add", "-A"], ["commit", "-q", "-m", "A reading list for the terminal"]):
        subprocess.run(git + args, check=True)

    # the card's and the computer's memory as a 16 GB card and 32 GB of RAM show it with the model loaded (stage.sh)
    os.makedirs(os.path.join(HOME, "bin"), exist_ok=True)
    smi = os.path.join(HOME, "bin", "nvidia-smi")
    open(smi, "w").write('#!/bin/sh\ncase "$*" in\n*name,*) echo "NVIDIA GeForce RTX 5070 Ti, 16303, 12.0" ;;\n'
                         '*memory.used*) echo "13004, 16303" ;;\n*memory.free*) echo "3299" ;;\nesac\n')
    os.chmod(smi, 0o755)
    open(os.path.join(HOME, "meminfo"), "w").write("MemTotal:       32768000 kB\nMemFree:        12000000 kB\nMemAvailable:   17400000 kB\n")
    print("seeded", HOME)


main()
