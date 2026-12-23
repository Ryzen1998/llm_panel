#!/usr/bin/env python3
"""Test only, private display: the switch from LLM Panel (egui) to LocalLM, end to end.

    T=<test folder> LLM_PANEL=<its program> python3 -I qt/kit/switch_drive.py       # start qt/kit/up.sh first

LLM_PANEL is a build of LLM Panel, which is no longer in the repo: the tag last-with-llm-panel builds it
(`cargo build --release` there makes target/release/llm-panel).

In a fake home laid out like an install of LLM Panel (its program, launcher and link; settings and chats, one of
them written by LLM Panel itself), it installs LocalLM with packaging/linux/install-local.sh and starts it as a
user does, `locallm` on the PATH: chats and settings are there, a second start raises the window, an artifact installs
as an app and its launcher opens it, the Code screen runs a task on DeepSeek Harness, `locallm status` answers for the
daemon, and `--undo` puts LLM Panel back with the same data.

Everything runs in one wall: no GPU (nogpu.py), a process list and a network of its own (no model server of the
owner's can be seen, reached or stopped), and the real home read-only but for the test folder and design-shots/.
Shots go to design-shots/qt-switch/. Exits 1 on a check that doesn't hold or a QML warning.
"""
import json, os, pathlib, shlex, shutil, signal, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "apps"))
T = pathlib.Path(os.environ.get("T") or REPO / "target" / "qt-test").resolve()
REAL = pathlib.Path(os.path.expanduser("~"))
SHOTS = REPO / "design-shots" / "qt-switch"
DSH = REAL / "local-llm/dsh/node_modules/.bin/dsh"

if os.environ.get("SWITCH_IN_WALL") != "1":
    import nogpu
    SHOTS.mkdir(parents=True, exist_ok=True)
    session = dict(l.strip().split("=", 1) for l in open(T / "session.env") if "=" in l)
    # the display's own runtime folder, found from its compositor
    env = dict(e.split("=", 1) for e in open(f"/proc/{session['MUTTER_PID']}/environ").read().split("\0") if "=" in e)
    wall = nogpu.wrap()[:-1] + ["--ro-bind", str(REAL), str(REAL), "--bind", str(T), str(T), "--bind", str(SHOTS), str(SHOTS),
                                "--unshare-pid", "--proc", "/proc", "--unshare-net", "--"]
    os.execvpe("bwrap", wall + [sys.executable, "-I", __file__], {**os.environ, "SWITCH_IN_WALL": "1", "T": str(T), "NO_GPU_WRAP": "1",
               "SWITCH_DISPLAY": os.path.join(env["XDG_RUNTIME_DIR"], "lp-qt")})

import apps_drive as A  # noqa: E402  (its Proc and checks)

home = T / "switch-home"
A.RUN.mkdir(mode=0o700)
A.LOG = open(T / "logs" / "switch.log", "w")
BIN = home / "local-llm" / "bin"
LINK = home / ".local" / "bin"
PORT = 18093


