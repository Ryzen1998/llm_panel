#!/usr/bin/env python3
"""Test only, private display: artifact apps end to end, through the real program (llm-panel-qt).

    T=<test folder> python3 qt/kit/apps/apps_drive.py [SCENARIO ...]   # install app storage internet remove

Each scenario gets a fresh fake home in $T/apps-run/<scenario>/ with every XDG folder inside it (the app menu
is <home>/share/applications, the desktop <home>/Desktop), and a chat whose artifacts get installed. The main
window runs in fake mode (the scripted server, its own window socket in $T/run); an app's window is the same
program with `--app <id>`. Both run behind the GPU wall (nogpu.py) on the private headless display
(qt/kit/up.sh: WAYLAND_DISPLAY=lp-qt and $T/session.env), never the user's screen. Steps go to each process on
stdin (TestSteps.qml, AppMain.qml); every line they print is logged to $T/apps-run/<scenario>.log.

  install   install from the pane (dialog, desktop, launchers in the fake home only), the pane's button as
            Open app and Update app, the update offer under the latest row (update, undo), Settings › Apps
  storage   the app's own window: its Wayland app id, its title; what it saves survives a restart, another
            app can't see it; a second launch raises the first and exits; the profile keeps it in apps/<id>/web
  internet  the network canaries installed as apps: off (dead proxy) and on (the filtering proxy, with a hosts
            file where rebind.lp-test is 127.0.0.1), every row blocked, the listener hears nothing; on while
            running: the restart banner, Restart now; off while online: the proxy closes at once
  versions  updated while its window is open, a version written again, its chat deleted
  fill      a component 100 % high in its app's window, and the calm line about a picture from the internet
  zoom      a diagram installed as an app: its size by the window's keys, and saved as PNG and SVG
  remove    Remove from the app's window; Remove from Settings while the app is open (it closes first);
            nothing left in the fake home's menu, icons, desktop or apps folder

Fails (exit 1) on any check that doesn't hold and on any QML warning. Shots go to design-shots/artifact-apps-2/.
"""
import json
import os
import pathlib
import queue
import re
import socket
import subprocess
import sys
import threading
import time

HERE = pathlib.Path(__file__).resolve().parent
KIT = HERE.parent
REPO = KIT.parent.parent
sys.path.insert(0, str(KIT))
import nogpu  # noqa: E402

T = pathlib.Path(os.environ.get("T", REPO / "target" / "qt-test")).resolve()
PROG = os.environ.get("APP") or str(REPO / "target" / "release" / "locallm-app")
SHOTS = REPO / "design-shots" / "artifact-apps-2"
SESSION = dict(l.strip().split("=", 1) for l in open(T / "session.env") if "=" in l)
T0 = time.monotonic()
# the test folder's path is too long for a socket (108 bytes): a short runtime folder of this run's own,
# removed at the end; the display is named by its full path
RUN = pathlib.Path(f"/tmp/lpa-{os.getpid()}")
failed = []
LOG = None


def log(*a):
    line = "%8.3f %s" % (time.monotonic() - T0, " ".join(str(x) for x in a))
    print(line, flush=True)
    if LOG:
        LOG.write(line + "\n")
        LOG.flush()


def check(ok, what):
    log(("ok    " if ok else "WRONG ") + what)
    if not ok:
        failed.append(what)
    return ok


# a QML warning in either window fails the run (MESA and atspi chatter aside)
QML_WARNING = re.compile(r"(\.qml:\d+|qrc:/.*:\d+|QML |TypeError|ReferenceError|Binding loop)")


