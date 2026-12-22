#!/usr/bin/env python3
"""Test only: stands in for the web search services on one port of 127.0.0.1, and for a page of the
public internet. It never contacts anything.

usage: fake_search.py PORT LOGFILE   (each request is a JSON line in LOGFILE; keys and passwords only
as "right" or "wrong")

  DuckDuckGo  GET /html/?q=…   the saved pages of tests/web-search; "nothing" in the words finds
                               nothing, "blocked" gets the puzzle (HTTP 202)
  Tavily      POST /search     the key "tvly-test-good" works, one with "nocredit" has no credits
                               left (432), any other is refused (401)
  SearXNG     GET /sx/search   user "ann", password "sx-test-secret"; /sxopen asks for none,
                               /sxnojson has no JSON (403), /sxdown answers 502, /sxfailed has no
                               engine that works
  a page      any other path, or a whole address as a proxy gets it (GET http://host/…);
              /missing is a 404
"slow" in the words takes 8 seconds everywhere.
"""
import base64, json, os, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, quote, urlsplit

PAGES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "web-search")
RIGHT = "Basic " + base64.b64encode(b"ann:sx-test-secret").decode()
lock = threading.Lock()


def page_of(name):
    with open(os.path.join(PAGES, name + ".html"), "rb") as f:
        return f.read()


def found(who, words):
    return [(f"https://{who}.example/{quote(words)}/{i}", f"{who} result {i} for {words}", f"What page {i} says about {words}, in a line or two of its own.") for i in range(1, 6)]


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def note(self, **kw):
        with lock:
            LOG.write(json.dumps({"t": round(time.time(), 3), **kw}) + "\n")

    def give(self, code, kind, data):
        data = data if isinstance(data, bytes) else json.dumps(data).encode()
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            self.wfile.write(data)
        except OSError:
            pass

    def do_GET(self):
        u = urlsplit(self.path)
        q = (parse_qs(u.query).get("q") or [""])[0]
        if "slow" in q:
            self.note(slow=q)
            time.sleep(8)
        if u.path.startswith("/html"):
            self.note(service="duckduckgo", q=q, auth=bool(self.headers.get("Authorization")))
            if "blocked" in q:
                return self.give(202, "text/html", page_of("blocked"))
            return self.give(200, "text/html", page_of("nothing" if "nothing" in q else "results"))
        if u.path.startswith("/sx"):
            auth = self.headers.get("Authorization")
            self.note(service="searxng", at=u.path, q=q, format=(parse_qs(u.query).get("format") or [""])[0], language=(parse_qs(u.query).get("language") or [""])[0], password="none" if not auth else "right" if auth == RIGHT else "wrong")
            where = u.path.split("/")[1]
            if where == "sx" and auth != RIGHT:
                return self.give(401, "text/html", b"<h1>401 Authorization Required</h1>")
            if where == "sxnojson":
                return self.give(403, "text/html", b"<h1>Forbidden</h1>")
            if where == "sxdown":
                return self.give(502, "text/html", b"<h1>Bad Gateway</h1>")
            some = [] if where == "sxfailed" or "nothing" in q else [{"url": a, "title": t, "content": c, "publishedDate": "2026-11-0%dT08:00:00" % i, "engine": "x"} for i, (a, t, c) in enumerate(found("searxng", q), 1)]
            return self.give(200, "application/json", {"query": q, "results": some, "unresponsive_engines": [["a", "timeout"]] if where == "sxfailed" else []})
        self.note(service="page", at=self.path, host=self.headers.get("Host"))
        if u.path == "/missing":
            return self.give(404, "text/html", b"<h1>Not here</h1>")
        if u.path == "/long":
            menu = "".join(f'<li><a href="/menu/{i}">Menu entry {i}</a></li>' for i in range(1500))
            text = "".join(f'<h2 id="c{i}">Chapter {i}</h2><p>Start{i}. {"Words of the chapter. " * 100}End{i}.</p>' for i in range(1, 41))
            return self.give(200, "text/html", f"<html><head><title>Long</title></head><body><nav><ul>{menu}</ul></nav><main><h1>Long</h1>{text}</main></body></html>".encode())
        self.give(200, "text/html", b"<html><head><title>A page</title></head><body><h1>Growing tomatoes</h1><p>The page's own words: water them in the morning.</p></body></html>")

    def do_POST(self):
        b = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")
        key = (self.headers.get("Authorization") or "").removeprefix("Bearer ")
        q = b.get("query", "")
        self.note(service="tavily", q=q, key="right" if key == "tvly-test-good" else "wrong", depth=b.get("search_depth"))
        if "slow" in q:
            time.sleep(8)
        if "nocredit" in key:
            return self.give(432, "application/json", {"detail": {"error": "This request exceeds your plan's set usage limit."}})
        if key != "tvly-test-good":
            return self.give(401, "application/json", {"detail": {"error": "Unauthorized: missing or invalid API key."}})
        some = [] if "nothing" in q else [{"url": a, "title": t, "content": c, "score": 0.9} for a, t, c in found("tavily", q)]
        self.give(200, "application/json", {"query": q, "results": some, "response_time": 0.1})


if __name__ == "__main__":
    LOG = open(sys.argv[2], "a", buffering=1)
    srv = ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler)
    print(f"fake-search: listening on 127.0.0.1:{srv.server_port}", flush=True)
    srv.serve_forever()
