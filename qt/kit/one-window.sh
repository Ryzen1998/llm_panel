#!/bin/sh
# Test only, private display (start qt/kit/up.sh first): two windows never run on the same data at
# once. The second launch asks the open window forward and exits. OTHER is the other program: LocalLM
# itself, or a build of LLM Panel (from the tag last-with-llm-panel), then both ways round.
# A fresh demo home (its settings name no model server) and the test's own runtime folder, with
# LLM_PANEL_SOCK unset so the real lock is taken: the socket is $T/run/llm-panel.sock, never the
# owner's. Every program here runs inside the GPU wall (nogpu.py).
#   T=<test folder> sh qt/kit/one-window.sh
set -u
T=${T:?the test folder, e.g. target/qt-test}
. "$T/session.env"
APP_QT=${APP_QT:-$T/../release/locallm-app}
OTHER=${OTHER:-$APP_QT}
home=$(mktemp -d "$T/home-one.XXXXXX")
env -i PATH=/usr/bin:/bin HOME="$home" LLM_PANEL_QT_DEMO=1 "$APP_QT" --demo-data > /dev/null || exit 1
wall=$(python3 -c "import sys; sys.path.insert(0, 'qt/kit'); import nogpu; print(' '.join(nogpu.wrap()))")
nogpu=$(python3 -c "import sys; sys.path.insert(0, 'qt/kit'); import nogpu; print(' '.join(k + '=' + v for k, v in nogpu.env('$T').items()))")
sock="$T/run/llm-panel.sock"
log="$T/logs/one-window"
run() { # NAME PROGRAM: the program in the home, on the private display, in the wall
    name=$1; shift
    # shellcheck disable=SC2086
    env -i PATH=/usr/bin:/bin HOME="$home" XDG_RUNTIME_DIR="$T/run" LANG=C.UTF-8 \
        DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" WAYLAND_DISPLAY=lp-qt QT_QPA_PLATFORM=wayland \
        NO_AT_BRIDGE=1 LLM_PANEL_QT_FAKE=1 $nogpu $wall "$@" > "$log-$name.out" 2>&1
}
wait_sock() {
    i=0
    while [ ! -S "$sock" ] && [ $i -lt 150 ]; do sleep 0.1; i=$((i + 1)); done
    [ -S "$sock" ]
}
second() { # NAME PROGRAM: a second launch must end by itself, quickly
    t0=$(date +%s%N)
    run "$@" &
    p=$!
    i=0
    while kill -0 $p 2> /dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
    if kill -0 $p 2> /dev/null; then
        kill $p
        echo "FAIL $1: the second launch kept running (it opened a window)"
        return 1
    fi
    wait $p
    echo "ok $1: exited $? after $(( ($(date +%s%N) - t0) / 1000000 )) ms"
}
first_done() { # PID: close the first window (the wall's --die-with-parent ends what runs in it)
    kill "$1"
    wait "$1" 2> /dev/null
    rm -f "$sock"
}
rm -f "$sock"
echo "the other first, then LocalLM"
run other-first "$OTHER" &
e=$!
if wait_sock; then
    [ -f "$home/local-llm/llm-panel.lock" ] && echo "ok the lock file is in the home's data folder"
    second qt-second "$APP_QT"
else
    echo "FAIL the other program never opened its socket"
fi
first_done $e
echo "LocalLM first, then the other"
# (it quits by itself after 4 s, the way a window closes: its socket goes with it)
run qt-first env LLM_PANEL_QT_STEPS="wait:4000;quit" "$APP_QT" &
q=$!
if wait_sock; then
    second other-second "$OTHER"
    sleep 0.5
    grep -q '^raise:' "$log-qt-first.out" && echo "ok LocalLM's window was asked forward" || echo "FAIL no raise reached LocalLM's window"
    i=0
    while kill -0 $q 2> /dev/null && [ $i -lt 150 ]; do sleep 0.1; i=$((i + 1)); done
    if kill -0 $q 2> /dev/null; then
        echo "FAIL LocalLM's window didn't quit"
        first_done $q
    else
        [ -e "$sock" ] && echo "FAIL the socket outlived LocalLM's window" || echo "ok the socket went with LocalLM's window"
    fi
else
    echo "FAIL LocalLM never opened its socket"
    first_done $q
fi
rm -rf "$home"
