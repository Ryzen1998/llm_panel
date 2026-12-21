#!/usr/bin/env python3
"""Test only: runs a command inside the GPU wall (nogpu.py): no GPU device files, and Mesa's
software EGL with nothing else to find. For test programs and one-off windows on the private
display, e.g. the whole suite: `T=target/qt-test qt/kit/inwall.py cargo test --release --workspace`.

usage: [T=<test folder>] inwall.py PROGRAM [ARG ...]   (the environment is passed on, plus nogpu.env)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import nogpu

if len(sys.argv) < 2:
    sys.exit(__doc__)
T = os.environ.get("T") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "target", "qt-test")
env = dict(os.environ)
env.update(nogpu.env(T))
argv = nogpu.wrap() + sys.argv[1:]
os.execvpe(argv[0], argv, env)
