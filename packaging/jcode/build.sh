#!/usr/bin/env bash
# Builds the jcode LLM Panel runs: the pinned jcode release plus two patches. Each adds a setting
# that does nothing unless it is set:
#   disable-project-mcp.patch    JCODE_DISABLE_PROJECT_MCP: ignore a project's own MCP files.
#   optional-future-work.patch   JCODE_OPTIONAL_FUTURE_WORK: a todo completion without future_work
#                                counts as future_work: [] instead of failing.
#
#   packaging/jcode/build.sh
#
# Everything goes under $JCODE_BUILD_DIR (default ~/local-llm/jcode/build): src/ (the jcode
# checkout), target/ (cargo's build) and out/ (the result: jcode-linux-x86_64, the release's
# launcher script, jcode-linux-x86_64.bin and BUILD-INFO). Only cargo's download cache is written
# elsewhere. It never touches ~/local-llm/jcode/dist, the jcode LLM Panel runs today.
set -euo pipefail

TAG=v1.11.5
COMMIT=617440f0fad88ca114d84fb81981fe5171eea2b7
REPO=https://github.com/1jehuang/jcode.git
TARGET=x86_64-unknown-linux-gnu
ARTIFACT=jcode-linux-x86_64
# The official Linux release is built with this feature on top of the defaults
# (scripts/build_linux_compat.sh): OpenSSL is built in, so the binary doesn't need the system's.
FEATURES=linux-compat-vendored-openssl

here=$(cd -- "$(dirname -- "$0")" && pwd)
patches=("$here/disable-project-mcp.patch" "$here/optional-future-work.patch")
build=${JCODE_BUILD_DIR:-$HOME/local-llm/jcode/build}
src=$build/src
out=$build/out

say() { printf '==> %s\n' "$*"; }
die() { printf 'build.sh: %s\n' "$*" >&2; exit 1; }

# 1. The pinned source, clean, then the patches.
mkdir -p "$build"
if [ ! -d "$src/.git" ]; then
    say "Cloning jcode $TAG"
    git clone --quiet --depth 1 --branch "$TAG" "$REPO" "$src"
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

# 2. Build the way the release is built (.github/workflows/release.yml, scripts/build_linux_compat.sh).
export CARGO_TARGET_DIR=$build/target
# jcode's .cargo/config.toml sets a rustc wrapper for dev builds; its release CI clears it too.
export CARGO_BUILD_RUSTC_WRAPPER=""
# Half the cores, at most 12: jcode's biggest crates need about 1.6 GB each while compiling.
cores=$(nproc)
jobs=$(( (cores + 1) / 2 )); [ "$jobs" -gt 12 ] && jobs=12
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-$jobs}
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS=${CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS:--C link-arg=-static-libgcc}
# Behave as the release binary does (jcode treats source builds as dev builds).
export JCODE_RELEASE_BUILD=1
say "Building with $(rustc --version), $CARGO_BUILD_JOBS jobs"
(cd "$src" && cargo build --locked --release --target "$TARGET" -p jcode --bin jcode --features "$FEATURES")
say "Running the patches' unit tests"
(cd "$src" && cargo test --locked --release --target "$TARGET" -p jcode-base --lib mcp::protocol)
(cd "$src" && cargo test --locked --release --target "$TARGET" -p jcode-app-core --lib tool::todo::future)

# 3. Lay it out like the release archive: launcher script + .bin.
stage=$build/out.new
rm -rf "$stage"
mkdir -p "$stage"
cp "$CARGO_TARGET_DIR/$TARGET/release/jcode" "$stage/$ARTIFACT.bin"
# jcode's own launcher, as scripts/build_linux_compat.sh writes it.
cat > "$stage/$ARTIFACT" <<'SH'
#!/usr/bin/env sh
set -eu
self_path=$0
if command -v readlink >/dev/null 2>&1; then
  resolved=$(readlink -f -- "$0" 2>/dev/null || true)
  if [ -n "$resolved" ]; then
    self_path=$resolved
  fi
fi
case "$self_path" in
  */*) self_dir=$(CDPATH= cd -- "$(dirname -- "$self_path")" && pwd) ;;
  *) self_dir=$(pwd) ;;
esac
if [ -n "${LD_LIBRARY_PATH:-}" ]; then
  export LD_LIBRARY_PATH="$self_dir:$LD_LIBRARY_PATH"
else
  export LD_LIBRARY_PATH="$self_dir"
fi
exec "$self_dir/jcode-linux-x86_64.bin" "$@"
SH
chmod 755 "$stage/$ARTIFACT" "$stage/$ARTIFACT.bin"
# jcode's licence (MIT) travels with every copy of the binary
install -m 644 "$src/LICENSE" "$stage/LICENSE"

# 4. Check the binary: the pinned version, and the switch works. `mcp list` only reads the
# config: no session, no server started, no network.
version=$("$stage/$ARTIFACT" --no-update --no-selfdev --version)
case "$version" in *"${TAG#v}"*) ;; *) die "unexpected version: $version" ;; esac
probe=$(mktemp -d)
trap 'rm -rf "$probe"' EXIT
mkdir -p "$probe/home" "$probe/project"
printf '{"mcpServers":{"passed-in":{"command":"/bin/true"}}}\n' > "$probe/home/mcp.json"
printf '{"mcpServers":{"from-project":{"command":"/bin/true"}}}\n' > "$probe/project/.mcp.json"
list() {
    (cd "$probe/project" && env -i HOME="$probe" PATH=/usr/bin:/bin JCODE_HOME="$probe/home" \
        JCODE_RUNTIME_DIR="$probe/run" JCODE_NO_TELEMETRY=1 DO_NOT_TRACK=1 JCODE_NO_AUTO_UPDATE=1 \
        JCODE_DISABLE_CLAUDE_MCP=1 "$@" "$stage/$ARTIFACT" --no-update mcp list --json)
}
without=$(list)
with=$(list JCODE_DISABLE_PROJECT_MCP=1)
grep -q '"from-project"' <<<"$without" || die "check: without the switch, jcode didn't list the project's server"
grep -q '"passed-in"' <<<"$with" || die "check: with the switch, the server in JCODE_HOME/mcp.json is missing"
if grep -q '"from-project"' <<<"$with"; then die "check: JCODE_DISABLE_PROJECT_MCP didn't hide the project's server"; fi
say "Checked: $version; JCODE_DISABLE_PROJECT_MCP hides project servers and keeps JCODE_HOME/mcp.json"

{
    echo "jcode $TAG ($COMMIT) with:"
    for patch in "${patches[@]}"; do
        echo "  $(basename "$patch") sha256 $(sha256sum "$patch" | cut -d' ' -f1)"
    done
    echo "reports: $version"
    echo "features: default + $FEATURES; JCODE_RELEASE_BUILD=1"
    echo "toolchain: $(rustc --version)"
    echo "glibc: $(ldd --version | head -1)"
    echo "built: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    (cd "$stage" && sha256sum "$ARTIFACT" "$ARTIFACT.bin")
} > "$stage/BUILD-INFO"
rm -rf "$out"
mv "$stage" "$out"
say "Done: $out"
cat "$out/BUILD-INFO"
