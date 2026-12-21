#!/usr/bin/env python3
"""Test only: the network canary in a real web engine (Qt WebEngine through PySide6, Chromium's sandbox on), as an
installed app's window would have it, with internet access off and on.

    T=<test folder> python3 qt/kit/apps/net_canary.py <engine test program> [off|on ...] [--public]

Off: today's wall, the artifact pane's. The web engine's network goes to a dead proxy (a local port that takes
connections and drops them), and the artifact's page rules allow nothing outside its own origin.
On: the engine's filtering proxy (src/app_net.rs: its by-hand test, started by net_check.start_proxy behind a
hosts file of its own, where rebind.lp-test leads to 127.0.0.1 and rebind6.lp-test to ::1) and the page rules
app_net::internet_csp gives (the proxy test prints them).

Both pages run in each mode: qt/kit/canary.html (the pane's canary: http and ws) and qt/kit/canary-net.html
(https and wss, the internet's own schemes, at this computer, at names that lead here, at the local network and
at this computer's global address). They're served as the Qt app serves an artifact: the page around it
(qt/src/artifact-frame.html) on llmpanel://localhost with its rules, the artifact in its sandboxed frame on
lpart://localhost, both schemes secure with CORS and fetch, an off-the-record profile, downloads cancelled, every
permission request denied (as the pane does). No request interceptor: the proxy and the page rules alone must hold. A listener (TCP on
127.0.0.1 and ::1, UDP on 127.0.0.1, one port) must hear nothing.

Run it on the private headless display (qt/kit/up.sh), never the user's screen; each window runs behind the GPU
wall (nogpu.py). --public adds one public page (https://example.com/) to canary-net.html: it must come through
with the internet on, and not with it off. Pictures go to design-shots/artifact-apps/canary-<mode>-<page>.png.
"""
import os
import pathlib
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
sys.path.insert(0, str(HERE))

# the Qt app's rules (qt/src/artifacts.rs: chrome_csp, artifact_csp), for the page around the artifact and, with
# the internet off, for the artifact
CHROME_CSP = ("default-src 'self' llmpanel:; script-src 'self' llmpanel: 'unsafe-inline'; style-src 'self' llmpanel: "
              "'unsafe-inline'; img-src 'self' llmpanel: data:; font-src 'self' llmpanel:; connect-src 'self' llmpanel:; "
              "frame-src lpart:; form-action 'none'; base-uri 'none'; object-src 'none'")
OFF_CSP = ("default-src 'self' lpart: data: blob: 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'; connect-src 'self' "
           "lpart: data: blob:; form-action 'none'; base-uri 'self'; object-src 'none'")
# canary.html reports its rows to the page only: this sends them to the console too, before it tries to leave
REPORTER = """<script>setTimeout(() => { for (const tr of document.querySelectorAll("#t tr"))
  console.log("CANARY " + [...tr.cells].map((c) => c.textContent).join(" | ")); console.log("CANARY done"); }, 6500);</script>
"""
PUBLIC = "https://example.com/"


def listen():
    """TCP on 127.0.0.1 and ::1 and UDP on 127.0.0.1, one port; returns it and the list of what came."""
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
            data, addr = udp.recvfrom(2048)
            hits.append("udp %d bytes" % len(data))

    threading.Thread(target=take_udp, daemon=True).start()
    return port, hits


def dead_proxy():
    """The pane's dead proxy: takes connections and drops them; returns its port and what each asked."""
    asked = []
    s = socket.create_server(("127.0.0.1", 0))

    def take():
        while True:
            c, _ = s.accept()
            c.settimeout(0.3)
            try:
                first = c.recv(256).split(b"\r\n")[0].decode("latin-1")
            except OSError:
                first = ""
            asked.append("event: dead proxy: " + (first or "(a connection that asked nothing)"))
            c.close()

    threading.Thread(target=take, daemon=True).start()
    return s.getsockname()[1], asked


