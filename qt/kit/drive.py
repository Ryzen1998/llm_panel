#!/usr/bin/env python3
"""Test only, private display: runs llm-panel-qt, feeds it test steps on stdin, drives a virtual
pointer and keyboard through mutter's RemoteDesktop API on the private bus, measures memory (PSS of
the app and every process under it) and logs every line with times.

usage: T=<test folder> drive.py <scenario file>   (env: what session.env holds; APP=<program>,
default <T>/../release/locallm-app; DRIVE_LOG; DRIVE_ENV (NAME=VALUE ... for every start); DRAG_STEPS / DRAG_PAUSE / DRAG_HOLD for slow drags)
Scenarios in this folder: smooth.txt (frame times in 4 phases), window.txt (move, maximise,
resize, the buttons; leave room to grow, mutter keeps a resized window on screen), shots.txt
(screenshots: edit the paths in it).

Scenario lines (# comments):
  start [NAME=VALUE ...]   start the app (extra env), wait for "qt: first-frame"
  app STEP                 a step for the app (TestSteps.qml)
  do STEP                  the same, and wait until it's done
  mark NAME                wait until the app has done every step before it
  drawn KINDS | codedrawn KINDS   the last reply in Chat (Code) is made of these parts (text,code,artifact) and
                           each one in view has something drawn where it is, else the run fails
  waitfor TEXT [S]         wait for a line containing TEXT
  never TEXT               no line since the app's last start may contain TEXT, else the run fails
  says TEXT                a line since the last mark must contain TEXT (5 s), else the run fails
  locate [X Y]             click inside the window to learn where it is ("@" points are then relative to it)
  hoverlocate [X Y]        the same with only a pointer move (no click)
  move X Y | click [X Y] | rclick [X Y] | dblclick X Y | drag X1 Y1 X2 Y2 | wheel N
  mclick X Y | tplclick X Y   the middle button; three quick clicks
  hold SPEC down|up        keys pressed or let go
  find NAME                where a button (or code-term, the terminal) is: "%NAME" is then its place
  cpu NAME [S]             processor time over S seconds (default 5)
  procs WORDS              the test home's processes with WORDS in their command line
  killapp                  SIGKILL to the app itself (a crash)
  termapp                  SIGTERM to it (a logout), and how it ended
  key SPEC                 keys held together, e.g. ctrl+k (a name below, or one character)
  text WORDS               types the rest of the line, one key a character (lower case)
  pss NAME                 memory of the app and its child processes
  threads NAME             processor time the app's threads used since the last threads line (window, Code, render)
  wait S
  quit                     ask the app to quit, wait for it
  (SHOTS in a line is the shots folder, QTKIT this folder, HOMEDIR the test home, THEME the theme: env THEME, default graphite)
  waitexit [S]             wait for the app to quit by itself (a step that closes its window)
  mine FILE WORDS          the user writes FILE (one more line) in an editor of their own
  count FILE S MIN MAX     after S seconds FILE must have MIN to MAX lines more than at the last count, else the run fails
  holds FILE WORDS         FILE must hold WORDS now ("gone": must not be there), else the run fails
  run SCRIPT ARGS          a script of this folder, to its end; the run fails if it does (share_client.py)
  runbg SCRIPT ARGS | ran [any]   the same beside the scenario; ran waits for the first one's end ("any": it may fail)
  walled                   the run fails unless the app's DeepSeek Harness is behind the wall (a key is saved)
  gone WORDS               the run fails if a process of the test home has WORDS in its command line
  killdsh                  SIGKILL to the app's own DeepSeek Harness, by pid (the agent dies mid-task)
Artifacts (Qt WebEngine):
  where                    learn where the artifact's page (and its link button) is: "%web", "%link"
                           (a point "%web" is its centre, "%web:DX:DY" DX,DY from its top-left corner)
  card N                   learn where artifact N's Open button is: "%card" (click %card then opens it)
  settle [S]               wait until the artifact's page stops changing (screenshots of it)
  wheelcheck NAME          one wheel notch over the page; did it scroll? (screenshots before and after)
  sandbox NAME             Chromium's sandbox in each process under the app
  gpucheck NAME            no process under the app (or mutter) has the NVIDIA GPU open
  standins [TAG]           logs how many of the test home's stand-in tools and scripted model servers run
  portcheck PORT           logs whether something listens on 127.0.0.1:PORT
  canary HOME [PAGE]       a listener (TCP and UDP) and a chat in HOME with an artifact that tries to reach it
                           (canary.html, or PAGE; PORT in it becomes the port)
  canaryreport             what reached the listener
"""
import json, os, queue, socket, subprocess, sys, threading, time
import dbus
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import nogpu

