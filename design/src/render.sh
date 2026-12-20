#!/usr/bin/env bash
# Render the built mockup pages to PNG with headless Firefox.
#
#   design/src/render.sh              # every built page, 1x and 2x
#   design/src/render.sh a/chat       # pages whose path contains "a/chat"
#   SCALES=1 design/src/render.sh b   # only 1x
#
# Firefox runs headless (no window), software-rendered (no GPU memory), with a
# profile of its own in design/.render/ (never the user's profile, and
# --no-remote keeps it away from a Firefox that is already open).
#
# A 2x picture is the same page with CSS zoom 2 in a window twice the size:
# Firefox's headless --screenshot ignores layout.css.devPixelsPerPx.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
design="$(dirname "$here")"
build="$design/.build"
out="$design/directions"
W="${W:-1440}"
H="${H:-900}"

prof="$design/.render/profile"
mkdir -p "$prof"
cat > "$prof/user.js" <<EOF
user_pref("gfx.webrender.software", true);
user_pref("layers.acceleration.disabled", true);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("toolkit.telemetry.enabled", false);
user_pref("toolkit.telemetry.unified", false);
user_pref("app.normandy.enabled", false);
user_pref("app.update.auto", false);
user_pref("extensions.update.enabled", false);
user_pref("browser.safebrowsing.malware.enabled", false);
user_pref("browser.safebrowsing.phishing.enabled", false);
user_pref("browser.safebrowsing.downloads.remote.enabled", false);
user_pref("network.captive-portal-service.enabled", false);
user_pref("network.connectivity-service.enabled", false);
user_pref("browser.display.use_document_fonts", 1);
user_pref("font.minimum-size.x-western", 0);
EOF

shopt -s nullglob
pages=()
for page in "$build"/*/*.html; do
  [[ "$page" == *@* ]] || pages+=("$page")   # leave out the zoomed copies
done
[[ ${#pages[@]} -gt 0 ]] || { echo "nothing built: run build.py first" >&2; exit 1; }

for scale in ${SCALES:-1 2}; do
  for page in "${pages[@]}"; do
    rel="${page#"$build"/}"                 # a/chat.html
    name="${rel%.html}"                     # a/chat
    if [[ $# -gt 0 ]]; then
      keep=0; for want in "$@"; do [[ "$name" == *"$want"* ]] && keep=1; done
      [[ $keep -eq 1 ]] || continue
    fi
    dir="${OUT_DIR:-$out}/$(dirname "$name")"
    mkdir -p "$dir"
    suffix=""; src="$page"
    if [[ "$scale" != 1 ]]; then
      suffix="@${scale}x"
      src="${page%.html}$suffix.html"
      sed "s|<html lang=\"en\">|<html lang=\"en\" style=\"zoom:$scale\">|" "$page" > "$src"
      grep -q "zoom:$scale" "$src" || { echo "no <html> tag to zoom in $rel" >&2; exit 1; }
    fi
    png="$dir/$(basename "$name")$suffix.png"
    rm -f "$png"
    env -u DISPLAY -u WAYLAND_DISPLAY MOZ_HEADLESS=1 LIBGL_ALWAYS_SOFTWARE=1 \
      firefox --headless --no-remote --profile "$prof" \
      --window-size="$((W * scale)),$((H * scale))" --screenshot "$png" "file://$src" >/dev/null 2>&1 || true
    [[ -s "$png" ]] || { echo "FAILED $name (${scale}x)" >&2; exit 1; }
    python3 "$here/squeeze.py" "$png" 2>/dev/null || true   # smaller file, same pixels (needs Pillow)
    echo "rendered ${png#"$design"/}"
  done
done
