#!/usr/bin/env bash
# Builds LocalLM's shareable Linux tarball: ~/local-llm/locallm-cachyos.tar.gz
#
#   packaging/linux/build-bundle.sh
#
# It packs the installed programs, ~/local-llm/bin/locallm (the command) and locallm-app (the
# window, Qt 6), with the icon, the install script (install-local.sh, as install.sh) and a README.
# The Code screen's agent is DeepSeek Harness (in ~/local-llm/dsh, not bundled): no jcode in it.
#
# LOCALLM_BIN_DIR picks another folder of programs (target/release, say), LLM_PANEL_BUNDLE_OUT
# another tarball, for trying the script out: test bundles go to a scratch folder, never over the
# real one. LLM_PANEL_ROOT is ~/local-llm by default.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="${LLM_PANEL_ROOT:-$HOME/local-llm}"
OUT="${LLM_PANEL_BUNDLE_OUT:-$ROOT/locallm-cachyos.tar.gz}"
FROM="${LOCALLM_BIN_DIR:-$ROOT/bin}"
NAME=locallm-rtx50

die() { echo "$*" >&2; exit 1; }

for p in locallm locallm-app; do
    [ -x "$FROM/$p" ] || die "No $FROM/$p."
done
"$FROM/locallm" --version >/dev/null || die "$FROM/locallm doesn't run."
"$FROM/locallm-app" --version >/dev/null || die "$FROM/locallm-app doesn't run (Qt 6 missing here?)."
ICON="$ROOT/llm-panel.svg"
[ -f "$ICON" ] || ICON="$HERE/../../assets/icon.svg"

# staged beside the tarball, not in /tmp (often RAM)
mkdir -p "$(dirname "$OUT")"
STAGE="$(mktemp -d "$(dirname "$OUT")/.locallm-bundle.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
dir="$STAGE/$NAME"
mkdir -p "$dir"
install -m 755 "$FROM/locallm" "$FROM/locallm-app" "$dir/"
install -m 644 "$ICON" "$dir/llm-panel.svg"
install -m 755 "$HERE/install-local.sh" "$dir/install.sh"

cat > "$dir/README.txt" <<'TXT'
LocalLM — a local AI: chat, code and the model server (NVIDIA RTX 50-Series / Linux x64)

Before you start, LocalLM's window needs Qt 6 from your system. On CachyOS or Arch:

  sudo pacman -S --needed qt6-base qt6-declarative qt6-webengine qt6-webchannel qt6-positioning

(If one is missing, LocalLM says which when it starts, and install.sh refuses until it's there.)

How to install:
  1. Double-click `locallm` (or run `./locallm`).
  2. The setup wizard installs everything, with live progress:
     - LocalLM into ~/local-llm/bin, in your app menu, and `locallm` on your PATH
     - uv + Basalt (the Linux x64 Blackwell engine) and CUDA 13 cuBLAS (no sudo needed)
     - Qwen4-35B-A3B-Unbound (NVFP4, ~32 GiB, resumable)
     - OpenCode, wired to your local model

Already set up (LLM Panel before)? Run `./install.sh` instead: it puts LocalLM in place of
LLM Panel, keeps your chats and settings where they are (~/local-llm), and keeps what it
replaces in ~/local-llm/backup/. `./install.sh --dry-run` shows what it would change;
`./install.sh --undo` puts LLM Panel back.

In a terminal: `locallm tui` (a terminal UI), `locallm status`, `locallm stop`,
`locallm setup` (the same setup, in the terminal), `locallm --help`.

Coding: the Code screen runs DeepSeek Harness, a coding agent, on your local model. It isn't
in this bundle: it goes in ~/local-llm/dsh, and the Code screen says so when it's missing.
You choose how much it asks before edits and commands.

Requirements:
  - NVIDIA RTX 50-series GPU (Blackwell, sm_120+) with driver R580+
  - Linux x86-64 with glibc 2.44 or newer (a current CachyOS or Arch Linux)
  - Qt 6.12 or newer with Qt WebEngine (above; LocalLM was built with 6.12)
  - ~40 GB free disk space
TXT

rm -f "$OUT.part"
tar -czf "$OUT.part" -C "$STAGE" "$NAME"
mv -f "$OUT.part" "$OUT"
ls -lh "$OUT"
