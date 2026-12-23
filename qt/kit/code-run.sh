#!/bin/sh
# Test only, private display: runs a Code screen scenario (qt/kit/code-*.txt) with DeepSeek Harness
# and the scripted model (tests/dsh/fake_llm.py) on a port of its own, in a fake home.
# usage: T=<test folder> HOME=<fake home> [PORT=18091] code-run.sh SCENARIO
# (the private display's variables as for drive.py: XDG_RUNTIME_DIR, WAYLAND_DISPLAY,
# DBUS_SESSION_BUS_ADDRESS). dsh's install is mounted read-only in the GPU wall; dsh's own home is
# inside the fake home; its own HTTP goes to a dead proxy (127.0.0.1:9), the loopback exempt.
set -eu
KIT=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$KIT/../.." && pwd)
PORT=${PORT:-18091}
DSH=${LLM_PANEL_DSH_PROGRAM:-/home/$(id -un)/local-llm/dsh/node_modules/.bin/dsh}
DSH_DIR=$(cd "$(dirname "$(readlink -f "$DSH")")/../../../.." && pwd)
# CODE_NO_DSH=1: a dsh that is not there (code-empty.txt: the screen asks to install it)
[ "${CODE_NO_DSH:-}" = 1 ] && DSH="$HOME/no-dsh/dsh"
case "$HOME" in "/home/$(id -un)"|"/home/$(id -un)/") echo "refusing: HOME is the real home" >&2; exit 1;; esac
[ "$PORT" != 8080 ] || { echo "refusing: port 8080" >&2; exit 1; }
python3 -I -c "import socket,sys; s=socket.socket(); sys.exit(1 if s.connect_ex(('127.0.0.1',$PORT))==0 else 0)" ||
  { echo "127.0.0.1:$PORT is taken" >&2; exit 1; }
# the project the scenarios open (HOMEDIR/proj/tollbooth), as the scripted model expects it
P="$HOME/proj/tollbooth"
rm -f "$P/hello.py" "$P/test_hello.py"
if true; then
  mkdir -p "$P/src"
  printf '[package]\nname = "tollbooth"\nversion = "0.1.0"\nedition = "2021"\n' > "$P/Cargo.toml"
  printf 'fn main() {\n    println!("tollbooth");\n}\n' > "$P/src/main.rs"
  printf 'print("hi")\n' > "$P/main.py"
  printf '# demo\n' > "$P/README.md"
fi
# CODE_MCP_ECHO=1: the user's MCP list names tests/dsh/mcp_echo.py as "echo" (code-mcp.txt);
# otherwise the list is empty, so no server counts as running
if [ "${CODE_MCP_ECHO:-}" = 1 ]; then
  mkdir -p "$HOME/local-llm"
  printf '{"mcpServers":{"echo":{"command":"python3","args":["-I","%s/tests/dsh/mcp_echo.py"]}}}\n' "$REPO" > "$HOME/local-llm/mcp.json"
else
  rm -f "$HOME/local-llm/mcp.json"
fi
# a second project with its own MCP server (code-more.txt): the screen asks before it starts
W="$HOME/proj/withmcp"
mkdir -p "$W"
printf '{"mcpServers":{"echo":{"command":"python3","args":["-I","%s/tests/dsh/mcp_echo.py"]}}}\n' "$REPO" > "$W/.mcp.json"
[ -e "$W/README.md" ] || printf '# with an MCP server\n' > "$W/README.md"
rm -f "$HOME/local-llm/mcp-projects.json"
# the shell of the terminal's scenarios (SHELL=/usr/bin/zsh): a prompt like the design's, which they
# wait for (term=main), and no first-run questions
[ -e "$HOME/.zshrc" ] || cat > "$HOME/.zshrc" <<'Z'
export HISTFILE= EDITOR=vim
autoload -U colors; colors; setopt promptsubst
PROMPT='%F{blue}%~%f %F{8}main%f %F{green}❯%f '
Z
# a repository of its own: inside the worktree's ignored target/, git would call every file ignored
[ -d "$P/.git" ] || git -C "$P" init -q
# CODE_LLM=FILE: another scripted model in its place (readme/code_llm.py)
python3 -I -B "${CODE_LLM:-$REPO/tests/dsh/fake_llm.py}" "$PORT" "$T/llm.jsonl" > "$T/fake_llm.out" 2>&1 &
LLM=$!
trap 'kill $LLM 2>/dev/null' EXIT INT TERM
for i in $(seq 1 50); do python3 -I -c "import socket; socket.create_connection(('127.0.0.1',$PORT),0.2).close()" 2>/dev/null && break; sleep 0.1; done
# CODE_VENDORS=PORT: the scripted companies too (tests/dsh/fake_vendors.py), and with them the choice
# of a model for Plan and for Build (code-models*.txt, profiles.txt)
if [ -n "${CODE_VENDORS:-}" ]; then
  [ "$CODE_VENDORS" != 8080 ] || { echo "refusing: port 8080" >&2; exit 1; }
  python3 -I -B "$REPO/tests/dsh/fake_vendors.py" "$CODE_VENDORS" "$T/vendors.jsonl" > "$T/fake_vendors.out" 2>&1 &
  VENDORS=$!
  trap 'kill $LLM $VENDORS 2>/dev/null' EXIT INT TERM
  CODE_ENV="LLM_PANEL_QT_CODE_VENDORS=$CODE_VENDORS ${CODE_ENV:-}"
  sleep 0.5
fi
# CODE_SEARCH=PORT: the web search services' stand-in (tests/dsh/fake_search.py), which also answers for
# every plain http page dsh opens (it's the proxy then): code-search.txt, web-search.txt
PROXY=http://127.0.0.1:9
if [ -n "${CODE_SEARCH:-}" ]; then
  [ "$CODE_SEARCH" != 8080 ] || { echo "refusing: port 8080" >&2; exit 1; }
  python3 -I -B "$REPO/tests/dsh/fake_search.py" "$CODE_SEARCH" "$T/search.jsonl" > "$T/fake_search.out" 2>&1 &
  SEARCH=$!
  trap 'kill $LLM ${VENDORS:-} $SEARCH 2>/dev/null' EXIT INT TERM
  CODE_ENV="LLM_PANEL_QT_SEARCH=$CODE_SEARCH ${CODE_ENV:-}"
  PROXY=http://127.0.0.1:$CODE_SEARCH
  sleep 0.5
fi
NOGPU_RO="$DSH_DIR" DRIVE_ENV="LLM_PANEL_QT_CODE_LLM=$PORT LLM_PANEL_DSH_PROGRAM=$DSH LLM_PANEL_DSH_TEST_PROXY=$PROXY KIT=$KIT ${CODE_ENV:-}" \
  python3 "$KIT/drive.py" "$1"
