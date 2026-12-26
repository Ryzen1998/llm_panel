#!/usr/bin/env python3
"""Test only, on the Windows build machine: the finished program starts and stops a model server that is built as
Basalt's is on Windows: a launcher that takes no notice of Ctrl+C, a Python server under it on the same hidden
console, and an engine process under that. Through `locallm daemon`, as LocalLM does it for its user (with none of
the test window's own rules about which server may be stopped), and from the window.

  stopped by Ctrl+C, and cleanly, sent by either program; one that takes no notice of it ended by force; stopped
  with the daemon; started and stopped twice from the window. Each time nothing of it may be left.

usage: engine-test.py FOLDER OUT     (FOLDER has locallm.exe and locallm-app.exe; OUT gets the window's log and pictures; needs rustc)
       engine-test.py --make TO      (only the stand-in, for another scenario's `put TO|HOMEDIR/local-llm/basalt`)
"""
import hashlib, json, os, pathlib, socket, subprocess, sys, tempfile, time

if os.name != "nt":
    sys.exit("engine-test.py: on Windows only (it uses LocalLM's own port)")
OUT = pathlib.Path(sys.argv[2]).resolve()
HERE = pathlib.Path(__file__).resolve().parent
PORT = 8080

SERVER = r'''
import http.server, json, pathlib, signal, subprocess, sys, time
here = pathlib.Path(__file__).resolve().parents[1]
arg = lambda f: sys.argv[sys.argv.index(f) + 1]
stubborn = (here / "stubborn").exists()
signal.signal(signal.SIGINT, signal.SIG_IGN if stubborn else signal.default_int_handler)
engine = subprocess.Popen([sys.executable, "-c", "import signal, time; signal.signal(signal.SIGINT, signal.SIG_IGN); time.sleep(900)", "engine-test-engine"])
up = time.monotonic() + 2
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        b = json.dumps({"service": "basalt", "loaded": time.monotonic() > up, "max_context": int(arg("--max-context"))}).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)
    def log_message(self, *a):
        pass
print("engine-test: listening on", arg("--port"), "config", pathlib.Path(arg("--config")).name, flush=True)
try:
    http.server.ThreadingHTTPServer(("127.0.0.1", int(arg("--port"))), Handler).serve_forever()
except KeyboardInterrupt:
    engine.terminate()
    engine.wait()
    (here / "ended-cleanly").write_text("")
'''

# (the window's own stand-in is a copy of the window's program: it has no console, so no Ctrl+C reaches it)
SCENARIO = """
run --demo-data
start LLM_PANEL_QT_FAKE=local
put ENGINE|HOMEDIR/local-llm/basalt
app resize:1280x800
mark
app startmodel
do serverwait:ready
says server ready after
do shot:SHOTS/engine-01-ready.png
mark
app stopmodel
do serverwait:stopped
says server stopped after
do shot:SHOTS/engine-02-stopped.png
mark
app startmodel
do serverwait:ready
says server ready after
mark
app stopmodel
do serverwait:stopped
says server stopped after
quit
"""


def make(basalt):
    for d in (basalt / "bin", basalt / "serve"):
        d.mkdir(parents=True)
    (basalt / "serve" / "server.py").write_text(SERVER, encoding="utf-8")
    (basalt / "basalt_config.json").write_text("{}")
    subprocess.run(["rustc", "--edition", "2021", "-O", "-o", str(basalt / "bin" / "basalt.exe"), str(HERE / "engine-test.rs")], check=True)


if sys.argv[1] == "--make":
    make(OUT)
    sys.exit()
APP, WINDOW = (pathlib.Path(sys.argv[1]).resolve() / n for n in ("locallm.exe", "locallm-app.exe"))
home = pathlib.Path(tempfile.mkdtemp(prefix="lp-engine-")) / "Zoë Test"
basalt, run = home / "local-llm" / "basalt", home / "run"
run.mkdir(parents=True)
make(basalt)
sock = run / "d.sock"
env = {k: v for k, v in os.environ.items() if not k.startswith("LLM_PANEL_")}
env.update(HOME=str(home), XDG_RUNTIME_DIR=str(run), LLM_PANEL_DAEMON_SOCK=str(sock), ENGINE_TEST_PYTHON=sys.executable)
t0, bad = time.monotonic(), 0


def say(ok, *words):
    global bad
    bad += not ok
    print("%6.1f  %s  %s" % (time.monotonic() - t0, "ok  " if ok else "FAIL", " ".join(map(str, words)).encode("ascii", "replace").decode()), flush=True)


def pipe():
    # (platform::pipe_name)
    path = "".join(c.lower() if c.isascii() else c for c in str(sock).replace("\\", "/"))
    return r"\\.\pipe\d-" + hashlib.sha256(path.encode()).hexdigest()[:16]


