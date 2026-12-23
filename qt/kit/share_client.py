#!/usr/bin/env python3
"""Test only: another device of the user's, asking the model a test window opened with "Use from my
other devices" (share.txt), on a loopback stand-in for the Tailscale address.

usage: share_client.py HOME ADDR WHAT [WORDS]
WHAT: openai | anthropic (a streamed reply with curl: whole, and piece by piece) | leave (goes after
the first pieces) | models[=NAME:TOKENS] (the one model, and its context) | nokey | wrongkey | admin | image | code=N (any answer, with status N) |
sdk (the official JavaScript clients, from dsh's folder, if they're there).
Prints one line, "FAIL …" and exit code 1 if it isn't as it should be. The key comes from the test
home's file and goes to curl on stdin, not on a command line."""
import json, os, re, subprocess, sys, time

home, addr, what = sys.argv[1:4]
words = " ".join(sys.argv[4:]) or "[[short]] hello"
assert addr.startswith("127."), "only loopback"
assert os.path.realpath(home) != os.path.realpath(os.path.expanduser("~%s" % os.environ.get("USER", ""))) or os.environ.get("USER") is None


def port():
    """The port something listens on at `addr`."""
    want = "".join("%02X" % int(b) for b in reversed(addr.split(".")))
    for l in open("/proc/net/tcp").read().splitlines()[1:]:
        f = l.split()
        if f[3] == "0A" and f[1].startswith(want + ":"):
            return int(f[1].split(":")[1], 16)
    print("FAIL nothing listens on", addr)
    sys.exit(1)


def key():
    return open(os.path.join(home, "local-llm/.keys/share-key")).read().strip()


