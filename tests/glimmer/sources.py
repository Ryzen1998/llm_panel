#!/usr/bin/env python3
"""Stand-ins for what Glimmer's setup fetches: GitHub (a small repository in a folder), PyTorch's and
PyPI's package lists, the engine's sources and Hugging Face's files, on 127.0.0.1.

  sources.py HOME   makes HOME/web and HOME/repo, writes HOME/sources.json (the port, the commit, the
                    files), then serves until its parent ends. HOME/requests.jsonl holds what was asked.
                    HOME/cut: the next answer for this path ends after half of it (once)."""
import hashlib, http.server, io, json, os, pathlib, re, struct, subprocess, sys, threading, time, zipfile

home = pathlib.Path(sys.argv[1])
web, repo = home / "web", home / "repo"

PREPARE = '''import argparse, os, pathlib, urllib.request
a = argparse.ArgumentParser(); a.add_argument("--backend"); a = a.parse_args()
w = pathlib.Path(".work"); (w / a.backend).mkdir(parents=True, exist_ok=True); (w / "tabby").mkdir(exist_ok=True)
if (w / "src.zip").exists(): raise SystemExit("SHA-256 mismatch. Inspect the cached download")
(w / "src.zip").write_bytes(b"PK half")
urllib.request.urlopen(os.environ["STAND_IN"] + "/src.zip").read()
(w / "tabby/main.py").write_text(""); (w / "backend").write_text(a.backend)
'''
BUILD = '''import os, pathlib, subprocess, sys, time, torch, small
print("arch", os.environ["TORCH_CUDA_ARCH_LIST"], "cuda", os.environ["CUDA_HOME"], "jobs", os.environ["MAX_JOBS"], "torch", torch.__version__)
subprocess.run(["nvcc", "--version"], check=True)
how = pathlib.Path(os.environ["HOME"], "build")
how = how.read_text() if how.exists() else ""
if how == "fail": print("round.cpp:12: error: no such thing", file=sys.stderr); raise SystemExit(1)
for i in range(1, 5):
    print(f"[{i}/4] Building CXX object part{i}.o")
    if how == "slow" and i == 2: subprocess.run(["sleep", "300"])
b = pathlib.Path(".work/backend").read_text()
for f in [f".work/{b}/exllamav3_ext.cpython-312.so", *(f"native/glimmer_{m}.cpython-312.so" for m in ("http", "round", "loop"))]: pathlib.Path(f).write_text("")
p = pathlib.Path("glimmer-exl3-cpp"); p.write_text("#!/bin/sh\\necho stand-in 0.1\\n"); p.chmod(0o755)
'''
SERVE = '''def main():
    with socket.socket() as s:
        s.bind(("127.0.0.1", a.port))
    os.chdir(T)
'''


def git(*a):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-C", str(repo), *a], check=True, capture_output=True, text=True).stdout.strip()


def wheel(folder, name, version, needs=()):
    d = web / folder / name; d.mkdir(parents=True, exist_ok=True)
    file, info = f"{name}-{version}-py3-none-any.whl", f"{name}-{version}.dist-info"
    parts = {f"{name}/__init__.py": f"__version__ = '{version}'\n", f"{info}/METADATA": f"Metadata-Version: 2.1\nName: {name}\nVersion: {version}\n" + "".join(f"Requires-Dist: {n}\n" for n in needs), f"{info}/WHEEL": "Wheel-Version: 1.0\nGenerator: t\nRoot-Is-Purelib: true\nTag: py3-none-any\n"}
    parts[f"{info}/RECORD"] = "".join(f"{k},,\n" for k in parts) + f"{info}/RECORD,,\n"
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w") as z:
        for k, v in parts.items(): z.writestr(k, v)
    (d / file).write_bytes(b.getvalue())
    (d / "index.html").write_text(f'<!DOCTYPE html><html><body><a href="{file.replace("+", "%2B")}#sha256={hashlib.sha256(b.getvalue()).hexdigest()}">{file}</a></body></html>')