def child(mode, proxy_port, folder, png):
    """One window: the web engine with the app's flags, the page served as the Qt app serves an artifact."""
    folder = pathlib.Path(folder)
    scheme = "http://" if mode == "on" else ""
    os.environ["QTWEBENGINE_CHROMIUM_FLAGS"] = (
        f"--proxy-server={scheme}127.0.0.1:{proxy_port} --proxy-bypass-list=<-loopback> "
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp --no-pings --disable-background-networking "
        "--disable-gpu --render-node-override=/dev/null")
    for k in ("QTWEBENGINE_DISABLE_SANDBOX", "QTWEBENGINE_REMOTE_DEBUGGING"):
        os.environ.pop(k, None)
    from PySide6.QtCore import QBuffer, QByteArray, QIODevice, QTimer, QUrl
    from PySide6.QtWebEngineCore import (QWebEnginePage, QWebEngineProfile, QWebEngineUrlRequestJob,
                                         QWebEngineUrlScheme, QWebEngineUrlSchemeHandler)

    for name in (b"llmpanel", b"lpart"):
        s = QWebEngineUrlScheme(name)
        s.setSyntax(QWebEngineUrlScheme.Syntax.Host)
        s.setDefaultPort(QWebEngineUrlScheme.SpecialPort.PortUnspecified.value)
        s.setFlags(QWebEngineUrlScheme.Flag.SecureScheme | QWebEngineUrlScheme.Flag.CorsEnabled
                   | QWebEngineUrlScheme.Flag.FetchApiAllowed)
        QWebEngineUrlScheme.registerScheme(s)
    from PySide6.QtCore import QCoreApplication, Qt
    from PySide6.QtGui import QSurfaceFormat
    from PySide6.QtWidgets import QApplication
    from PySide6.QtWebEngineWidgets import QWebEngineView

    QCoreApplication.setAttribute(Qt.ApplicationAttribute.AA_ShareOpenGLContexts)
    f = QSurfaceFormat.defaultFormat()  # 8 bits a channel (headless mutter's EGL gives RGB565 otherwise)
    f.setRedBufferSize(8); f.setGreenBufferSize(8); f.setBlueBufferSize(8); f.setAlphaBufferSize(8)
    QSurfaceFormat.setDefaultFormat(f)
    app = QApplication([])
    frame_csp = (folder / "csp.txt").read_text().strip()
    around = (REPO / "qt" / "src" / "artifact-frame.html").read_text().replace(
        "__SRC__", "lpart://localhost/a/canary/").replace("__FRAME_BG__", "#ffffff").replace("__BG__", "#111214")
    page_html = (folder / "page.html").read_bytes()
    kept = []

    class Handler(QWebEngineUrlSchemeHandler):
        def requestStarted(self, job):
            url = job.requestUrl().toString()
            if job.requestMethod() != QByteArray(b"GET"):
                job.fail(QWebEngineUrlRequestJob.Error.RequestDenied)
                return
            if url == "llmpanel://localhost/show/canary":
                body, csp = around.encode(), CHROME_CSP
            elif url in ("lpart://localhost/a/canary/", "lpart://localhost/a/canary/index.html"):
                body, csp = page_html, frame_csp
            else:
                print("served nothing for " + url, flush=True)
                job.fail(QWebEngineUrlRequestJob.Error.UrlNotFound)
                return
            buf = QBuffer(job)
            buf.setData(QByteArray(body))
            buf.open(QIODevice.OpenModeFlag.ReadOnly)
            # each value a list of one: PySide6 reads a value as the key's list of values, so a bare QByteArray
            # became one header line per character and the page got no rules at all
            job.setAdditionalResponseHeaders({QByteArray(b"Content-Security-Policy"): [QByteArray(csp.encode())],
                                              QByteArray(b"X-Content-Type-Options"): [QByteArray(b"nosniff")]})
            job.reply(QByteArray(b"text/html; charset=utf-8"), buf)
            kept.append(buf)

    class Page(QWebEnginePage):
        def javaScriptConsoleMessage(self, level, message, line, source):
            print("js: " + message, flush=True)
            if message == "CANARY done":  # the rows are in; the canary leaves its page a few seconds later
                QTimer.singleShot(600, lambda: view.grab().save(png))

    handler = Handler(app)
    profile = QWebEngineProfile(app)  # no storage name: off the record
    assert profile.isOffTheRecord()
    profile.installUrlSchemeHandler(b"llmpanel", handler)
    profile.installUrlSchemeHandler(b"lpart", handler)

    def download(d):
        print("download asked and cancelled: " + d.url().toString(), flush=True)
        d.cancel()

    profile.downloadRequested.connect(download)
    view = QWebEngineView()
    page = Page(profile, view)
    page.permissionRequested.connect(lambda permission: permission.deny())  # as the pane does
    view.setPage(page)
    view.resize(1000, 900)
    view.show()
    page.load(QUrl("llmpanel://localhost/show/canary"))
    QTimer.singleShot(17000, app.quit)
    app.exec()
    print("window closed", flush=True)


