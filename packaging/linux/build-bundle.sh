#!/usr/bin/env bash
# Builds LLM Panel's shareable Linux tarball: ~/local-llm/llm-panel-cachyos.tar.gz
#
#   packaging/linux/build-bundle.sh
#
# It packs the installed ~/local-llm/bin/llm-panel, the artifact viewer beside it
# (llm-panel-viewer) and LLM Panel's build of jcode from ~/local-llm/jcode/build/out (made by
# packaging/jcode/build.sh). This is ~/local-llm/build-bundle.sh with the viewer added; it replaces
# that script.
#
# LLM_PANEL_BIN and LLM_PANEL_VIEWER_BIN pick other binaries (the viewer defaults to the one beside
# LLM_PANEL_BIN), LLM_PANEL_BUNDLE_OUT another tarball, for trying the script out: test bundles go
# to a scratch folder, never over the real one. LLM_PANEL_ROOT is ~/local-llm by default.
set -euo pipefail

ROOT="${LLM_PANEL_ROOT:-$HOME/local-llm}"
OUT="${LLM_PANEL_BUNDLE_OUT:-$ROOT/llm-panel-cachyos.tar.gz}"
PANEL="${LLM_PANEL_BIN:-$ROOT/bin/llm-panel}"
VIEWER="${LLM_PANEL_VIEWER_BIN:-$(dirname "$PANEL")/llm-panel-viewer}"
JCODE="$ROOT/jcode/build/out"
NAME=llm-panel-rtx50

die() { echo "$*" >&2; exit 1; }

[ -f "$PANEL" ] || die "No $PANEL."
[ -f "$VIEWER" ] || die "No $VIEWER: build it with cargo build --release -p llm-panel-viewer and install it beside llm-panel."
# the viewer runs on the system's WebKitGTK 4.1 (webkit2gtk-4.1), like the one it was built against
if command -v readelf >/dev/null; then
    readelf -d "$VIEWER" | grep -q 'libwebkit2gtk-4\.1\.so' || die "$VIEWER doesn't use WebKitGTK 4.1."
fi

# LLM Panel's build of jcode: whole, and matching the sums in its BUILD-INFO
for f in jcode-linux-x86_64 jcode-linux-x86_64.bin BUILD-INFO; do
    [ -f "$JCODE/$f" ] || die "No $JCODE/$f: build jcode first (packaging/jcode/build.sh)."
done
sums="$(grep -E '^[0-9a-f]{64}  jcode-linux-x86_64(\.bin)?$' "$JCODE/BUILD-INFO" || true)"
[ "$(printf '%s\n' "$sums" | grep -c .)" = 2 ] || die "$JCODE/BUILD-INFO doesn't list the sums of both jcode files."
(cd "$JCODE" && printf '%s\n' "$sums" | sha256sum --check --quiet --strict -) || die "jcode in $JCODE doesn't match its BUILD-INFO."
LICENSE="$JCODE/LICENSE"
[ -f "$LICENSE" ] || LICENSE="$ROOT/jcode/build/src/LICENSE"
[ -f "$LICENSE" ] || die "No jcode LICENSE in $JCODE or $ROOT/jcode/build/src."

# staged beside the tarball, not in /tmp (often RAM)
mkdir -p "$(dirname "$OUT")"
STAGE="$(mktemp -d "$(dirname "$OUT")/.llm-panel-bundle.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
dir="$STAGE/$NAME"
mkdir -p "$dir/jcode"
install -m 755 "$PANEL" "$dir/llm-panel"
install -m 755 "$VIEWER" "$dir/llm-panel-viewer"
install -m 644 "$ROOT/llm-panel.svg" "$dir/llm-panel.svg"
install -m 755 "$ROOT/install.sh" "$dir/install.sh"
install -m 755 "$JCODE/jcode-linux-x86_64" "$JCODE/jcode-linux-x86_64.bin" "$dir/jcode/"
install -m 644 "$JCODE/BUILD-INFO" "$dir/jcode/BUILD-INFO"
install -m 644 "$LICENSE" "$dir/jcode/LICENSE"

cat > "$dir/README.txt" <<'TXT'
LLM Panel — Local AI Chat + Basalt + OpenCode (NVIDIA RTX 50-Series / Linux x64)

How to install (no terminal required):
  1. Double-click `llm-panel` (or run `./llm-panel`).
  2. Click "Install & Set Up" in the GUI window.

The GUI installer automatically handles everything with live progress:
  - Installs LLM Panel into ~/local-llm and adds it to your app launcher
  - Installs uv + Basalt (latest Linux x64 Blackwell engine)
  - Fetches CUDA 13 cuBLAS libraries automatically (no sudo required)
  - Downloads Qwen4-35B-A3B-Unbound (NVFP4 + GPU Vision + DFlash 2, ~32 GiB, resumable)
  - Installs & wires up OpenCode coding agent to your local Basalt server
  - Opens straight into the Chat Panel ready to use

Coding: the Code screen (Ctrl+2) runs jcode, an open-source coding agent, on your local
model; you choose how much it asks before edits and commands (Ask, Review or Turbo). The
jcode it uses comes in this folder (jcode/): LLM Panel's build of jcode 1.11.5, with two
small changes so that it starts only the MCP servers you set up in LLM Panel and so that a
finished plan ends with its answer. jcode/BUILD-INFO lists what was built and the files'
checksums; LLM Panel checks them before using it, so nothing is downloaded for it.
jcode is MIT-licensed, (c) Jeremy Huang (github.com/1jehuang/jcode): see jcode/LICENSE.

Artifacts: in Chat, the model can make pages, small apps, charts and diagrams. They open
in LLM Panel's own viewer window (llm-panel-viewer, beside llm-panel), offline: nothing in
them can reach the network or your files. The viewer uses your system's WebKitGTK 4.1
(package webkit2gtk-4.1 on CachyOS and Arch). Without it everything else works, and the
viewer's Open button says what to install. The libraries artifacts can use (React, Chart.js,
D3, Three.js, Mermaid, Tailwind, Babel) are built into the viewer; their licences are listed
in LLM Panel's source (viewer/vendor/).

Requirements:
  - NVIDIA RTX 50-series GPU (Blackwell, sm_120+) with driver R580+
  - Linux x86-64 with glibc 2.44 or newer (a current CachyOS or Arch Linux)
  - WebKitGTK 4.1 for artifacts (optional)
  - ~40 GB free disk space
TXT

rm -f "$OUT.part"
tar -czf "$OUT.part" -C "$STAGE" "$NAME"
mv -f "$OUT.part" "$OUT"
ls -lh "$OUT"