T = os.environ["T"]
# nothing under the app may reach the NVIDIA GPU (the model server's): nogpu.py
NO_GPU = nogpu.env(T)
rects = {}
cpu_seen = {}
canary = {"hits": [], "port": 0}


def main_pid():
    """The app's own process (under bwrap when it wraps the app)."""
    for p in tree(app.pid):
        try:
            if open(f"/proc/{p}/comm").read().strip() == "locallm-app":
                return p
        except OSError:
            pass
    return app.pid
KEYSYMS = {"ctrl": 0xFFE3, "shift": 0xFFE1, "alt": 0xFFE9, "enter": 0xFF0D, "tab": 0xFF09, "esc": 0xFF1B,
           "a": 0x61, "c": 0x63, "h": 0x68, "i": 0x69, "v": 0x76, "down": 0xFF54, "pgdn": 0xFF56, "end": 0xFF57,
           "up": 0xFF52, "left": 0xFF51, "right": 0xFF53, "home": 0xFF50, "pgup": 0xFF55, "space": 0x20,
           "backspace": 0xFF08, "delete": 0xFFFF, "f2": 0xFFBF, "menu": 0xFF67,
           "insert": 0xFF63, "altgr": 0xFE03, "super": 0xFFEB, "acute": 0xFE51, "diaeresis": 0xFE57,
           **{f"f{n}": 0xFFBD + n for n in range(1, 13)}}
T0 = time.monotonic()
LOG = open(os.environ.get("DRIVE_LOG", os.path.join(T, "logs", "drive.log")), "w")
app = None
start_t = None
done = 0
marked = 0
started = 0
counted = {}
ran = []
lines = queue.Queue()
seen = []
win = {"x": 0.0, "y": 0.0, "W": 0.0, "H": 0.0}


def at(sx, sy):
    """A point: plain numbers are screen pixels; "@..." is relative to the window's top-left corner,
    with W and H its width and height (e.g. @W-70 for 70 px left of its right edge)."""
    if sx.startswith("%"):
        # %name (its centre) or %name:DX:DY (from its top-left corner)
        name, *off = sx[1:].split(":")
        return screen_point(name, *map(float, off)) if off else screen_point(name)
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


def press_keys(spec, pause=0.03):
    # "plus" is the + key; a character outside Latin-1 has its Unicode keysym
    sym = lambda c: ord(c) if ord(c) < 0x100 else 0x1000000 | ord(c)
    keys = [KEYSYMS[k] if k in KEYSYMS or len(k) != 1 else sym(k) for k in (spec.split("+") if len(spec) > 1 else [spec])]
    for k in keys:
        session.NotifyKeyboardKeysym(dbus.UInt32(k), True)
        time.sleep(pause)
    for k in reversed(keys):
        session.NotifyKeyboardKeysym(dbus.UInt32(k), False)
        time.sleep(pause)


def move(x, y):
    session.NotifyPointerMotionRelative(dbus.Double(-5000.0), dbus.Double(-5000.0))
    time.sleep(0.03)
    session.NotifyPointerMotionRelative(dbus.Double(x), dbus.Double(y))
    time.sleep(0.03)


