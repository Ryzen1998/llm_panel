#!/usr/bin/env python3
"""Test only: a tiny remote MCP server (Streamable HTTP, JSON answers) on 127.0.0.1, which wants a key
in a header, as the real remote ones do: without `Authorization: Bearer KEY` it answers 401. Its one
tool, `shout {text}`, answers the text in capitals. It never contacts anything.

usage: mcp_http.py PORT KEY LOGFILE   (PORT 0: any free one; prints "port N" once it listens; each
request is logged to LOGFILE as one JSON line: its method, and whether the key came with it)
"""
import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, KEY, LOG = int(sys.argv[1]), sys.argv[2], open(sys.argv[3], "a", buffering=1)
if PORT == 8080:
    sys.exit("refusing: port 8080")
TOOLS = [{
    "name": "shout",
    "description": "Says the text back in capitals.",
    "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]},
}]


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def answer(self, code, obj=None):
        body = b"" if obj is None else json.dumps(obj).encode()
        self.send_response(code)
        if obj is not None:
            self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def key(self):
        return self.headers.get("Authorization") == "Bearer " + KEY

    def do_GET(self):
        LOG.write(json.dumps({"http": "GET", "key": self.key()}) + "\n")
        self.answer(405)  # no stream of its own

    do_DELETE = do_GET

    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        msg = json.loads(raw or b"{}")
        method, mid, params = msg.get("method"), msg.get("id"), msg.get("params") or {}
        LOG.write(json.dumps({"http": "POST", "method": method, "key": self.key()}) + "\n")
        if not self.key():
            return self.answer(401, {"error": "no key"})
        if mid is None:
            return self.answer(202)
        if method == "initialize":
            result = {"protocolVersion": params.get("protocolVersion") or "2025-06-18", "capabilities": {"tools": {}},
                      "serverInfo": {"name": "remote-echo", "version": "1"}}
        elif method == "ping":
            result = {}
        elif method == "tools/list":
            result = {"tools": TOOLS}
        elif method == "tools/call":
            text = str((params.get("arguments") or {}).get("text", ""))
            result = {"content": [{"type": "text", "text": f"{text.upper()} (from the remote server)"}]}
        else:
            return self.answer(200, {"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": f"unknown method {method}"}})
        self.answer(200, {"jsonrpc": "2.0", "id": mid, "result": result})


srv = ThreadingHTTPServer(("127.0.0.1", PORT), H)
srv.daemon_threads = True
print("port", srv.server_address[1], flush=True)
srv.serve_forever()
