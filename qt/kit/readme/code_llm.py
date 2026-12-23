#!/usr/bin/env python3
"""Test only: the scripted model behind the README's pictures of the Code screen: fake_llm.py (tests/dsh) with an
everyday task in the invented project "shelf" (seed.py). It never contacts anything.

usage: code_llm.py PORT LOGFILE   (code-run.sh runs it: CODE_LLM)
"""
import json, os, sys, time
from http.server import ThreadingHTTPServer

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "tests", "dsh"))
import fake_llm

PAUSE = 3
SHOW = '''def show(books):
    for book in books:
'''
SHOW_NEW = '''def show(books, as_json=False):
    if as_json:
        print(json.dumps(books, indent=2, ensure_ascii=False))
        return
    for book in books:
'''
ADD = '''    commands.add_parser("list", help="show every book")
'''
ADD_NEW = '''    listing = commands.add_parser("list", help="show every book")
    listing.add_argument("--json", action="store_true", help="print JSON")
'''
TEST = '''        self.assertEqual(len(run("list").splitlines()), 2)
'''
TEST_NEW = TEST + '''
    def test_json_keeps_every_field(self):
        books = json.loads(run("list", "--json"))
        self.assertEqual(books[1]["title"], "Piranesi")
        self.assertEqual(set(books[1]), {"title", "author", "read"})
'''
DONE = """`shelf list --json` now prints the whole list as JSON, and `shelf list` looks as it did.

- `shelf/cli.py`: the new option, passed on to `show()`
- `tests/test_cli.py`: a test that every field is there

Both tests pass. Titles with accents stay readable, because the output isn't escaped to ASCII."""

PLAN = """# Remember when a book was finished

## What changes
1. **shelf/store.py**: a `save()` beside `load()`, which writes to a temporary file first.
2. **shelf/cli.py**: `shelf done TITLE` sets `read` and today's date as `finished`.
3. **tests/test_cli.py**: finishing a book, and a title that isn't on the list.

## What stays
- Books without a date load as before.
- `shelf list` prints the same lines.
"""


def steps_for(kind, names, words="", messages=()):
    pick = fake_llm.pick
    bash, edit, read = pick(names, "bash"), pick(names, "edit"), pick(names, "read")

    def change(path, old, new):
        return edit, {"file_path": path, "old_string": old, "new_string": new}

    look = [(read, {"file_path": "shelf/cli.py"}), (read, {"file_path": "tests/test_cli.py"})]
    if "finished" in words:
        return [("Plan mode: read first.", "I'll look at how books are stored.", look + [(read, {"file_path": "shelf/store.py"})]),
                ("That's enough for a plan.", "", [(pick(names, "exit_plan_mode"), {"plan": PLAN})]), ("", "Starting with the store.", [])]
    if "json" in words.lower():
        return [("The option belongs to the list command. I'll read the command line and its test first.",
                 "I'll read the command line and its test first.", look),
                ("argparse makes this small: a flag on the subcommand, and show() decides.", "A flag on `list`, and `show()` does the rest:",
                 [change("shelf/cli.py", "import argparse\n", "import argparse\nimport json\n"), change("shelf/cli.py", SHOW, SHOW_NEW),
                  change("shelf/cli.py", ADD, ADD_NEW), change("shelf/cli.py", "        show(load())", "        show(load(), args.json)")]),
                ("Now a test.", "Now a test for it:",
                 [change("tests/test_cli.py", "import io\n", "import io\nimport json\n"), change("tests/test_cli.py", TEST, TEST_NEW)]),
                ("Run them.", "", [(bash, {"command": "python3 -m unittest", "description": "Run the tests"})]),
                ("", DONE, [])]
    return [("", "Books are stored in `books.json`, one entry each with `title`, `author` and `read`.", [])]


def reply_for(body, real=fake_llm.reply_for):
    steps, at = real(body)
    asked = fake_llm.last_user(body.get("messages") or [])[1]
    if fake_llm.tool_names(body):
        # (about as long as a model takes, so the times in the picture are no feat)
        time.sleep(PAUSE)
    elif "title" in json.dumps(body.get("messages")).lower():
        return [("", "Finished dates for books" if "finished" in asked else "Add --json to shelf list" if "--json" in asked else "Where books are stored", [])], 0
    return steps, at


fake_llm.steps_for = steps_for
fake_llm.reply_for = reply_for
if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", fake_llm.PORT), fake_llm.Handler).serve_forever()
