#!/usr/bin/env python3
"""Test only, private display: starts a program with the given env, samples the PSS of it and
every process under it at the given seconds, notes when a file appears, then stops it (by pid).
usage: memrun.py LABEL SAMPLES(e.g. 8,15) WATCHFILE TIMEOUT -- PROGRAM [ARGS] ; env via ENV_* vars (on
top of nogpu.py's, with ENV_T the test folder); the program runs in nogpu.py's bwrap"""
import os, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import nogpu
label, samples, watch, timeout = sys.argv[1], [float(x) for x in sys.argv[2].split(",")], sys.argv[3], float(sys.argv[4])
prog = sys.argv[sys.argv.index("--") + 1:]
env = {k[4:]: v for k, v in os.environ.items() if k.startswith("ENV_")}
env = {**nogpu.env(env.get("T", os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "target", "qt-test"))), **env}
prog = nogpu.wrap() + prog
def tree(pid):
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
        p = todo.pop(); out.append(p); todo.extend(kids.get(p, []))
    return out
def pss(pid):
    total, parts = 0, []
    for p in tree(pid):
        try:
            kb = next(int(l.split()[1]) for l in open(f"/proc/{p}/smaps_rollup") if l.startswith("Pss:"))
            comm = open(f"/proc/{p}/comm").read().strip()
        except (OSError, StopIteration):
            continue
        total += kb; parts.append(f"{comm}:{kb // 1024}")
    return total, parts
t0 = time.monotonic()
log = open(env.get("HOME", "/nonexistent") + f"/../logs/{label}.out", "w")
p = subprocess.Popen(prog, env=env, stdout=log, stderr=subprocess.STDOUT)
print(f"{label}: pid {p.pid}")
seen = False
todo = sorted(samples)
while time.monotonic() - t0 < timeout and p.poll() is None:
    t = time.monotonic() - t0
    if not seen and watch != "-" and os.path.exists(watch):
        seen = True
        print(f"{label}: {os.path.basename(watch)} after {t*1000:.0f} ms")
    if todo and t >= todo[0]:
        todo.pop(0)
        total, parts = pss(p.pid)
        print(f"{label}: PSS at {t:.0f}s {total/1024:.1f} MB ({', '.join(parts)})")
    time.sleep(0.01)
if p.poll() is None:
    left = tree(p.pid)
    p.terminate()
    try:
        p.wait(10)
    except subprocess.TimeoutExpired:
        p.kill(); p.wait()
    for q in left[1:]:
        try:
            os.kill(q, 15)
        except ProcessLookupError:
            pass
print(f"{label}: exit {p.returncode}")
