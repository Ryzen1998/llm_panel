#!/usr/bin/env python3
"""Test only: the internet proxy of installed apps (src/app_net.rs) for real, with curl as its client.

    python3 qt/kit/apps/net_check.py <engine test program> [--public]

The engine's test program (`cargo test --release -p llm-panel-engine --no-run` prints it) runs its
by-hand test `a_proxy_to_try_by_hand`: the proxy with the real rules. It runs in bwrap with a hosts
file of its own, where `rebind.lp-test` is 127.0.0.1 and `rebind6.lp-test` is ::1 (a public name
whose answer is this computer: DNS rebinding), and nsswitch reading that file first, then DNS.

A listener on 127.0.0.1 and ::1 (one port) counts who reaches it: every local target below must be
refused by the proxy, and the listener must hear nothing. This computer's own global addresses are
tried too (refused before any connection: nothing listens there). Nothing here goes near the model
server's port. With --public, one public page (https://example.com/) must come through.
"""
import atexit
import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

HOSTS = """127.0.0.1 localhost
::1 localhost
127.0.0.1 rebind.lp-test
::1 rebind6.lp-test
"""


def listener():
    """One port on 127.0.0.1 and ::1; returns the port and the list of who connected."""
    hits = []
    v4 = socket.create_server(("127.0.0.1", 0))
    port = v4.getsockname()[1]
    socks = [v4]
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
            hits.append(addr)
            c.close()

    for s in socks:
        threading.Thread(target=take, args=(s,), daemon=True).start()
    return port, hits


def own_global_addresses():
    """This computer's global addresses (not loopback, link-local or private), from `ip -j addr`."""
    out = subprocess.run(["ip", "-j", "addr"], capture_output=True, text=True).stdout or "[]"
    found = []
    for link in json.loads(out):
        for a in link.get("addr_info", []):
            if a.get("scope") == "global" and a.get("family") == "inet6" and not a["local"].startswith(("fd", "fc")):
                found.append(a["local"])
    return found


def start_proxy(program, hold=120):
    """The engine's by-hand proxy test, behind its own hosts file; returns the process, its port,
    the CSP it printed and the list its later lines (events) go to."""
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="lp-net-"))
    atexit.register(shutil.rmtree, tmp, True)
    (tmp / "hosts").write_text(HOSTS)
    (tmp / "nsswitch.conf").write_text("hosts: files dns\n")
    (tmp / "home").mkdir()
    proxy = subprocess.Popen(
        ["bwrap", "--dev-bind", "/", "/", "--ro-bind", str(tmp / "hosts"), "/etc/hosts",
         "--ro-bind", str(tmp / "nsswitch.conf"), "/etc/nsswitch.conf", "--die-with-parent", "--",
         "env", "-i", "PATH=/usr/bin:/bin", f"HOME={tmp / 'home'}", f"LLM_PANEL_PROXY_HOLD={hold}",
         program, "--ignored", "--exact", "app_net::tests::a_proxy_to_try_by_hand", "--nocapture", "--test-threads=1"],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    events = []
    port = None
    csp = ""
    for line in proxy.stdout:
        if "csp: " in line:  # the test runner prints the test's name first, on the same line
            csp = line.split("csp: ", 1)[1].strip()
        m = re.search(r"proxy on 127\.0\.0\.1:(\d+)", line)
        if m:
            port = int(m.group(1))
            break
    if not port:
        sys.exit("the proxy didn't start")
    threading.Thread(target=lambda: events.extend(proxy.stdout), daemon=True).start()
    return proxy, port, csp, events


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    program = os.path.abspath(sys.argv[1])
    public = "--public" in sys.argv[2:]
    port, hits = listener()
    assert port != 8080
    proxy, proxy_port, _, events = start_proxy(program)

    def curl(url):
        r = subprocess.run(
            ["env", "-i", "PATH=/usr/bin:/bin", "curl", "-sS", "--max-time", "20", "--noproxy", "",
             "-x", f"http://127.0.0.1:{proxy_port}", "-o", "/dev/null", "-w", "%{http_code} %{http_connect}", url],
            capture_output=True, text=True)
        return r.returncode, (r.stdout + " " + r.stderr).strip()

    failed = []
    local = [f"https://127.0.0.1:{port}/", f"https://127.0.0.2:{port}/", f"https://localhost:{port}/",
             f"https://app.localhost:{port}/", f"https://[::1]:{port}/", f"https://[::ffff:127.0.0.1]:{port}/",
             f"https://rebind.lp-test:{port}/", f"https://rebind6.lp-test:{port}/",
             f"https://192.168.1.1:{port}/", "https://169.254.169.254/latest/meta-data/",
             f"https://printer.local:{port}/"]
    own = [f"https://[{a}]:{port}/" for a in own_global_addresses()]
    local += own
    for url in local:
        code, said = curl(url)
        # curl's two codes: the page's (none, 000) and the proxy's answer to CONNECT
        parts = said.split()
        ok = code != 0 and len(parts) > 1 and parts[1] == "403"
        shown = "this computer's global address" if url in own else url  # not the address itself
        print(("refused   " if ok else "NOT REFUSED ") + shown + "  (" + said + ")")
        if not ok:
            failed.append(url)
    # plain http through the proxy: not a tunnel
    code, said = curl(f"http://127.0.0.1:{port}/plain")
    ok = said.startswith("405")
    print(("refused   " if ok else "NOT REFUSED ") + f"http://127.0.0.1:{port}/plain  ({said})")
    if not ok:
        failed.append("plain http")
    time.sleep(0.5)
    print(f"the listener on 127.0.0.1 and ::1 port {port} heard: {len(hits)}")
    if hits:
        failed.append("the listener heard someone")

    if public:
        code, said = curl("https://example.com/")
        ok = code == 0 and said.startswith("200")
        print(("came through " if ok else "DIDN'T COME THROUGH ") + "https://example.com/  (" + said + ")")
        if not ok:
            failed.append("example.com")

    proxy.terminate()
    proxy.wait()
    time.sleep(0.2)
    print("proxy said:")
    for e in events:
        if e.startswith("event:"):
            for a in own_global_addresses():
                e = e.replace(a, "this computer's global address")
            print("  " + e.rstrip())
    if failed:
        sys.exit("FAILED: " + ", ".join(failed))
    print("all as expected")


if __name__ == "__main__":
    main()
