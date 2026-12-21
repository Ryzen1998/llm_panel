#!/usr/bin/env bash
# Installs LocalLM on this computer, in place of LLM Panel (the egui app), or puts LLM Panel back.
#
#   packaging/linux/install-local.sh [--dry-run] [--from DIR]   install LocalLM
#   packaging/linux/install-local.sh [--dry-run] --undo         put LLM Panel back
#
# What it installs, from DIR (default: this script's folder when the programs are beside it, as in
# the bundle, else the repo's target/release):
#   ~/local-llm/bin/locallm         the command (no Qt): tui, daemon, status, setup, …
#   ~/local-llm/bin/locallm-app     the window (Qt 6), which `locallm` runs
#   ~/.local/bin/locallm            a link to the command
#   ~/.local/share/applications/locallm.desktop
# and it takes LLM Panel's launcher and link away (~/.local/share/applications/llm-panel.desktop,
# ~/.local/bin/llm-panel), so the app menu shows one app. LLM Panel's program
# (~/local-llm/bin/llm-panel) stays where it is: --undo needs it, and so does an llm-panel.service.
#
# Every file it replaces or removes is kept first in ~/local-llm/backup/switch-<date>-<time>/, and
# each program is written under a temporary name and renamed into place. Chats, settings, the
# memory note, the model and its server are never touched. It refuses to run while LocalLM or
# LLM Panel (the window or the daemon) is running, and stops nothing itself.
#
# --dry-run prints every change and makes none. HOME, XDG_DATA_HOME and LOCALLM_ROOT (default
# ~/local-llm) pick where it works, for trying it out in a scratch home.
set -euo pipefail

DRY=0 UNDO=0 FROM=""
while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY=1 ;;
        --undo) UNDO=1 ;;
        --from) shift; FROM="${1:?--from needs a folder}" ;;
        -h|--help) sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $1 (use --dry-run, --undo, --from DIR)" >&2; exit 2 ;;
    esac
    shift
done

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="${LOCALLM_ROOT:-$HOME/local-llm}"
BIN="$ROOT/bin"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS="$DATA/applications"
LOCAL_BIN="$HOME/.local/bin"
STAMP="$(date +%Y%m%d-%H%M%S)"
BACKUP="$ROOT/backup/switch-$STAMP"

die() { echo "install-local: $*" >&2; exit 1; }
say() { echo "$*"; }
# every change goes through `act`: printed, and made unless --dry-run
act() {
    local shown
    shown="$(printf '%q ' "$@")"
    if [ "$DRY" = 1 ]; then echo "would: ${shown% }"; else echo "+ ${shown% }"; "$@"; fi
}

[ -d "$ROOT" ] || die "$ROOT doesn't exist: LocalLM keeps its data there (install LLM Panel or run 'locallm setup' first)."

# --- nothing of LocalLM's or LLM Panel's may be running ------------------------------------------
running=""
lock="$ROOT/llm-panel.lock"
if [ -e "$lock" ] && command -v flock >/dev/null && ! flock -n "$lock" true 2>/dev/null; then
    running="the window or the daemon holds $lock"
