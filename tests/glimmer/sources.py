#!/usr/bin/env python3
"""Stand-ins for what Glimmer's setup fetches: GitHub (a small repository in a folder), PyTorch's and
PyPI's package lists, the engine's sources and Hugging Face's files, on 127.0.0.1.

  And, for setup as one (tests/setup_all.rs, qt/kit/setup-real.py): Basalt's release, cuBLAS, Qwen4's file and an
  npm registry with a small dsh, all made up. HOME/all.json is what LLM_PANEL_SETUP_SOURCES names.

  sources.py HOME   makes HOME/web and HOME/repo, writes HOME/sources.json (the port, the commit, the
                    files), then serves until its parent ends. HOME/requests.jsonl holds what was asked.
                    HOME/npm-cache, a link to an npm cache's _cacache: the lock file LocalLM ships and the
                    real packages from there, in place of the made-up dsh.
                    HOME/cut: the next answer for this path ends after half of it (once)."""
import base64, hashlib, http.server, io, json, os, pathlib, re, struct, subprocess, sys, tarfile, threading, time, zipfile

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
p = pathlib.Path("glimmer-exl3-cpp"); p.write_text("""#!/bin/bash
[ "$1" = -m ] || { echo stand-in 0.1; exit; }
export STAND_IN_HOME="$HOME"
exec -a ./glimmer-exl3-cpp python3 -B 'STAND_IN_PY' "$@"
"""); p.chmod(0o755)
'''
BUILD = BUILD.replace("STAND_IN_PY", str(pathlib.Path(__file__).resolve().parent / "stand_in.py"))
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


def tgz(path, parts):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(path, "w:gz") as t:
        for n, (text, mode) in parts.items():
            i = tarfile.TarInfo(n); b = text.encode(); i.size, i.mode = len(b), mode; t.addfile(i, io.BytesIO(b))
    return path.read_bytes()


# Basalt: a launcher that starts the stand-in engine (stand_in.py) and an environment without packages
STAND_IN = pathlib.Path(__file__).resolve().parent / "stand_in.py"
LAUNCH = f'''#!/usr/bin/env bash
export STAND_IN_HOME="${{STAND_IN_HOME:-$HOME}}"
shift 2
exec .venv/bin/python -B {STAND_IN} -m serve.server "$@"
'''
LOCK = 'version = 1\nrevision = 3\nrequires-python = "==3.12.*"\n\n[[package]]\nname = "basalt"\nversion = "0.8.0"\nsource = { virtual = "." }\n'
PROJECT = '[project]\nname = "basalt"\nversion = "0.8.0"\nrequires-python = "==3.12.*"\ndependencies = []\n'
b = tgz(web / "basalt-linux-x64.tar.gz", {"basalt/bin/basalt": (LAUNCH, 0o755), "basalt/pyproject.toml": (PROJECT, 0o644), "basalt/uv.lock": (LOCK, 0o644), "basalt/BUILD.json": ('{"version": "0.8.0"}', 0o644)})
basalt_name = "basalt-linux-x64.tar.gz"
if os.name == "nt":
    # (tests/setup_windows.rs: its own program stands in for basalt.exe)
    basalt_name = "basalt-windows-x64.zip"
    with zipfile.ZipFile(web / basalt_name, "w") as z:
        z.write(os.environ["STAND_IN_EXE"], "basalt/bin/basalt.exe")
        for n, t in {"pyproject.toml": PROJECT, "uv.lock": LOCK, "BUILD.json": '{"version": "0.11.0"}'}.items(): z.writestr("basalt/" + n, t)
    b = (web / basalt_name).read_bytes()
basalt_sha = hashlib.sha256(b).hexdigest()
with zipfile.ZipFile(web / "cublas.whl", "w") as z:
    for n in ("libcublas.so.13", "libcublasLt.so.13", "cublas64_13.dll", "cublasLt64_13.dll"): z.writestr("nvidia/cublas/lib/" + n, b"made up")
(web / "qwen").mkdir(); (web / "qwen/Qwen4-35B-A3B-Unbound-NVFP4.basalt").write_bytes(os.urandom(4_000_000))

# npm: dsh and two packages of its, one with an install script that must never run
DSH = '''#!/usr/bin/env node
require("small-one");
if (process.argv[2] === "--version") { console.log("0.3.0-rc.2"); process.exit(0); }
console.error("a stand-in"); process.exit(1);
'''
js = lambda **k: (json.dumps(k), 0o644)
npm = {"@deepseek-ai/dsh": ("0.3.0-rc.2", {"package/bin/dsh.js": (DSH, 0o755), "package/lib/bin.js": (DSH, 0o755), "package/package.json": js(name="@deepseek-ai/dsh", version="0.3.0-rc.2", bin={"dsh": "bin/dsh.js"}, dependencies={"small-one": "1.0.0", "small-two": "1.0.0"})}),
       "small-one": ("1.0.0", {"package/index.js": ("module.exports = 1\n", 0o644), "package/package.json": js(name="small-one", version="1.0.0")}),
       "small-two": ("1.0.0", {"package/index.js": ("module.exports = 2\n", 0o644), "package/package.json": js(name="small-two", version="1.0.0", scripts={"install": "touch \"$HOME/script-ran\""})})}
lock = {"name": "locallm-dsh", "lockfileVersion": 3, "requires": True, "packages": {"": {"name": "locallm-dsh", "dependencies": {"@deepseek-ai/dsh": "0.3.0-rc.2"}}}}
for n, (v, parts) in npm.items():
    file = f"{n}/-/{n.split('/')[-1]}-{v}.tgz"
    b = tgz(web / "npm" / file, parts)
    own = json.loads(parts["package/package.json"][0])
    lock["packages"]["node_modules/" + n] = {"version": v, "resolved": "https://registry.npmjs.org/" + file, "integrity": "sha512-" + base64.b64encode(hashlib.sha512(b).digest()).decode()} | {k: own[k] for k in ("bin", "dependencies") if k in own} | ({"hasInstallScript": True} if "scripts" in own else {})
package = {"name": "locallm-dsh", "private": True, "dependencies": {"@deepseek-ai/dsh": "0.3.0-rc.2"}}
real = {}
if (home / "npm-cache").exists():
    own = pathlib.Path(__file__).resolve().parents[2] / "src/setup/dsh"
    package, lock = json.loads((own / "package.json").read_text()), json.loads((own / "package-lock.json").read_text())
    for v in lock["packages"].values():
        if "resolved" in v:
            h = base64.b64decode(v["integrity"].split("-", 1)[1]).hex()
            real["/npm/" + v["resolved"].split("/", 3)[3]] = home / "npm-cache/content-v2/sha512" / h[:2] / h[2:4] / h[4:]
cuda = home / "cuda/bin"; cuda.mkdir(parents=True)
(cuda / "nvcc").write_text('#!/bin/sh\nif [ -e "$HOME/nvcc-broken" ]; then echo "unsupported GNU version! gcc versions later than 15 are not supported" >&2; exit 1; fi\necho "Cuda compilation tools, release 13.5, V13.5.79"\n'); (cuda / "nvcc").chmod(0o755)


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        p = self.path.split("?")[0]
        with open(home / "requests.jsonl", "a") as f: f.write(json.dumps({"path": p, "range": self.headers.get("Range")}) + "\n")
        f = web / p.replace("%2B", "+").strip("/")
        f = real.get(p.replace("%2f", "/"), f)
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
at = f"http://127.0.0.1:{s.server_port}"
(web / "basalt.json").write_text(json.dumps({"assets": [{"name": basalt_name, "browser_download_url": at + "/" + basalt_name, "digest": "sha256:" + basalt_sha}]}))
(web / "cublas.json").write_text(json.dumps({"urls": [{"filename": f"nvidia_cublas-13-py3-none-{o}.whl", "url": at + "/cublas.whl", "digests": {"sha256": hashlib.sha256((web / "cublas.whl").read_bytes()).hexdigest()}} for o in ("manylinux_2_27_x86_64", "win_amd64")]}))
(home / "all.json").write_text(json.dumps({"web": at, "engine": str(repo), "commit": commit, **said, "dsh_package": json.dumps(package), "dsh_lock": json.dumps(lock)}))
tmp = home / "sources.tmp"; tmp.write_text(json.dumps({"port": s.server_port, "commit": commit, **said})); tmp.rename(home / "sources.json")
up = os.getppid()
threading.Thread(target=s.serve_forever, daemon=True).start()
end = time.time() + 180
while os.getppid() == up and time.time() < end: time.sleep(0.2)
