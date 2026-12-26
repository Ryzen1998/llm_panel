#!/usr/bin/env python3
"""Test only: runs scenarios of qt/kit/win/ on the built window without a compositor's help, for the
Windows build machine (.github/workflows/qt-windows.yml): each on a test home of its own, driven by
the app's own steps (TestSteps.qml) over stdin, its pictures from the window's own grab. It also runs on Linux
with QT_QPA_PLATFORM=offscreen.

usage: win_drive.py APP OUT SCENARIO ...     (OUT gets the pictures and a log for each scenario)

Lines (# comments), as drive.py has them:
  start [NAME=VALUE ...]   starts the app and waits for its first frame
  app STEP | do STEP       a step; "do" waits until it's done
  mark NAME                waits until every step before it is done
  says TEXT                a line since the last mark must hold TEXT (10 s)
  waitfor TEXT [S]         waits for a line with TEXT
  try STEP                 a step that may fail (its picture is the answer)
  run ARGS                 the app itself with ARGS, to its end (--demo-data)
  mkdir PATH | write PATH TEXT
  put FROM|TO              the files of the folder FROM into TO, in place of any there
  quit                     asks it to quit and waits
  saved WORDS              after a quit: one chat on the disk has a message with WORDS, and the reply so far
  SHOTS, HOMEDIR, QTKIT: the pictures' folder, the test home, qt/kit. SKIPWIN at a line's start: not on Windows.
The run fails if a scenario does; the others go on.
"""
import json, os, pathlib, queue, shlex, shutil, subprocess, sys, tempfile, threading, time

APP, OUT = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve()
KIT = pathlib.Path(__file__).resolve().parent
WIN = os.name == "nt"
OUT.mkdir(parents=True, exist_ok=True)


class Failed(Exception):
    pass


