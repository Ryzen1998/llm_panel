#!/bin/sh
# Test only: runs one scenario of this folder for the README's pictures, on the private display that qt/kit/up.sh
# started, in the test home seed.py wrote. The computer's memory and the card in the pictures are made up (a mount
# namespace of its own shows HOME/meminfo, and HOME/bin/nvidia-smi answers for the card).
#   T=target/qt-test THEME=graphite SCALE=2 qt/kit/readme/stage.sh chat.txt
#   … CODE=1 …                         a Code screen scenario, through qt/kit/code-run.sh with code_llm.py
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
T=$(cd "${T:-$ROOT/target/qt-test}" && pwd)
. "$T/session.env"
DSH=${LLM_PANEL_DSH_PROGRAM:-/home/$(id -un)/local-llm/dsh/node_modules/.bin/dsh}
ENV="PATH=$T/home/bin:/usr/bin:/bin QT_SCALE_FACTOR=${SCALE:-2}"
if [ "${CODE:-}" = 1 ]; then RUN="sh $HERE/../code-run.sh"; else RUN="python3 $HERE/../drive.py"; fi
exec env -i PATH=/usr/bin:/bin HOME="$T/home" XDG_RUNTIME_DIR="$T/run" WAYLAND_DISPLAY=lp-qt LANG=C.UTF-8 T="$T" \
  DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" THEME="${THEME:-graphite}" SHOTS="${SHOTS:-$T/shots}" \
  APP="$ROOT/target/release/locallm-app" DRIVE_LOG="$T/logs/readme.log" DRIVE_ENV="$ENV" CODE_ENV="$ENV" \
  LLM_PANEL_DSH_PROGRAM="$DSH" CODE_LLM="$HERE/code_llm.py" \
  unshare --map-current-user --keep-caps -m sh -c 'mount --bind "$HOME/meminfo" /proc/meminfo && exec setpriv --ambient-caps=-all --inh-caps=-all '"$RUN"' "$0"' "$HERE/$1"
