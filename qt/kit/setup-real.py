#!/usr/bin/env python3
"""Test only, private display: setup from an empty home to a first chat, with LocalLM's own code doing all of it.

    T=<test folder> python3 -I qt/kit/setup-real.py glimmer | qwen | both     # start qt/kit/up.sh first

glimmer   Muse Glimmer and the coding agent; LocalLM is killed in the middle and started again; then Start, a chat,
          and a message on the Code screen (the real dsh, when NPM_CACHE names an npm cache's _cacache that holds its
          packages; a made-up one that isn't started otherwise)
qwen      Qwen4 alone, a chat, then the agent from the Code screen's own Install
both      both models, stopped in Glimmer's build and carried on; Qwen4 is in use, and Glimmer takes over when picked

What it fetches comes from tests/glimmer/sources.py on this wall's own loopback, and the engines are stand-ins
(tests/glimmer/stand_in.py). Everything runs in one wall: no GPU, a process list and a network of its own (8080 and
8099 in there are the test's; no model server of the owner's can be seen or reached), and the real home read-only but
for the test folder and design-shots/. Shots go to design-shots/setup-real/. Exits 1 on a check that doesn't hold.
"""
import json, os, pathlib, shutil, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "apps"))
T = pathlib.Path(os.environ.get("T") or REPO / "target" / "qt-test").resolve()
REAL = pathlib.Path(os.path.expanduser("~"))
SHOTS = REPO / "design-shots" / "setup-real"
WHAT = sys.argv[1]

if os.environ.get("SETUP_IN_WALL") != "1":
    import nogpu
    SHOTS.mkdir(parents=True, exist_ok=True)
    wall = nogpu.wrap()[:-1] + ["--ro-bind", str(REAL), str(REAL), "--bind", str(T), str(T), "--bind", str(SHOTS), str(SHOTS),
                                "--unshare-pid", "--proc", "/proc", "--unshare-net", "--"]
    uv = subprocess.run(["uv", "python", "dir"], capture_output=True, text=True).stdout.strip()
    os.execvpe("bwrap", wall + [sys.executable, "-I", __file__, WHAT], {**os.environ, "SETUP_IN_WALL": "1", "T": str(T), "NO_GPU_WRAP": "1",
               "UV_PYTHONS": uv, "UV_PROGRAM": shutil.which("uv")})

import apps_drive as A  # noqa: E402  (its Proc and checks)

# (in this wall every run has the same pids: the runtime folder is named by the run)
A.RUN = pathlib.Path(f"/tmp/lps-{WHAT}")
A.LOG = open(T / "logs" / f"setup-real-{WHAT}.log", "w")
home = T / f"setup-{WHAT}"
root = home / "local-llm"
check = A.check


def env():
    e = A.env_for(home, {"PATH": f"{home}/bin:/usr/bin:/bin", "LLM_PANEL_QT_FAKE": "own", "CUDA_HOME": str(home / "cuda"),
                         "STAND_IN": WEB, "LLM_PANEL_SETUP_SOURCES": str(home / "all.json"), "UV_CACHE_DIR": str(home / "uv-cache"),
                         "UV_PYTHON_INSTALL_DIR": os.environ["UV_PYTHONS"], "UV_PYTHON_DOWNLOADS": "never"})
    for k in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"):
        e.pop(k)
    return e


class Win(A.Proc):
    prefix = "qt: "

    def __init__(self, name):
        super().__init__(name, [], env())
        check(self.waitfor("qt: first-frame", 40) is not None, f"{name}: drew its first frame")
        self.step("resize:1240x860")

    def shot(self, name):
        n = len(self.seen)
        self.step("wait:300")
        self.send(f"shot:{SHOTS / name}.png")
        self.waitfor(f"shot {SHOTS / name}.png", 20, n)

    def view(self):
        n = len(self.seen)
        self.send("setupstate")
        return json.loads((self.waitfor("setup view ", 10, n) or "setup view {}").split("setup view ", 1)[1])

    def part(self, key):
        return next((p for p in self.view().get("parts", []) if p["key"] == key), {})

    def until(self, what, f, timeout=90):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if f():
                return check(True, what)
            time.sleep(0.2)
        A.log("view", json.dumps(self.view()))
        return check(False, what)

    def choose(self, *keys):
        for k in ("qwen", "glimmer", "agent", "opencode"):
            self.step(f"setupchoose:{k}={int(k in keys)}")

    def chat(self, words, shot):
        self.step("startmodel")
        n = len(self.seen)
        self.send("serverwait:ready")
        check("server ready after" in (self.waitfor("server ready", 40, n) or ""), "the model started")
        self.step(f"send:{words}")
        self.step("waitreply")
        n = len(self.seen)
        self.send("chatstate")
        check("messages=2" in (self.waitfor("chatstate", 10, n) or ""), "a message and its reply are in the chat")
        self.shot(shot)

    def quit(self):
        self.step("stopmodel")
        self.step("serverwait:stopped")
        self.send("quit")
        check(self.wait_exit(30) == 0, f"{self.name}: quit cleanly")


