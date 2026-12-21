#!/usr/bin/env python3
"""Test only: a tiny MCP server on stdio (one JSON-RPC message per line), for the dsh engine's
tests. Its one tool, `shout {text}`, answers the text in capitals with where it runs: the server
name LLM Panel marked it with (LLM_PANEL_MCP_SERVER), its folder and its pid. It never contacts
anything.

usage: mcp_echo.py [LOGFILE]   (each call is logged to LOGFILE as one JSON line)
"""
import json, os, sys

LOG = open(sys.argv[1], "a", buffering=1) if len(sys.argv) > 1 else None
TOOLS = [{
    "name": "shout",
    "description": "Says the text back in capitals.",
    "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]},
}]


def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    try:
        msg = json.loads(line)
    except ValueError:
        continue
    method, mid = msg.get("method"), msg.get("id")
    if mid is None:
        continue  # a notification
    if method == "initialize":
        version = (msg.get("params") or {}).get("protocolVersion") or "2025-06-18"
        send({"jsonrpc": "2.0", "id": mid, "result": {
            "protocolVersion": version, "capabilities": {"tools": {}},
            "serverInfo": {"name": "echo", "version": "1"}}})
    elif method == "ping":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "tools/list":
        send({"jsonrpc": "2.0", "id": mid, "result": {"tools": TOOLS}})
    elif method == "tools/call":
        params = msg.get("params") or {}
        text = str((params.get("arguments") or {}).get("text", ""))
        where = {"server": os.environ.get("LLM_PANEL_MCP_SERVER", ""), "cwd": os.getcwd(), "pid": os.getpid()}
        if LOG:
            LOG.write(json.dumps({"tool": params.get("name"), "text": text, **where}) + "\n")
        if params.get("name") != "shout":
            send({"jsonrpc": "2.0", "id": mid, "result": {"isError": True, "content": [{"type": "text", "text": "no such tool"}]}})
            continue
        answer = f"{text.upper()} (server={where['server']} cwd={where['cwd']} pid={where['pid']})"
        send({"jsonrpc": "2.0", "id": mid, "result": {"content": [{"type": "text", "text": answer}]}})
    else:
        send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": f"unknown method {method}"}})