fi
# programs started from this install's bin folder (the window, the daemon, the TUI, a helper)
for p in /proc/[0-9]*; do
    exe="$(readlink "$p/exe" 2>/dev/null || true)"
    case "$exe" in
        "$BIN"/*) running="${running:+$running; }pid ${p#/proc/} runs $exe" ;;
    esac
done
if [ -n "$running" ]; then
    die "LocalLM or LLM Panel is running ($running). Quit the window (and run 'llm-panel stop' or 'locallm stop' for the daemon), then run this again. Nothing was changed."
fi

# the backup folder, made on the first change
backed=0
# where FILE is kept in a backup folder: its path under HOME (or the whole path), so two files of
# one name (the link ~/.local/bin/locallm and the program it names) never meet
kept_as() {
    case "$1" in
        "$HOME"/*) printf '%s' "${1#"$HOME"/}" ;;
        *) printf 'root%s' "$1" ;;
    esac
}
keep() { # keep FILE (a file or a link) in the backup folder
    [ -e "$1" ] || [ -L "$1" ] || return 0
    local to
    to="$BACKUP/$(kept_as "$1")"
    backed=1
    act mkdir -p "$(dirname "$to")"
    act cp -P --preserve=mode,timestamps "$1" "$to"
}
put_file() { # put_file SRC DST MODE: through a temporary name, renamed into place
    local tmp
    tmp="$(dirname "$2")/.$(basename "$2").new"
    act install -m "$3" "$1" "$tmp"
    act mv -f "$tmp" "$2"
}
put_link() { # put_link TARGET LINK
    local tmp
    tmp="$(dirname "$2")/.$(basename "$2").new"
    act ln -sfn "$1" "$tmp"
    act mv -Tf "$tmp" "$2"
}
put_text() { # put_text DST (text on stdin)
    local tmp text
    tmp="$(dirname "$1")/.$(basename "$1").new"
    text="$(cat)"
    if [ "$DRY" = 1 ]; then
        echo "would: write $1:"; printf '%s\n' "$text" | sed 's/^/    /'
    else
        echo "+ write $1"; printf '%s\n' "$text" > "$tmp"; mv -f "$tmp" "$1"
    fi
}
# a path as one word of a desktop entry's Exec= line
exec_word() {
    case "$1" in
        *[[:space:]\"\'\\\>\<~\|\&\;\$\*\?\#\(\)\`]*)
            printf '"%s"' "$(printf '%s' "$1" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g')" ;;
        *) printf '%s' "$1" ;;
    esac
}
refresh_menu() {
    if command -v update-desktop-database >/dev/null; then act update-desktop-database "$APPS"; fi
}
# GNOME's dash: says how to pin, never changes the setting. dash_note OLD.desktop OLD-NAME NEW-NAME
dash_note() {
    local favs="${LOCALLM_TEST_FAVORITES-}"
    if [ -z "$favs" ] && command -v gsettings >/dev/null; then
        favs="$(gsettings get org.gnome.shell favorite-apps 2>/dev/null || true)"
    fi
    case "$favs" in
        *"'$1'"*) say "Note: $2 is pinned in GNOME's dash ($1), and its launcher is gone. Pin $3 instead: open it from the app menu, right-click its icon in the dash and choose 'Pin to Dash'. The old pin then shows nothing; if it stays, right-click it › Unpin." ;;
    esac
}
service_note() {
    local unit="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/llm-panel.service"
    if [ -f "$unit" ]; then
        say "Note: $unit exists. It starts LLM Panel's own daemon ($(sed -n 's/^ExecStart=//p' "$unit")), which still works:"
        say "      the program stays. To have LocalLM's daemon start at login instead:"
        say "      locallm install-service && systemctl --user disable --now llm-panel && systemctl --user enable --now locallm"
    fi
}

if [ "$UNDO" = 1 ]; then
    # --- put LLM Panel back ---------------------------------------------------------------------
    [ -x "$BIN/llm-panel" ] || die "$BIN/llm-panel isn't there, so there's no LLM Panel to put back."
    say "Putting LLM Panel back (LocalLM's programs are kept in $BACKUP)."
    for f in "$APPS/locallm.desktop" "$LOCAL_BIN/locallm" "$BIN/locallm" "$BIN/locallm-app"; do
        if [ -e "$f" ] || [ -L "$f" ]; then keep "$f"; act rm -f "$f"; fi
    done
    # LLM Panel's launcher as it was (the newest backup that has it), else as LLM Panel writes it
    entry="$(kept_as "$APPS/llm-panel.desktop")"
    old="$(ls -1d "$ROOT"/backup/switch-*/ 2>/dev/null | sort -r | while read -r d; do [ -f "$d/$entry" ] && { echo "$d"; break; }; done || true)"
    act mkdir -p "$APPS" "$LOCAL_BIN"
    if [ -n "$old" ]; then
        put_file "$old/$entry" "$APPS/llm-panel.desktop" 644
    else
        put_text "$APPS/llm-panel.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=LLM Panel
