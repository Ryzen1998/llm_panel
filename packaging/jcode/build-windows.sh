#!/usr/bin/env bash
# Builds the jcode LLM Panel runs on Windows, from Linux: the same pinned release and the same two
# patches as build.sh, cross-compiled for x86_64-pc-windows-msvc with cargo-xwin.
#
#   packaging/jcode/build-windows.sh
#
# On Windows jcode has no `api-bridge` subcommand, so LLM Panel runs two programs: `jcode.exe serve`
# and `jcode-harness-api-bridge.exe` (the same bridge code, as the standalone binary jcode's source
# has). Both are built here, with a static C runtime (no Visual C++ runtime DLL needed).
#
# Everything goes under $JCODE_BUILD_DIR (default ~/local-llm/jcode/build-windows): src/ (the
# jcode checkout), target/ (cargo's build) and out/ (jcode.exe, jcode-harness-api-bridge.exe,
# LICENSE and BUILD-INFO). Nothing of build.sh's Linux build is touched. If $JCODE_SRC_MIRROR
# names a local jcode checkout that has the tag (build.sh's src/), it's cloned from there instead
# of GitHub.
#
# Needs: rustup's x86_64-pc-windows-msvc target and cargo-xwin, whose first run downloads
# Microsoft's CRT and Windows SDK (Microsoft's licence: XWIN_ACCEPT_LICENSE=1 says it was accepted).
# Wine, if installed, runs the checks at the end.
set -euo pipefail

TAG=v1.11.5
COMMIT=617440f0fad88ca114d84fb81981fe5171eea2b7
REPO=https://github.com/1jehuang/jcode.git
TARGET=x86_64-pc-windows-msvc

here=$(cd -- "$(dirname -- "$0")" && pwd)
patches=("$here/disable-project-mcp.patch" "$here/optional-future-work.patch")
build=${JCODE_BUILD_DIR:-$HOME/local-llm/jcode/build-windows}
src=$build/src
out=$build/out

say() { printf '==> %s\n' "$*"; }
die() { printf 'build-windows.sh: %s\n' "$*" >&2; exit 1; }

[ "${XWIN_ACCEPT_LICENSE:-}" = 1 ] || die "set XWIN_ACCEPT_LICENSE=1 once Microsoft's licence for the CRT and SDK is accepted"
command -v cargo-xwin >/dev/null || die "cargo-xwin isn't installed (cargo install --locked cargo-xwin)"
rustup target list --installed | grep -qx "$TARGET" || die "rustup target add $TARGET"

# 1. The pinned source, clean, then the patches (as build.sh does).
mkdir -p "$build"
if [ ! -d "$src/.git" ]; then
    from=${JCODE_SRC_MIRROR:-$REPO}
    say "Cloning jcode $TAG from $from"
    git clone --quiet --no-hardlinks --branch "$TAG" "$from" "$src"
fi
if ! git -C "$src" cat-file -e "$COMMIT^{commit}" 2>/dev/null; then
    say "Fetching jcode $TAG"
    git -C "$src" fetch --quiet --depth 1 origin tag "$TAG"
fi
[ "$(git -C "$src" rev-parse "$TAG^{commit}")" = "$COMMIT" ] || die "tag $TAG isn't commit $COMMIT"
git -C "$src" checkout --quiet --force --detach "$COMMIT"
git -C "$src" clean -fdxq
for patch in "${patches[@]}"; do
    say "Applying $(basename "$patch")"
    git -C "$src" apply "$patch"
done

# 2. Build: default features, as jcode's own Windows release (.github/workflows/release.yml).
export CARGO_TARGET_DIR=$build/target
# jcode's .cargo/config.toml sets a POSIX-shell rustc wrapper; its Windows CI clears it too.
export CARGO_BUILD_RUSTC_WRAPPER=""
cores=$(nproc)
jobs=$(( (cores + 1) / 2 )); [ "$jobs" -gt 12 ] && jobs=12
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-$jobs}
# A static C runtime: the programs need no Visual C++ runtime DLL (a missing DLL would stop the
# approval gate's caller from starting anything, and jcode reads a start failure as "allow").
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS:--C target-feature=+crt-static}
# aws-lc-sys: its prebuilt assembly objects, since NASM isn't needed for them
export AWS_LC_SYS_PREBUILT_NASM=${AWS_LC_SYS_PREBUILT_NASM:-1}
# only the x86_64 CRT and SDK (cargo-xwin's default adds ARM64)
export XWIN_ARCH=${XWIN_ARCH:-x86_64}
export JCODE_RELEASE_BUILD=1
say "Building with $(rustc --version), $CARGO_BUILD_JOBS jobs, for $TARGET"
(cd "$src" && cargo xwin build --locked --release --target "$TARGET" -p jcode --bin jcode)
(cd "$src" && cargo xwin build --locked --release --target "$TARGET" -p jcode-harness-api-server --bin jcode-harness-api-bridge)

