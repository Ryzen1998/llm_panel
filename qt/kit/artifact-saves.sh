#!/bin/sh
# Test only, private display: what artifacts save (artifact-saves.txt), then an artifact that tries to read another's
# (saves-thief.html). HOME is a fresh home after `--demo-data`; the display's variables as for drive.py.
set -eu
KIT=$(cd "$(dirname "$0")" && pwd)
python3 -I "$KIT/art-seed.py" "$HOME" "Saved" saves.html
python3 -I "$KIT/art-seed.py" "$HOME" "Large" saves-large.html
DRIVE_LOG="$T/logs/saves.log" python3 "$KIT/drive.py" "$KIT/artifact-saves.txt"
# (the chat was deleted) again, with something saved, and the thief beside it
python3 -I "$KIT/art-seed.py" "$HOME" "Saved" saves.html
printf 'start LLM_PANEL_QT_FAKE=1\nmark a\napp open:Saved\napp wait:500\napp art:0\nsays CHECK saves had 0\nwait 1\nquit\n' > "$T/victim.txt"
DRIVE_LOG="$T/logs/victim.log" python3 "$KIT/drive.py" "$T/victim.txt"
URL=$(sed -n 's/.*artifact html llmpanel:\/\/localhost\/show\/\([^ ]*\).*/\1/p' "$T/logs/victim.log" | head -1)
[ -n "$URL" ]
sed "s/OTHER/${URL%/*}/g; s/HASH/${URL#*/}/g" "$KIT/artifact-pages/saves-thief.html" > "$T/thief.html"
python3 -I "$KIT/art-seed.py" "$HOME" "Thief" "$T/thief.html"
# (the victim's page is open first, so its addresses are known)
printf 'start LLM_PANEL_QT_FAKE=1\nmark a\napp open:Saved\napp wait:500\napp art:0\nsays CHECK saves had 1\nmark b\napp open:Thief\napp wait:500\napp art:0\nwait 3.5\nsays CHECK thief got nothing\nmark c\napp open:Saved\napp wait:500\napp art:0\nsays CHECK saves had 2\nwait 0.5\nquit\nnever .qml:\n' > "$T/thief.txt"
DRIVE_LOG="$T/logs/thief.log" python3 "$KIT/drive.py" "$T/thief.txt"
