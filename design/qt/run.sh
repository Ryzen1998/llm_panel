#!/bin/sh
# run.sh <scenario> [log name]: the Qt app on the private display that qt/kit/up.sh started, with a
# fake HOME and the GPU wall on (the kit's driver wraps the app). Everything it writes stays under
# target/qt-test, but for the pictures when SHOTS names another folder:
#   design/qt/run.sh design/qt/pointer.txt pointer
#   SHOTS=$PWD/design/qt/shots design/qt/run.sh design/qt/states.txt states
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
T=$ROOT/target/qt-test
. "$T/session.env"
exec env -i PATH=/usr/bin:/bin HOME="$T/home" XDG_RUNTIME_DIR="$T/run" LANG=C.UTF-8 DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
  T="$T" DRAG_STEPS="${DRAG_STEPS:-20}" SHOTS="${SHOTS:-$T/shots}" APP="$ROOT/target/release/llm-panel-qt" DRIVE_LOG="$T/logs/${2:-drive}.log" \
  timeout "${LIMIT:-300}" python3 "$ROOT/design/qt/drive.py" "$1"