def settings():
    s = json.loads((root / "panel-state.json").read_text())
    return s, [p["model"] for p in s["profiles"]]


def lines(f):
    return [json.loads(x) for x in (home / f).read_text().splitlines()] if (home / f).exists() else []


def in_the_menu():
    entry = home / ".local/share/applications/locallm.desktop"
    text = entry.read_text() if entry.exists() else ""
    icon = next((x[5:] for x in text.splitlines() if x.startswith("Icon=")), "/nowhere")
    check(pathlib.Path(icon).is_file() and "<svg" in pathlib.Path(icon).read_text(), f"the menu entry has its icon: {icon}")
    r = subprocess.run([str(home / ".local/bin/locallm"), "--version"], env=env(), capture_output=True, text=True)
    check(r.stdout.startswith("locallm "), "the locallm command is there")


def glimmer(w):
    v = w.view()
    check([p["key"] for p in v["parts"]] == ["qwen", "glimmer", "agent", "opencode"] and w.part("qwen")["on"] and not w.part("opencode")["on"], "the first choice: Qwen4 and the agent")
    w.choose("glimmer", "agent")
    (home / "build").write_text("slow")
    w.step("setupbegin")
    w.until("Glimmer is being built", lambda: "Building" in w.part("glimmer").get("detail", ""))
    w.shot("glimmer-building")
    w.p.kill()  # (a crash; a power cut)
    w.wait_exit()
    (home / "build").unlink()
    w = Win("again")
    w.step("setupwait:start")
    check(w.part("glimmer")["on"] and w.part("agent")["on"] and not w.part("qwen")["on"], "opened again it's on setup, with the same choice")
    w.step("setupbegin")
    w.step("setupwait:done")
    check(w.view()["phase"] == "done", "Glimmer and the agent are installed")
    w.shot("glimmer-done")
    in_the_menu()
    w.step("setupfinish")
    s, models = settings()
    check(models == ["glimmer-exl3-cpp/models/honkware-uncensored-sc"], f"Glimmer is the only model: {models}")
    check(not (root / "basalt").exists() and not (root / "start-server.sh").exists(), "nothing of Qwen4's is there")
    w.chat("Hello Glimmer", "glimmer-chat")
    check([x["kind"] for x in lines("starts.jsonl")] == ["glimmer"], "Glimmer's engine ran, and no other")
    if (home / "npm-cache").exists():
        (home / "proj").mkdir()
        w.step("screen:code")
        w.step(f'codeact:openProject:{{"dir":"{home}/proj"}}')
        w.step("codewait:ready")
        n = len(lines("requests.jsonl"))
        w.step("codesend:Hello from Code")
        w.step("codewait:text=Hello there.")
        asked = [x for x in lines("requests.jsonl")[n:] if x["kind"] == "glimmer"]
        check(any("Hello from Code" in json.dumps(x["body"]) for x in asked), "the agent's request went to Glimmer")
        w.step("codewait:idle")
        w.shot("glimmer-code")
    return w