def tell(what):
    with open(pipe(), "r+b", buffering=0) as p:
        p.write((json.dumps({"t": what}) + "\n").encode())
        time.sleep(1)


def state():
    r = subprocess.run([APP, "status"], env=env, capture_output=True, timeout=30)
    line = next((l for l in r.stdout.decode("utf-8", "replace").splitlines() if l.startswith("model ")), "")
    return line.rpartition("\u2014")[2].strip().lower()


def until(want, s):
    """Seconds until the model is in this state, or None."""
    start = time.monotonic()
    while time.monotonic() - start < s:
        if state().startswith(want):
            return time.monotonic() - start
        time.sleep(0.2)
    return None


def running():
    ps = ("Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and ($_.CommandLine -like '*serve.server*' -or $_.CommandLine -like '*basalt.exe*' "
          "-or $_.CommandLine -like '*engine-test-engine*') } | ForEach-Object { \"$($_.ProcessId) $($_.Name)$(if ($_.CommandLine -like '*-m serve.server*') { ' (the server)' })\" }")
    return [l.strip() for l in subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True, timeout=60).stdout.splitlines() if l.strip()]


def started(name):
    (basalt / "ended-cleanly").unlink(missing_ok=True)
    tell("StartModel")
    s = until("ready", 40)
    procs = running()
    say(s is not None and len(procs) == 3, f"{name}: ready after {s and round(s, 1)} s, state {state()!r}, its programs: {', '.join(procs)}")
    if s is None:
        log = home / "local-llm" / "llm-panel-server.log"
        for f in [log, *home.glob("local-llm/*.log")]:
            if f.is_file():
                print(f"--- {f.name}\n{f.read_text(encoding='utf-8', errors='replace')[-1500:]}".encode("ascii", "replace").decode())
    return next((int(p.split()[0]) for p in procs if p.endswith("(the server)")), 0)


def gone(name, s, clean, least, most):
    left, was_clean = running(), (basalt / "ended-cleanly").exists()
    say(s is not None and least <= s <= most and not left and was_clean == clean,
        f"{name}: gone after {s and round(s, 1)} s ({least} to {most}), cleanly: {was_clean}, left: {', '.join(left) or 'nothing'}")


with socket.socket() as probe:
    probe.bind(("127.0.0.1", PORT))
log = open(home / "daemon.txt", "wb")
daemon = subprocess.Popen([APP, "daemon"], env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
try:
    s = until("stopped", 30)
    say(s is not None, f"the daemon runs, the model is {state()!r}")

    started("first start")
    tell("StopModel")
    gone("Ctrl+C", until("stopped", 30), True, 0, 8)

    (basalt / "stubborn").write_text("")
    started("started again")
    tell("StopModel")
    gone("one that takes no notice of Ctrl+C", until("stopped", 40), False, 7, 20)

    (basalt / "stubborn").unlink()
    server = started("a third time")
    r = subprocess.run([WINDOW, "__llm-panel-ctrl-c", str(server)], env=env, timeout=20)
    say(r.returncode == 0, "the window's program sends a Ctrl+C: ended with", r.returncode)
    gone("Ctrl+C from the window's program", until("stopped", 30), True, 0, 8)

    started("a fourth time")
    t = time.monotonic()
    r = subprocess.run([APP, "stop"], env=env, capture_output=True, timeout=60)
    say(r.returncode == 0, "locallm stop:", (r.stdout + r.stderr).decode("utf-8", "replace").strip())
    gone("with the daemon", time.monotonic() - t, True, 0, 15)
    say(daemon.wait(10) == 0, "the daemon ended with", daemon.returncode)

    (basalt / "ended-cleanly").unlink(missing_ok=True)
    scenario = home.parent / "engine.txt"
    scenario.write_text(SCENARIO.replace("ENGINE", basalt.as_posix()), encoding="utf-8")
    r = subprocess.run([sys.executable, "-B", str(HERE.parents[1] / "qt" / "kit" / "win_drive.py"), str(WINDOW), str(OUT), str(scenario)],
                       env={k: v for k, v in env.items() if k not in ("HOME", "XDG_RUNTIME_DIR")}, timeout=240)
    left = running()
    say(r.returncode == 0 and not left, f"from the window: ended with {r.returncode}, left: {', '.join(left) or 'nothing'}")
except Exception as e:
    say(False, type(e).__name__, e)
finally:
    if daemon.poll() is None:
        daemon.kill()
    log.close()
    if bad:
        print("--- daemon\n" + (home / "daemon.txt").read_text(encoding="utf-8", errors="replace")[-3000:].encode("ascii", "replace").decode())
print("engine test:", f"{bad} failed" if bad else "all ok")
sys.exit(1 if bad else 0)
