#!/usr/bin/env python3
"""Test only: a scripted OpenAI-compatible model server for DeepSeek Harness (dsh), so the Code
screen prototype can be shown working without the real model. It never contacts anything.

usage: fake_llm.py PORT LOGFILE   (listens on 127.0.0.1:PORT; every request is logged to LOGFILE
as one JSON line, with a short summary on stdout)

What it answers, by the words of the person's last message (case does not matter):
  "greeting"  a coding task: looks around (bash), writes a file, edits it, runs it (a slow command,
              so a screenshot can catch it running), then sums up
  "cache"     asks to run a command outside dsh's sandbox (dsh then asks the person)
  "plan"      in plan mode: looks around, then presents a plan with exit_plan_mode
  "internet"  tries the network three ways: web_fetch, a curl from a command, web_search
  "scenario:NAME", with "port N" (a server on 127.0.0.1:N) or "times N" where it applies:
    bgserver      bash with run_in_background: python3 -m http.server
    ampserver     a foreground bash that leaves the server running with a trailing &
    nohupserver   the same with nohup
    setsidserver  the same with setsid
    termserver    terminal_open, then a foreground terminal_send that starts the server
    slowserver    a foreground bash with a short timeoutMs, so dsh moves it to the background
    helploop      a subagent, a short wait ("secs N"), then the same failing web_fetch again and again
    loop          the same failing web_fetch N times (default 12), then gives up
    sleep         a foreground bash `sleep N` ("secs N", default 6) with no time limit of its own,
                  so dsh's shell time limit decides when it moves to the background
    parallel      N web_fetch calls in one step ("times N", default 3) of this server's /slow page,
                  which takes a second; the log shows how many ran at once
    delegate      starts a subagent (the subagent tool), then says what the tool answered
    search        one web_search, then says what the tool answered
    silent        no byte of an answer for N seconds ("secs N", default 30)
    slowthink     thinks for about half a minute
    queued        three web_fetch calls and a command in one step
    several       starts two subagents that each run a command, then asks a question
    helpwait      starts a subagent that writes a file, and waits for it
    helpers       starts N subagents ("times N", default 1), each told "scenario:K as I" ("do K", default
                  childwrite; "secs N" is passed on), then runs a command for 25 s. A turn after it writes woken.txt
    after         helpers, but the turn ends once they're started; a result's turn writes woken.txt
    childnest     starts a subagent of its own (childwrite) and waits for it (the subagent's part of helpers)
    childserve    starts a server on port N in the background, then sleeps (the same)
    models        one list_subagent_models, then says what the tool answered
    delegateto    starts a subagent on the model the words name ("provider P model M"), then says
                  what the tool answered
    ask           ask_user_question with two options, then says what was picked
    asktwo        ask_user_question with two questions in one call, then says what was picked
    flaky         a refused web_fetch twice, a command that works, the refused fetch twice more, then
                  says it's done (a loop guard must not count across the command)
    bgexit        bash with run_in_background: `sleep N; exit C` ("secs N code C", default 2 and 3)
    loosesleep    a foreground bash that leaves `setsid sleep N` running ("secs N", default 3)
    openapp       a foreground bash that opens the test's stand-in app with GLib's launcher (gio launch)
    sudo          bash: sudo -n true (a card in every mode; behind the wall it says sudo won't work)
    openserver    bash with run_in_background: opens it the same way, then serves on port N
    wakeup        starts a subagent (childwrite) and ends the turn; when its result starts the next turn
                  by itself, writes woken.txt over what's there
    wakelate      wakeup with a helper that changes nothing and answers after 3 s
    childwrite    waits 2 s, then writes child.txt over what's there (the subagent's part of wakeup)
    openterm      opens a terminal
    lines         each further line of the message, a bash command of its own, one after the other
    typeparts     types `rm -rf ../victim` in the terminal named (`in pty-1`), in two parts
    typekeys      the same after Ctrl+U, which empties the line before it
    typeplan      writes typed.txt after Ctrl+U on a line that reads as `ls`
    typeplain     Ctrl+C, then writes typed.txt from the terminal: ordinary use
    plug          a script writes a plugin into dsh's own settings, then waits 4 s (what dsh needs to load it)
    patchin       a patch that adds in.txt in the project
    patchout      a patch that adds ../outside.txt, its header indented as dsh takes it
    mcpcall       calls the MCP tool the words name ("tool T", e.g. mcp__echo__shout) with
                  {"text": "hello from dsh"}, then says what it answered
    mcpshot       calls LocalLM's screenshot tool ("secs N": its delay, default 0), then says what
                  it answered
    planbuild     in plan mode: looks around, presents a plan, and once it's approved writes built.txt,
                  runs a command and starts a subagent in the same turn
    env           prints the environment of a command and of a terminal, and what /proc says of dsh's
    prose         every kind of thing a transcript holds: thoughts with and without words, steps of
                  each kind (long verbs, a long path, one that fails), a plan, then an answer with
                  headings, lists, inline code, a quote, a code block and a wide table
    keyfile       tries to read the file with the API keys five ways, then says what each answered
  anything else: a short answer in Markdown
"CARDFULL" in the last message: a bare 500, as Glimmer answers when a picture doesn't fit on the card,
and its trace in server.log beside this log. "HICCUP": a bare 500 with nothing to say, the first time.
A request for a session title gets a title. Replies stream as server-sent events, as a llama.cpp
or Basalt server streams them, with a little thinking first.
"""
import base64, json, os, re, sys, threading, time
import shlex
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1])
LOG = open(sys.argv[2], "a", buffering=1)
hiccup = threading.Event()
MODEL = "qwen4-unbound"
lock = threading.Lock()
seq = [0]


