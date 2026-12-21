"""Test only: keeps everything the kit starts off the NVIDIA GPU (the model server's).

env(T): Mesa's software EGL and nothing else to find: no Vulkan driver, VA-API driver, GBM backend
or CUDA device. wrap(): bwrap around a program so it can't even open the GPU's device files
(/dev/dri empty, each /dev/nvidia* is /dev/null): Qt WebEngine probes /dev/dri/renderD128 for GBM
when EGL names no render node, as Mesa's software EGL doesn't. NO_GPU_WRAP=1 leaves it out."""
import os


def env(T):
    d = os.path.join(T, "nogpu")
    os.makedirs(d, exist_ok=True)
    return {"LIBGL_ALWAYS_SOFTWARE": "1", "__EGL_VENDOR_LIBRARY_FILENAMES": "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
            "__GLX_VENDOR_LIBRARY_NAME": "mesa", "GALLIUM_DRIVER": "llvmpipe",
            "VK_DRIVER_FILES": os.path.join(d, "none.json"), "VK_ICD_FILENAMES": os.path.join(d, "none.json"),
            "LIBVA_DRIVERS_PATH": d, "LIBVA_DRIVER_NAME": "none", "GBM_BACKENDS_PATH": d, "CUDA_VISIBLE_DEVICES": ""}


def wrap():
    if os.environ.get("NO_GPU_WRAP") == "1":
        return []
    w = ["bwrap", "--dev-bind", "/", "/", "--die-with-parent"]
    for d in ("/dev/dri", "/dev/nvidia-caps"):
        if os.path.isdir(d):
            w += ["--tmpfs", d]
    for f in sorted(os.listdir("/dev")):
        if f.startswith("nvidia") and not os.path.isdir("/dev/" + f):
            w += ["--ro-bind", "/dev/null", "/dev/" + f]
    # folders the app may read but never change (NOGPU_RO, ":"-separated): dsh's install
    for d in filter(None, os.environ.get("NOGPU_RO", "").split(":")):
        w += ["--ro-bind", d, d]
    return w + ["--"]