def curl(path, headers, body=None, method=None):
    conf = ["url = http://%s:%d%s" % (addr, PORT, path), "silent", "show-error", "no-buffer", "max-time = 40", "noproxy = *", 'write-out = "\\nSTATUS %{http_code}"']
    conf += ['header = "%s"' % h for h in headers]
    if body is not None:
        conf += ["data = %s" % json.dumps(json.dumps(body)), 'header = "Content-Type: application/json"']
    p = subprocess.Popen(["curl", "--config", "-"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    p.stdin.write("\n".join(conf).encode())
    p.stdin.close()
    got, times = b"", []
    while True:
        b = os.read(p.stdout.fileno(), 65536)
        if not b:
            break
        got += b
        times.append(time.time())
        if what == "leave" and len(times) > 3:
            p.kill()
            return got.decode(), times, 0
    p.wait()
    text = got.decode()
    return text, times, int(re.findall(r"STATUS (\d+)$", text)[0])


def end(ok, *said):
    print("ok" if ok else "FAIL", what, *said)
    sys.exit(0 if ok else 1)


PORT = port()
chat = {"model": "whatever", "stream": True, "messages": [{"role": "user", "content": words}]}
bearer, xkey = "Authorization: Bearer " + key(), "x-api-key: " + key()
t0 = time.time()
if what in ("openai", "leave"):
    out, times, code = curl("/v1/chat/completions", [bearer], chat)
    if what == "leave":
        end("data:" in out, "left after %d bytes" % len(out))
    end(code == 200 and "data: [DONE]" in out and len(times) > 5, code, "%d arrivals, first after %.2f s, last after %.2f s" % (len(times), times[0] - t0, times[-1] - t0))
elif what == "anthropic":
    out, times, code = curl("/v1/messages", [xkey, "anthropic-version: 2023-06-01"], dict(chat, max_tokens=100))
    end(code == 200 and "message_stop" in out and len(times) > 5, code, "%d arrivals, first after %.2f s, last after %.2f s" % (len(times), times[0] - t0, times[-1] - t0))
elif what.startswith("models"):
    out, _, code = curl("/v1/models", [bearer])
    rows = json.loads(out.split("\n")[0])["data"] if code == 200 else []
    good = len(rows) == 1
    if good and "=" in what:
        name, n = what[7:].rsplit(":", 1)
        r = rows[0]
        good = [r["id"], r.get("context_length"), r.get("max_model_len"), r.get("meta", {}).get("n_ctx")] == [name] + [int(n)] * 3
        good = good and json.loads(curl("/v1/models/" + name, [bearer])[0].split("\n")[0]) == r
        good = good and curl("/v1/models", [])[2] == 401
    end(good, code, out.split("\n")[0])
elif what in ("nokey", "wrongkey"):
    out, _, code = curl("/v1/chat/completions", [bearer[:-1] + ("A" if bearer[-1] != "A" else "B")] if what == "wrongkey" else [], chat)
    end(code == 401 and "invalid_api_key" in out, code, out.split("\n")[0])
elif what == "admin":
    codes = [curl(p, [bearer], {} if m == "POST" else None)[2] for m, p in [("GET", "/"), ("GET", "/metrics"), ("GET", "/props"), ("POST", "/unload"), ("POST", "/v1/unload"), ("GET", "/api-monitor")]]
    end(set(codes) == {404}, codes)
elif what == "image":
    body = dict(chat, messages=[{"role": "user", "content": [{"type": "image_url", "image_url": {"url": "file:///etc/hostname"}}]}])
    out, _, code = curl("/v1/chat/completions", [bearer], body)
    end(code == 400, code, out.split("\n")[0])
elif what.startswith("code="):
    out, _, code = curl("/v1/chat/completions", [bearer], chat)
    end(code == int(what[5:]), code, out.split("\n")[0][:200])
elif what == "sdk":
    libs = "/home/%s/local-llm/dsh/node_modules" % os.popen("id -un").read().strip()
    if not os.path.isdir(libs + "/openai"):
        end(True, "left out: the clients aren't here")
    js = """
import { createRequire } from 'node:module';
const need = createRequire(process.env.LIBS + '/x.js');
const OpenAI = need('openai'), Anthropic = need('@anthropic-ai/sdk');
const at = process.env.AT, apiKey = process.env.KEY, out = [];
const o = new (OpenAI.default ?? OpenAI)({ baseURL: at + '/v1', apiKey });
let n = 0, text = '';
for await (const c of await o.chat.completions.create({ model: 'm', stream: true, messages: [{ role: 'user', content: '[[short]] hi' }] })) { n++; text += c.choices[0]?.delta?.content ?? ''; }
out.push(n > 5 && text.length > 20 ? 'openai ' + n + ' pieces' : 'FAIL openai');
const r = await o.chat.completions.create({ model: 'm', messages: [{ role: 'user', content: 'hi' }] });
out.push(r.choices[0].message.content ? 'openai whole' : 'FAIL openai whole');
out.push('models ' + (await o.models.list()).data.map(m => m.id));
// with and without /v1, as people type it
for (const baseURL of [at, at + '/v1']) {
  const a = new (Anthropic.default ?? Anthropic)({ baseURL, apiKey });
  let k = 0;
  for await (const e of a.messages.stream({ model: 'm', max_tokens: 99, messages: [{ role: 'user', content: 'hi' }] })) k++;
  out.push(k > 5 ? 'anthropic ' + k + ' events' : 'FAIL anthropic');
}
try { await new (OpenAI.default ?? OpenAI)({ baseURL: at + '/v1', apiKey: 'wrong' }).models.list(); out.push('FAIL wrong key'); } catch (e) { out.push(e.constructor.name + ' ' + e.status); }
console.log(out.join(', '));
"""
    env = {"PATH": "/usr/bin", "HOME": home, "LIBS": libs, "AT": "http://%s:%d" % (addr, PORT), "KEY": key()}
    r = subprocess.run(["node", "--input-type=module", "-e", js], env=env, capture_output=True, text=True, timeout=50)
    end(r.returncode == 0 and "FAIL" not in r.stdout and "AuthenticationError 401" in r.stdout, r.stdout.strip(), r.stderr.strip()[-600:])
