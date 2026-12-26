#!/usr/bin/env python3
"""Stand-ins for the two local models and the graphics card, for tests: nothing real is started.

stand_in.py --make HOME     makes HOME/local-llm with a whole Glimmer folder (tiny files, the real
                            start script's variables), Basalt's start-server.sh, and HOME/bin/nvidia-smi
stand_in.py -m ...          the engine itself, as those scripts start it

HOME/card            the card's free memory in MiB when nothing runs (15000 if missing)
HOME/behave          words: load=SECONDS, oom=fast|all (out of memory while loading), stubborn (SIGTERM
                     does nothing), silent (ends while loading with nothing to say), pictures=N (a picture of
                     more than N blocks of 28 x 28 pixels ends as the real one's does when the card is full;
                     broken: another failure, for each picture)
HOME/starts.jsonl    each start: {t, kind, ctx, kv, draft, port, others: engines that ran then}
HOME/requests.jsonl  each POST: {kind, path, auth, body}
"""
import base64, json, os, signal, struct, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

KEY = "stand-in-key-0123456789"
HERE = os.path.abspath(__file__)


def write(path, text, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, mode)


def weights(path):
    head = json.dumps({"a": {"dtype": "U8", "shape": [4], "data_offsets": [0, 4]}}).encode()
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(len(head).to_bytes(8, "little") + head + b"1234")


def make(home):
    root = os.path.join(home, "local-llm")
    g = os.path.join(root, "glimmer-exl3-cpp")
    for p in ["scripts/serve.py", ".work/tabby/main.py", ".work/src/exllamav3_ext.so", "native/glimmer_http.so", "native/glimmer_round.so", "native/glimmer_loop.so"]:
        write(os.path.join(g, p), "")
    write(os.path.join(g, ".work/backend"), "src")
    write(os.path.join(g, "glimmer-exl3-cpp" + (".exe" if os.name == "nt" else "")), "", 0o755)
    write(os.path.join(g, ".venv", *(("Scripts", "python.exe") if os.name == "nt" else ("bin", "python"))), "", 0o755)
    m = os.path.join(g, "models/honkware-uncensored-sc")
    for p in ["config.json", "generation_config.json", "processor_config.json", "tokenizer.json"]:
        write(os.path.join(m, p), "{}")
    write(os.path.join(m, "model.safetensors.index.json"), json.dumps({"weight_map": {"a": "model-1.safetensors", "b": "model-2.safetensors"}}))
    weights(os.path.join(m, "model-1.safetensors"))
    weights(os.path.join(m, "model-2.safetensors"))
    write(os.path.join(g, "drafts/assistant/config.json"), "{}")
    weights(os.path.join(g, "drafts/assistant/model.safetensors"))
    write(os.path.join(g, "start-glimmer.sh"), f"""#!/usr/bin/env bash
cd "$(dirname "$0")"
export STAND_IN_HOME='{home}'
if [ "${{DRAFT_MAX:-7}}" != 0 ]; then D=(--draft-model drafts/assistant --draft "${{DRAFT_MAX:-7}}"); else D=(--draft 0); fi
exec -a ./glimmer-exl3-cpp python3 -B '{HERE}' -m models/honkware-uncensored-sc "${{D[@]}}" --ctx "${{CTX:-262144}}" --kv "${{KV:-Q4}}" --port "${{PORT:-8099}}" "$@"
""", 0o755)
    write(os.path.join(root, "start-server.sh"), f"""#!/usr/bin/env bash
export STAND_IN_HOME='{home}'
exec python3 -B '{HERE}' -m serve.server --port "$PORT" --max-context "$CTX"
""", 0o755)
    write(os.path.join(home, "bin/nvidia-smi"), f"""#!/usr/bin/env python3
import os, sys
home = '{home}'
try: free = int(open(home + '/card').read())
except Exception: free = 15000
d = home + '/on-card'
for p in os.listdir(d) if os.path.isdir(d) else []:
    if os.path.exists('/proc/' + p): free -= int(open(d + '/' + p).read() or 0)
free = max(free, 0)
q = next((a.split('=', 1)[1] for a in sys.argv if a.startswith('--query-gpu=')), '')
v = {{'name': 'NVIDIA GeForce RTX 5070 Ti', 'memory.total': 16303, 'memory.free': free, 'memory.used': 16303 - free, 'compute_cap': '12.0'}}
print(', '.join(str(v.get(k.strip(), '')) for k in q.split(',')))
""", 0o755)


