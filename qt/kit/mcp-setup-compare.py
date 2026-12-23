#!/usr/bin/env python3
"""The MCP page's compare sheets, the design on the left and Qt on the right.
Run qt/kit/mcp.txt first with SHOTS at
design-shots/qt-mcp-setup (git-ignored); the sheets go to design-shots/qt-mcp-setup/compare/.

The test home is made up, so the data differs a little from the design's: the design's project
and sessions are the Code screen's (not in the Qt app yet), the times are the scripted install's
seconds, and the window's sidebar shows the demo chats."""
import importlib.util, pathlib

WT = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("qt_compare", WT / "design/src/qt_compare.py")
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
m.SHOTS = WT / "design-shots/qt-mcp-setup"
m.OUT = WT / "design-shots/qt-mcp-setup/compare"
m.OUT.mkdir(parents=True, exist_ok=True)

PAIRS = [
    ("mcp", "mcp", "mcp/mcp", "MCP servers, Installed: four of yours (one checking, one that didn't start) and the project's two"),
    ("mcp-edit", "mcp-edit", "mcp/mcp-edit", "Edit server, after Check"),
    ("mcp-machine", "mcp-machine", "mcp/mcp-machine", "On this machine: other apps' servers"),
    ("mcp-catalog", "mcp-catalog", "mcp/mcp-catalog", "Catalog: \"database\" (the registry's answer from a test file)"),
    ("mcp-install", "mcp-install", "mcp/mcp-install", "Install from the catalog"),
    ("mcp-paste", "mcp-paste", "mcp/mcp-paste", "Paste JSON with two servers"),
]

for p in PAIRS:
    try:
        print(p[0], "%dx%d" % m.pair(*p))
    except Exception as e:
        print(p[0], "FAILED", e)
