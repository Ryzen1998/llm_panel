#!/bin/sh
# Test only: a private headless mutter (Wayland only, no X11) on its own D-Bus session, rendered
# in software with Mesa (never the NVIDIA GPU, so it takes nothing from the model server). Never
# the user's screen or bus. T is the test folder (target/qt-test), with home/ and run/ (mode 700)
# and, while mutter 51.2 wants libdisplay-info 0.3 and the system has 0.4, that library in oldlib/
# (bsdtar -xf /var/cache/pacman/pkg/libdisplay-info-0.3.0-1.1-x86_64_v3.pkg.tar.zst -C $T/oldlib usr/lib).
#   env -i PATH=/usr/bin:/bin T=$T HOME=$T/home XDG_RUNTIME_DIR=$T/run LANG=C.UTF-8 MON=1920x1080 \
#     setsid dbus-run-session -- sh qt/kit/up.sh &
# Writes $T/session.env (bus address, pids) and stays until mutter exits: stop it with
# `kill $MUTTER_PID` from that file.
set -u
T=${T:?the test folder, e.g. target/qt-test}
export LIBGL_ALWAYS_SOFTWARE=1 __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json __GLX_VENDOR_LIBRARY_NAME=mesa
# and no Vulkan driver, VA-API driver, GBM backend or CUDA device to find (the GPU is the model server's)
mkdir -p "$T/nogpu"
export VK_DRIVER_FILES="$T/nogpu/none.json" VK_ICD_FILENAMES="$T/nogpu/none.json" LIBVA_DRIVERS_PATH="$T/nogpu" LIBVA_DRIVER_NAME=none \
  GBM_BACKENDS_PATH="$T/nogpu" CUDA_VISIBLE_DEVICES= GALLIUM_DRIVER=llvmpipe
mkdir -p "$T/logs"
: > "$T/session.env.tmp"
echo "DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS" >> "$T/session.env.tmp"
echo "INNER_PID=$$" >> "$T/session.env.tmp"
# mutter 51.2 wants libdisplay-info 0.3; the system has 0.4: the old library, for this mutter only
LD_LIBRARY_PATH="$T/oldlib/usr/lib" mutter --headless --wayland --no-x11 --virtual-monitor "${MON:-1440x900}" --wayland-display lp-qt > "$T/logs/mutter.log" 2>&1 &
MUTTER=$!
echo "MUTTER_PID=$MUTTER" >> "$T/session.env.tmp"
i=0
while [ ! -S "$XDG_RUNTIME_DIR/lp-qt" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
mv "$T/session.env.tmp" "$T/session.env"
wait $MUTTER