# 3. Lay it out: the two programs and jcode's licence (MIT), which travels with every copy.
stage=$build/out.new
rm -rf "$stage"
mkdir -p "$stage"
cp "$CARGO_TARGET_DIR/$TARGET/release/jcode.exe" "$stage/jcode.exe"
cp "$CARGO_TARGET_DIR/$TARGET/release/jcode-harness-api-bridge.exe" "$stage/jcode-harness-api-bridge.exe"
install -m 644 "$src/LICENSE" "$stage/LICENSE"
for exe in jcode.exe jcode-harness-api-bridge.exe; do
    # no Visual C++ runtime import (vcruntime140.dll, msvcp140.dll, the UCRT's api-ms-win-crt-*)
    if command -v llvm-objdump >/dev/null; then
        if llvm-objdump -p "$stage/$exe" | grep -iE 'DLL Name: (vcruntime|msvcp|api-ms-win-crt|ucrtbase)'; then
            die "$exe needs the Visual C++ runtime"
        fi
    fi
done

# 4. Checks under Wine, where it's installed: the version, and the switch works. `mcp list` only
# reads the config: no session, no server started, no network. Wine isn't Windows: the user's
# Windows PC stays the final word.
version="(not run: no Wine)"
if command -v wine >/dev/null; then
    probe=$(mktemp -d)
    trap 'rm -rf "$probe"' EXIT
    # a Wine prefix of the build's own (never ~/.wine), with no Mono or Gecko install prompt
    export WINEPREFIX=${JCODE_WINEPREFIX:-$build/wine-prefix} WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml="
    version=$(wine "$stage/jcode.exe" --no-update --no-selfdev --version 2>/dev/null | tr -d '\r')
    case "$version" in *"${TAG#v}"*) ;; *) die "unexpected version under Wine: $version" ;; esac
    mkdir -p "$probe/home" "$probe/project"
    printf '{"mcpServers":{"passed-in":{"command":"cmd.exe"}}}\n' > "$probe/home/mcp.json"
    printf '{"mcpServers":{"from-project":{"command":"cmd.exe"}}}\n' > "$probe/project/.mcp.json"
    list() {
        (cd "$probe/project" && env JCODE_HOME="$(winepath -w "$probe/home")" \
            JCODE_RUNTIME_DIR="$(winepath -w "$probe")\\run" JCODE_NO_TELEMETRY=1 DO_NOT_TRACK=1 \
            JCODE_NO_AUTO_UPDATE=1 JCODE_DISABLE_CLAUDE_MCP=1 "$@" \
            wine "$stage/jcode.exe" --no-update mcp list --json 2>/dev/null)
    }
    without=$(list)
    with=$(list JCODE_DISABLE_PROJECT_MCP=1)
    grep -q '"from-project"' <<<"$without" || die "check: without the switch, jcode didn't list the project's server"
    grep -q '"passed-in"' <<<"$with" || die "check: with the switch, the server in JCODE_HOME/mcp.json is missing"
    if grep -q '"from-project"' <<<"$with"; then die "check: JCODE_DISABLE_PROJECT_MCP didn't hide the project's server"; fi
    say "Checked under Wine: $version; JCODE_DISABLE_PROJECT_MCP hides project servers"
fi

{
    echo "jcode $TAG ($COMMIT) for Windows x64 with:"
    for patch in "${patches[@]}"; do
        echo "  $(basename "$patch") sha256 $(sha256sum "$patch" | cut -d' ' -f1)"
    done
    echo "reports: $version"
    echo "features: default; JCODE_RELEASE_BUILD=1; static CRT"
    echo "toolchain: $(rustc --version), cargo-xwin $(cargo xwin --version 2>/dev/null | awk '{print $2}')"
    echo "built: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    (cd "$stage" && sha256sum jcode.exe jcode-harness-api-bridge.exe)
} > "$stage/BUILD-INFO"
rm -rf "$out"
mv "$stage" "$out"
say "Done: $out"
cat "$out/BUILD-INFO"
