#!/usr/bin/env python3
"""The Code screen's compare sheets, the design on the left and Qt on the right. Run the Code
scenarios first (qt/kit/code-run.sh with code-empty.txt, code-task.txt, code-plan.txt,
code-settings.txt, code-quit.txt, code-more.txt, code-error.txt) with SHOTS at design-shots (they write into
design-shots/qt-code-screen, git-ignored); the sheets go to design-shots/qt-code-screen/compare/.

The test home is made up, so the data differs from the design's: the scripted model's tasks
(hello.py, not try_take_n), its sessions' names, a remote "Scripted replies" profile, and a fake
home's paths."""
import importlib.util, pathlib

WT = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("qt_compare", WT / "design/src/qt_compare.py")
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
m.SHOTS = WT / "design-shots/qt-code-screen"
m.OUT = WT / "design-shots/qt-code-screen/compare"
m.OUT.mkdir(parents=True, exist_ok=True)

PAIRS = [
    ("code-empty", "code-empty", "code-empty", "no project open: Open a project, the recent ones"),
    ("code-install", "code-install", "code-not-installed", "DeepSeek Harness not installed"),
    ("code-ask", "code-ask", "code-ask", "Ask mode: an approval card"),
    ("code-turbo", "code-turbo", "code-done", "a finished task (scripted: hello.py)"),
    ("code-turbo-asks", "code-turbo-asks", "code-outside", "Turbo: what still asks (outside the project)"),
    ("code-mode-menu", "code-mode-menu", "code-mode-menu", "the approval mode menu"),
    ("code-plan", "code-plan", "code-plan", "Plan mode: the plan card"),
    ("code-plan-question", "code-plan-question", "code-question", "the agent asks a question"),
    ("code-review", "code-review", "code-review-open", "Review: the changed files, one open"),
    ("code-review-reject", "code-review-reject", "code-review", "Review: the list (the reject prompt isn't drawn here)"),
    ("code-running", "code-running", "code-running", "the Running tab: a server the agent left running"),
    ("code-running-narrow", "code-running-narrow", "code-running-popover", "the status bar's Running popover"),
    ("chat-running", "chat-running", "chat-running-chip", "Chat with the agent's server still running"),
    ("code-mcp", "code-mcp", "code-mcp-ask", "a project's own MCP server asks first"),
    ("code-error", "code-error", "code-error", "the coding agent stopped mid-task (code-error.txt: dsh killed by its pid)"),
    ("quit-running", "quit-running", "quit-agent", "quitting with only the agent's server running (the merged QuitPrompt: Cancel, Stop them and quit)"),
    ("quit-agent", "quit-agent", "quit-agent", "the same against the merged design's own picture"),
    ("quit-both", "quit-both", "quit-prompt", "quitting: the agent's server and MCP server stop, the model and a tool can keep running"),
    ("settings-code", "settings-code", "settings-code", "Settings › Code agent › General"),
    ("settings-code-limits", "settings-code-limits", "settings-code-limits-saved", "Limits, from the running dsh, one change saved"),
]

for p in PAIRS:
    try:
        print(p[0], "%dx%d" % m.pair(*p))
    except Exception as e:
        print(p[0], "FAILED", e)
