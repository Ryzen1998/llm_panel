#!/bin/sh
# The bar for a change to the Qt app: the whole workspace builds with 0 warnings, and the full
# suite passes under a fake HOME (never the real one: the tests write settings and chats).
# Logs: target/qt-test/logs/build.log and test.log. It takes a few minutes: run it in the background.
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
cd "$ROOT" || exit 1
T=$ROOT/target/qt-test
H=$T/fakehome
rm -rf "$H"
mkdir -p "$H" "$T/logs"
chmod 700 "$H"
# The tests' runtime folder holds only sockets, and a socket's path may be 107 bytes at most: the
# fake HOME's own path is too long for the tests that open one in a folder under it. So it is a
# short folder in /tmp (a few sockets: nothing that takes memory), removed at the end.
R=$(mktemp -d /tmp/lpq-XXXXXX) || exit 1
chmod 700 "$R"
cargo build --release --workspace > "$T/logs/build.log" 2>&1
echo "build: exit $?, $(grep -c -E '^(warning|error)' "$T/logs/build.log") warnings or errors"
tail -1 "$T/logs/build.log"
env HOME="$H" CARGO_HOME="$HOME/.cargo" RUSTUP_HOME="$HOME/.rustup" XDG_RUNTIME_DIR="$R" \
  cargo test --release --workspace > "$T/logs/test.log" 2>&1
echo "test: exit $?"
rm -rf "$R"
grep -E '^(warning|error)|FAILED|panicked|^failures' "$T/logs/test.log" | head -20
grep -E '^ +Running|^ +Doc-tests|^test result' "$T/logs/test.log" | sed -E 's/ \(target[^)]*\)//; s/^ +//'
grep -E '^test result' "$T/logs/test.log" | awk '{p += $4; f += $6; i += $8} END {print "total: " p " passed, " f " failed, " i " ignored"}'