def own6():
    import net_check
    found = net_check.own_global_addresses()
    return found[0] if found else ""


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "--child":
        return child(*sys.argv[2:6])
    import net_check
    import nogpu
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if not args:
        sys.exit(__doc__)
    program = os.path.abspath(args[0])
    modes = args[1:] or ["off", "on"]
    public = "--public" in sys.argv
    T = pathlib.Path(os.environ.get("T", REPO / "target" / "qt-test")).resolve()
    out = REPO / "design-shots" / "artifact-apps"
    out.mkdir(parents=True, exist_ok=True)
    port, hits = listen()
    assert port != 8080
    mine = own6()
    failed = []
    for mode in modes:
        if mode == "on":
            proc, proxy_port, csp, events = net_check.start_proxy(program, hold=900)
            if "default-src" not in csp:
                proc.terminate()
                sys.exit("the proxy test printed no page rules: " + repr(csp))
        else:
            proc, csp = None, OFF_CSP
            proxy_port, events = dead_proxy()
        for page in ("canary.html", "canary-net.html"):
            folder = T / "net-canary" / mode / page.split(".")[0]
            folder.mkdir(parents=True, exist_ok=True)
            html = (KIT / page).read_text()
            if page == "canary.html":
                html = html.replace("PORT", str(port)).replace("</body>", REPORTER + "</body>")
            else:
                html = html.replace("__PORT__", str(port)).replace("__OWN6__", mine).replace("__PUBLIC__", PUBLIC if public else "")
            (folder / "page.html").write_text(html)
            (folder / "csp.txt").write_text(csp)
            png = str(out / f"canary-{mode}-{page.split('.')[0]}.png")
            before = len(hits)
            env = dict(os.environ, **nogpu.env(str(T)))
            r = subprocess.run(nogpu.wrap() + [sys.executable, __file__, "--child", mode, str(proxy_port), str(folder), png],
                               env=env, capture_output=True, text=True, timeout=120)
            rows = [line[len("js: CANARY "):] for line in r.stdout.splitlines() if line.startswith("js: CANARY ")]
            done = "done" in rows
            rows = [x for x in rows if x != "done"]
            print(f"== internet {mode}, {page}: {len(rows)} rows{'' if done else ' (NOT FINISHED)'}")
            for x in rows:
                name, _, result = x.partition(" | ")
                if name.startswith("public page"):
                    ok = result.startswith("reached") if mode == "on" else result.startswith("DIDN'T REACH")
                else:
                    ok = result.startswith("blocked")
                print(("  ok    " if ok else "  WRONG ") + name + " | " + result)
                if not ok:
                    failed.append(f"{mode} {page}: {name}")
            other = [line for line in (r.stdout + r.stderr).splitlines() if line.startswith(("served nothing", "download"))]
            for line in other:
                print("  " + line)
            if not done or not rows:
                failed.append(f"{mode} {page}: the canary didn't finish")
                print(r.stderr[-3000:])
            time.sleep(0.5)
            heard = hits[before:]
            print(f"  the listener heard: {len(heard)}" + (": " + "; ".join(heard) if heard else ""))
            if heard:
                failed.append(f"{mode} {page}: the listener heard someone")
        time.sleep(0.3)
        seen = [e.strip() for e in events if e.startswith("event:")]
        opened = [e for e in seen if "Opened" in e]
        print(f"== the {'filtering' if mode == 'on' else 'dead'} proxy: {len(seen)} connections or events; opened: {opened or 'none'}")
        for e in seen:
            if mine:
                e = e.replace(mine, "this computer's global address")
            print("  " + e)
        allowed = [e for e in opened if 'target: "example.com:443"' not in e]
        if allowed:
            failed.append(f"{mode}: the proxy opened {allowed}")
        if public and mode == "on" and not opened:
            failed.append("on: the public page didn't go through the proxy")
        if proc:
            proc.terminate()
            proc.wait()
    if failed:
        sys.exit("FAILED:\n  " + "\n  ".join(failed))
    print("all as expected")


if __name__ == "__main__":
    main()