class Run:
    def __init__(self, name):
        self.name, self.app, self.lines, self.seen, self.since, self.marks = name, None, queue.Queue(), [], 0, 0
        # (a user's folder with a space and an umlaut, as many are)
        self.home = pathlib.Path(tempfile.mkdtemp(prefix="lp-")) / "Zoë Test"
        self.home.mkdir()
        self.log = open(OUT / f"{name}.log", "w", encoding="utf-8")
        self.t0 = time.monotonic()

    def say(self, *a):
        line = "%8.2f %s" % (time.monotonic() - self.t0, " ".join(map(str, a)))
        print(f"[{self.name}] {line}".encode("ascii", "replace").decode(), flush=True)
        self.log.write(line + "\n")
        self.log.flush()

    def env(self, extra):
        e = {k: v for k, v in os.environ.items() if not k.startswith("LLM_PANEL_")}
        run = self.home / "run"
        run.mkdir(exist_ok=True)
        e.update(HOME=str(self.home), LLM_PANEL_QT_FAKE="1", LLM_PANEL_QT_STEPS="wait:1", LLM_PANEL_SOCK=str(run / "w.sock"), LLM_PANEL_DAEMON_SOCK=str(run / "d.sock"),
                 QT_FORCE_STDERR_LOGGING="1")
        # programs' settings go into the test home too
        e.update(XDG_RUNTIME_DIR=str(run), XDG_DATA_HOME=str(self.home / "data"), XDG_CONFIG_HOME=str(self.home / "config"), XDG_CACHE_HOME=str(self.home / "cache"))
        e.update(kv.split("=", 1) for kv in extra)
        return e

    def start(self, extra):
        self.since = len(self.seen)
        self.app = subprocess.Popen([APP], env=self.env(extra), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

        def read(p):
            for b in p.stdout:
                self.lines.put(b.decode("utf-8", "replace").rstrip())
            self.lines.put(None)
        threading.Thread(target=read, args=(self.app,), daemon=True).start()
        self.until("qt: first-frame", 90)

    def until(self, text, s):
        end = time.monotonic() + s
        while True:
            if any(text in l for l in self.seen[self.since:]):
                return
            try:
                l = self.lines.get(timeout=max(0.01, end - time.monotonic()))
            except queue.Empty:
                raise Failed(f"no line with {text!r} within {s} s") from None
            if l is None:
                raise Failed(f"the app ended (exit {self.app.wait()}) before {text!r}")
            self.seen.append(l)
            self.say(l)

    def stuck(self):
        """What it said last, and where each of its threads is (Windows' own debugger, if it's there)."""
        time.sleep(1)
        while not self.lines.empty():
            l = self.lines.get()
            if l is not None:
                self.say(l)
        cdb = pathlib.Path(os.environ.get("ProgramFiles(x86)", "")) / "Windows Kits" / "10" / "Debuggers" / "x64" / "cdb.exe"
        if not WIN or not cdb.is_file():
            return self.say("(no debugger here: its threads aren't shown)" if WIN else "")
        r = subprocess.run([cdb, "-pv", "-p", str(self.app.pid), "-y", "srv*" + tempfile.gettempdir() + "*https://msdl.microsoft.com/download/symbols", "-c", "~*kc 30; qd"],
                           capture_output=True, timeout=180)
        for l in r.stdout.decode("utf-8", "replace").splitlines():
            if l.strip() and not l.startswith(("ModLoad", "****")):
                self.say("  |", l[:160])

    def step(self, s):
        try:
            self.app.stdin.write((s + "\n").encode())
            self.app.stdin.flush()
        except OSError as e:
            raise Failed(f"the app doesn't take steps any more: {e}") from None

    def mark(self):
        self.marks += 1
        self.step(f"log:MARK{self.marks}.")
        self.until(f"MARK{self.marks}.", 150)

    def line(self, line):
        cmd, _, arg = line.partition(" ")
        if cmd == "SKIPWIN":
            return None if WIN else self.line(arg)
        if cmd == "start":
            self.start(shlex.split(arg))
        elif cmd == "app":
            self.step(arg)
            if arg.startswith("shot:"):
                self.step("garbled")
        elif cmd == "do":
            self.step(arg)
            if arg.startswith("shot:"):
                self.step("garbled")
            self.mark()
        elif cmd == "try":
            self.step(arg)
        elif cmd == "mark":
            self.mark()
            self.since = len(self.seen)
        elif cmd == "says":
            self.step("wait:1")
            self.until(arg, 10)
        elif cmd == "waitfor":
            text, _, s = arg.rpartition(" ")
            self.until(text, float(s)) if text and s.isdigit() else self.until(arg, 60)
        elif cmd == "run":
            p = subprocess.run([APP, *arg.split()], env={**self.env([]), "LLM_PANEL_QT_DEMO": "1"}, capture_output=True, timeout=120)
            self.say("run", arg, "exit", p.returncode, p.stdout.decode("utf-8", "replace").strip(), p.stderr.decode("utf-8", "replace").strip())
            if p.returncode:
                raise Failed(f"{arg} failed")
        elif cmd == "mkdir":
            pathlib.Path(arg).mkdir(parents=True, exist_ok=True)
        elif cmd == "put":
            a, b = map(pathlib.Path, arg.split("|"))
            for f in (f for f in a.rglob("*") if f.is_file()):
                to = b / f.relative_to(a)
                to.parent.mkdir(parents=True, exist_ok=True)
                if to.exists():
                    # (renamed, not written over: it may be a hard link to the app itself)
                    to.rename(to.with_name(to.name + ".before"))
                shutil.copy2(f, to)
        elif cmd == "write":
            path, _, text = arg.partition("|")
            pathlib.Path(path).parent.mkdir(parents=True, exist_ok=True)
            pathlib.Path(path).write_text(text.replace("\\n", "\n"), encoding="utf-8")
        elif cmd == "saved":
            # a chat on the disk with these words of the user's, and with what the reply had said so far
            chats = [json.loads(p.read_text(encoding="utf-8")) for p in (self.home / "local-llm" / "chats").glob("*.json")]
            mine = [c["messages"] for c in chats if any(arg in str(m.get("content")) for m in c.get("messages", []))]
            if len(mine) != 1 or len(mine[0]) < 2 or not str(mine[0][-1].get("content")).strip():
                raise Failed(f"no saved reply to {arg!r}: {mine}")
            self.say("saved:", str(mine[0][-1]["content"])[:80])
        elif cmd == "quit":
            self.step("quit")
            try:
                code = self.app.wait(40)
            except subprocess.TimeoutExpired:
                self.stuck()
                raise Failed("it didn't quit within 40 s") from None
            self.say("quit: exit", code)
            self.app = None
            if code:
                raise Failed(f"it quit with {code}")
        else:
            raise Failed(f"unknown line: {line}")

    def go(self, text):
        try:
            for line in text.splitlines():
                line = line.strip()
                if line and not line.startswith("#"):
                    self.line(line.replace("SHOTS", OUT.as_posix()).replace("HOMEDIR", self.home.as_posix()).replace("QTKIT", KIT.as_posix()))
            # a state that never came (the app only logs it)
            late = [l for l in self.seen if "(waited for " in l]
            if late:
                raise Failed(" ".join(late))
            # words read in the wrong encoding, in any of the pictures (the kit's own test texts hold none)
            wrong = [l for l in self.seen if "garbled " in l and "garbled 0" not in l]
            if wrong:
                raise Failed("garbled words: " + " ".join(sorted(set(wrong))))
            return True
        except Failed as e:
            self.say("FAILED:", e)
            return False
        except Exception as e:
            self.say("FAILED:", type(e).__name__, e)
            return False
        finally:
            if self.app and self.app.poll() is None:
                self.app.kill()  # (the one started here)
                self.app.wait()
            self.log.close()


bad = []
for f in sys.argv[3:]:
    p = pathlib.Path(f)
    r = Run(p.stem)
    if not r.go(p.read_text(encoding="utf-8")):
        bad.append(p.stem)
    warns = [l for l in r.seen if "qt: " not in l and any(w in l for w in ("qrc:", "TypeError", "ReferenceError", "Binding loop"))]
    for w in warns[:10]:
        print(f"[{p.stem}] QML warns: {w}".encode("ascii", "replace").decode())
print("failed:", ", ".join(bad) if bad else "none")
sys.exit(1 if bad else 0)
