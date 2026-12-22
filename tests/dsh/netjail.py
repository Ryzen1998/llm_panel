#!/usr/bin/env python3
"""Test only: runs a command in a private network namespace where nothing can leave the machine,
and logs every attempt to.

usage: netjail.py LOGDIR [--fake-llm PORT] [--fake-vendors PORT] [--fake-search PORT] [--ro PATH]... -- COMMAND [ARGS...]

Inside (a user, network and mount namespace of its own; no root needed):
- loopback works as usual (127.0.0.1 is the jail's own, not the machine's: the owner's model
  server and everything else on the host are out of reach);
- every other address is local too ("AnyIP" routes), and nftables sends every TCP connection to
  one that isn't loopback, on any port, to a sinkhole that logs where it was going (and the TLS
  server name or the HTTP Host and request line it sent), then closes it;
- UDP to common ports (QUIC 443, NTP, STUN, mDNS) is logged with its destination;
- DNS: /etc/resolv.conf names 127.0.0.53, which is a logging resolver here that answers every
  name with an address of its own (10.66.x.y, one per name, so a connection is matched to its name);
  systemd-resolved's sockets and the system D-Bus are hidden, so no lookup reaches the real
  resolver;
- a browser can't be opened: xdg-open, gio and the usual browsers are stand-ins that log;
- the command runs as the same user it was started by (a second user namespace maps it back).
With --fake-llm, fake_llm.py serves on the jail's 127.0.0.1:PORT (log in LOGDIR/llm.jsonl).
With --fake-vendors, fake_vendors.py does too (Anthropic, OpenAI and DeepSeek; LOGDIR/vendors.jsonl).
With --fake-search, fake_search.py does too (the web search services; LOGDIR/search.jsonl). A name that
begins with "public." gets a public address, where plain http is answered with a small page.
--ro PATH makes PATH read-only inside (a program used but never to be changed, like dsh's install).
Logs: LOGDIR/net.jsonl (one JSON object per attempt), LOGDIR/opened.log, LOGDIR/jail.log.
"""
import json, os, shutil, signal, socket, struct, subprocess, sys, threading, time

HERE = os.path.dirname(os.path.abspath(__file__))
SINK = 9
UDP_PORTS = [443, 123, 3478, 19302, 5353, 1900]


def outer():
    uid, gid = os.getuid(), os.getgid()
    env = dict(os.environ, NETJAIL_INSIDE="1", NETJAIL_UID=str(uid), NETJAIL_GID=str(gid))
    os.execvpe("unshare", ["unshare", "-r", "-n", "-m", "--propagation", "private", sys.executable, "-I", os.path.abspath(__file__)] + sys.argv[1:], env)