def weights(n):
    h = json.dumps({"x": {"dtype": "U8", "shape": [n], "data_offsets": [0, n]}}).encode()
    return struct.pack("<Q", len(h)) + h + os.urandom(n)


for f, t in {"scripts/serve.py": SERVE, "tools/prepare.py": PREPARE, "tools/build_linux.py": BUILD, "requirements-linux.txt": "small==1.0\n", "native/round.cpp": "", ".gitignore": ".work/\n.venv/\n"}.items():
    (repo / f).parent.mkdir(parents=True, exist_ok=True); (repo / f).write_text(t)
git("init", "-q", "-b", "main"); git("add", "-A"); git("commit", "-qm", "one"); commit = git("rev-parse", "HEAD")
(repo / "scripts/serve.py").write_text("newer, not the one asked for\n"); git("commit", "-qam", "two")
wheel("torch/cu130", "torch", "2.10.0+cu130"); wheel("pypi", "small", "1.0", ["other"]); wheel("pypi", "other", "2.0")
(web / "src.zip").write_bytes(b"PK whole")
files = {"model": {n: b"{}" for n in ("config.json", "generation_config.json", "processor_config.json", "tokenizer.json", "LICENSE")}, "drafter": {"config.json": b"{}", "model.safetensors": weights(200_000)}}
files["model"]["model.safetensors.index.json"] = json.dumps({"weight_map": {"a": "m1.safetensors", "b": "m2.safetensors"}}).encode()
files["model"] |= {"m1.safetensors": weights(3_000_000), "m2.safetensors": weights(500_000)}
said = {}
for part, fs in files.items():
    (web / part).mkdir(parents=True)
    for n, b in fs.items(): (web / part / n).write_bytes(b)
    said[part] = [{"path": n, "bytes": len(b), "sha256": hashlib.sha256(b).hexdigest()} for n, b in fs.items()]
cuda = home / "cuda/bin"; cuda.mkdir(parents=True)
(cuda / "nvcc").write_text('#!/bin/sh\nif [ -e "$HOME/nvcc-broken" ]; then echo "unsupported GNU version! gcc versions later than 15 are not supported" >&2; exit 1; fi\necho "Cuda compilation tools, release 13.5, V13.5.79"\n'); (cuda / "nvcc").chmod(0o755)


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        p = self.path.split("?")[0]
        with open(home / "requests.jsonl", "a") as f: f.write(json.dumps({"path": p, "range": self.headers.get("Range")}) + "\n")
        f = web / p.replace("%2B", "+").strip("/")
        if f.is_dir(): f = f / "index.html"
        if not f.is_file(): self.send_response(404); self.send_header("Content-Length", "0"); self.end_headers(); return
        b, at = f.read_bytes(), 0
        if m := re.fullmatch(r"bytes=(\d+)-", self.headers.get("Range") or ""): at = int(m[1])
        self.send_response(206 if at else 200)
        if at: self.send_header("Content-Range", f"bytes {at}-{len(b) - 1}/{len(b)}")
        self.send_header("Content-Type", "text/html" if f.name == "index.html" else "application/octet-stream")
        self.send_header("Content-Length", str(len(b) - at)); self.end_headers()
        cut = home / "cut"
        if cut.exists() and cut.read_text() == p:
            cut.unlink(); self.wfile.write(b[at:at + (len(b) - at) // 2]); self.wfile.flush(); self.close_connection = True; return
        self.wfile.write(b[at:])

    def do_HEAD(self):
        f = web / self.path.replace("%2B", "+").strip("/")
        self.send_response(200 if f.is_file() else 404); self.send_header("Content-Length", str(f.stat().st_size if f.is_file() else 0)); self.end_headers()

    def log_message(self, *a): pass


s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
tmp = home / "sources.tmp"; tmp.write_text(json.dumps({"port": s.server_port, "commit": commit, **said})); tmp.rename(home / "sources.json")
up = os.getppid()
threading.Thread(target=s.serve_forever, daemon=True).start()
end = time.time() + 180
while os.getppid() == up and time.time() < end: time.sleep(0.2)
