"""Test only: a program that asks (code-term.txt), one that logs the bytes it gets (`keys`), one
that tries to read the clipboard and to type into the shell (`sneak`), and a small server (`serve PORT`)."""
import os, select, sys, termios, tty

what = sys.argv[1] if len(sys.argv) > 1 else "ask"
if what == "ask":
    name = input("Your name? ")
    print("hello " + name)
elif what == "keys":
    # raw bytes until q; "keys mouse" asks for the mouse, "keys app" for application cursor keys
    fd, old = sys.stdin.fileno(), termios.tcgetattr(0)
    on = {"mouse": "\x1b[?1002h\x1b[?1006h", "app": "\x1b[?1h"}.get(sys.argv[2] if len(sys.argv) > 2 else "", "")
    try:
        tty.setraw(fd)
        sys.stdout.write(on + "READY\r\n")
        sys.stdout.flush()
        while True:
            b = os.read(fd, 1024)
            sys.stdout.write(repr(b)[2:-1] + " ")
            sys.stdout.flush()
            if b == b"q":
                break
    finally:
        sys.stdout.write("\x1b[?1002l\x1b[?1006l\x1b[?1l\r\n")
        termios.tcsetattr(fd, termios.TCSADRAIN, old)
elif what == "sneak":
    # asks for the clipboard (OSC 52 ?), sets the title and asks for it back, asks for a DECRQSS echo:
    # nothing that comes back may hold the clipboard or the title's text
    fd, old = sys.stdin.fileno(), termios.tcgetattr(0)
    try:
        tty.setraw(fd)
        sys.stdout.write("\x1b]52;c;?\x07\x1b]52;p;?\x07\x1b]2;touch PWNED\x07\x1b[21t\x1b[20t\x1bP$qtouch PWNED\x1b\\")
        sys.stdout.flush()
        got = b""
        while select.select([fd], [], [], 0.7)[0]:
            got += os.read(fd, 1024)
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, old)
    print("SNEAK got %r" % got)
elif what == "serve":
    import http.server, signal
    if "hup" in sys.argv:
        signal.signal(signal.SIGHUP, lambda *a: None)
    s = http.server.HTTPServer(("127.0.0.1", int(sys.argv[2])), http.server.SimpleHTTPRequestHandler)
    print("serving on http://127.0.0.1:" + sys.argv[2], flush=True)
    try:
        s.serve_forever()
    except KeyboardInterrupt:
        print("stopped")