GenericName=Local AI chat
Comment=Chat with your local model, start/stop it, open Aider
Exec=$(exec_word "$BIN/llm-panel")
Icon=$ROOT/llm-panel.svg
Terminal=false
Categories=Development;
StartupWMClass=llm-panel
EOF
    fi
    put_link "$BIN/llm-panel" "$LOCAL_BIN/llm-panel"
    refresh_menu
    dash_note locallm.desktop LocalLM "LLM Panel"
    say "Done: LLM Panel is back in the app menu and on the PATH as llm-panel."
    exit 0
fi

# --- install LocalLM ------------------------------------------------------------------------------
if [ -z "$FROM" ]; then
    if [ -x "$HERE/locallm" ] && [ -x "$HERE/locallm-app" ]; then FROM="$HERE"; else FROM="$(cd "$HERE/../.." && pwd)/target/release"; fi
fi
for p in locallm locallm-app; do
    [ -x "$FROM/$p" ] || die "No $FROM/$p: build it first (cargo build --release -p locallm -p llm-panel-qt) or pass --from DIR."
done
"$FROM/locallm" --version >/dev/null || die "$FROM/locallm doesn't run."
if command -v ldd >/dev/null; then
    missing="$(ldd "$FROM/locallm-app" 2>/dev/null | awk '/=> not found/ {print $1}' | tr '\n' ' ')"
    if [ -n "$missing" ]; then
        die "LocalLM's window needs Qt 6, and these libraries weren't found: $missing
Install them first (on Arch and CachyOS: sudo pacman -S --needed qt6-base qt6-declarative qt6-webengine qt6-webchannel qt6-positioning). Nothing was changed."
    fi
fi
same() { [ -e "$2" ] && [ "$(readlink -f "$1")" = "$(readlink -f "$2")" ]; }

say "Installing LocalLM $("$FROM/locallm" --version | awk '{print $2}') from $FROM into $BIN."
act mkdir -p "$BIN" "$APPS" "$LOCAL_BIN"
for p in locallm locallm-app; do
    if same "$FROM/$p" "$BIN/$p"; then say "($BIN/$p is the program being installed: left as it is)"; continue; fi
    keep "$BIN/$p"
    put_file "$FROM/$p" "$BIN/$p" 755
done
# the icon, only if it's missing (the app's own data folder keeps it)
if [ ! -f "$ROOT/llm-panel.svg" ]; then
    for icon in "$FROM/llm-panel.svg" "$HERE/../../assets/icon.svg"; do
        if [ -f "$icon" ]; then put_file "$icon" "$ROOT/llm-panel.svg" 644; break; fi
    done
fi
# the command on the PATH, and LLM Panel's link away
keep "$LOCAL_BIN/locallm"
put_link "$BIN/locallm" "$LOCAL_BIN/locallm"
if [ -e "$LOCAL_BIN/llm-panel" ] || [ -L "$LOCAL_BIN/llm-panel" ]; then
    keep "$LOCAL_BIN/llm-panel"
    act rm -f "$LOCAL_BIN/llm-panel"
fi
# the launcher, and LLM Panel's away
keep "$APPS/locallm.desktop"
put_text "$APPS/locallm.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=LocalLM
GenericName=Local AI Chat
Comment=Chat with your local model, code with it, and run its server
Exec=$(exec_word "$BIN/locallm")
Icon=$ROOT/llm-panel.svg
Terminal=false
Categories=Development;
StartupWMClass=locallm
EOF
if [ -f "$APPS/llm-panel.desktop" ]; then
    keep "$APPS/llm-panel.desktop"
    act rm -f "$APPS/llm-panel.desktop"
fi
refresh_menu
dash_note llm-panel.desktop "LLM Panel" LocalLM
service_note
if [ "$backed" = 1 ]; then say "What was replaced is kept in $BACKUP."; fi
if [ "$DRY" = 1 ]; then say "Dry run: nothing was changed."; else say "Done: LocalLM is in the app menu, and 'locallm' is on the PATH (~/.local/bin). Undo: $0 --undo"; fi