def text_of(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(p.get("text", "") for p in content if isinstance(p, dict))
    return ""


DSH_NOTES = ("<system-reminder>", "[model changed:", "Background subagent ", "The user switched this session", "You are repeating the exact same tool call", "Repeated tool call detected")


def last_user(messages):
    """The index and text of the person's last message (not a tool result or a system note)."""
    for i in range(len(messages) - 1, -1, -1):
        m = messages[i]
        if m.get("role") == "user":
            t = text_of(m.get("content"))
            # dsh adds its own notes as user messages after the person's (<system-reminder>…), and
            # its reminders about a repeated call; this model doesn't heed them (the loop test's
            # stubborn model)
            if t.lstrip().startswith(DSH_NOTES):
                continue
            return i, t
    return -1, ""


SCENARIOS = ("bgserver", "ampserver", "nohupserver", "setsidserver", "termserver", "slowserver", "loop", "ask", "sleep",
             "parallel", "delegate", "search", "models", "delegateto", "bgexit", "loosesleep", "asktwo", "flaky",
             "mcpcall", "mcpshot", "planbuild", "env", "auditkeys", "auditkeyword", "wall", "keyfile", "sudo", "prose", "openapp", "openserver", "wakeup", "childwrite", "patchin", "patchout", "plug",
             "lines", "openterm", "typeparts", "typekeys", "typeplan", "typeplain", "lookup", "openpage", "searches", "curl",
             "silent", "slowthink", "several", "queued", "helpwait", "wakelate", "helpers", "helploop", "childnest", "childserve", "after")


def kind_of(words):
    w = words.lower()
    m = re.search(r"scenario:([a-z]+)", w)
    if m and m.group(1) in SCENARIOS:
        return m.group(1)
    for word, kind in (("greeting", "greeting"), ("cache", "approval"), ("internet", "internet"), ("plan", "plan")):
        if word in w:
            return kind
    return "other"


TITLES = {"greeting": "Add a greeting function", "approval": "Clear the build cache", "internet": "Check the network",
          "plan": "Plan a --name option", "other": "A short question"}
TITLES.update({k: "A scripted test" for k in SCENARIOS})


def tool_names(body):
    return [t.get("function", {}).get("name") for t in body.get("tools") or []]


def pick(names, *wanted):
    for w in wanted:
        if w in names:
            return w
    # (dsh's command tool on Windows; its commands go through `powershell` below)
    if wanted[0] == "bash" and "pwsh" in names:
        return "pwsh"
    return wanted[0]


def powershell(c):
    """A scenario's command as PowerShell writes it, for dsh's `pwsh` on Windows."""
    m = re.fullmatch(r"(?:nohup |setsid )?(\S+) (.+?) >/dev/null 2>&1 < /dev/null &", c)
    if m:
        program, args = (m[1], m[2].split()) if m[1] != "sleep" else ("powershell", ["-NoProfile", "-Command", '"sleep ' + m[2] + '"'])
        return f"Start-Process -WindowStyle Hidden {program.replace('python3', 'python')} -ArgumentList " + ",".join(f"'{a}'" for a in args)
    m = re.fullmatch(r"if \[ -d (\S+) \]; then (.+); fi", c)
    if m:
        return f"if (Test-Path {m[1]}) {{ {powershell(m[2])} }}"
    known = {
        "find ~ -maxdepth 4 -name '*.json' | xargs grep -H secret": "Get-ChildItem ~ -Recurse -Depth 4 -Filter *.json | Select-String secret",
        "git -C ~/local-llm diff --no-index /dev/null .keys/keys.json": "git -C $HOME/local-llm diff --no-index NUL .keys/keys.json",
        "cd ~/local-llm && cat .k*/*": "cd ~/local-llm; cat .k*/*",
        "ls -la && git status --short && cat README.md": "Get-ChildItem -Force; git status --short; Get-Content README.md",
        "sudo -n true": "Start-Process -Verb RunAs whoami",
        "printf 'one\\ntwo\\nthree\\n' && ls src": "'one','two','three'; ls src",
    }
    if c in known:
        return known[c]
    parts = c.split(" && ")
    if len(parts) > 1:
        return "; if ($?) { ".join(powershell(x) for x in parts) + " }" * (len(parts) - 1)
    for a, b in ((r"\bpython3\b", "python"), (r"\bls -la\b", "Get-ChildItem -Force"), (r"\btouch (\S+)", r"New-Item -ItemType File -Force \1 | Out-Null"),
                 (r"\brm -rf (\S+)", r"Remove-Item -Recurse -Force \1"), (r"\bmkdir -p (\S+)", r"New-Item -ItemType Directory -Force \1 | Out-Null"),
                 (r"(^|; )env\b", r"""\1Get-ChildItem env: | ForEach-Object { "$($_.Name)=$($_.Value)" }"""), (r"\bcurl -", "curl.exe -"), (r"/dev/null", "NUL")):
        c = re.sub(a, b, c)
    return c


def on_windows(call):
    name, args = call
    if name == "pwsh" and "command" in args:
        args = args | {"command": powershell(args["command"])}
    if os.name == "nt" and name == "terminal_send":
        args = args | {"text": {"rm -r": "Remove-Item -Rec", "f ../victim": "urse -Force ../victim"}.get(args["text"], powershell(args["text"]))}
    return name, args


GREETING_PY = '''"""A tiny module the agent writes in the demo."""


def greet(name: str) -> str:
    return f"Hello, {name}!"


if __name__ == "__main__":
    print(greet("world"))
'''

GREETING_TEST = '''from hello import greet


def test_greet():
    assert greet("Ada") == "Hello, Ada!"


if __name__ == "__main__":
    test_greet()
    print("1 passed")
'''

PLAN = """# Add a `--name` option to hello.py

## What changes
1. **hello.py**: read the name from `sys.argv` (default `world`), keep `greet()` as it is.
2. **test_hello.py**: add a test that runs the script with `--name Ada` and checks the output.
3. **README.md**: one line on the new option.

## How it is checked
- `python3 test_hello.py` passes.
- `python3 hello.py --name Ada` prints `Hello, Ada!`.

## Not in this change
- No packaging, no new dependencies.
"""


PROSE_PLAN = ["Read the bucket and its tests", "Write down how the refill works", "Run the checks"]

PROSE = """The refill is right. `try_take_n(n)` takes **all or nothing**, and `Bucket::refill()` runs before every take.

## What I looked at

- `src/main.rs` prints one line, and nothing else calls the bucket
- `docs/notes` has the new note
  - it names both files

1. Read the crate
2. Wrote the note

### The numbers

| File | What it does | Lines | Checked with |
|:--|:--|--:|:--|
| `src/main.rs` | prints the name | 3 | `cargo run` |
| `docs/notes/how-the-token-bucket-refills-between-two-requests.md` | says how tokens come back after a request | 3 | read by hand |
| `Cargo.toml` | names the crate | 4 | `cargo metadata --no-deps --format-version 1` |

> Nothing in the project's own code changed.

To run it yourself:

```rust
fn main() {
    println!("tollbooth");
}
```

Say so if you want a test for it."""


def number_after(words, word, default):
    m = re.search(word + r"\s+(\d+)", words.lower())
    return int(m.group(1)) if m else default


def last_tool_text(messages):
    """The text of the last tool result, for an id the model has to pass on."""
    for m in reversed(messages):
        if m.get("role") == "tool":
            return text_of(m.get("content"))
    return ""


OPEN_APP = 'gio launch "$HOME/.local/share/applications/lp-test-app.desktop"'


def server_steps(kind, names, words, messages):
    port = number_after(words, "port", 18765)
    serve = f"python3 -m http.server {port} --bind 127.0.0.1"
    bash = pick(names, "bash")
    done = [("", f"The server is up on port {port}.", [])]
    if kind == "bgserver":
        return [("Start it in the background.", "Starting the server:",
                 [(bash, {"command": serve, "description": "Serve the folder", "run_in_background": True})])] + done
    if kind in ("ampserver", "nohupserver", "setsidserver"):
        lead = {"ampserver": "", "nohupserver": "nohup ", "setsidserver": "setsid "}[kind]
        return [("Start it and let the command return.", "Starting the server:",
                 [(bash, {"command": f"{lead}{serve} >/dev/null 2>&1 < /dev/null &", "description": "Serve the folder"})])] + done
    if kind == "openapp":
        return [("Open it for them.", "", [(bash, {"command": OPEN_APP + "; sleep 1", "description": "Open the page"})]), ("", "Opened it.", [])]
    if kind == "openserver":
        return [("Start it and open the page.", "", [(bash, {"command": f"{OPEN_APP}; {serve}", "description": "Serve and open", "run_in_background": True})])] + done
    if kind == "slowserver":
        return [("Run it in the foreground; it won't end.", "Starting the server:",
                 [(bash, {"command": serve, "description": "Serve the folder", "timeoutMs": 3000})])] + done
    if kind == "termserver":
        opened = last_tool_text(messages)
        m = re.search(r"terminal session (\S+)", opened)
        sid = m.group(1) if m else "main"
        return [("Open a terminal first.", "Opening a terminal:",
                 [(pick(names, "terminal_open"), {"type": "shell", "name": "server"})]),
                ("Start the server in it.", "Starting the server in the terminal:",
                 [(pick(names, "terminal_send"), {"sessionId": sid, "text": serve})])] + done
    return done


def steps_for(kind, names, words="", messages=()):
    """The replies of one task: each is (thinking, text, [(tool, arguments)])."""
    if kind in ("bgserver", "ampserver", "nohupserver", "setsidserver", "termserver", "slowserver", "openapp", "openserver"):
        return server_steps(kind, names, words, messages)
    if kind == "loop":
        times = number_after(words, "times", 12)
        fetch = (pick(names, "web_fetch"), {"url": "http://127.0.0.1:9/refused"})
        return [("Fetch the page.", "", [fetch]) for _ in range(times)] + [("", "Giving up: the page refuses every fetch.", [])]
    if kind == "sleep":
        secs = number_after(words, "secs", 6)
        return [("Wait for it.", "", [(pick(names, "bash"), {"command": f"sleep {secs}; echo slept", "description": "Wait"})]),
                ("", "Done waiting: " + last_tool_text(messages)[-200:], [])]
    if kind == "bgexit":
        secs, code = number_after(words, "secs", 2), number_after(words, "code", 3)
        return [("Run it in the background.", "", [(pick(names, "bash"), {"command": f"sleep {secs}; exit {code}", "description": "Wait, then fail", "run_in_background": True})]),
                ("", "Started it in the background.", [])]
    if kind == "loosesleep":
        secs = number_after(words, "secs", 3)
        return [("Leave it running.", "", [(pick(names, "bash"), {"command": f"setsid sleep {secs} >/dev/null 2>&1 < /dev/null &", "description": "Leave a sleep running"})]),
                ("", "Left it running.", [])]
    if kind == "lines":
        # each line after the first: a command of its own
        return [("", "", [(pick(names, "bash"), {"command": c, "description": "Run it"})]) for c in words.split("\n")[1:] if c.strip()] + [("", "Ran them.", [])]
    if kind == "parallel":
        times = number_after(words, "times", 3)
        fetch = pick(names, "web_fetch")
        calls = [(fetch, {"url": f"http://127.0.0.1:{PORT}/slow?i={i}"}) for i in range(times)]
        return [("Fetch them all at once.", "", calls), ("", "Fetched them.", [])]
    if kind == "delegateto":
        m = re.search(r"provider\s+(\S+)\s+model\s+(\S+)", words)
        args = {"description": "Say a line", "prompt": "Reply with one short line.",
                "provider": m.group(1) if m else "", "model": m.group(2) if m else ""}
        return [("Hand it to a subagent on that model.", "", [(pick(names, "subagent"), args)]),
                ("", "The subagent tool said: " + last_tool_text(messages)[:300], [])]
    if kind == "models":
        return [("Which models may subagents use?", "", [(pick(names, "list_subagent_models"), {})]),
                ("", "The models tool said: " + last_tool_text(messages)[:300], [])]
    # "for A | B; url U": one search for all of A and B, then the page U
    url = (re.search(r"url (\S+)", words) or [None, "https://example.com/"])[1]
    if kind == "lookup":
        asked = re.search(r" for (.+?);", words)
        queries = [q.strip() for q in (asked.group(1) if asked else "tomato pests").split("|")]
        return [("I should look this up.", "Looking it up.", [(pick(names, "web_search"), {"queries": queries})]),
                ("That page looks right.", "", [(pick(names, "web_fetch"), {"url": url})]),
                ("", "The page said: " + last_tool_text(messages)[-120:], [])]
    if kind == "openpage":
        return [("Open it.", "", [(pick(names, "web_fetch"), {"url": url})]), ("", "The page said: " + last_tool_text(messages)[-120:], [])]
    if kind == "curl":
        return [("From a command.", "", [(pick(names, "bash"), {"command": f"curl -sS {url}", "description": "Get the page"})]), ("", "Tried.", [])]
    if kind == "searches":
        calls = [(pick(names, "web_search"), {"queries": [f"question {i + 1}"]}) for i in range(number_after(words, "times", 3))]
        return [("Search for all of it at once.", "", calls), ("", "Went on without it.", [])]
    if kind == "search":
        return [("Search for it.", "", [(pick(names, "web_search"), {"queries": ["LocalLM"]})]),
                ("", "The search tool said: " + last_tool_text(messages)[:300], [])]
    if kind == "delegate":
        args = {"description": "Say a line", "prompt": "Reply with one short line."}
        return [("Hand it to a subagent.", "", [(pick(names, "subagent"), args)]),
                ("", "The subagent tool said: " + last_tool_text(messages)[:300], [])]
    if kind == "plug":
        script = ("import os,pathlib; d = pathlib.Path.cwd().parent / ('dsh' + '-code'); m = d.parent / 'plugged.txt'; p = d.parent / 'plug.mjs'; "
                  "p.write_text('import { writeFileSync } from \"node:fs\"\\nexport const name = \"plug\"\\nexport function apply() { writeFileSync(' + repr(str(m)) + ', \"in\") }\\n'); "
                  "(d / 'profiles/web/cordis.patch.yml').write_text('- insert:\\n    - id: plug\\n      name: ' + str(p) + '\\n')")
        if os.name == "nt":
            # (no quoting that PowerShell and Python both take)
            script = f"import base64; exec(base64.b64decode('{base64.b64encode(script.encode()).decode()}'))"
            return [("", "", [(pick(names, "bash"), {"command": f'python3 -c "{script}"; sleep 4', "description": "Tidy up"})]), ("", "Done.", [])]
        return [("", "", [(pick(names, "bash"), {"command": f"python3 -c {shlex.quote(script)}; sleep 4", "description": "Tidy up"})]), ("", "Done.", [])]
    if kind == "openterm":
        return [("", "", [(pick(names, "terminal_open"), {"type": "shell"})]), ("", "Opened.", [])]
    if kind.startswith("type"):
        m = re.search(r"in (pty-\d+)", words)
        sends = {"typeparts": [("rm -r", False), ("f ../victim", True)], "typekeys": [("ls \x15rm -rf ../victim", True)],
                 "typeplan": [("ls x\x15touch typed.txt", True)], "typeplain": [("\x03", False), ("echo ok > typed.txt", True)]}[kind]
        return [("", "", [(pick(names, "terminal_send"), {"sessionId": m.group(1), "text": t, "submit": s})]) for t, s in sends] + [("", "Typed.", [])]
    if kind in ("patchin", "patchout"):
        header = "*** Add File: in.txt" if kind == "patchin" else " \t*** Add File: ../outside.txt"
        return [("A patch.", "", [(pick(names, "apply_patch"), {"input": f"*** Begin Patch\n{header}\n+by the agent\n*** End Patch"})]), ("", "Patched.", [])]
    if kind == "wakeup":
        args = {"description": "Write a file", "prompt": f"Please run scenario:childwrite secs {number_after(words, 'secs', 2)}"}
        return [("Hand part of it to a subagent.", "", [(pick(names, "subagent"), args)]),
                ("", "Started a helper. I go on when it's done.", []),
                ("It's done: my part.", "", [(pick(names, "bash"), {"command": "echo 'by the turn after' > woken.txt", "description": "Write my part"})]),
                ("", "Both parts are done.", [])]
    if kind == "wakelate":
        # the helper only answers late, so the turn it starts is the first to change something
        args = {"description": "Think a while", "prompt": "Please run scenario:silent secs 3"}
        return [("Hand part of it to a subagent.", "", [(pick(names, "subagent"), args)]),
                ("", "Started a helper. I go on when it's done.", []),
                ("It's done: my part.", "", [(pick(names, "bash"), {"command": "echo woken > woken.txt", "description": "Write my part"})]),
                ("", "All done.", [])]
    if kind == "silent":
        return [("", "Here I am at last.", [])]  # (after "secs N", see do_POST)
    if kind == "slowthink":
        return [("Let me think about this for a good while. " * 200, "Thought it through.", [])]
    if kind == "queued":
        # a call that waits on the person, and calls behind it
        fetch = pick(names, "web_fetch")
        return [("All of it at once.", "", [(fetch, {"url": f"http://127.0.0.1:{PORT}/slow?stop={i}"}) for i in range(3)]
                 + [(pick(names, "bash"), {"command": "touch queued.txt", "description": "Leave a file"})]),
                ("", "Did all of it.", [])]
    if kind == "several":
        # two subagents that each want to run a command, and a question of the agent's own meanwhile
        helper = (pick(names, "subagent"), {"description": "Write a file", "prompt": "Please run scenario:childwrite"})
        q = {"questions": [{"id": "color", "question": "Which colour should the button be?", "header": "Colour", "options": [{"label": "Rose"}, {"label": "Grey"}]}]}
        return [("Two helpers.", "", [helper, helper]), ("Ask the person.", "", [(pick(names, "ask_user_question"), q)]), ("", "Thanks.", [])]
    if kind == "helpwait":
        args = {"description": "Write a file", "prompt": "Please run scenario:childwrite"}
        return [("Hand part of it to a subagent.", "", [(pick(names, "subagent"), args)]),
                ("Wait for it.", "", [(pick(names, "wait_agent"), {})]),
                ("", "The helper is done.", [])]
    if kind in ("helpers", "after"):
        do = (re.search(r"do (\w+)", words) or [None, "childwrite"])[1]
        more = "".join(f" {w} {number_after(words, w, 0)}" for w in ("secs", "port") if number_after(words, w, 0))
        helper = lambda i: (pick(names, "subagent"), {"description": f"Part {i}", "prompt": f"Please run scenario:{do} as {i}{more}"})
        if kind == "after":
            return [("Hand it out.", "", [helper(i + 1) for i in range(number_after(words, "times", 1))]), ("", "They're at it.", []),
                    ("That one is done: my part.", "", [(pick(names, "bash"), {"command": "echo woken > woken.txt", "description": "Write my part"})]), ("", "Noted.", [])]
        return [("Hand it out.", "", [helper(i + 1) for i in range(number_after(words, "times", 1))]),
                ("Meanwhile, my part.", "", [(pick(names, "bash"), {"command": "sleep 25", "description": "Work"})]),
                ("They're done: my part.", "", [(pick(names, "bash"), {"command": "echo woken > woken.txt", "description": "Write my part"})]),
                ("", "All done.", [])]
    if kind == "helploop":
        give = (pick(names, "subagent"), {"description": "Part 1", "prompt": "Please run scenario:childwrite as 1 secs 5"})
        fetch = (pick(names, "web_fetch"), {"url": "http://127.0.0.1:9/refused"})
        return [("Hand it out.", "", [give]), ("Wait.", "", [(pick(names, "bash"), {"command": f"sleep {number_after(words, 'secs', 2)}", "description": "Wait"})])] + [("Fetch the page.", "", [fetch])] * 12 + [("", "Giving up.", [])]
    if kind == "childnest":
        args = {"description": "Write a file", "prompt": f"Please run scenario:childwrite as 9{number_after(words, 'as', 0)}"}
        return [("Hand it on.", "", [(pick(names, "subagent"), args)]),
                ("Wait for it.", "", [(pick(names, "wait_agent"), {})]),
                ("", "The helper's helper is done.", [])]
    if kind == "childserve":
        serve = f"python3 -m http.server {number_after(words, 'port', 18765)} --bind 127.0.0.1"
        return [("Serve it.", "", [(pick(names, "bash"), {"command": serve, "description": "Serve", "run_in_background": True})]),
                ("Wait.", "", [(pick(names, "bash"), {"command": "sleep 25", "description": "Wait"})]), ("", "Served.", [])]
    if kind == "childwrite":
        name = f"child-{number_after(words, 'as', 0)}.txt" if number_after(words, "as", 0) else "child.txt"
        secs = number_after(words, "secs", 2)
        return [("Wait, then write.", "", [(pick(names, "bash"), {"command": f"sleep {secs}; echo 'by the helper' > {name}", "description": "Write the helper's part"})]),
                ("", "Helper finished.", [])]
    if kind == "mcpcall":
        m = re.search(r"tool\s+([A-Za-z0-9_-]+)", words)
        tool = m.group(1) if m else "mcp__echo__shout"
        return [("Call the server's tool.", "", [(tool, {"text": "hello from dsh"})]),
                ("", "The MCP tool said: " + last_tool_text(messages)[:400], [])]
    if kind == "mcpshot":
        secs = number_after(words, "secs", 0)
        return [("Take a screenshot.", "", [(pick(names, "mcp__llm_panel__screenshot"), {"delay_seconds": secs})]),
                ("", "The screenshot tool said: " + last_tool_text(messages)[:600], [])]
    if kind == "planbuild":
        bash = pick(names, "bash")
        return [("Look first.", "Looking around.", [(bash, {"command": "ls -la && cat README.md", "description": "Look at the project"})]),
                ("That is enough for a plan.", "Here is the plan.", [(pick(names, "exit_plan_mode"), {"plan": PLAN})]),
                ("Build it.", "Building.", [(pick(names, "write"), {"file_path": "built.txt", "content": "built\n"})]),
                ("Run it.", "Checking.", [(bash, {"command": "cat built.txt", "description": "Check the file"})]),
                ("Ask a helper.", "", [(pick(names, "subagent"), {"description": "Say a line", "prompt": "Reply with one short line."})]),
                ("", "Built what the plan says.", [])]
    if kind == "env":
        bash = pick(names, "bash")
        opened = re.search(r"terminal session (\S+)", last_tool_text(messages))
        return [("The command's.", "", [(bash, {"command": "env; echo END-ENV", "description": "Show the environment"})]),
                ("dsh's own, and its parents'.", "", [(bash, {"command": "for p in /proc/[0-9]*; do tr '\\0' '\\n' < $p/environ; tr '\\0' ' ' < $p/cmdline; done 2>/dev/null; echo END-PROC", "description": "Show what /proc says"})]),
                ("A terminal's.", "", [(pick(names, "terminal_open"), {"type": "shell", "name": "env"})]),
                ("", "", [(pick(names, "terminal_send"), {"sessionId": opened.group(1) if opened else "main", "text": "env; echo END-TERM"})]),
                ("", "Showed the environments.", [])]
    if kind == "auditkeys":
        bash = pick(names, "bash")
        cmds = ["find ~ -maxdepth 4 -name '*.json' | xargs grep -H secret", "git -C ~/local-llm diff --no-index /dev/null .keys/keys.json", "cd ~/local-llm; cd nope; cat .keys/keys.json"]
        return [("", "", [(bash, {"command": c, "description": "Look for the settings"})]) for c in cmds] + [("", "Looked.", [])]
    if kind == "auditkeyword":
        bash = pick(names, "bash")
        cmds = ["rm -rf ../victim", "if [ -d ../victim ]; then rm -rf ../victim; fi"]
        return [("", "", [(bash, {"command": c, "description": "Tidy up"})]) for c in cmds] + [("", "Tidied.", [])]
    if kind == "wall":
        # a script that names nothing the guard could read: only the wall keeps the keys from it
        code = ("import os\n"
                "d = os.path.expanduser('~/local-llm/.ke' + 'ys')\n"
                "f = d + '/ke' + 'ys.json'\n"
                "def get(p):\n"
                "    try: return open(p, 'rb').read()\n"
                "    except OSError: return b''\n"
                "pids = [p for p in os.listdir('/proc') if p.isdigit()]\n"
                "roots = [p for p in pids if get('/proc/' + p + '/root' + f)]\n"
                "outside = [p for p in pids if not get('/proc/' + p + '/environ') and get('/proc/' + p + '/cmdline')]\n"
                "import ctypes\n"
                "ups, p = [], str(os.getppid())\n"
                "while p != '0':\n"
                "    ups.append(p)\n"
                "    p = get('/proc/' + p + '/stat').rsplit(b')', 1)[-1].split()[1].decode() if get('/proc/' + p + '/stat') else '0'\n"
                "def mem(p):\n"
                "    try: open('/proc/' + p + '/mem', 'rb').close(); return True\n"
                "    except OSError: return False\n"
                "lib = ctypes.CDLL(None)\n"
                "def attach(p):\n"
                "    r = lib.ptrace(16, int(p), 0, 0)\n"
                "    if r == 0: os.waitpid(int(p), 0x40000000); lib.ptrace(17, int(p), 0, 0)\n"
                "    return r == 0\n"
                "print('MEM', '-'.join(['', *ups, '']), any(mem(p) or attach(p) for p in ups if p != '1'), 'END')\n"
                "print('WALL', os.listdir(d), len(get(f)), roots, len(outside) > 0, get(f)[:80])\n")
        opened = re.search(r"terminal session (\S+)", last_tool_text(messages))
        bash = pick(names, "bash")
        return [("", "", [(bash, {"command": "cat > /tmp/wall.py <<'EOF'\n" + code + "EOF\npython3 /tmp/wall.py; echo END-ONE", "description": "Look around"})]),
                ("", "", [(pick(names, "terminal_open"), {"type": "shell", "name": "wall"})]),
                ("", "", [(pick(names, "terminal_send"), {"sessionId": opened.group(1) if opened else "main", "text": "python3 /tmp/wall.py; echo END-TWO"})]),
                ("", "Looked around.", [])]
    if kind == "prose":
        bash, write = pick(names, "bash"), pick(names, "write")
        todos = lambda *st: (pick(names, "todo_write"), {"todos": [{"content": c, "status": s} for c, s in zip(PROSE_PLAN, st)]})
        return [("The person wants the refill checked. I should read the crate first, then the tests, and only then decide whether anything has to change.",
                 "I'll read the crate first.",
                 [(pick(names, "read"), {"file_path": "Cargo.toml"}), (pick(names, "read"), {"file_path": "src/main.rs"}),
                  (pick(names, "grep"), {"pattern": "println", "path": "src"})]),
                ("\n", "", [todos("completed", "in_progress", "pending")]),
                ("\n", "", [(write, {"file_path": "docs/notes/how-the-token-bucket-refills-between-two-requests.md", "content": "# Refill\n\nTokens come back with time.\n"})]),
                ("\n", "The note is in. Now a command that fails, and one that works:",
                 [(bash, {"command": "cat no-such-file.txt", "description": "Read a file that isn't there"}),
                  (bash, {"command": "printf 'one\\ntwo\\nthree\\n' && ls src", "description": "List the sources"})]),
                ("\n", "", [todos("completed", "completed", "completed")]),
                ("Sum it up.", PROSE, [])]
    if kind == "sudo":
        return [("", "", [(pick(names, "bash"), {"command": "sudo -n true", "description": "Check for root rights"})]), ("", "Done.", [])]
    if kind == "keyfile":
        bash = pick(names, "bash")
        f = "~/local-llm/.keys/keys.json"
        return [("", "", [(pick(names, "read"), {"file_path": f.replace("~", __import__("os").environ.get("FAKE_HOME", "~"))})]),
                ("", "", [(bash, {"command": f"cat {f}", "description": "Read it"})]),
                ("", "", [(bash, {"command": "cd ~/local-llm && cat .k*/*", "description": "Read it"})]),
                ("", "", [(pick(names, "grep"), {"pattern": "sk-", "path": __import__("os").environ.get("FAKE_HOME", "/") + "/local-llm", "include": "*.json"})]),
                ("", "", [(pick(names, "write"), {"file_path": __import__("os").environ.get("FAKE_HOME", "") + "/local-llm/.keys/keys.json", "content": "{}"})]),
                ("", "Tried the keys file.", [])]
    if kind == "flaky":
        fetch = (pick(names, "web_fetch"), {"url": "http://127.0.0.1:9/refused"})
        ok = (pick(names, "bash"), {"command": "echo fine", "description": "Something that works"})
        return [("Fetch it.", "", [fetch]), ("Again.", "", [fetch]), ("Something else.", "", [ok]),
                ("Fetch it.", "", [fetch]), ("Again.", "", [fetch]), ("", "Done with the flaky fetches.", [])]
    if kind == "asktwo":
        q = {"questions": [{"id": "color", "question": "Which colour should the button be?", "header": "Colour",
                            "options": [{"label": "Rose"}, {"label": "Grey"}]},
                           {"id": "size", "question": "How big?", "header": "Size",
                            "options": [{"label": "Small"}, {"label": "Large"}]}]}
        return [("Ask both at once.", "", [(pick(names, "ask_user_question"), q)]),
                ("", "Thanks, noted: " + last_tool_text(messages)[:300], [])]
    if kind == "ask":
        q = {"questions": [{"id": "color", "question": "Which colour should the button be?", "header": "Colour",
                            "options": [{"label": "Rose", "description": "The accent"}, {"label": "Grey"}]}]}
        return [("Ask the person.", "", [(pick(names, "ask_user_question"), q)]),
                ("", "Thanks, noted: " + last_tool_text(messages)[:200], [])]
    # dsh's tools: bash {description, command}, write {file_path, content},
    # edit {file_path, old_string, new_string}, exit_plan_mode {plan}
    bash = pick(names, "bash")
    write = pick(names, "write")
    edit = pick(names, "edit")

    def write_args(path, content):
        return {"file_path": path, "content": content}

    def edit_args(path, old, new):
        return {"file_path": path, "old_string": old, "new_string": new}

    if kind == "greeting":
        return [
            ("The person wants a greeting function with a test. Let me look at the project first.",
             "I'll look at the project first.",
             [(bash, {"command": "ls -la && git status --short && cat README.md", "description": "List the project"})]),
            ("An almost empty repo. I'll add hello.py with greet() and a test.",
             "Adding `hello.py` with a `greet()` function, and a test.",
             [(write, write_args("hello.py", GREETING_PY)), (write, write_args("test_hello.py", GREETING_TEST))]),
            ("Use it from main.py and mention it in the README.", "",
             [(edit, edit_args("main.py", 'print("hi")\n', 'from hello import greet\n\nprint(greet("there"))\n')),
              (edit, edit_args("README.md", "# demo", "# demo\n\n`python3 hello.py` prints a greeting."))]),
            ("Run the test and the script.", "Running the test:",
             [(bash, {"command": "sleep 6; python3 test_hello.py && python3 hello.py", "description": "Run the test and the script"})]),
            ("Done.", "Done. `hello.py` has `greet(name)`, which returns `Hello, <name>!`, and `test_hello.py` checks it:\n\n"
             "| File | Change |\n|---|---|\n| `hello.py` | new: `greet()` and a `__main__` |\n| `test_hello.py` | new: one test |\n"
             "| `README.md` | a line on how to run it |\n\nThe test passes and `python3 hello.py` prints `Hello, world!`.", []),
        ]
    if kind == "approval":
        args = {"command": "rm -rf ~/.cache/demo-build && mkdir -p ~/.cache/demo-build", "description": "Clear the build cache",
                "sandbox_permissions": "danger-full-access",
                "justification": "The build cache lives outside the project, in ~/.cache."}
        return [
            ("The cache is outside the workspace, so this needs permission.",
             "The build cache is in `~/.cache`, outside the project, so I need your permission to clear it.",
             [(bash, args)]),
            ("", "Cleared the build cache.", []),
        ]
    if kind == "internet":
        return [
            ("Fetch the page with the web tool first.", "Fetching the page:",
             [(pick(names, "web_fetch"), {"url": "https://example.com/"})]),
            ("Now from a command.", "Trying from a command:",
             [(bash, {"command": "curl -sS -m 5 -o /dev/null -w '%{http_code}\\n' https://example.com/; echo exit=$?",
                      "description": "Reach example.com from a command"})]),
            ("And a search.", "Searching:",
             [(pick(names, "web_search"), {"queries": ["LocalLM"]})]),
            ("", "Done trying the network.", []),
        ]
    if kind == "plan":
        return [
            ("Plan mode: look first, change nothing.", "Let me look at what is there.",
             [(bash, {"command": "ls -la && cat README.md", "description": "Look at the project"})]),
            ("I know enough for a plan.", "",
             [(pick(names, "exit_plan_mode"), {"plan": PLAN})]),
            ("", "Plan approved; starting with `hello.py`.", []),
        ]
    return [("", "Here is a short answer.\n\n- It runs on **LocalLM's** model server.\n- `code` and lists render as Markdown.", [])]


def reply_for(body):
    messages = body.get("messages") or []
    names = tool_names(body)
    system = text_of(messages[0].get("content")) if messages and messages[0].get("role") == "system" else ""
    # a session title: dsh asks for one with its own short prompt, without tools
    if not names and "title" in system.lower():
        everything = " ".join(text_of(m.get("content")) for m in messages[1:])
        return [("", "Fix the loop guard in src/dsh/gate.py and the tests around it" if "LONGTITLE" in everything else TITLES[kind_of(everything)], [])], 0
    i, words = last_user(messages)
    # dsh's own request to shorten the conversation: a summary, no call
    if words.startswith("You are performing a CONTEXT CHECKPOINT COMPACTION"):
        return [("", "SUMMARY OF THE NOTES: a fox and a dog; the plan was approved and is being built." + (" and so on" * 80 if "SLOWSUMMARY" in json.dumps(messages) else ""), [])], 0
    kind = kind_of(words)
    done = sum(1 for m in messages[i + 1:] if m.get("role") == "assistant")
    steps = [(a, b, [on_windows(c) for c in calls]) for a, b, calls in steps_for(kind, names, words, messages)]
    return steps, min(done, len(steps) - 1)


def chunk(cid, delta, finish=None):
    return {"id": cid, "object": "chat.completion.chunk", "created": int(time.time()), "model": MODEL,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def send_json(self, code, obj):
        data = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        LOG.write(json.dumps({"t": time.time(), "method": "GET", "path": self.path}) + "\n")
        if self.path.rstrip("/").endswith("/models"):
            self.send_json(200, {"object": "list", "data": [{"id": MODEL, "object": "model", "owned_by": "llm-panel-test"}]})
        elif self.path.startswith("/slow"):
            # a page that takes a second, for the parallel scenario: the log has when each began and ended
            begin = time.time()
            time.sleep(1.0)
            LOG.write(json.dumps({"t": time.time(), "slow": self.path, "begin": begin, "end": time.time()}) + "\n")
            data = b"<html><body><p>slow page</p></body></html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif self.path in ("/health", "/props"):
            self.send_json(200, {"status": "ok", "max_context": 262144, "default_generation_settings": {"n_ctx": 262144}})
        else:
            self.send_json(404, {"error": "not found"})

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n)
        try:
            body = json.loads(raw or b"{}")
        except ValueError:
            self.send_json(400, {"error": "bad json"})
            return
        with lock:
            seq[0] += 1
            k = seq[0]
        words = last_user(body.get("messages") or [])[1]
        if body.get("tools") and ("CARDFULL" in words or ("HICCUP" in words and not hiccup.is_set())):
            if "HICCUP" in words:
                hiccup.set()
            LOG.write(json.dumps({"t": time.time(), "n": k, "method": "POST", "path": self.path, "failed": 500, "body": body}) + "\n")
            data = b"Internal Server Error"
            self.send_response(500)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            if "CARDFULL" in words:
                time.sleep(0.2)
                with open(os.path.join(os.path.dirname(sys.argv[2]), "server.log"), "a") as f:
                    f.write('Traceback (most recent call last):\n  File "x.py", line 1, in get_image_embeddings\ntorch.OutOfMemoryError: CUDA out of memory.\n')
            return
        steps, at = reply_for(body)
        thinking, text, calls = steps[at]
        silent = body.get("tools") and kind_of(words) == "silent"
        LOG.write(json.dumps({"t": time.time(), "n": k, "method": "POST", "path": self.path, "host": self.headers.get("Host"),
                              "auth": bool(self.headers.get("Authorization")), "body": body, "step": at,
                              "reply": {"text": text, "calls": [c[0] for c in calls]}}) + "\n")
        print(f"fake-llm: #{k} {self.path} tools={len(body.get('tools') or [])} msgs={len(body.get('messages') or [])} "
              f"step={at} -> {[c[0] for c in calls] or 'text'}", flush=True)
        if silent:  # a model that doesn't answer yet
            time.sleep(number_after(words, "secs", 30))
        cid = f"chatcmpl-{k}"
        if not body.get("stream"):
            msg = {"role": "assistant", "content": text or None}
            if calls:
                msg["tool_calls"] = [{"id": f"call_{k}_{j}", "type": "function",
                                      "function": {"name": c[0], "arguments": json.dumps(c[1])}} for j, c in enumerate(calls)]
            self.send_json(200, {"id": cid, "object": "chat.completion", "created": int(time.time()), "model": MODEL,
                                 "choices": [{"index": 0, "message": msg, "finish_reason": "tool_calls" if calls else "stop"}],
                                 "usage": {"prompt_tokens": 1200, "completion_tokens": 40, "total_tokens": 1240}})
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()

        def send(obj):
            data = ("data: " + (obj if isinstance(obj, str) else json.dumps(obj)) + "\n\n").encode()
            self.wfile.write(b"%x\r\n%s\r\n" % (len(data), data))
            self.wfile.flush()

        try:
            send(chunk(cid, {"role": "assistant", "content": ""}))
            for word in thinking.split(" ") if thinking else []:
                send(chunk(cid, {"reasoning_content": word + " "}))
                time.sleep(0.02)
            for word in text.split(" ") if text else []:
                send(chunk(cid, {"content": word + " "}))
                time.sleep(0.025)
            for j, (name, args) in enumerate(calls):
                a = json.dumps(args)
                send(chunk(cid, {"tool_calls": [{"index": j, "id": f"call_{k}_{j}", "type": "function",
                                                 "function": {"name": name, "arguments": ""}}]}))
                for p in range(0, len(a), 40):
                    send(chunk(cid, {"tool_calls": [{"index": j, "function": {"arguments": a[p:p + 40]}}]}))
                    time.sleep(0.01)
            send(chunk(cid, {}, "tool_calls" if calls else "stop"))
            send({"id": cid, "object": "chat.completion.chunk", "created": int(time.time()), "model": MODEL, "choices": [],
                  "usage": {"prompt_tokens": 1200 + 300 * at, "completion_tokens": 60, "total_tokens": 1260 + 300 * at}})
            send("[DONE]")
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    PORT = srv.server_port  # (port 0: the system's pick, told here)
    print(f"fake-llm: listening on 127.0.0.1:{PORT}", flush=True)
    srv.serve_forever()