def qwen(w):
    w.choose("qwen")
    w.step("setupbegin")
    w.step("setupwait:done")
    check(w.view()["phase"] == "done", "Qwen4 is installed")
    in_the_menu()
    w.step("setupfinish")
    s, models = settings()
    check(models == ["Qwen4-35B-A3B-Unbound-NVFP4.basalt"], f"Qwen4 is the only model: {models}")
    w.chat("Hello Qwen", "qwen-chat")
    check([x["kind"] for x in lines("starts.jsonl")] == ["basalt"], "Basalt ran, and no other")
    # the agent, from the Code screen
    (home / "proj").mkdir()
    w.step("screen:code")
    w.step(f'codeact:openProject:{{"dir":"{home}/proj"}}')
    w.step("codewait:down")
    w.until("the Code screen was looked at", lambda: w.view().get("phase") not in (None, "looking"))
    w.shot("qwen-code-install")
    w.step("agentinstall")
    w.until("the agent is installed", lambda: w.view()["agent"]["here"], 60)
    r = subprocess.run([str(root / "dsh/node_modules/.bin/dsh"), "--version"], env=env(), capture_output=True, text=True)
    check(r.stdout.strip() == "0.3.0-rc.2", "it's the pinned version")
    w.shot("qwen-code-after")
    return w


def both(w):
    w.choose("qwen", "glimmer")
    w.shot("both-start")
    (home / "build").write_text("slow")
    w.step("setupbegin")
    w.until("Glimmer is being built", lambda: "Building" in w.part("glimmer").get("detail", ""))
    s, models = settings()
    check("Qwen4-35B-A3B-Unbound-NVFP4.basalt" in models, "Qwen4 is there to use already")
    w.step("setupcancel")
    w.step("setupwait:error")
    w.shot("both-stopped")
    (home / "build").unlink()
    check(w.part("qwen")["state"] in ("done", "already") and w.part("glimmer")["on"], "stopped: Qwen4 stays done, Glimmer stays chosen")
    w.step("setupbegin")
    w.step("setupwait:done")
    w.shot("both-done")
    w.step("setupfinish")
    s, models = settings()
    check(len(models) == 2 and s["profiles"][s["active_profile"]]["model"].startswith("Qwen4"), f"both are there and Qwen4 is in use: {models}")
    w.chat("Hello Qwen", "both-chat")
    w.step("settings:model")
    w.shot("both-settings")
    w.step("settingsclose")
    w.step(f"profile:{next(i for i, m in enumerate(models) if 'glimmer' in m)}")
    w.until("Glimmer took over", lambda: [x["kind"] for x in lines("starts.jsonl")] == ["basalt", "glimmer"] or w.send("startmodel"), 30)
    w.step("serverwait:ready")
    return w


subprocess.run(["rm", "-rf", str(home), str(A.RUN)], check=True)
A.RUN.mkdir(mode=0o700)
home.mkdir()
if WHAT == "glimmer" and os.environ.get("NPM_CACHE"):
    (home / "npm-cache").symlink_to(pathlib.Path(os.environ["NPM_CACHE"]).resolve())
subprocess.run([sys.executable, "-B", str(REPO / "tests/glimmer/stand_in.py"), "--make", str(home)], check=True)  # (for its nvidia-smi)
shutil.rmtree(root)
(home / "bin/uv").symlink_to(os.environ["UV_PROGRAM"])
# LocalLM as it was unpacked
(home / "unpacked").mkdir()
for p in ("locallm", "locallm-app"):
    shutil.copy2(REPO / "target/release" / p, home / "unpacked" / p)
A.PROG = str(home / "unpacked/locallm-app")
server = subprocess.Popen([sys.executable, "-B", str(REPO / "tests/glimmer/sources.py"), str(home)])
while not (home / "sources.json").exists():
    time.sleep(0.05)
WEB = f"http://127.0.0.1:{json.loads((home / 'sources.json').read_text())['port']}"
procs = []
orig = A.Proc.__init__
A.Proc.__init__ = lambda self, *a, **k: (orig(self, *a, **k), procs.append(self))[0]
try:
    w = Win("window")
    w.step("setupwait:start")
    w = {"glimmer": glimmer, "qwen": qwen, "both": both}[WHAT](w)
    w.quit()
except Exception as e:
    import traceback
    traceback.print_exc()
    A.failed.append(repr(e))
finally:
    for q in procs:
        q.stop()
    server.kill()
    subprocess.run(["rm", "-rf", str(A.RUN)])
warnings = [f"{q.name}: {x}" for q in procs for x in q.warnings]
if A.failed or warnings:
    print("FAILED:\n  " + "\n  ".join(A.failed + warnings))
    sys.exit(1)
print("all as expected")