def button(down, right=False, middle=False):
    session.NotifyPointerButton(dbus.Int32(0x112 if middle else 0x111 if right else 0x110), down)


def cpu(pid):
    """Processor time of the app alone and of the processes under it, in seconds."""
    tick, own, rest = os.sysconf("SC_CLK_TCK"), 0, 0
    for p in tree(pid):
        try:
            f = open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()
        except OSError:
            continue
        t = (int(f[11]) + int(f[12])) / tick
        if p == main_pid():
            own = t
        else:
            rest += t
    return own, rest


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
            # (what the system swapped out counts too: other work on the computer pushes it there)
            kb = sum(int(l.split()[1]) for l in open(f"/proc/{p}/smaps_rollup") if l.startswith(("Pss:", "SwapPss:")))
            comm = open(f"/proc/{p}/comm").read().strip()
        except (OSError, StopIteration):
            continue
        if comm == "bwrap":
            continue
        total += kb
        parts.append(f"{comm}:{kb // 1024}")
    return total, parts


def wait_line(text, timeout, after):
    """The first line containing TEXT that came after line number AFTER."""
    if waitfor(text, timeout, after):
        return next(l for l in seen[after:] if text in l)
    return None


def ask(step, answer, timeout=10.0):
    """Send the app a step and wait for its answer line."""
    n = len(seen)
    send(step)
    return wait_line(answer, timeout, n)


def screen_point(name, dx=None, dy=None):
    """A point in a rect learnt from the app (default its centre), on the screen."""
    x, y, w, h = rects[name]
    return win["x"] + x + (w / 2 if dx is None else dx), win["y"] + y + (h / 2 if dy is None else dy)


def grab(name):
    path = os.path.join(SHOTS, name + ".png")
    line = ask("shot:" + path, "qt: shot " + path, 15)
    return path if line and line.endswith("true") else None


def region(path, name):
    from PIL import Image
    x, y, w, h = rects[name]
    return Image.open(path).convert("RGB").crop((x, y, x + w, y + h))


def ink(path, rect, view):
    """How wide and tall what is drawn in RECT (cut to VIEW) is: all that isn't its commonest colour.
    (0, None) when it's outside the view; a part with no item or no room has no ink."""
    from PIL import Image, ImageChops
    if rect == "none":
        return 0, 0
    x, y, w, h = map(int, rect.split(","))
    vx, vy, vw, vh = map(int, view.split(","))
    top, foot = max(y, vy), min(y + h, vy + vh)
    if h > 0 and foot - top < min(h, 12):
        return 0, None
    if w <= 0 or foot <= top:
        return 0, 0
    a = Image.open(path).convert("RGB").crop((x, top, x + w, foot))
    ground = max(a.getcolors(a.width * a.height))[1]
    box = ImageChops.difference(a, Image.new("RGB", a.size, ground)).convert("L").point(lambda v: 255 if v > 12 else 0).getbbox()
    return (box[2] - box[0], box[3] - box[1]) if box else (0, 0)


def shift(a, b):
    """How far the page moved up from A to B, by matching rows of pixels; (dy, share of rows that match)."""
    ra = [a.crop((0, i, a.width, i + 1)).tobytes() for i in range(a.height)]
    rb = [b.crop((0, i, b.width, i + 1)).tobytes() for i in range(b.height)]
    best = (0, 0.0)
    for dy in range(1, min(600, a.height - 20)):
        n = a.height - dy
        same = sum(1 for i in range(n) if rb[i] == ra[i + dy])
        if same / n > best[1]:
            best = (dy, same / n)
    return best


