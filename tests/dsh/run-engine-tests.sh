#!/bin/sh
# tests/dsh/run-engine-tests.sh [TEST NAME…]: the Code screen's dsh engine against the real dsh
# (tests/dsh_engine.rs), inside the network jail with the scripted model on 127.0.0.1:18080, under
# a fake HOME in target/dsh-engine-test/. dsh's install is mounted read-only. The jail has no user
# systemd manager, so dsh runs its commands in process groups (its fallback), not scopes.
# LLM_PANEL_STOP_ROUNDS, LLM_PANEL_STOP_LOAD and LLM_PANEL_STOP_BUSY: see tests/dsh/stop_tests.rs.
# LLM_PANEL_DSH_TEST_KEY=1 runs every test with an API key saved, so with dsh behind the wall.
set -eu
REPO=$(cd "$(dirname "$0")/../.." && pwd)
DSH=${LLM_PANEL_DSH_PROGRAM:-$HOME/local-llm/dsh/node_modules/.bin/dsh}
OUT=$REPO/target/dsh-engine-test
BIN=$(cd "$REPO" && env -u TMPDIR cargo test --release --test dsh_engine --no-run --message-format=json 2>/dev/null |
  python3 -I -c 'import json,sys
for l in sys.stdin:
    m = json.loads(l)
    if m.get("reason") == "compiler-artifact" and m.get("target", {}).get("name") == "dsh_engine" and m.get("executable"):
        print(m["executable"])')
[ -x "$BIN" ] || { echo "couldn't build tests/dsh_engine.rs" >&2; exit 1; }
if [ "${1:-}" = --scopes ]; then
  # Scope mode: outside the jail, against the real user systemd manager, so dsh puts each command in
  # a transient scope of its own (only the test's own scopes; nothing else of the session is
  # touched). The scripted model runs on the host's 127.0.0.1:18080; dsh's own outgoing HTTP goes
  # to a dead proxy (127.0.0.1:9), with the loopback exempt.
  shift
  OUT=$REPO/target/dsh-engine-test-scopes
  rm -rf "$OUT"; mkdir -p "$OUT/home"
  python3 -I -c 'import socket,sys; s=socket.socket(); sys.exit(1 if s.connect_ex(("127.0.0.1",18080))==0 else 0)' ||
    { echo "127.0.0.1:18080 is taken" >&2; exit 1; }
  python3 -I "$REPO/tests/dsh/fake_llm.py" 18080 "$OUT/llm.jsonl" > "$OUT/fake_llm.out" 2>&1 &
  LLM=$!
  trap 'kill $LLM 2>/dev/null' EXIT
  for i in $(seq 1 50); do python3 -I -c 'import socket; socket.create_connection(("127.0.0.1",18080),0.2).close()' 2>/dev/null && break; sleep 0.1; done
  env -i HOME="$OUT/home" PATH=/usr/bin:/bin LANG=C.UTF-8 XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}" \
    LLM_PANEL_DSH_TEST_PROXY=http://127.0.0.1:9 \
    LLM_PANEL_DSH_ENGINE_TEST=1 ${LLM_PANEL_DSH_TEST_KEY:+LLM_PANEL_DSH_TEST_KEY=1} LLM_PANEL_STOP_ROUNDS="${LLM_PANEL_STOP_ROUNDS:-2}" LLM_PANEL_STOP_LOAD="${LLM_PANEL_STOP_LOAD:-0}" LLM_PANEL_STOP_BUSY="${LLM_PANEL_STOP_BUSY:-100}" LLM_PANEL_DSH_LOG="${LLM_PANEL_DSH_LOG:-0}" LLM_PANEL_DSH_TEST_EVENTS="${LLM_PANEL_DSH_TEST_EVENTS:-0}" LLM_PANEL_DSH_PROGRAM="$DSH" LLM_PANEL_DSH_LLM_LOG="$OUT/llm.jsonl" \
    "$BIN" --test-threads=1 --nocapture "$@"
  exit
fi
# LLM_PANEL_DSH_TEST_OUT: another folder, so parts of the suite can run side by side (each in a jail)
OUT=${LLM_PANEL_DSH_TEST_OUT:-$OUT}
rm -rf "$OUT"; mkdir -p "$OUT/home" "$OUT/run"; chmod 700 "$OUT/run"
FAKE_HOME="$OUT/home" python3 -I "$REPO/tests/dsh/netjail.py" "$OUT/jail" --fake-llm 18080 --fake-vendors 18081 --fake-search 18082 --ro "$HOME/local-llm/dsh" -- \
  env -i HOME="$OUT/home" PATH=/usr/bin:/bin LANG=C.UTF-8 XDG_RUNTIME_DIR="$OUT/run" \
  LLM_PANEL_DSH_ENGINE_TEST=1 ${LLM_PANEL_DSH_TEST_KEY:+LLM_PANEL_DSH_TEST_KEY=1} LLM_PANEL_STOP_ROUNDS="${LLM_PANEL_STOP_ROUNDS:-2}" LLM_PANEL_STOP_LOAD="${LLM_PANEL_STOP_LOAD:-0}" LLM_PANEL_STOP_BUSY="${LLM_PANEL_STOP_BUSY:-100}" LLM_PANEL_DSH_LOG="${LLM_PANEL_DSH_LOG:-0}" LLM_PANEL_DSH_TEST_EVENTS="${LLM_PANEL_DSH_TEST_EVENTS:-0}" LLM_PANEL_DSH_PROGRAM="$DSH" LLM_PANEL_DSH_LLM_LOG="$OUT/jail/llm.jsonl" LLM_PANEL_DSH_VENDOR_LOG="$OUT/jail/vendors.jsonl" LLM_PANEL_DSH_SEARCH_LOG="$OUT/jail/search.jsonl" \
  "$BIN" --test-threads=1 --nocapture "$@"
