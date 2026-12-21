"""The kit's driver (qt/kit/drive.py, as it is) with two things the Graphite checks need:
more keys (b, k, n, 2, backslash, for the shortcuts), and
    find KEY TEXT[:N]
which asks the app where the Nth button named TEXT is (its text or its tooltip), for "click %KEY".
"""
import os

root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
path = os.path.join(root, "qt", "kit", "drive.py")
src = open(path).read()

keys = '"a": 0x61,'
assert keys in src
src = src.replace(keys, keys + ' "b": 0x62, "k": 0x6B, "n": 0x6E, "2": 0x32, "backslash": 0x5C,', 1)

hook = '    elif cmd == "settle":'
assert hook in src
src = src.replace(hook, '''    elif cmd == "find":
        line = ask("rect:" + step.split(None, 2)[2], "qt: rect ")
        val = line.split()[2] if line else "none"
        if val != "none":
            rects[args[0]] = tuple(map(int, val.split(",")))
        log("find", args[0], val, line.split(" of ")[-1] if line else "")
''' + hook, 1)

exec(compile(src, path, "exec"), {"__name__": "__main__", "__file__": path})