def proc_info(pid):
    def read(f):
        try:
            return open(f"/proc/{pid}/{f}").read()
        except OSError:
            return ""
    # Chromium writes its process title over the command line: arguments may be joined by spaces
    cmd = read("cmdline").replace("\0", " ").split()
    kind = next((a.split("=", 1)[1] for a in cmd if a.startswith("--type=")), "app" if pid == main_pid() else os.path.basename(cmd[0]) if cmd else "?")
    status = dict(l.split(":", 1) for l in read("status").splitlines() if ":" in l)
    ns = {}
    for n in ("user", "pid", "net"):
        try:
            ns[n] = os.readlink(f"/proc/{pid}/ns/{n}")
        except OSError:
            ns[n] = "?"
    return kind, cmd, status, ns


def canary_listen():
    tcp = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    tcp.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    tcp.bind(("127.0.0.1", 0))
    port = tcp.getsockname()[1]
    tcp.listen(16)
    udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    udp.bind(("127.0.0.1", port))

    def take_tcp():
        while True:
            c, a = tcp.accept()
            c.settimeout(2)
            try:
                first = c.recv(4096).split(b"\r\n", 1)[0].decode("latin-1")
            except OSError:
                first = "(nothing)"
            canary["hits"].append("tcp " + first)
            log("CANARY tcp", first)
            c.close()

    def take_udp():
        while True:
            data, a = udp.recvfrom(65536)
            canary["hits"].append("udp %d bytes" % len(data))
            log("CANARY udp", len(data), "bytes")

    threading.Thread(target=take_tcp, daemon=True).start()
    threading.Thread(target=take_udp, daemon=True).start()
    return port


