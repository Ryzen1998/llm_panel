#!/usr/bin/env python3
"""Spawn-to-first-frame, n times: the window prints "qt: first-frame". Also --version (how long each
program takes to load and exit). Prints medians. Runs in nogpu.py's bwrap and environment (off the
GPU). usage: startup.py T ROOT N [QT_HOME] (QT_APP=<program> for another build of the window)"""
import os, statistics, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import nogpu
T, root, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
qt_home = sys.argv[4] if len(sys.argv) > 4 else f"{T}/home"
base = {"PATH": "/usr/bin:/bin", "XDG_RUNTIME_DIR": f"{T}/run", "LANG": "C.UTF-8", "DBUS_SESSION_BUS_ADDRESS": os.environ["DBUS_SESSION_BUS_ADDRESS"],
        "WAYLAND_DISPLAY": "lp-qt", "NO_AT_BRIDGE": "1", **nogpu.env(T)}
W = nogpu.wrap()
qt_app = os.environ.get("QT_APP") or f"{root}/target/release/locallm-app"
def qt():
    env = dict(base, HOME=qt_home, QT_QPA_PLATFORM="wayland", LLM_PANEL_QT_FAKE="1", LLM_PANEL_SOCK=f"{T}/run/startup.sock", LLM_PANEL_QT_STEPS="wait:200;quit")
    t0 = time.monotonic()
    p = subprocess.Popen(W + [qt_app], env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
    ms = None
    for line in p.stdout:
        if b"qt: first-frame" in line and ms is None:
            ms = (time.monotonic() - t0) * 1000
    p.wait()
    return ms
def version(prog):
    t0 = time.monotonic()
    subprocess.run(W + [prog, "--version"], env=dict(base, HOME=f"{T}/home"), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return (time.monotonic() - t0) * 1000
q = [qt() for _ in range(n)]
print("first frame ms:", [round(x) for x in q], "median", round(statistics.median(q)))
for name, prog in (("locallm", f"{root}/target/release/locallm"), ("locallm-app", qt_app)):
    v = [version(prog) for _ in range(20)]
    print(f"{name} --version ms: median {statistics.median(v):.1f} min {min(v):.1f}")