def env(**extra):
    e = A.env_for(home, {"WAYLAND_DISPLAY": os.environ["SWITCH_DISPLAY"], "PATH": f"{LINK}:/usr/bin:/bin"})
    # the real lock and socket (in this home and this runtime folder), and XDG's default folders
    for k in ("LLM_PANEL_SOCK", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"):
        e.pop(k, None)
    e.update(LLM_PANEL_QT_CODE_LLM=str(PORT), LLM_PANEL_DSH_PROGRAM=str(DSH), LLM_PANEL_DSH_TEST_PROXY="http://127.0.0.1:9")
    e.update(extra)
    return e


REALISH = {k: v for k, v in env().items() if not k.startswith("LLM_PANEL_")}  # as a user's own start


def run(*cmd, e=None, timeout=60):
    r = subprocess.run([str(c) for c in cmd], env=e or REALISH, capture_output=True, text=True, timeout=timeout, stdin=subprocess.DEVNULL)
    A.log("$", " ".join(str(c) for c in cmd), "->", r.returncode, (r.stdout + r.stderr).strip()[-600:])
    return r


class Win(A.Proc):
    """The window as `locallm`, found on the PATH, starts it."""
    prefix = "qt: "

    def __init__(self, name="window", args=(), first="qt: first-frame"):
        A.PROG = "locallm"
        os.environ["PATH"] = f"{LINK}:/usr/bin:/bin"  # Popen looks the program up here
        super().__init__(name, list(args), env())
        self.prefix = first.split()[0] + " "
        A.check(self.waitfor(first, 40) is not None, f"{name}: drew its first frame")

    def shot(self, name):
        n = len(self.seen)
        self.send(f"shot:{SHOTS / name}.png")
        self.waitfor(f"shot {SHOTS / name}.png", 20, n)

    def quit(self):
        self.send("quit")
        A.check(self.wait_exit(30) == 0, f"{self.name}: quit cleanly")


def data():
    """The user's data: settings and chats, by content."""
    root = home / "local-llm"
    return {str(p.relative_to(root)): p.read_bytes() for p in [root / "panel-state.json", *sorted((root / "chats").glob("*.json"))]}


def menu():
    return sorted(p.name for p in (home / ".local/share/applications").glob("*.desktop"))


def main():
    rel = REPO / "target" / "release"
    subprocess.run(["rm", "-rf", str(home)], check=True)
    # --- today's install, LLM Panel's
    for d in (BIN, LINK, home / ".local/share/applications", home / "Desktop", home / "proj/tollbooth"):
        d.mkdir(parents=True)
    shutil.copy2(os.environ["LLM_PANEL"], BIN / "llm-panel")
    shutil.copy2(REPO / "assets/icon.svg", home / "local-llm/llm-panel.svg")
    (LINK / "llm-panel").symlink_to(BIN / "llm-panel")
    entry = f"[Desktop Entry]\nType=Application\nName=LLM Panel\nExec={BIN}/llm-panel\nIcon={home}/local-llm/llm-panel.svg\nStartupWMClass=llm-panel\n"
    (home / ".local/share/applications/llm-panel.desktop").write_text(entry)
    run(rel / "locallm-app", "--demo-data", e=dict(REALISH, LLM_PANEL_QT_DEMO="1"))
    # LLM Panel writes a chat of its own, with an artifact, and saves its settings
    reply = home / "reply.txt"
    reply.write_text("Make me a counter page.\n---\nHere it is.\n\n" + A.artifact("counter", "html", "Start Counter", A.COUNTER.replace("VERSION", "v1")) + "\n")
    before = data()
    run(BIN / "llm-panel", e=dict(env(), GDK_BACKEND="wayland", LLM_PANEL_SHOT=str(SHOTS / "egui-before.png"), LLM_PANEL_DELAY="1",
                                 LLM_PANEL_PROMPTS=f"MEMOFF|||ART:FAKE:{reply}|||ART:WAIT:idle|||ART:SLEEP:1"), timeout=90)
    after = data()
    new = [k for k in after if k not in before]
    A.check(len(new) == 1, f"LLM Panel wrote a chat of its own: {new}")
    title = json.loads(after[new[0]])["title"] if new else ""
    st = json.loads(after["panel-state.json"])
    A.check(st["memory"] is False, "LLM Panel saved its settings (memory off)")

    # --- the script refuses while LLM Panel is open
    egui = subprocess.Popen([str(BIN / "llm-panel")], env=dict(env(), GDK_BACKEND="wayland"), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    sock = A.RUN / "llm-panel.sock"
    for _ in range(200):
        if sock.exists():
            break
        time.sleep(0.1)
    install = REPO / "packaging/linux/install-local.sh"
    r = run(install)
    A.check(r.returncode != 0 and "is running" in r.stderr and not (BIN / "locallm").exists(), "install refuses while LLM Panel's window is open")
    r = run(rel / "locallm", e=env())
    A.check(r.returncode == 0 and egui.poll() is None, "locallm raises LLM Panel's open window instead of opening a second one")
    egui.terminate()
    egui.wait()
    kept = data()

    # --- the switch
    r = run(install)
    A.check(r.returncode == 0, "install-local.sh installs")
    A.check(menu() == ["locallm.desktop"], f"one app in the menu: {menu()}")
    A.check(data() == kept, "settings and chats are byte for byte the same after the install")
    A.check(run("locallm", "--version").stdout.startswith("locallm "), "locallm is on the PATH")
    r = run("locallm", "status")
    A.check(r.returncode != 0 and "daemon is not running" in r.stderr + r.stdout, "locallm status with no daemon says so")

    # --- the window
    w = Win()
    exes = sorted({os.readlink(f"/proc/{p}/exe") for p in os.listdir("/proc") if p.isdigit() and os.path.exists(f"/proc/{p}/exe")} & {str(BIN / "locallm"), str(BIN / "locallm-app")})
    A.check(exes == [str(BIN / "locallm"), str(BIN / "locallm-app")], f"both installed programs run: {exes}")
    w.step("wait:500")
    w.step(f"open:{title}")
    chats = len(list((home / "local-llm/chats").glob("*.json")))
    A.check(any("opened" in s and "messages=2" in s for s in w.seen), f"LLM Panel's chat ({title!r}, of {chats}) opens with its 2 messages")
    w.step("wait:600")
    w.shot("proof-chat")
    w.step("settings:about")
    w.step("wait:500")
    w.shot("proof-about")
    w.step("settings:memory")
    w.step("wait:500")
    w.shot("proof-memory-off")
    w.step("settingsclose")
    A.check(json.loads((home / "local-llm/panel-state.json").read_text())["memory"] is False, "LLM Panel's setting (memory off) is kept")
    n = len(w.seen)
    r = run("locallm", e=env())
    A.check(r.returncode == 0 and w.waitfor("raise: another launch", 10, n) is not None, "locallm again raises the open window and exits")
    r = run(BIN / "llm-panel", e=env())
    A.check(r.returncode == 0 and w.waitfor("raise: another launch", 10, n + 1) is not None, "LLM Panel's program raises it too: never both")
    r = run(install)
    A.check(r.returncode != 0 and "is running" in r.stderr, "install refuses while LocalLM is open")

    # --- an artifact as an app
    app = A.install_from_pane(w, 0, "Start Counter", 0, 0)
    w.quit()
    app = app.split()[0] if app else A.first_id(home)
    did = f"llm-panel-app-{app}.desktop"
    # A test window writes the program it is into the launcher; a user's start of LocalLM puts the installed
    # command in place of a program that's gone. So: name one that's gone, and start as a user does.
    manifest = home / "local-llm/apps" / app / "app.json"
    m = json.loads(manifest.read_text())
    m["program"] = str(home / "gone/llm-panel-qt")
    manifest.write_text(json.dumps(m))
    u = subprocess.Popen(["locallm"], env=REALISH, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, start_new_session=True)
    launcher = home / ".local/share/applications" / did
    for _ in range(150):
        if launcher.exists() and f'{BIN}/locallm" --app' in launcher.read_text():
            break
        time.sleep(0.1)
    lock = subprocess.run(["flock", "-n", str(home / "local-llm/llm-panel.lock"), "true"]).returncode
    A.check(lock != 0 and sock.exists(), "a user's own start (no test variables) holds the shared lock and socket")
    u.send_signal(signal.SIGTERM)  # the command's own pid: the window ends with it
    u.wait()
    line = next((x for x in launcher.read_text().splitlines() if x.startswith("Exec=")), "") if launcher.exists() else ""
    A.check(line == f'Exec="{BIN}/locallm" --app {app}', f"the app's launcher starts the installed command: {line}")
    args = shlex.split(line[5:].replace("%%", "%"))
    A.PROG = args[0]
    a = A.Proc("app", args[1:], env())
    a.prefix = "app: "
    A.check(a.waitfor("app: first-frame", 40) is not None and a.waitfor("STORE starts=", 20) is not None, "the launcher opens the app and its page runs")
    a.stop()
    time.sleep(0.5)

    # --- the Code screen, on DeepSeek Harness and a scripted model
    p = home / "proj/tollbooth"
    (p / "main.py").write_text('print("hi")\n')
    (p / "README.md").write_text("# demo\n")
    subprocess.run(["git", "-C", str(p), "init", "-q"], check=True)
    llm = subprocess.Popen([sys.executable, "-I", str(REPO / "tests/dsh/fake_llm.py"), str(PORT), str(T / "logs/switch-llm.jsonl")], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.7)
    c = Win("code window")
    c.step("screen:code")
    c.step("codeact:openProject:" + json.dumps({"dir": str(p)}))
    c.step("codewait:ready")
    c.step("codeact:newSession")
    c.step('codeact:mode:{"mode":"turbo"}')
    c.step("codesend:Please write a greeting function")
    c.step("codewait:idle")
    c.step("wait:600")
    c.shot("proof-code")
    A.check((p / "hello.py").exists(), "the Code screen started a session and the agent wrote hello.py")
    c.quit()
    llm.terminate()
    llm.wait()

    # --- the daemon
    d = subprocess.Popen(["locallm", "daemon"], env=REALISH, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ok = False
    for _ in range(50):
        r = subprocess.run(["locallm", "status"], env=REALISH, capture_output=True, text=True)
        if r.returncode == 0:
            ok = True
            break
        time.sleep(0.1)
    A.log("status:", r.stdout.strip())
    A.check(ok and "running (v" in r.stdout, "locallm status answers for the daemon")
    A.check(run("locallm", "stop", "--keep-model").returncode == 0 and d.wait(20) == 0, "locallm stop ends it")

    # --- and back
    kept = data()
    r = run(install, "--undo")
    A.check(r.returncode == 0 and "llm-panel.desktop" in menu() and "locallm.desktop" not in menu(), f"--undo puts LLM Panel back: {menu()}")
    A.check((home / ".local/share/applications/llm-panel.desktop").read_text() == entry, "its launcher is as it was")
    A.check(data() == kept, "settings and chats are untouched by the undo")
    r = run("llm-panel", e=dict(env(), GDK_BACKEND="wayland", LLM_PANEL_SHOT=str(SHOTS / "egui-after-undo.png"), LLM_PANEL_DELAY="1"))
    A.check(r.returncode == 0, "LLM Panel starts again on the same data")


procs = []
orig = A.Proc.__init__
A.Proc.__init__ = lambda self, *a, **k: (orig(self, *a, **k), procs.append(self))[0]
try:
    main()
except Exception as e:
    import traceback
    traceback.print_exc()
    A.failed.append(repr(e))
finally:
    for q in procs:
        q.stop()
    subprocess.run(["rm", "-rf", str(A.RUN)])
warnings = [f"{q.name}: {x}" for q in procs for x in q.warnings]
for x in warnings:
    print("QML WARNING", x)
if A.failed or warnings:
    print("FAILED:\n  " + "\n  ".join(A.failed + [f"{len(warnings)} QML warnings"] * bool(warnings)))
    sys.exit(1)
print("all as expected")