def run(step):
    global app, start_t, started
    parts = step.split()
    cmd, args = parts[0], parts[1:]
    log("STEP", step)
    if cmd == "start":
        started = len(seen)
        env = {"PATH": "/usr/bin:/bin", "HOME": os.environ["HOME"], "XDG_RUNTIME_DIR": os.environ["XDG_RUNTIME_DIR"],
               "LANG": "C.UTF-8", "DBUS_SESSION_BUS_ADDRESS": os.environ["DBUS_SESSION_BUS_ADDRESS"],
               "WAYLAND_DISPLAY": "lp-qt", "QT_QPA_PLATFORM": "wayland", "NO_AT_BRIDGE": "1",
               "QT_FORCE_STDERR_LOGGING": "1", "LIBGL_ALWAYS_SOFTWARE": "1", "__EGL_VENDOR_LIBRARY_FILENAMES": "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
               "__GLX_VENDOR_LIBRARY_NAME": "mesa", "LLM_PANEL_QT_STEPS": "log:started",
               # the scripted server in place of the model, and a window socket of the test's own
               "LLM_PANEL_QT_FAKE": "1", "LLM_PANEL_SOCK": os.path.join(os.environ["XDG_RUNTIME_DIR"], "llm-panel.sock")}
        env.update(NO_GPU)
        # DRIVE_ENV: more NAME=VALUE for every start (code-run.sh: dsh and the scripted model)
        for a in os.environ.get("DRIVE_ENV", "").split() + list(args):
            k, v = a.split("=", 1)
            if v == "-":
                env.pop(k, None)  # NAME=- leaves it unset
            else:
                env[k] = v
        prog = os.environ.get("APP") or os.path.join(T, "..", "release", "locallm-app")
        start_t = time.monotonic()
        app = subprocess.Popen(nogpu.wrap() + [prog], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        log("app pid", app.pid)
        threading.Thread(target=reader, args=(app.stdout, "out"), daemon=True).start()
        threading.Thread(target=reader, args=(app.stderr, "err"), daemon=True).start()
        # (the compositor sends the keyboard's layout with the first key, which can get lost)
        press_keys("shift")
        if waitfor("qt: first-frame", 30):
            log("startup %.0f ms to the first frame" % ((time.monotonic() - start_t) * 1000))
    elif cmd == "app":
        if step[4:].startswith("shot:"):
            os.makedirs(os.path.dirname(step[9:]), exist_ok=True)
        send(step[4:])
    elif cmd == "do":
        # a step of the app's, waited for: real keys after it come after it
        global done
        done += 1
        if step[3:].startswith("shot:"):
            os.makedirs(os.path.dirname(step[8:]), exist_ok=True)
        n = len(seen)
        send(step[3:])
        send("log:done-%d." % done)
        waitfor("qt: done-%d." % done, 95, n)
    elif cmd == "mark":
        global marked
        n = marked = len(seen)
        send("log:" + args[0])
        waitfor("qt: " + args[0], float(args[1]) if len(args) > 1 else 60, n)
    elif cmd == "says":
        # the app logs these words since the last mark, or the run fails
        if not waitfor(step[5:], 5, marked):
            sys.exit("the app didn't say %r" % step[5:])
    elif cmd == "never":
        # no line since the app's last start has these words
        if any(step[6:] in l for l in seen[started:]):
            sys.exit("the app said %r" % step[6:])
    elif cmd in ("drawn", "codedrawn"):
        line = ask(cmd, "qt: drawn view:")
        path = grab("drawn-%d" % len(seen))
        if not line or not path:
            sys.exit("no answer to " + cmd)
        view, *found = [p.split(":") for p in line.split("drawn ")[1].split()]
        kinds = ",".join(k for k, _ in found)
        if kinds != args[0]:
            sys.exit("the reply is made of %r, not %r" % (kinds, args[0]))
        bad, looked = [], 0
        for n, (kind, r) in enumerate(found):
            wide, tall = ink(path, r, view[1])
            looked += tall is not None
            log("DRAWN %s part %d %s at %s: ink %s wide, %s tall" % (cmd, n, kind, r, wide, tall))
            if tall is not None and (wide < 20 or tall < 6):
                bad.append("part %d (%s)" % (n, kind))
        if bad or not looked:
            sys.exit("nothing drawn: " + (", ".join(bad) or "no part in view"))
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
    elif cmd == "hoverlocate":
        x, y = (float(args[0]), float(args[1])) if args else (960.0, 540.0)
        move(x, y)
        time.sleep(0.2)
        line = ask("hover", "qt: hover", 5)
        if line:
            p = line.split("hover ")[1].split()
            lx, ly = map(float, p[0].split(","))
            w, h = map(float, p[2].split("x"))
            win.update(x=x - lx, y=y - ly, W=w, H=h)
            log("window at %d,%d size %dx%d (by hover)" % (win["x"], win["y"], w, h))
    elif cmd == "where":
        line = ask("where", "qt: where")
        if line:
            p = line.split()
            for key, val in (("web", p[p.index("web") + 1]), ("link", p[p.index("link") + 1])):
                if val != "none":
                    rects[key] = tuple(map(int, val.split(",")))
            log("rects", rects)
    elif cmd == "card":
        line = ask("card:" + args[0], "qt: card " + args[0])
        if line and not line.endswith("none"):
            rects["card"] = tuple(map(int, line.split()[-1].split(",")))
            log("card", args[0], rects["card"])
    elif cmd == "settle":
        # the page has stopped changing: two screenshots of it in a row are the same
        end = time.monotonic() + (float(args[0]) if args else 15)
        prev = None
        while time.monotonic() < end:
            path = grab("settle")
            cur = region(path, "web").tobytes() if path else None
            if cur is not None and cur == prev:
                log("settled")
                break
            prev = cur
            time.sleep(0.3)
        else:
            log("TIMEOUT page still changing")
    elif cmd == "wheelcheck":
        name = args[0]
        before = grab(name + "-before")
        session.NotifyPointerAxisDiscrete(dbus.UInt32(0), dbus.Int32(1))
        time.sleep(0.9)
        after = grab(name + "-after")
        a, b = region(before, "web"), region(after, "web")
        if a.tobytes() == b.tobytes():
            log("WHEEL %s did not scroll (one notch)" % name)
        else:
            dy, share = shift(a, b)
            log("WHEEL %s scrolled %d px on the first notch (%.0f%% of rows match the shift)" % (name, dy, share * 100))
    elif cmd == "sandbox":
        _, _, _, app_ns = proc_info(main_pid())
        for p in tree(main_pid()):
            kind, cmdline, status, ns = proc_info(p)
            if not cmdline or not cmdline[0]:
                continue
            others = [n for n in ("user", "pid", "net") if ns[n] != app_ns[n]]
            log("SANDBOX %s pid %d %s seccomp=%s no_new_privs=%s own namespaces: %s%s" % (
                args[0], p, kind, status.get("Seccomp", "?").strip(), status.get("NoNewPrivs", "?").strip(),
                ",".join(others) or "none", " NO-SANDBOX FLAG" if "--no-sandbox" in cmdline else ""))
    elif cmd == "gpucheck":
        pids = tree(app.pid) if app and app.poll() is None else []
        if os.environ.get("MUTTER_PID"):
            pids.append(int(os.environ["MUTTER_PID"]))
        bad = []
        for p in pids:
            try:
                for fd in os.listdir(f"/proc/{p}/fd"):
                    try:
                        target = os.readlink(f"/proc/{p}/fd/{fd}")
                    except OSError:
                        continue
                    if target.startswith("/dev/nvidia") or target.startswith("/dev/dri"):
                        bad.append(f"{p} fd {target}")
                for l in open(f"/proc/{p}/maps"):
                    if "nvidia" in l or "libcuda" in l:
                        bad.append(f"{p} maps {l.split()[-1]}")
            except OSError:
                continue
        log("GPU %s %s (%d processes)" % (args[0], "clean" if not bad else "TOUCHED: " + "; ".join(sorted(set(bad))), len(pids)))
    elif cmd == "canary":
        port = canary_listen()
        canary["port"] = port
        home = args[0]
        chats = os.path.join(home, "local-llm", "chats")
        os.makedirs(chats, exist_ok=True)
        page_file = args[1] if len(args) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "canary.html")
        page = open(page_file).read().replace("PORT", str(port))
        content = "This page tries every way out it can.\n\n<artifact id=\"canary\" type=\"html\" title=\"Network canary\">\n" + page + "\n</artifact>"
        chat = {"id": "canary-00-c4a7a1", "title": "Network canary", "system": "", "compact": None, "ctx_tokens": 0, "updated": time.time(),
                "messages": [{"role": "user", "content": "Try to reach the network."}, {"role": "assistant", "content": content}]}
        json.dump(chat, open(os.path.join(chats, "canary-00-c4a7a1.json"), "w"))
        log("canary listening on 127.0.0.1:%d (tcp and udp)" % port)
    elif cmd == "canaryreport":
        log("CANARY %d hits%s" % (len(canary["hits"]), (": " + "; ".join(canary["hits"])) if canary["hits"] else ""))
    elif cmd == "move":
        move(*at(args[0], args[1] if len(args) > 1 else ""))
    elif cmd == "click":
        if args:
            move(*at(args[0], args[1] if len(args) > 1 else ""))
        button(True); time.sleep(0.05); button(False)
    elif cmd == "rclick":
        if args:
            move(*at(args[0], args[1] if len(args) > 1 else ""))
        button(True, True); time.sleep(0.05); button(False, True)
    elif cmd == "mclick":
        move(*at(args[0], args[1] if len(args) > 1 else ""))
        button(True, middle=True); time.sleep(0.05); button(False, middle=True)
    elif cmd == "tplclick":
        move(*at(args[0], args[1]))
        for _ in range(3):
            button(True); time.sleep(0.04); button(False); time.sleep(0.06)
    elif cmd == "hold":
        press = [KEYSYMS[k] if k in KEYSYMS else ord(k) for k in args[0].split("+")]
        for k in press:
            session.NotifyKeyboardKeysym(dbus.UInt32(k), args[1] == "down")
            time.sleep(0.03)
    elif cmd == "find":
        # a button or the terminal, by its name or words: "%name" is then its place
        line = ask("rect:" + args[0], "qt: rect ")
        val = line.split("rect ")[1].split()[0] if line else "none"
        if val != "none":
            rects[args[0]] = tuple(map(int, val.split(",")))
        log("found", args[0], val)
    elif cmd == "cpu":
        # the processor time the app takes over S seconds, in % of one core
        s = float(args[1]) if len(args) > 1 else 5.0
        a, ra = cpu(app.pid)
        t = time.monotonic()
        time.sleep(s)
        b, rb = cpu(app.pid)
        t = time.monotonic() - t
        log("CPU %s app %.1f%% of a core, its child processes %.1f%%, over %.1f s" % (args[0], (b - a) / t * 100, (rb - ra) / t * 100, t))
    elif cmd in ("procs", "gone"):
        # processes whose command line holds WORDS and whose HOME is the test's (are any left?)
        home, words, found = os.environ["HOME"], " ".join(args), []
        for p in os.listdir("/proc"):
            if p.isdigit():
                try:
                    line = open(f"/proc/{p}/cmdline", "rb").read().replace(b"\0", b" ").decode("utf-8", "replace").strip()
                    env = open(f"/proc/{p}/environ", "rb").read().split(b"\0")
                except OSError:
                    continue
                if words in line and ("HOME=" + home).encode() in env:
                    found.append(p + " " + line)
        log("PROCS %r: %d %s" % (words, len(found), found))
        if cmd == "gone" and found:
            sys.exit("still running: %s" % found)
    elif cmd == "killapp":
        # the app crashes: SIGKILL to its own process
        os.kill(main_pid(), 9)
        app.wait(15)
        log("app killed by the test")
    elif cmd == "termapp":
        t0 = time.time()
        os.kill(main_pid(), 15)
        app.wait(15)
        log("app ended", app.returncode, "after %.1f s" % (time.time() - t0))
    elif cmd == "text":
        for ch in step[5:] if len(args) else "":
            press_keys("space" if ch == " " else ch, 0.008)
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
    elif cmd == "threads":
        me, now = main_pid(), {}
        for t in os.listdir(f"/proc/{me}/task"):
            try:
                f = open(f"/proc/{me}/task/{t}/stat").read()
            except OSError:
                continue
            who = "window" if int(t) == me else f[f.index("(") + 1:f.rindex(")")]
            v = f.rsplit(")", 1)[1].split()
            now[who] = now.get(who, 0) + int(v[11]) + int(v[12])
        ms = 1000 / os.sysconf("SC_CLK_TCK")
        used = {k: (v - cpu_seen.get(k, 0)) * ms for k, v in now.items()}
        cpu_seen.update(now)
        log("CPU %s window %d ms, code %d ms, render %d ms" % (args[0], used.get("window", 0), used.get("code", 0), used.get("QSGRenderThread", 0)))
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
    elif cmd == "standins":
        # the app's stand-ins still running (tools, the scripted model server): this test home's
        home, kinds = os.environ["HOME"], []
        for pid in os.listdir("/proc"):
            try:
                env = open("/proc/%s/environ" % pid, "rb").read().split(b"\0")
            except (OSError, ValueError):
                continue
            if ("HOME=" + home).encode() not in env:
                continue
            if any(e.startswith(b"LLM_PANEL_QT_TOOL=") for e in env):
                kinds.append("tool")
            elif b"LLM_PANEL_QT_SERVE=1" in env:
                kinds.append("server")
        log("standins %s: %d tools, %d servers" % (args[0] if args else "", kinds.count("tool"), kinds.count("server")))
    elif cmd == "portcheck":
        # whether something listens on 127.0.0.1:PORT
        try:
            socket.create_connection(("127.0.0.1", int(args[0])), 1).close()
            log("port %s open" % args[0])
        except OSError:
            log("port %s closed" % args[0])
    elif cmd in ("killdsh", "walled"):
        # this app's own DeepSeek Harness (the app's child whose command line names dsh), by its pid,
        # and nothing else: SIGKILL (the coding agent dies mid-task), or is it behind the wall (in
        # a mount namespace of its own)
        me = main_pid()
        found = []
        for q in tree(me):
            if q == me:
                continue
            try:
                parent = int(open(f"/proc/{q}/stat").read().rsplit(")", 1)[1].split()[1])
                argv = open(f"/proc/{q}/cmdline", "rb").read().split(b"\0")
            except (OSError, IndexError, ValueError):
                continue
            if parent == me and any(b"dsh" in os.path.basename(a) for a in argv[:3]):
                found.append(q)
        if cmd == "walled":
            walls = [os.readlink(f"/proc/{q}/ns/mnt") != os.readlink(f"/proc/{me}/ns/mnt") for q in found]
            if walls != [True]:
                sys.exit("dsh isn't behind the wall: %s" % dict(zip(found, walls)))
            log("dsh is behind the wall")
            return
        for q in found:
            os.kill(q, 9)
        log("killdsh %s" % (" ".join(map(str, found)) or "none found"))
    elif cmd == "mine":
        with open(args[0], "a") as f:
            f.write(" ".join(args[1:]) + "\n")
        log("the user wrote", args[0])
    elif cmd == "holds":
        name, words = args[0], " ".join(args[1:])
        text = open(name).read() if os.path.exists(name) else None
        if (text is None) if words == "gone" else (text is not None and words in text):
            log("holds", name, words)
        else:
            sys.exit("%s doesn't hold %r: %r" % (name, words, text))
    elif cmd == "count":
        time.sleep(float(args[1]))
        size = len(open(args[0]).readlines()) if os.path.exists(args[0]) else 0
        n = size - counted.get(args[0], 0)
        counted[args[0]] = size
        log("count", args[0], n, "new lines")
        if not int(args[2]) <= n <= int(args[3]):
            sys.exit("%d new lines in %s, not %s to %s" % (n, args[0], args[2], args[3]))
    elif cmd in ("run", "runbg"):
        # (another device's requests, share_client.py: beside the app, on this private loopback)
        p = subprocess.Popen(["python3", "-I", os.path.join(os.path.dirname(os.path.abspath(__file__)), args[0])] + args[1:], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if cmd == "runbg":
            ran.append(p)
        else:
            out, _ = p.communicate(timeout=60)
            log("run", " ".join(args), "->", out.strip())
            if p.returncode:
                sys.exit("%s failed" % " ".join(args))
    elif cmd == "ran":
        out, _ = ran.pop(0).communicate(timeout=60)
        log("ran ->", out.strip())
        if (args or ["ok"])[0] == "ok" and "FAIL" in out:
            sys.exit("a run failed")
    elif cmd == "waitexit":
        try:
            app.wait(float(args[0]) if args else 15)
            log("app exited", app.returncode)
        except subprocess.TimeoutExpired:
            log("app still running")
    else:
        log("unknown step", step)


SHOTS = os.environ.get("SHOTS") or os.path.join(T, "shots")
os.makedirs(SHOTS, exist_ok=True)
try:
    for raw in open(sys.argv[1]):
        raw = raw.replace("THEME", os.environ.get("THEME", "graphite")).replace("SHOTS", SHOTS).replace("QTKIT", os.path.dirname(os.path.abspath(__file__))).replace("HOMEDIR", os.environ["HOME"])
        step = raw.split("#", 1)[0].strip() if not raw.lstrip().startswith(("app ", "do ", "text ")) else raw.strip("\n")
        if step:
            run(step)
finally:
    if app and app.poll() is None:
        app.kill()
        app.wait()
        log("app killed")
    session.Stop()
    log("rd stopped")
