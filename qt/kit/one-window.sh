#!/bin/sh
# Test only, private display (start qt/kit/up.sh first): the egui app and the Qt app never run on
# the same data at once. Both ways round, the second launch asks the open window forward and exits.
# A fresh demo home (its settings name no model server) and the test's own runtime folder, with
# LLM_PANEL_SOCK unset so the real lock is taken: the socket is $T/run/llm-panel.sock, never the
# owner's. Every program here runs inside the GPU wall (nogpu.py).
#   T=<test folder> sh qt/kit/one-window.sh
set -u
T=${T:?the test folder, e.g. target/qt-test}
. "$T/session.env"
APP_QT=${APP_QT:-$T/../release/llm-panel-qt}
APP_EGUI=${APP_EGUI:-$T/../release/llm-panel}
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
echo "egui first, then Qt"
run egui-first "$APP_EGUI" &
e=$!
if wait_sock; then
    [ -f "$home/local-llm/llm-panel.lock" ] && echo "ok the lock file is in the home's data folder"
    second qt-second "$APP_QT"
else
    echo "FAIL the egui app never opened its socket"
fi
first_done $e
echo "Qt first, then egui"
# (it quits by itself after 4 s, the way a window closes: its socket goes with it)
run qt-first env LLM_PANEL_QT_STEPS="wait:4000;quit" "$APP_QT" &
q=$!
if wait_sock; then
    second egui-second "$APP_EGUI"
    sleep 0.5
    grep -q '^raise:' "$log-qt-first.out" && echo "ok the Qt window was asked forward" || echo "FAIL no raise reached the Qt window"
    i=0
    while kill -0 $q 2> /dev/null && [ $i -lt 150 ]; do sleep 0.1; i=$((i + 1)); done
    if kill -0 $q 2> /dev/null; then
        echo "FAIL the Qt window didn't quit"
        first_done $q
    else
        [ -e "$sock" ] && echo "FAIL the socket outlived the Qt window" || echo "ok the socket went with the Qt window"
    fi
else
    echo "FAIL the Qt app never opened its socket"
    first_done $q
fi
rm -rf "$home"
