#!/bin/bash
# Test only: runs scenarios side by side, each on a private headless display and in a new empty home of its own
# (target/qs-N; setup's scenarios want no chats there). Prints each one's end; exits 1 if one fails or QML warns.
#   [THEME=…] [MON=1500x960] [DRIVE_ENV="QT_SCALE_FACTOR=1.5"] [SHOTS=…] qt/kit/side-by-side.sh setup.txt setup-more.txt …
# A name with ".sh:" before it (code-run.sh:FILE) is run by that script of this folder instead of drive.py.
set -u
KIT=$(cd "$(dirname "$0")" && pwd); REPO=$(cd "$KIT/../.." && pwd)
SHOTS=${SHOTS:-$REPO/design-shots}
one() {
  local n=$1 what=$2 T="$REPO/target/qs-$1" by=drive.py
  rm -rf "$T"; mkdir -p "$T/home" "$T/logs" "$T/oldlib" "$SHOTS"; mkdir -m 700 "$T/run"
  bsdtar -xf /var/cache/pacman/pkg/libdisplay-info-0.3.0-1.1-x86_64_v3.pkg.tar.zst -C "$T/oldlib" usr/lib 2>/dev/null
  env -i PATH=/usr/bin:/bin T="$T" HOME="$T/home" XDG_RUNTIME_DIR="$T/run" LANG=C.UTF-8 MON="${MON:-1500x960}" \
    setsid dbus-run-session -- sh "$KIT/up.sh" > "$T/logs/up.log" 2>&1 &
  for _ in $(seq 100); do [ -e "$T/session.env" ] && break; sleep 0.1; done
  . "$T/session.env"
  case "$what" in *.sh:*) by=${what%%:*}; what=${what#*:};; esac
  case "$by" in *.py) by="python3 -I $KIT/$by";; *) by="sh $KIT/$by";; esac
  env -i PATH=/usr/bin:/bin HOME="$T/home" XDG_RUNTIME_DIR="$T/run" WAYLAND_DISPLAY=lp-qt LANG=C.UTF-8 T="$T" SHOTS="$SHOTS" \
    DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" THEME="${THEME:-graphite}" APP="$REPO/target/release/locallm-app" \
    DRIVE_LOG="$T/logs/drive.log" DRIVE_ENV="${DRIVE_ENV:-}" PORT=$((18200 + n)) CODE_NO_DSH="${CODE_NO_DSH:-}" \
    timeout "${LIMIT:-150}" $by "$KIT/$what" > "$T/logs/out.log" 2>&1
  local rc=$?
  local warns; warns=$(grep -E "qrc:|QML|TypeError|ReferenceError|Binding loop" "$T/logs/out.log" | grep -v "qt: " | head -5)
  # (what this display started, by its own pids)
  kill "$MUTTER_PID" 2>/dev/null
  for p in $(pgrep -u "$(id -u)" -f "dbus-daemon|gvfsd|dbus-run-session"); do
    cat "/proc/$p/environ" 2>/dev/null | tr '\0' '\n' | grep -qx "XDG_RUNTIME_DIR=$T/run" && kill "$p" 2>/dev/null
  done
  echo "$what: exit $rc${warns:+, QML warns: $warns}  ($T/logs/out.log)"
  [ $rc = 0 ] && [ -z "$warns" ]
}
n=0; pids=()
for s in "$@"; do n=$((n + 1)); one "$n" "$s" & pids+=($!); done
bad=0; for p in "${pids[@]}"; do wait "$p" || bad=1; done
exit $bad
