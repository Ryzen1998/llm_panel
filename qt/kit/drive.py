#!/usr/bin/env python3
"""Test only, private display: runs llm-panel-qt, feeds it test steps on stdin, drives a virtual
pointer and keyboard through mutter's RemoteDesktop API on the private bus, measures memory (PSS of
the app and every process under it) and logs every line with times.

usage: T=<test folder> drive.py <scenario file>   (env: what session.env holds; APP=<program>,
default <T>/../release/llm-panel-qt; DRIVE_LOG; DRAG_STEPS / DRAG_PAUSE / DRAG_HOLD for slow drags)
Scenarios in this folder: smooth.txt (frame times in 4 phases), window.txt (move, maximise,
resize, the buttons; leave room to grow, mutter keeps a resized window on screen), shots.txt
(screenshots: edit the paths in it).

Scenario lines (# comments):
  start [NAME=VALUE ...]   start the app (extra env), wait for "qt: first-frame"
  app STEP                 a step for the app (TestSteps.qml)
  mark NAME                wait until the app has done every step before it
  waitfor TEXT [S]         wait for a line containing TEXT
  locate [X Y]             click inside the window to learn where it is ("@" points are then relative to it)
  move X Y | click [X Y] | dblclick X Y | drag X1 Y1 X2 Y2 | wheel N | key SPEC
  pss NAME                 memory of the app and its child processes
  wait S
  quit                     ask the app to quit, wait for it
"""
import os, queue, subprocess, sys, threading, time
import dbus

T = os.environ["T"]
KEYSYMS = {"ctrl": 0xFFE3, "shift": 0xFFE1, "alt": 0xFFE9, "enter": 0xFF0D, "tab": 0xFF09, "esc": 0xFF1B,
           "a": 0x61, "c": 0x63, "h": 0x68, "i": 0x69, "v": 0x76, "down": 0xFF54, "pgdn": 0xFF56, "end": 0xFF57}
T0 = time.monotonic()
LOG = open(os.environ.get("DRIVE_LOG", os.path.join(T, "logs", "drive.log")), "w")
app = None
start_t = None
lines = queue.Queue()
seen = []
win = {"x": 0.0, "y": 0.0, "W": 0.0, "H": 0.0}


def at(sx, sy):
    """A point: plain numbers are screen pixels; "@..." is relative to the window's top-left corner,
    with W and H its width and height (e.g. @W-70 for 70 px left of its right edge)."""
    def one(s, base):
        if s.startswith("@"):
            return win[base] + float(eval(s[1:], {"__builtins__": {}}, {"W": win["W"], "H": win["H"]}))
        return float(s)
    return one(sx, "x"), one(sy, "y")


def log(*a):
    line = "%8.3f %s" % (time.monotonic() - T0, " ".join(str(x) for x in a))
    print(line, flush=True)
    LOG.write(line + "\n")
    LOG.flush()


bus = dbus.SessionBus()
name = "org.gnome.Mutter.RemoteDesktop"
for _ in range(100):
    try:
        rd = dbus.Interface(bus.get_object(name, "/org/gnome/Mutter/RemoteDesktop"), "org.gnome.Mutter.RemoteDesktop")
        path = rd.CreateSession()
        break
    except dbus.DBusException:
        time.sleep(0.1)
else:
    sys.exit("no RemoteDesktop on this bus")
session = dbus.Interface(bus.get_object(name, path), "org.gnome.Mutter.RemoteDesktop.Session")
session.Start()
log("rd ready")


def reader(stream, tag):
    for raw in iter(stream.readline, b""):
        text = raw.decode("utf-8", "replace").rstrip("\n")
        if tag == "err" and ("MESA" in text or "atspi" in text):
            continue
        log(tag, text)
        seen.append(text)
        lines.put(text)
    log(tag, "<closed>")


def waitfor(text, timeout=20.0, after=0):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if any(text in s for s in seen[after:]):
            return True
        try:
            lines.get(timeout=0.05)
        except queue.Empty:
            pass
    log("TIMEOUT waiting for", repr(text))
    return False


def send(step):
    app.stdin.write((step + "\n").encode())
    app.stdin.flush()


def press_keys(spec):
    keys = [KEYSYMS[k] for k in spec.split("+")]
    for k in keys:
        session.NotifyKeyboardKeysym(dbus.UInt32(k), True)
        time.sleep(0.03)
    for k in reversed(keys):
        session.NotifyKeyboardKeysym(dbus.UInt32(k), False)
        time.sleep(0.03)


def move(x, y):
    session.NotifyPointerMotionRelative(dbus.Double(-5000.0), dbus.Double(-5000.0))
    time.sleep(0.03)
    session.NotifyPointerMotionRelative(dbus.Double(x), dbus.Double(y))
    time.sleep(0.03)


def button(down):
    session.NotifyPointerButton(dbus.Int32(0x110), down)


def tree(pid):
    """The pid and every process under it."""
    kids = {}
    for p in os.listdir("/proc"):
        if p.isdigit():
            try:
                ppid = int(open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()[1])
                kids.setdefault(ppid, []).append(int(p))
            except (OSError, IndexError, ValueError):
                pass
    out, todo = [], [pid]
    while todo:
        p = todo.pop()
        out.append(p)
        todo.extend(kids.get(p, []))
    return out