def blocks(url):
    """How many blocks the real engine would cut a PNG or JPEG into (about: it rounds to the picture's shape)."""
    b = base64.b64decode(url.split(",", 1)[1])
    if b[:4] == b"\x89PNG":
        w, h = struct.unpack(">II", b[16:24])
    else:
        i = 2
        while b[i + 1] not in (0xC0, 0xC1, 0xC2):
            i += 2 + struct.unpack(">H", b[i + 2:i + 4])[0]
        h, w = struct.unpack(">HH", b[i + 5:i + 9])
    return min(4096, max(1, round(w / 28)) * max(1, round(h / 28)))


def fails(why, inside):
    """As the real one: the answer first, then the trace in its log."""
    time.sleep(0.15)
    print(f"HTTP handler error {why.split(':')[0]}\nTraceback (most recent call last):\n  File \"x.py\", line 1, in {inside}\n    y()\ntorch.{why}", file=sys.stderr, flush=True)


def main():
    home = os.environ["STAND_IN_HOME"]
    args = sys.argv[1:]
    opt = lambda k, d=None: args[args.index(k) + 1] if k in args else d
    glimmer = opt("-m") != "serve.server"
    kind = "glimmer" if glimmer else "basalt"
    port, ctx, draft = int(opt("--port")), int(opt("--ctx") or opt("--max-context")), opt("--draft", "")
    # (what a stopped test leaves behind ends by itself)
    threading.Thread(target=lambda: (time.sleep(120), os._exit(9)), daemon=True).start()
    try:
        behave = dict((w.split("=") + [""])[:2] for w in open(home + "/behave").read().split())
    except OSError:
        behave = {}
    card = os.path.join(home, "on-card")
    os.makedirs(card, exist_ok=True)
    others = [p for p in os.listdir(card) if os.path.exists("/proc/" + p)]
    with open(home + "/starts.jsonl", "a") as f:
        f.write(json.dumps({"t": time.time(), "kind": kind, "ctx": ctx, "kv": opt("--kv"), "draft": draft, "port": port, "others": others}) + "\n")
    mine = os.path.join(card, str(os.getpid()))
    with open(mine, "w") as f:
        f.write(str(12500 if draft == "0" or not glimmer else 14300))
    ends = lambda *_: os._exit(0)
    if "stubborn" not in behave:
        signal.signal(signal.SIGTERM, ends)
    signal.signal(signal.SIGINT, ends)
    time.sleep(float(behave.get("load", "0.3")))
    if "silent" in behave:
        sys.exit(1)
    if glimmer and (behave.get("oom") == "all" or behave.get("oom") == "fast" and draft != "0"):
        print("Traceback (most recent call last):\ntorch.OutOfMemoryError: CUDA out of memory. Tried to allocate 512.00 MiB.", flush=True)
        os._exit(1)
    folder = os.getcwd()
    log = None
    if glimmer:
        write(os.path.join(folder, ".work/tabby/api_tokens.yml"), json.dumps({"api_key": KEY, "admin_key": "x"}))
        log = os.path.join(folder, ".work/tabby/logs", time.strftime("%Y-%m-%d_%H-%M-%S_1.log"))
        write(log, "")
    state = {"n": 0, "busy": 0}
    one = threading.Lock()

    class H(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *a):
            pass

        def say(self, code, v):
            b = json.dumps(v).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(b)))
            self.end_headers()
            self.wfile.write(b)

        def allowed(self):
            if not glimmer or self.headers.get("Authorization") == "Bearer " + KEY:
                return True
            self.close_connection = True
            self.say(401, {"detail": "Invalid API key"})
            return False

        def do_GET(self):
            # (the real one answers nothing while it reads a long prompt)
            while glimmer and state.get("reading"):
                time.sleep(0.05)
            if self.path == "/health":
                return self.say(200, {"status": "ok"})
            if self.path == "/v1/models" and self.allowed():
                m = {"id": "honkware-uncensored-sc" if glimmer else "qwen4-unbound", "object": "model"}
                if glimmer:
                    m.update(meta={"n_ctx": ctx}, max_model_len=ctx)
                return self.say(200, {"object": "list", "data": [m]})
            if not glimmer and self.path == "/props":
                return self.say(200, {"default_generation_settings": {"n_ctx": ctx}, "n_ctx": ctx})
            if not glimmer and self.path == "/metrics":
                return self.say(200, {"live": {"state": "generating" if state["busy"] else "idle", "queued": 0}, "requests": []})
            if self.path != "/v1/models":
                self.say(404, {"detail": "Not Found"})

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
            with open(home + "/requests.jsonl", "a") as f:
                f.write(json.dumps({"kind": kind, "path": self.path, "auth": self.headers.get("Authorization"), "body": body}) + "\n")
            if not self.allowed():
                return
            if glimmer and self.path not in ("/v1/chat/completions", "/v1/completions"):
                return self.say(404, {"detail": "Not Found"})
            if glimmer and body.get("reasoning_effort") not in (None, "low", "medium", "high", "xhigh"):
                return self.say(400, {"error": {"message": "reasoning_effort must be one of low, medium, high, xhigh"}})
            state["n"] += 1
            if log:
                with open(log, "a") as f:
                    f.write(f"2026-12-22 15:22:36.{state['n']:03} | INFO     | #{state['n']} chat/completions (stream): …\n")
            last = body.get("messages", [{}])[-1].get("content", "")
            last = last if isinstance(last, str) else json.dumps(last)
            state["busy"] += 1
            try:
                pics = [p["image_url"]["url"] for m in body.get("messages", []) if isinstance(m.get("content"), list) for p in m["content"] if p.get("type") == "image_url"]
                if glimmer and pics and "pictures" in behave:
                    most = max(map(blocks, pics))
                    broken = behave["pictures"] == "broken"
                    # (the card's memory a picture takes stays taken, as in the real one)
                    with one:
                        state["most"] = max(state.get("most", 0), 14300 + most // 4)
                        with open(mine + ".new", "w") as f:
                            f.write(str(state["most"]))
                        os.replace(mine + ".new", mine)
                    if broken or most > int(behave["pictures"]):
                        b = b"Internal Server Error"
                        self.send_response(500)
                        self.send_header("Content-Type", "text/plain; charset=utf-8")
                        self.send_header("Content-Length", str(len(b)))
                        self.end_headers()
                        self.wfile.write(b)
                        return fails("OSError: image file is truncated" if broken else "OutOfMemoryError: CUDA out of memory. Tried to allocate 379.69 MiB. GPU 0 has a total capacity of 15.52 GiB of which 120.00 MiB is free.", "get_image_embeddings")
                if "[[full]]" in last:
                    return self.say(400, {"error": {"message": "CUDA out of memory. Tried to allocate 20.00 MiB."}})
                if not body.get("stream"):
                    return self.say(200, {"choices": [{"message": {"role": "assistant", "content": "A short answer"}, "finish_reason": "stop"}]})
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()
                self.close_connection = True
                if "[[read]]" in last:
                    state["reading"] = True
                    time.sleep(7)
                    state["reading"] = False
                slow = "[[slow]]" in last
                only = "[[only thinks]]" in last
                parts = [{"reasoning_content": "Hm."}] + ([] if only else [{"content": w} for w in (["word "] * 60 if slow else ["Hello ", "there."])])
                for p in parts:
                    self.wfile.write(b"data: " + json.dumps({"choices": [{"index": 0, "delta": p}]}).encode() + b"\n\n")
                    self.wfile.flush()
                    time.sleep(0.1 if slow else 0.01)
                end = {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 20, "completion_tokens": 5}, "timings": {"predicted_per_second": 155.0, "predicted_n": 5}}
                self.wfile.write(b"data: " + json.dumps(end).encode() + b"\n\ndata: [DONE]\n\n")
            except OSError:
                pass
            finally:
                state["busy"] -= 1

    class S(ThreadingHTTPServer):
        daemon_threads = True

    try:
        S(("127.0.0.1", port), H).serve_forever()
    except OSError as e:
        print(f"OSError: [Errno 98] Address already in use {e}", flush=True)
        os._exit(1)


if sys.argv[1:2] == ["--make"]:
    make(os.path.abspath(sys.argv[2]))
else:
    main()
