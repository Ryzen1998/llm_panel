#!/usr/bin/env bash
# Builds LLM Panel's Windows zip: llm-panel-windows-x64.zip (Windows 10/11 x64, NVIDIA RTX 50-series).
#
#   XWIN_ACCEPT_LICENSE=1 packaging/windows/build-bundle.sh
#
# It cross-builds llm-panel.exe and llm-panel-viewer.exe (the artifact viewer) here with cargo-xwin
# (MSVC, a static C runtime, so no Visual C++ runtime is needed), with the SHA-256 of LLM Panel's
# build of jcode for Windows compiled in, and packs them with that build (made by
# packaging/jcode/build-windows.sh): LLM Panel installs only the jcode it was built with. The
# viewer uses the WebView2 runtime that comes with Windows 10/11; nothing of it is packed.
#
# XWIN_ACCEPT_LICENSE=1 accepts Microsoft's licence for the CRT and Windows SDK that cargo-xwin
# downloads (once, into ~/.cache/cargo-xwin).
# LLM_PANEL_BUNDLE_OUT picks the zip (default: target/windows-bundle/llm-panel-windows-x64.zip in
# the repo; never the Linux bundle). JCODE_BUILD_DIR picks jcode's build folder (default
# ~/local-llm/jcode/build-windows). LLM_PANEL_EXE packs an llm-panel.exe built already instead (it
# must have the same jcode sums compiled in; checked), and LLM_PANEL_VIEWER_EXE an
# llm-panel-viewer.exe (both or neither).
set -euo pipefail

REPO="$(cd "$(dirname "$0")/../.." && pwd)"
JCODE="${JCODE_BUILD_DIR:-$HOME/local-llm/jcode/build-windows}/out"
OUT="${LLM_PANEL_BUNDLE_OUT:-$REPO/target/windows-bundle/llm-panel-windows-x64.zip}"
TARGET=x86_64-pc-windows-msvc
NAME=llm-panel-windows-x64

die() { echo "$*" >&2; exit 1; }

# LLM Panel's build of jcode: whole, and matching the sums in its BUILD-INFO
for f in jcode.exe jcode-harness-api-bridge.exe BUILD-INFO LICENSE; do
    [ -f "$JCODE/$f" ] || die "No $JCODE/$f: build jcode for Windows first (packaging/jcode/build-windows.sh)."
done
sums="$(grep -E '^[0-9a-f]{64}  (jcode\.exe|jcode-harness-api-bridge\.exe)$' "$JCODE/BUILD-INFO" || true)"
[ "$(printf '%s\n' "$sums" | grep -c .)" = 2 ] || die "$JCODE/BUILD-INFO doesn't list the sums of both jcode files."
(cd "$JCODE" && printf '%s\n' "$sums" | sha256sum --check --quiet --strict -) || die "jcode in $JCODE doesn't match its BUILD-INFO."
# in the order the panel reads them: the program, then the bridge
pinned="$(printf '%s\n' "$sums" | awk '$2 == "jcode.exe" { a = $1 } $2 == "jcode-harness-api-bridge.exe" { b = $1 } END { print a "," b }')"

if [ -n "${LLM_PANEL_EXE:-}" ] || [ -n "${LLM_PANEL_VIEWER_EXE:-}" ]; then
    [ -n "${LLM_PANEL_EXE:-}" ] && [ -n "${LLM_PANEL_VIEWER_EXE:-}" ] || die "Set both LLM_PANEL_EXE and LLM_PANEL_VIEWER_EXE, or neither."
    EXE="$LLM_PANEL_EXE"
    VIEWER="$LLM_PANEL_VIEWER_EXE"
else
    [ "${XWIN_ACCEPT_LICENSE:-}" = 1 ] || die "Set XWIN_ACCEPT_LICENSE=1 to accept Microsoft's licence for the CRT and SDK cargo-xwin downloads."
    command -v cargo-xwin >/dev/null || die "cargo-xwin isn't installed (cargo install cargo-xwin)."
    echo "Building llm-panel.exe and llm-panel-viewer.exe for $TARGET…"
    # LNK4099: Microsoft's CRT objects come without their debug info; nothing is missing
    (cd "$REPO" && env XWIN_ARCH=x86_64 CARGO_BUILD_RUSTC_WRAPPER="" \
        CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static -C link-arg=/ignore:4099" \
        LLM_PANEL_JCODE_SHA256="$pinned" \
        cargo xwin build --release --target "$TARGET" -p llm-panel -p llm-panel-viewer)
    EXE="$REPO/target/$TARGET/release/llm-panel.exe"
    VIEWER="$REPO/target/$TARGET/release/llm-panel-viewer.exe"
fi
[ -f "$EXE" ] || die "No $EXE."
[ -f "$VIEWER" ] || die "No $VIEWER."
grep -qaF "$pinned" "$EXE" || die "$EXE wasn't built with this jcode's sums (LLM_PANEL_JCODE_SHA256=$pinned)."
if command -v llvm-objdump >/dev/null; then
    for f in "$EXE" "$VIEWER"; do
        # no Visual C++ runtime import (vcruntime140.dll, msvcp140.dll, the UCRT's api-ms-win-crt-*)
        if llvm-objdump -p "$f" | grep -iE 'DLL Name: (vcruntime|msvcp|api-ms-win-crt|ucrtbase)'; then
            die "$f needs the Visual C++ runtime: build it with -C target-feature=+crt-static."
        fi
    done
    # WebView2's loader is linked in (webview2-com-sys): no WebView2Loader.dll to ship
    if llvm-objdump -p "$VIEWER" | grep -iE 'DLL Name: WebView2Loader'; then
        die "$VIEWER needs WebView2Loader.dll; it should be linked in statically."
    fi
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
dir="$STAGE/$NAME"
mkdir -p "$dir/jcode"
install -m 755 "$EXE" "$dir/llm-panel.exe"
install -m 755 "$VIEWER" "$dir/llm-panel-viewer.exe"
install -m 755 "$JCODE/jcode.exe" "$JCODE/jcode-harness-api-bridge.exe" "$dir/jcode/"
install -m 644 "$JCODE/BUILD-INFO" "$JCODE/LICENSE" "$dir/jcode/"
# Notepad-friendly line ends
sed 's/$/\r/' "$REPO/packaging/windows/README.txt" > "$dir/README.txt"

mkdir -p "$(dirname "$OUT")"
rm -f "$OUT.part"
(cd "$STAGE" && bsdtar --format zip --options zip:compression=deflate -cf "$OUT.part" "$NAME")
mv -f "$OUT.part" "$OUT"
ls -lh "$OUT"
