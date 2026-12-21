#!/bin/sh
# Try the Qt app on your own screen, with made-up chats only. It runs the built app in a new
# throwaway home folder holding the demo chats (12 of them; "Artifacts: one of each kind" has an
# HTML page, a React app, a Mermaid diagram, a Markdown document and an SVG picture), and removes
# that folder when the window closes.
#
# It never reads or writes your real data: ~/local-llm (chats, settings, memory, MCP, jcode) and
# ~/.claude.json stay untouched, because the app's home (and its config, data, cache and state
# folders) is the throwaway one. It never talks to the model server: this app's replies come from a
# scripted server inside it (LLM_PANEL_QT_FAKE), and artifacts can't reach the network at all. It
# has a window socket of its own, so it never brings your open LLM Panel forward or waits for it.
# "Open in browser" opens the link in your own browser, as you.
#
#   qt/kit/try.sh                        the app as built (cargo build --release -p llm-panel-qt)
#   LLM_PANEL_QT_NO_GPU=1 qt/kit/try.sh  the same, with artifacts drawn without the GPU
#
# What to try: open "Artifacts: one of each kind", click Open on an artifact, then move the pointer
# over the page and turn the wheel once, without clicking in it first: the page should move at once.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
app="$root/target/release/llm-panel-qt"
if [ ! -x "$app" ]; then
    echo "Build the Qt app first, in $root: cargo build --release -p llm-panel-qt" >&2
    exit 1
fi

mkdir -p "$root/target/qt-try"
home=$(mktemp -d "$root/target/qt-try/home.XXXXXX")
# the window's socket in a folder of its own (a short path: socket paths are limited in length)
run=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/lp-try.XXXXXX")
trap 'rm -rf "$home" "$run"' EXIT
trap 'exit 130' INT TERM HUP

# "Open in browser" runs xdg-open: this one runs the real one as you (your home, your settings,
# your PATH), not with the app's throwaway folders
q() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }
if opener=$(command -v xdg-open); then
    mkdir "$home/bin"
    {
        echo '#!/bin/sh'
        echo 'unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_STATE_HOME'
        for v in HOME PATH XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_STATE_HOME; do
            if eval "[ -n \"\${$v+1}\" ]"; then
                eval "val=\$$v"
                echo "export $v=$(q "$val")"
            fi
        done
        echo "exec $(q "$opener") \"\$@\""
    } > "$home/bin/xdg-open"
    chmod +x "$home/bin/xdg-open"
    PATH="$home/bin:$PATH"
fi

# the app's home, config, data, cache and state all in the throwaway folder, the scripted
# server, its own window socket, and no test hooks
unset LLM_PANEL_QT_STEPS
export HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" \
    XDG_CACHE_HOME="$home/.cache" XDG_STATE_HOME="$home/.local/state" PATH \
    LLM_PANEL_QT_FAKE=1 LLM_PANEL_SOCK="$run/llm-panel.sock"
if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    export QT_QPA_PLATFORM="${QT_QPA_PLATFORM:-wayland}"
fi

LLM_PANEL_QT_DEMO=1 "$app" --demo-data
echo "LLM Panel (Qt) on made-up chats in $home; the folder goes away when you close the window."
"$app"
