#!/usr/bin/env python3
"""PSS of one process grouped by what is mapped (a library, [heap], anonymous), largest first."""
import collections, sys
pid, top = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 12
groups, name = collections.Counter(), None
for line in open(f"/proc/{pid}/smaps"):
    parts = line.split()
    if "-" in parts[0] and len(parts) >= 5 and not parts[0].endswith(":"):
        name = parts[5] if len(parts) >= 6 else "[anon]"
        if name.startswith("/"):
            name = name.rsplit("/", 1)[-1]
        if "llvmpipe" in name or name.startswith("memfd:"):
            name = name
    elif parts[0] == "Pss:":
        groups[name] += int(parts[1])
total = sum(groups.values())
print(f"total {total/1024:.1f} MB")
for k, v in groups.most_common(top):
    print(f"  {v/1024:7.1f} MB  {k}")
mesa = sum(v for k, v in groups.items() if any(s in k for s in ("LLVM", "gallium", "dri", "mesa", "EGL_mesa", "GLX_mesa", "llvmpipe")))
print(f"mesa+llvm files: {mesa/1024:.1f} MB")