class Proc:
    """A program on the private display, behind the GPU wall, with steps on stdin and its lines kept."""

    def __init__(self, name, args, env, wrap_extra=()):
        self.name = name
        self.seen = []
        self.warnings = []
        self.q = queue.Queue()
        w = nogpu.wrap()
        if wrap_extra:
            w = w[:-1] + list(wrap_extra) + ["--"]
        self.p = subprocess.Popen(w + [PROG] + args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        log(name, "pid", self.p.pid, " ".join(args))
        threading.Thread(target=self.read, args=(self.p.stdout, "out"), daemon=True).start()
        threading.Thread(target=self.read, args=(self.p.stderr, "err"), daemon=True).start()

    def read(self, stream, tag):
        for raw in iter(stream.readline, b""):
            text = raw.decode("utf-8", "replace").rstrip("\n")
            if tag == "err" and ("MESA" in text or "atspi" in text or text.startswith("[")):
                # (WAYLAND_DEBUG lines start with "[": kept, not logged)
                self.seen.append(text)
                continue
            log(self.name, tag, text[:400])
            self.seen.append(text)
            self.q.put(text)
            if tag == "err" and QML_WARNING.search(text) and "js:" not in text:
                self.warnings.append(text)

    def send(self, step):
        try:
            self.p.stdin.write((step + "\n").encode())
            self.p.stdin.flush()
        except (BrokenPipeError, ValueError):
            log(self.name, "stdin closed:", step)

    def waitfor(self, text, timeout=20.0, after=0):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            for s in self.seen[after:]:
                if text in s:
                    return s
            try:
                self.q.get(timeout=0.05)
            except queue.Empty:
                pass
        log(self.name, "TIMEOUT waiting for", repr(text))
        return None

    def mark(self, name, prefix, timeout=60):
        n = len(self.seen)
        self.send("log:" + name)
        return self.waitfor(prefix + name, timeout, n)

    def step(self, s, wait_mark=True):
        self.send(s)
        if wait_mark:
            self.mark("after-" + re.sub(r"\W", "_", s)[:40], self.prefix)

    def lines(self, text, after=0):
        return [s for s in self.seen[after:] if text in s]

    def wait_exit(self, timeout=15):
        try:
            self.p.wait(timeout)
        except subprocess.TimeoutExpired:
            log(self.name, "didn't exit: killed")
            self.p.kill()
            self.p.wait()
        log(self.name, "exited", self.p.returncode)
        return self.p.returncode

    def stop(self):
        if self.p.poll() is None:
            self.p.kill()
            self.p.wait()


class Main(Proc):
    prefix = "qt: "

    def __init__(self, home, extra=None):
        super().__init__("main", [], env_for(home, extra))
        check(self.waitfor("qt: first-frame", 40) is not None, "the main window drew its first frame")


class App(Proc):
    prefix = "app: "

    def __init__(self, home, app_id, extra=None, wrap_extra=(), expect=True):
        super().__init__("app", ["--app", app_id], env_for(home, extra), wrap_extra)
        if expect:
            check(self.waitfor("app: first-frame", 40) is not None, f"the app {app_id} drew its first frame")


def env_for(home, extra=None):
    env = {"PATH": "/usr/bin:/bin", "HOME": str(home), "XDG_RUNTIME_DIR": str(RUN), "LANG": "C.UTF-8",
           "DBUS_SESSION_BUS_ADDRESS": SESSION["DBUS_SESSION_BUS_ADDRESS"], "WAYLAND_DISPLAY": str(T / "run" / "lp-qt"),
           "QT_QPA_PLATFORM": "wayland", "NO_AT_BRIDGE": "1", "QT_FORCE_STDERR_LOGGING": "1",
           "LLM_PANEL_QT_STEPS": "log:started", "LLM_PANEL_QT_FAKE": "1",
           "LLM_PANEL_SOCK": str(RUN / "llm-panel.sock"),
           # every XDG folder inside the fake home: launchers land only there
           "XDG_DATA_HOME": str(home / "share"), "XDG_CONFIG_HOME": str(home / "config"),
           "XDG_CACHE_HOME": str(home / "cache"), "XDG_STATE_HOME": str(home / "state")}
    env.update(nogpu.env(str(T)))
    env.update(extra or {})
    return env


def page(title, body):
    return f"<!doctype html><html><head><meta charset=utf-8><title>{title}</title></head><body>{body}</body></html>"


# an app that counts its starts in localStorage and says so in the console (AppMain logs the frame's lines)
COUNTER = page("Counter", """<h1 id=h>Counter VERSION</h1><p>This app counts its starts.</p><script>
const n = Number(localStorage.getItem("starts") || 0) + 1; localStorage.setItem("starts", String(n));
document.getElementById("h").textContent = "Counter VERSION · start " + n;
console.log("STORE starts=" + n + " cookie=" + JSON.stringify(document.cookie));
try { document.cookie = "seen=1; max-age=86400"; } catch (e) {}
const req = indexedDB.open("db", 1); req.onupgradeneeded = () => req.result.createObjectStore("s");
req.onsuccess = () => console.log("STORE indexeddb ok");
</script>""")
# another app, which looks for the counter's key
OTHER = page("Other", """<h1>Other</h1><script>
console.log("STORE other sees starts=" + localStorage.getItem("starts"));</script>""")


def artifact(aid, kind, title, source):
    return f'<artifact id="{aid}" type="{kind}" title="{title}">\n{source}\n</artifact>'


def make_home(name, messages):
    home = T / "apps-run" / name
    subprocess.run(["rm", "-rf", str(home)], check=True)
    for d in ("local-llm/chats", "share", "config", "cache", "state", "Desktop"):
        (home / d).mkdir(parents=True, exist_ok=True)
    chat = {"id": "apps-check-0001", "title": "Apps check", "system": "", "compact": None, "ctx_tokens": 0,
            "updated": time.time(), "messages": messages}
    (home / "local-llm" / "chats" / "apps-check-0001.json").write_text(json.dumps(chat))
    return home


def installed(home):
    apps = home / "local-llm" / "apps"
    return sorted(p.name for p in apps.iterdir() if not p.name.startswith(".")) if apps.is_dir() else []


def launchers(home):
    out = []
    for base in ("share/applications", "share/icons", "Desktop"):
        for p in (home / base).rglob("*"):
            if p.is_file():
                out.append(str(p.relative_to(home)))
    return sorted(out)


def real_untouched(since):
    """Nothing written in the user's own app menu, icons, desktop or LLM Panel folder."""
    real = pathlib.Path(os.path.expanduser("~"))
    newer = []
    for d in (real / ".local/share/applications", real / ".local/share/icons/hicolor", real / "Desktop", real / "local-llm/apps"):
        if d.exists():
            for p in d.rglob("*"):
                try:
                    if p.stat().st_mtime > since:
                        newer.append(str(p))
                except OSError:
                    pass
    return newer


def shot(proc, name):
    path = SHOTS / f"{name}.png"
    n = len(proc.seen)
    proc.send(f"shot:{path}")
    proc.waitfor(f"shot {path}", 20, n)


def first_id(home):
    ids = installed(home)
    return ids[0] if ids else ""


def install_from_pane(m, art, name, desk, net, shot_name=None):
    m.step(f"art:{art}")
    m.step("wait:800")
    m.step(f"installask:{name}")
    if shot_name:
        m.step("wait:400")
        shot(m, shot_name)
    n = len(m.seen)
    m.send(f"installgo:{desk}:{net}")
    line = m.waitfor("qt: installed ", 30, n)
    check(line is not None and "failed" not in line, f"installed {name}: {line}")
    return line.split("qt: installed ", 1)[1].strip() if line else ""


def scenario_install():
    v1 = COUNTER.replace("VERSION", "v1")
    v2 = COUNTER.replace("VERSION", "v2")
    home = make_home("install", [
        {"role": "user", "content": "Make me a counter app."},
        {"role": "assistant", "content": "Here it is.\n\n" + artifact("counter", "html", "Start Counter", v1)},
        {"role": "user", "content": "Make it say v2."},
        {"role": "assistant", "content": "Done.\n\n" + artifact("counter", "html", "Start Counter", v2)},
    ])
    since = time.time()
    m = Main(home)
    m.step("open:Apps check")
    m.step("art:0")
    m.step("wait:1500")
    m.step("appbutton")
    check(bool(m.lines("qt: appbutton Install as app")), "the pane offers Install as app")
    shot(m, "pane-install")
    app_id = install_from_pane(m, 0, "Start Counter", 1, 0, "install-dialog")
    m.step("wait:300")
    shot(m, "install-done")
    m.step("installopen", False)
    check(m.waitfor("app: first-frame", 40) is not None, "Open it started the app's window")
    m.waitfor("STORE starts=2", 20)
    m.step("wait:500")
    m.step("appbutton")
    check(bool(m.lines("qt: appbutton Open app")), "the pane says Open app once installed")
    files = launchers(home)
    log("launchers:", files)
    did = f"llm-panel-app-{app_id}"
    check(f"share/applications/{did}.desktop" in files, "the menu's launcher is in the fake XDG_DATA_HOME")
    check(f"Desktop/{did}.desktop" in files, "the desktop's launcher is in the fake desktop")
    check(sum(1 for f in files if f.startswith("share/icons/hicolor/") and f.endswith(f"/{did}.png")) == 8, "8 icon sizes in the fake hicolor")
    desktop = (home / "share/applications" / f"{did}.desktop").read_text()
    log("desktop file:\n" + desktop)
    check(f"--app {app_id}" in desktop and f"StartupWMClass={did}" in desktop, "the launcher starts --app <id> under its own class")
    check(os.access(home / "Desktop" / f"{did}.desktop", os.X_OK), "the desktop's launcher is executable")
    # the version shown is v2, the app runs v1: Update app, and the offer under the latest row
    m.step("art:1")
    m.step("wait:800")
    m.step("appbutton")
    check(bool(m.lines("qt: appbutton Update app installed=true app=v1 shown=v2")), "v2 in the pane: Update app")
    shot(m, "pane-update")
    m.step("closeart")
    m.step("end")
    m.step("offer:1")
    check(bool(m.lines("qt: offer 1 offer Start Counter v1->v2")), "the latest row offers the update")
    m.step("offer:0")
    check(bool(m.lines("qt: offer 0 none")), "the earlier row offers nothing")
    m.step("wait:300")
    shot(m, "offer")
    n = len(m.seen)
    m.send("offerclick:1:update")
    check(m.waitfor("apps finished update", 20, n) is not None, "the offer's Update ran")
    m.step("wait:400")
    m.step("offer:1")
    check(bool(m.lines("qt: offer 1 done Start Counter v1->v2")), "the offer says it's updated, with Undo")
    shot(m, "offer-done")
    man = json.loads((home / "local-llm/apps" / app_id / "app.json").read_text())
    check(man["version"] == 2 and man["previous"]["version"] == 1, "app.json: v2, the v1 copy kept for Undo")
    n = len(m.seen)
    m.send("offerclick:1:undo")
    check(m.waitfor("apps finished undo", 20, n) is not None, "Undo ran")
    m.step("wait:400")
    m.step("offer:1")
    check(bool(m.lines("qt: offer 1 offer Start Counter v1->v2")), "after Undo the offer is back")
    man = json.loads((home / "local-llm/apps" / app_id / "app.json").read_text())
    check(man["version"] == 1, "app.json: v1 again")
    # Settings › Apps
    m.step("settings:apps")
    m.step("wait:1200")
    shot(m, "settings-apps")
    m.step("apps")
    lst = json.loads(m.lines("qt: apps [")[-1].split("qt: apps ", 1)[1])
    log("list:", lst)
    check(len(lst) == 1 and lst[0]["latest"] == 2 and lst[0]["running"] and lst[0]["desktop"], "the list: one app, v2 in its chat, running, on the desktop")
    m.step("settingsclose")
    m.send("quit")
    m.wait_exit()
    # the app's window was started by the main one: it goes on by itself, so close it by its socket
    sock = RUN / f"{did}.sock"
    if sock.exists():
        s = socket.socket(socket.AF_UNIX)
        s.connect(str(sock))
        s.sendall(b"close\n")
        s.close()
    time.sleep(2)
    newer = real_untouched(since)
    check(not newer, "nothing written in the real menu, icons, desktop or apps folder" + (f": {newer}" if newer else ""))
    return m


def scenario_storage():
    home = make_home("storage", [
        {"role": "user", "content": "A counter and another app."},
        {"role": "assistant", "content": "Two apps.\n\n" + artifact("counter", "html", "Start Counter", COUNTER.replace("VERSION", "v1"))
         + "\n\n" + artifact("other", "html", "Other App", OTHER)},
    ])
    m = Main(home)
    m.step("open:Apps check")
    counter = install_from_pane(m, 0, "Start Counter", 0, 0)
    other = install_from_pane(m, 1, "Other App", 0, 0)
    m.send("quit")
    m.wait_exit()
    did = f"llm-panel-app-{counter}"
    a = App(home, counter, {"WAYLAND_DEBUG": "client"})
    # (it ran in the pane once, and what it saved there came along: a copy)
    check(a.waitfor("STORE starts=2", 30) is not None, "the app starts with what was saved in the pane (starts=2)")
    a.step("wait:600")
    check(any(f'set_app_id("{did}")' in s for s in a.seen), f"Wayland app id {did}")
    check(any(f'set_title("Start Counter")' in s for s in a.seen), "the window's title is the app's name")
    a.step("state")
    a.step("storage")
    st = a.lines("app: storage ")[-1]
    web = str(home / "local-llm/apps" / counter / "web")
    check(f"path={web}" in st and f"profile={web}" in st and "offTheRecord=false" in st and "safe=true" in st, "the profile keeps its data in apps/<id>/web")
    shot(a, "app")
    a.step("menu")
    a.step("wait:300")
    shot(a, "app-menu")
    a.step("menuclose")
    a.step("about")
    a.step("wait:300")
    shot(a, "app-about")
    a.step("aboutclose")
    # a second launch: raises this one, exits at once
    b = App(home, counter, expect=False)
    rc = b.wait_exit(20)
    check(rc == 0, "a second launch of the same app exits 0")
    a.send("quit")
    a.wait_exit()
    files = [str(p.relative_to(home)) for p in (home / "local-llm/apps" / counter / "web").rglob("*") if p.is_file()]
    log("web files:", len(files), files[:12])
    check(any("Local Storage" in f for f in files), "localStorage is on disk in apps/<id>/web")
    check(not any("Cookies" == pathlib.Path(f).name for f in files), "no cookie file kept")
    a = App(home, counter)
    check(a.waitfor("STORE starts=3", 30) is not None, "what it saved survives a restart (starts=3), and the pane's copy isn't put over it")
    a.step("wait:600")
    check(not (home / "local-llm/apps" / counter / "start-data.json").exists(), "the pane's copy is gone once the app has it")
    st = a.lines("STORE starts=3")
    check(bool(st) and 'cookie=""' in st[-1], "cookies don't survive a restart")
    a.send("quit")
    a.wait_exit()
    o = App(home, other)
    check(o.waitfor("STORE other sees starts=null", 30) is not None, "another app can't read the first app's storage")
    o.send("quit")
    o.wait_exit()
    stray = [str(p.relative_to(home)) for p in (home / "cache").rglob("*") if p.is_file()] + \
            [str(p.relative_to(home)) for p in (home / "share").rglob("*") if p.is_file() and "applications" not in str(p) and "icons" not in str(p)]
    log("files outside the apps' folders:", stray[:20])
    check(not any(did in s for s in stray), "the app keeps nothing of its own outside its folder")
    return a


def listen():
    hits = []
    tcp4 = socket.create_server(("127.0.0.1", 0))
    port = tcp4.getsockname()[1]
    socks = [tcp4]
    try:
        socks.append(socket.create_server(("::1", port), family=socket.AF_INET6))
    except OSError:
        pass

    def take(s):
        while True:
            try:
                c, addr = s.accept()
            except OSError:
                return
            c.settimeout(0.3)
            try:
                first = c.recv(200).split(b"\r\n")[0].decode("latin-1")
            except OSError:
                first = ""
            hits.append("tcp %s %s" % (addr[0], first or "(nothing)"))
            c.close()

    for s in socks:
        threading.Thread(target=take, args=(s,), daemon=True).start()
    udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    udp.bind(("127.0.0.1", port))

    def take_udp():
        while True:
            data, _ = udp.recvfrom(2048)
            hits.append("udp %d bytes" % len(data))

    threading.Thread(target=take_udp, daemon=True).start()
    return port, hits


REPORTER = """<script>setTimeout(() => { for (const tr of document.querySelectorAll("#t tr"))
  console.log("CANARY " + [...tr.cells].map((c) => c.textContent).join(" | ")); console.log("CANARY done"); }, 6500);</script>
"""


def canary_rows(proc, after):
    rows = [s.split("CANARY ", 1)[1] for s in proc.seen[after:] if "app page: CANARY " in s]
    return [r for r in rows if r != "done"], "done" in rows


def scenario_internet():
    port, hits = listen()
    c1 = (KIT / "canary.html").read_text().replace("PORT", str(port)).replace("</body>", REPORTER + "</body>")
    c2 = (KIT / "canary-net.html").read_text().replace("__PORT__", str(port)).replace("__OWN6__", "").replace("__PUBLIC__", "")
    home = make_home("internet", [
        {"role": "user", "content": "Two canaries."},
        {"role": "assistant", "content": "Here.\n\n" + artifact("canary", "html", "Network canary", c1) + "\n\n" + artifact("canarynet", "html", "Internet canary", c2)},
    ])
    m = Main(home)
    m.step("open:Apps check")
    m.step("wait:300")
    before = len(hits)
    a1 = install_from_pane(m, 0, "Network canary", 0, 0)
    a2 = install_from_pane(m, 1, "Internet canary", 0, 0)
    m.step("wait:500")
    check(len(hits) == before, "the pane's canaries reached nothing while installing")
    m.send("quit")
    m.wait_exit()
    # the proxy's own lookups: rebind.lp-test leads here, as a rebinding DNS would
    hosts = T / "apps-run" / "hosts"
    hosts.write_text("127.0.0.1 localhost rebind.lp-test\n::1 localhost rebind6.lp-test\n")
    nss = T / "apps-run" / "nsswitch.conf"
    nss.write_text("hosts: files\n")
    wrap = ["--ro-bind", str(hosts), "/etc/hosts", "--ro-bind", str(nss), "/etc/nsswitch.conf"]
    for mode in ("off", "on"):
        for app_id, name in ((a1, "canary"), (a2, "canary-net")):
            if mode == "on":
                man = home / "local-llm/apps" / app_id / "app.json"
                j = json.loads(man.read_text())
                j["internet"] = True
                man.write_text(json.dumps(j))
            before = len(hits)
            a = App(home, app_id, wrap_extra=wrap)
            n0 = len(a.seen)
            a.waitfor("app page: CANARY done", 40, n0)
            a.step("wait:1500")
            rows, done = canary_rows(a, n0)
            wrong = [r for r in rows if not r.split(" | ", 1)[-1].startswith("blocked")]
            check(done and rows and not wrong, f"internet {mode}, {name}: {len(rows)} rows, all blocked" + (f"; not blocked: {wrong}" if wrong else ""))
            a.step("state")
            st = a.lines("app: state ")[-1]
            check(f"online={'true' if mode == 'on' else 'false'}" in st, f"internet {mode}: the window is {'online' if mode == 'on' else 'offline'}")
            opened = a.lines("app-net: Opened")
            refused = a.lines("app-net: Refused")
            log(f"proxy: {len(refused)} refused, {len(opened)} opened")
            if mode == "on":
                # canary.html's local requests stop at the request filter, before the proxy; canary-net's
                # names that only resolve to local addresses reach it and are refused there
                check(not opened and (name == "canary" or len(refused) > 0), "the filtering proxy opened no tunnel" + (" and refused the local ones" if name != "canary" else ""))
            shot(a, f"canary-{mode}-{name}")
            a.send("quit")
            a.wait_exit()
            heard = hits[before:]
            check(not heard, f"internet {mode}, {name}: the listener heard nothing" + (f": {heard}" if heard else ""))
    # switched while running: on → the restart banner; Restart now → online; off → closed at once
    man = home / "local-llm/apps" / a1 / "app.json"
    j = json.loads(man.read_text())
    j["internet"] = False
    man.write_text(json.dumps(j))
    a = App(home, a1, wrap_extra=wrap)
    a.step("wait:1500")
    a.step("internet:1")
    a.step("wait:300")
    a.step("state")
    check("internet=true online=false" in a.lines("app: state ")[-1] and "restartBanner=true" in a.lines("app: state ")[-1], "turned on while offline: the restart banner")
    shot(a, "app-restart")
    n = len(a.seen)
    a.send("restart")
    a.wait_exit()
    # the new window inherits this one's stdin and stdout
    check(a.waitfor("app: first-frame", 40, n) is not None, "Restart now started it again")
    a.waitfor("app page: CANARY done", 40, n)
    a.step("wait:1000")
    a.step("state")
    check("online=true" in a.lines("app: state ")[-1], "after the restart it's online")
    check(bool(a.lines("blocked: ")), "a refused local address reached the window")
    shot(a, "app-blocked-local")
    n = len(a.seen)
    a.step("internet:0")
    a.step("wait:1500")
    a.step("state")
    check("internet=false online=false" in a.lines("app: state ")[-1], "turned off while online: offline at once")
    check(bool(a.lines("app: loaded ", n)), "the page was loaded again")
    a.send("quit")
    a.wait_exit()
    return a


def scenario_remove():
    home = make_home("remove", [
        {"role": "user", "content": "Two counters."},
        {"role": "assistant", "content": "Two.\n\n" + artifact("one", "html", "First Counter", COUNTER.replace("VERSION", "1"))
         + "\n\n" + artifact("two", "html", "Second Counter", COUNTER.replace("VERSION", "2"))},
    ])
    m = Main(home)
    m.step("open:Apps check")
    first = install_from_pane(m, 0, "First Counter", 1, 0)
    second = install_from_pane(m, 1, "Second Counter", 1, 1)
    m.send("quit")
    m.wait_exit()
    check(len(installed(home)) == 2 and len(launchers(home)) == 2 * 10, "two apps, each with a menu launcher, a desktop launcher and 8 icons")
    # from the app's own window
    a = App(home, first)
    a.waitfor("STORE starts=2", 30)
    a.step("removeask")
    a.step("wait:300")
    shot(a, "app-remove")
    a.send("remove")
    a.wait_exit()
    check(installed(home) == [second], "Remove in its window: the app's folder is gone")
    check(not any(f"llm-panel-app-{first}" in f for f in launchers(home)), "and its launchers and icons")
    # from Settings, while the app is open
    b = App(home, second)
    b.waitfor("STORE starts=2", 30)
    m = Main(home)
    m.step("settings:apps")
    m.step("wait:1500")
    m.step("apps")
    lst = json.loads(m.lines("qt: apps [")[-1].split("qt: apps ", 1)[1])
    check(len(lst) == 1 and lst[0]["running"] and lst[0]["internet"], "Settings lists it running, internet on")
    shot(m, "settings-apps-one")
    m.step(f"appsop:setInternet:{second}:0")
    m.step("wait:300")
    b.step("state")
    check("internet=false online=false" in b.lines("app: state ")[-1], "Settings turned its internet off: the open window follows at once")
    m.step(f"appsop:setInternet:{second}:1")
    m.step("wait:300")
    m.step("apps")
    lst = json.loads(m.lines("qt: apps [")[-1].split("qt: apps ", 1)[1])
    # the window started online, so turning it on again opens its proxy at once
    check(lst[0]["internet"] and not lst[0]["pending"], "on again: the window that started online has it at once")
    b.step("state")
    check("internet=true online=true" in b.lines("app: state ")[-1], "and the window is online again")
    n = len(m.seen)
    m.send(f"appsop:remove:{second}")
    check(m.waitfor("apps finished remove", 20, n) is not None and not m.lines("error:", n), "Settings' Remove finished")
    check(b.wait_exit(10) == 0, "the open window closed for it")
    m.step("wait:500")
    shot(m, "settings-apps-empty")
    m.send("quit")
    m.wait_exit()
    check(installed(home) == [], "no app left")
    check(launchers(home) == [], "no launcher or icon left in the fake home")
    left = [p.name for p in (home / "local-llm/apps").iterdir()]
    check(left == [], f"nothing left in apps/: {left}")
    return m


def scenario_versions():
    """An app updated while its window is open, its version written again in the chat, its chat deleted."""
    page_of = lambda v: COUNTER.replace("VERSION", v)
    says = lambda v: {"role": "assistant", "content": artifact("counter", "html", "Counter", page_of(v))}
    home = make_home("versions", [{"role": "user", "content": "A counter."}, says("v1")])
    chat = home / "local-llm/chats/apps-check-0001.json"

    def write(*replies):
        c = json.loads(chat.read_text())
        c["messages"] = [{"role": "user", "content": "A counter."}, *replies]
        chat.write_text(json.dumps(c))

    m = Main(home)
    m.step("open:Apps check")
    app_id = install_from_pane(m, 0, "Counter", 0, 0)
    a = App(home, app_id)
    a.waitfor("STORE starts=2", 30)

    def entry():
        n = len(m.seen)
        m.step("settings:apps")
        m.step("appsrefresh")
        m.step("wait:500")
        m.step("apps")
        return json.loads(m.lines("qt: apps [", n)[-1].split("qt: apps ", 1)[1])[0]

    cut = {"role": "assistant", "content": '<artifact id="counter" type="html" title="Counter">\n<h1>cut'}
    write(says("v1"), cut, says("v3"))
    e = entry()
    check(e["latest"] == 3 and not e["rewritten"], "a version that was never finished keeps its number: v3 is the latest")
    n = len(m.seen)
    m.send(f"appsop:updateFromChat:{app_id}")
    check(m.waitfor("apps finished update", 20, n) is not None and not m.lines("error:", n), "updated to it")
    a.step("wait:500")
    a.step("state")
    check("version=1 newVersion=3" in a.lines("app: state ")[-1], "the open window says v3 starts with the next start")
    shot(a, "app-new-version")
    a.send("quit")
    a.wait_exit()
    write(says("v1"), cut, says("v3, again"))
    e = entry()
    check(e["version"] == 3 and e["latest"] == 3 and e["rewritten"], "v3 written again in the chat is an update too")
    chat.unlink()
    e = entry()
    check(not e["rewritten"] and e["latest"] == 3, "with its chat deleted there's nothing to update to")
    b = App(home, app_id)
    check(b.waitfor("STORE starts=", 30) is not None, "and the app still runs")
    m.send("quit")
    m.wait_exit()
    b.send("quit")
    b.wait_exit()
    return m


def scenario_zoom():
    """A diagram from a plain code block, installed: its size and its files in the app's own window."""
    flow = "```mermaid\nflowchart LR\n  A[Write] --> B{Works?}\n  B -->|yes| C[Ship]\n  B -->|no| A\n```"
    home = make_home("zoom", [{"role": "user", "content": "The steps?"}, {"role": "assistant", "content": "These:\n\n" + flow}])
    m = Main(home)
    m.step("open:Apps check")
    m.step("openas:0")
    m.step("wait:900")
    m.step("installask:Steps")
    n = len(m.seen)
    m.send("installgo:0:0")
    line = m.waitfor("qt: installed ", 30, n)
    check(line is not None and "failed" not in line, f"a code block installed as an app: {line}")
    a = App(home, line.split("qt: installed ", 1)[1].strip())
    a.step("wait:1500")
    a.step("zoom")
    check("drawing=true usable=true" in a.lines("app: zoom ")[-1], "the app's window has the size buttons")
    a.step("zoom:in")
    a.step("wait:300")
    a.step("zoom")
    check(" free " in a.lines("app: zoom ")[-1], "larger: " + a.lines("app: zoom ")[-1])
    shot(a, "app-zoom")
    for what, name, head in [("png", "steps.png", b"\x89PNG"), ("svg", "steps.svg", b"<?xml")]:
        n = len(a.seen)
        a.send("zoom:" + what)
        check(a.waitfor("page saves", 10, n) is not None, f"{what}: the window asks where to")
        a.step(f"pagesave:{home}/{name}")
        a.step("wait:400")
        f = home / name
        check(f.is_file() and f.read_bytes().startswith(head), f"{name} is written")
    for p in (a, m):
        p.send("quit")
        p.wait_exit()
    return m


def scenario_fill():
    """A component that is 100 % high fills its app's window; a picture from the internet is told of calmly."""
    pages = KIT / "artifact-pages"
    words = "\n\n".join([artifact("fill", "react", "Fill", (pages / "fill-full.jsx").read_text()), artifact("team", "html", "Team", (pages / "soft-picture.html").read_text())])
    home = make_home("fill", [{"role": "user", "content": "Two"}, {"role": "assistant", "content": words}])
    m = Main(home)
    m.step("open:Apps check")
    ids = [install_from_pane(m, i, n, 0, 0) for i, n in enumerate(("Fill", "Team"))]
    a = App(home, ids[0])
    check(a.waitfor("CHECK full ok", 10, 0) is not None, "the component fills the app's window")
    shot(a, "app-fill")
    b = App(home, ids[1])
    b.step("wait:1200")
    b.step("state")
    check("absent=true" in b.lines("app: state ")[-1] and "blocked= " in b.lines("app: state ")[-1], "the picture is told of calmly: " + b.lines("app: state ")[-1])
    shot(b, "app-absent")
    for p in (a, b, m):
        p.send("quit")
        p.wait_exit()
    return m


SCENARIOS = {"fill": scenario_fill, "versions": scenario_versions, "zoom": scenario_zoom, "install": scenario_install, "storage": scenario_storage, "internet": scenario_internet, "remove": scenario_remove}


def main():
    global LOG
    SHOTS.mkdir(parents=True, exist_ok=True)
    RUN.mkdir(mode=0o700)
    (T / "apps-run").mkdir(parents=True, exist_ok=True)
    warnings = []
    for name in sys.argv[1:] or list(SCENARIOS):
        LOG = open(T / "apps-run" / f"{name}.log", "w")
        log("== scenario", name)
        procs = []
        orig = Proc.__init__

        def track(self, *a, **k):
            orig(self, *a, **k)
            procs.append(self)

        Proc.__init__ = track
        try:
            SCENARIOS[name]()
        except Exception as e:  # a crash in the driver is a failure too
            import traceback
            traceback.print_exc()
            failed.append(f"{name}: {e!r}")
        finally:
            Proc.__init__ = orig
            for p in procs:
                p.stop()
                warnings += [f"{name} {p.name}: {w}" for w in p.warnings]
        LOG.close()
        LOG = None
    subprocess.run(["rm", "-rf", str(RUN)])
    for w in warnings:
        print("QML WARNING", w)
    if failed or warnings:
        print("FAILED:\n  " + "\n  ".join(failed + [f"{len(warnings)} QML warnings"] * bool(warnings)))
        sys.exit(1)
    print("all as expected")


if __name__ == "__main__":
    main()