def pss(pid):
    total, parts = 0, []
    for p in tree(pid):
        try:
            kb = next(int(l.split()[1]) for l in open(f"/proc/{p}/smaps_rollup") if l.startswith("Pss:"))
            comm = open(f"/proc/{p}/comm").read().strip()
        except (OSError, StopIteration):
            continue
        total += kb
        parts.append(f"{comm}:{kb // 1024}")
    return total, parts


def run(step):
    global app, start_t
    parts = step.split()
    cmd, args = parts[0], parts[1:]
    log("STEP", step)
    if cmd == "start":
        env = {"PATH": "/usr/bin:/bin", "HOME": os.environ["HOME"], "XDG_RUNTIME_DIR": os.environ["XDG_RUNTIME_DIR"],
               "LANG": "C.UTF-8", "DBUS_SESSION_BUS_ADDRESS": os.environ["DBUS_SESSION_BUS_ADDRESS"],
               "WAYLAND_DISPLAY": "lp-qt", "QT_QPA_PLATFORM": "wayland", "NO_AT_BRIDGE": "1",
               "QT_FORCE_STDERR_LOGGING": "1", "LIBGL_ALWAYS_SOFTWARE": "1", "__EGL_VENDOR_LIBRARY_FILENAMES": "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
               "__GLX_VENDOR_LIBRARY_NAME": "mesa", "LLM_PANEL_QT_STEPS": "log:started"}
        for a in args:
            k, v = a.split("=", 1)
            env[k] = v
        prog = os.environ.get("APP") or os.path.join(T, "..", "release", "llm-panel-qt")
        start_t = time.monotonic()
        app = subprocess.Popen([prog], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        log("app pid", app.pid)
        threading.Thread(target=reader, args=(app.stdout, "out"), daemon=True).start()
        threading.Thread(target=reader, args=(app.stderr, "err"), daemon=True).start()
        if waitfor("qt: first-frame", 30):
            log("startup %.0f ms to the first frame" % ((time.monotonic() - start_t) * 1000))
    elif cmd == "app":
        send(step[4:])
    elif cmd == "mark":
        n = len(seen)
        send("log:" + args[0])
        waitfor("qt: " + args[0], float(args[1]) if len(args) > 1 else 60, n)
    elif cmd == "waitfor":
        waitfor(args[0], float(args[1]) if len(args) > 1 else 20)
    elif cmd == "locate":
        # click at a screen point inside the window; the app says where in it the press landed
        n = len(seen)
        x, y = (float(args[0]), float(args[1])) if args else (960.0, 540.0)
        move(x, y)
        button(True); time.sleep(0.05); button(False)
        if waitfor("qt: press", 5, n):
            line = next(l for l in seen[n:] if "qt: press" in l)
            p = line.split("press ")[1].split()
            lx, ly = map(float, p[0].split(","))
            w, h = map(float, p[2].split("x"))
            win.update(x=x - lx, y=y - ly, W=w, H=h)
            log("window at %d,%d size %dx%d" % (win["x"], win["y"], w, h))
    elif cmd == "move":
        move(*at(args[0], args[1]))
    elif cmd == "click":
        if args:
            move(*at(args[0], args[1]))
        button(True); time.sleep(0.05); button(False)
    elif cmd == "dblclick":
        move(*at(args[0], args[1]))
        for _ in range(2):
            button(True); time.sleep(0.04); button(False); time.sleep(0.06)
    elif cmd == "drag":
        (x1, y1), (x2, y2) = at(args[0], args[1]), at(args[2], args[3])
        move(x1, y1)
        button(True)
        time.sleep(0.1)
        n, pause = (int(os.environ.get("DRAG_STEPS", "20")), float(os.environ.get("DRAG_PAUSE", "0.02")))
        for i in range(n):
            session.NotifyPointerMotionRelative(dbus.Double((x2 - x1) / n), dbus.Double((y2 - y1) / n))
            time.sleep(pause)
        time.sleep(float(os.environ.get("DRAG_HOLD", "0.1")))
        button(False)
    elif cmd == "wheel":
        n = int(args[0])
        for _ in range(abs(n)):
            session.NotifyPointerAxisDiscrete(dbus.UInt32(0), dbus.Int32(1 if n > 0 else -1))
            time.sleep(0.02)
    elif cmd == "key":
        press_keys(args[0])
    elif cmd == "pss":
        total, parts = pss(app.pid)
        log("PSS %s %.1f MB (%s)" % (args[0], total / 1024, ", ".join(parts)))
    elif cmd == "wait":
        time.sleep(float(args[0]))
    elif cmd == "quit":
        send("quit")
        try:
            app.wait(15)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait()
        log("app exited", app.returncode)
    else:
        log("unknown step", step)


SHOTS = os.environ.get("SHOTS") or os.path.join(T, "shots")
os.makedirs(SHOTS, exist_ok=True)
try:
    for raw in open(sys.argv[1]):
        raw = raw.replace("SHOTS", SHOTS)
        step = raw.split("#", 1)[0].strip() if not raw.lstrip().startswith("app ") else raw.strip()
        if step:
            run(step)
finally:
    if app and app.poll() is None:
        app.kill()
        app.wait()
        log("app killed")
    session.Stop()
    log("rd stopped")