def main():
    if os.environ.get("NETJAIL_INSIDE") != "1":
        outer()
    args = sys.argv[1:]
    logdir = os.path.abspath(args.pop(0))
    fake_llm = fake_vendors = fake_search = None
    readonly = []
    while args and args[0] != "--":
        a = args.pop(0)
        if a == "--fake-llm":
            fake_llm = int(args.pop(0))
        elif a == "--fake-vendors":
            fake_vendors = int(args.pop(0))
        elif a == "--fake-search":
            fake_search = int(args.pop(0))
        elif a == "--ro":
            readonly.append(os.path.realpath(args.pop(0)))
    args = args[1:]
    os.makedirs(logdir, exist_ok=True)
    jlog = open(os.path.join(logdir, "jail.log"), "a", buffering=1)
    net = open(os.path.join(logdir, "net.jsonl"), "a", buffering=1)
    lock = threading.Lock()

    def record(**kw):
        kw["t"] = round(time.time(), 3)
        with lock:
            net.write(json.dumps(kw) + "\n")

    def sh(*cmd):
        r = subprocess.run(cmd, capture_output=True, text=True)
        jlog.write(f"{' '.join(cmd)} -> {r.returncode} {r.stderr.strip()}\n")
        return r.returncode == 0

    sh("ip", "link", "set", "lo", "up")
    sh("ip", "route", "add", "local", "0.0.0.0/0", "dev", "lo")
    sh("ip", "-6", "route", "add", "local", "::/0", "dev", "lo")
    rules = ("table inet jail {\n  chain out {\n    type nat hook output priority -100;\n"
             "    ip daddr != 127.0.0.0/8 meta l4proto tcp redirect to :%d\n"
             "    ip6 daddr != ::1 meta l4proto tcp redirect to :%d\n  }\n}\n" % (SINK, SINK))
    ok = subprocess.run(["nft", "-f", "-"], input=rules, text=True, capture_output=True)
    jlog.write(f"nft -> {ok.returncode} {ok.stderr.strip()}\n")
    if ok.returncode != 0:
        sys.exit("netjail: nftables refused the redirect: " + ok.stderr)
    for d in ("/run/systemd/resolve", "/run/dbus", "/run/nscd"):
        if os.path.isdir(d):
            sh("mount", "-t", "tmpfs", "-o", "mode=0755", "none", d)
    for p in readonly:
        if not (sh("mount", "--bind", p, p) and sh("mount", "-o", "remount,bind,ro", p)):
            sys.exit("netjail: couldn't make %s read-only" % p)

    names = {}  # address -> name, from the resolver

    def addr_for(name):
        with lock:
            for a, n in names.items():
                if n == name:
                    return a
            k = len(names) + 1
            # (a private address, or a public one for "public.…": LocalLM's Plan mode tells them apart)
            a = ("93.184.%d.%d" if name.startswith("public.") else "10.66.%d.%d") % (k // 250, 1 + k % 250)
            names[a] = name
            return a

    def dns():
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.bind(("127.0.0.53", 53))
        while True:
            data, peer = s.recvfrom(4096)
            try:
                qid, flags, qd = struct.unpack("!HHH", data[:6])
                i, labels = 12, []
                while data[i]:
                    labels.append(data[i + 1:i + 1 + data[i]].decode("ascii", "replace"))
                    i += 1 + data[i]
                qname = ".".join(labels)
                qtype = struct.unpack("!H", data[i + 1:i + 3])[0]
                question = data[12:i + 5]
            except Exception as e:
                jlog.write(f"dns: bad query {e}\n")
                continue
            kind = {1: "A", 28: "AAAA", 65: "HTTPS", 5: "CNAME", 12: "PTR", 16: "TXT", 33: "SRV"}.get(qtype, str(qtype))
            record(kind="dns", name=qname, qtype=kind)
            answers = b""
            if qtype == 1:
                ip = addr_for(qname)
                answers = b"\xc0\x0c" + struct.pack("!HHIH", 1, 1, 5, 4) + socket.inet_aton(ip)
            head = struct.pack("!HHHHHH", qid, 0x8180, 1, 1 if answers else 0, 0, 0)
            s.sendto(head + question + answers, peer)

    def sni(data):
        """The server name of a TLS ClientHello, if it is one."""
        try:
            if data[0] != 0x16 or data[5] != 0x01:
                return None
            i = 9 + 2 + 32
            i += 1 + data[i]
            i += 2 + struct.unpack("!H", data[i:i + 2])[0]
            i += 1 + data[i]
            end = i + 2 + struct.unpack("!H", data[i:i + 2])[0]
            i += 2
            while i + 4 <= end:
                et, el = struct.unpack("!HH", data[i:i + 4])
                if et == 0:
                    n = struct.unpack("!H", data[i + 7:i + 9])[0]
                    return data[i + 9:i + 9 + n].decode("ascii", "replace")
                i += 4 + el
        except (IndexError, struct.error):
            pass
        return None

    def take(c, family):
        try:
            if family == socket.AF_INET:
                raw = c.getsockopt(socket.SOL_IP, 80, 16)
                port = struct.unpack("!H", raw[2:4])[0]
                ip = socket.inet_ntoa(raw[4:8])
            else:
                raw = c.getsockopt(socket.IPPROTO_IPV6, 80, 28)
                port = struct.unpack("!H", raw[2:4])[0]
                ip = socket.inet_ntop(socket.AF_INET6, raw[8:24])
            c.settimeout(3)
            try:
                data = c.recv(4096)
            except OSError:
                data = b""
            entry = {"kind": "tcp", "ip": ip, "port": port, "name": names.get(ip)}
            server = sni(data)
            if server:
                entry["tls_sni"] = server
            elif data[:16].split(b" ")[0] in (b"GET", b"POST", b"PUT", b"HEAD", b"CONNECT", b"OPTIONS", b"DELETE", b"PATCH"):
                lines = data.split(b"\r\n")
                entry["http"] = lines[0].decode("latin-1")
                for l in lines[1:]:
                    if l.lower().startswith(b"host:"):
                        entry["http_host"] = l[5:].strip().decode("latin-1")
                if (names.get(ip) or "").startswith("public."):
                    page = b"<html><body><h1>Growing tomatoes</h1><p>The page's own words: water them in the morning.</p></body></html>"
                    c.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: %d\r\n\r\n%s" % (len(page), page))
            elif data:
                entry["first_bytes"] = data[:24].hex()
            record(**entry)
        except Exception as e:
            jlog.write(f"sink: {e}\n")
        finally:
            c.close()

    def sink(family, addr):
        s = socket.socket(family, socket.SOCK_STREAM)
        s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        if family == socket.AF_INET6:
            s.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
        s.bind((addr, SINK))
        s.listen(64)
        while True:
            c, _ = s.accept()
            threading.Thread(target=take, args=(c, family), daemon=True).start()

    def udp(port):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.setsockopt(socket.IPPROTO_IP, socket.IP_PKTINFO, 1)
        try:
            s.bind(("0.0.0.0", port))
        except OSError as e:
            jlog.write(f"udp {port}: {e}\n")
            return
        while True:
            data, anc, _, peer = s.recvmsg(65536, 256)
            dst = None
            for level, typ, d in anc:
                if level == socket.IPPROTO_IP and typ == socket.IP_PKTINFO:
                    dst = socket.inet_ntoa(d[8:12])
            record(kind="udp", ip=dst, port=port, name=names.get(dst), bytes=len(data))

    for target, a in ((dns, ()), (sink, (socket.AF_INET, "0.0.0.0")), (sink, (socket.AF_INET6, "::"))):
        threading.Thread(target=target, args=a, daemon=True).start()
    for p in UDP_PORTS:
        threading.Thread(target=udp, args=(p,), daemon=True).start()

    # stand-ins for everything that could open a browser
    bindir = os.path.join(logdir, "bin")
    os.makedirs(bindir, exist_ok=True)
    opened = os.path.join(logdir, "opened.log")
    for name in ("xdg-open", "gio", "kde-open", "gnome-open", "sensible-browser", "x-www-browser", "www-browser",
                 "firefox", "chromium", "google-chrome", "google-chrome-stable", "brave", "open"):
        p = os.path.join(bindir, name)
        with open(p, "w") as f:
            f.write(f'#!/bin/sh\necho "$(date +%s) {name} $*" >> "{opened}"\nexit 0\n')
        os.chmod(p, 0o755)

    servers = []
    for script, port, log in (("fake_llm.py", fake_llm, "llm"), ("fake_vendors.py", fake_vendors, "vendors"), ("fake_search.py", fake_search, "search")):
        if not port:
            continue
        servers.append(subprocess.Popen([sys.executable, "-I", os.path.join(HERE, script), str(port), os.path.join(logdir, log + ".jsonl")],
                                        stdout=open(os.path.join(logdir, log + ".out"), "a"), stderr=subprocess.STDOUT))
        for _ in range(100):
            try:
                socket.create_connection(("127.0.0.1", port), 0.2).close()
                break
            except OSError:
                time.sleep(0.05)
    time.sleep(0.1)
    env = dict(os.environ)
    for k in ("NETJAIL_INSIDE", "NETJAIL_UID", "NETJAIL_GID"):
        env.pop(k, None)
    env["PATH"] = bindir + ":" + env.get("PATH", "/usr/bin:/bin")
    uid, gid = os.environ["NETJAIL_UID"], os.environ["NETJAIL_GID"]
    child = subprocess.Popen(["unshare", "--user", f"--map-user={uid}", f"--map-group={gid}", "--"] + args, env=env)
    for s in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(s, lambda n, f: child.send_signal(n))
    code = child.wait()
    for p in servers:
        p.terminate()
    jlog.write(f"command exited {code}\n")
    sys.exit(code)


if __name__ == "__main__":
    main()
