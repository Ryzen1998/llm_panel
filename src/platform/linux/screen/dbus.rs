//! A small D-Bus client: just what the desktop portal's Screenshot call needs. A connection to the
//! session bus over its Unix socket (EXTERNAL authentication), method calls and their replies,
//! signals, and the wire format of the types those carry. No D-Bus library is linked for this.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

pub const METHOD_CALL: u8 = 1;
pub const METHOD_RETURN: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;

/// The largest message this client reads (the D-Bus limit is 128 MiB; nothing it asks for is near).
const MAX_MESSAGE: usize = 16 << 20;
/// How deep containers and variants may nest in a message read.
const MAX_DEPTH: usize = 64;

/// A D-Bus value. Arrays carry their element's signature, so an empty one can be written too.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Path(String),
    Sig(String),
    /// A file descriptor's index in the message (this client never receives descriptors).
    Fd(u32),
    Variant(Box<Value>),
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    Entry(Box<Value>, Box<Value>),
}

impl Value {
    pub fn signature(&self) -> String {
        match self {
            Value::Byte(_) => "y".into(),
            Value::Bool(_) => "b".into(),
            Value::I16(_) => "n".into(),
            Value::U16(_) => "q".into(),
            Value::I32(_) => "i".into(),
            Value::U32(_) => "u".into(),
            Value::I64(_) => "x".into(),
            Value::U64(_) => "t".into(),
            Value::F64(_) => "d".into(),
            Value::Str(_) => "s".into(),
            Value::Path(_) => "o".into(),
            Value::Sig(_) => "g".into(),
            Value::Fd(_) => "h".into(),
            Value::Variant(_) => "v".into(),
            Value::Array(e, _) => format!("a{e}"),
            Value::Struct(vs) => format!("({})", vs.iter().map(Value::signature).collect::<String>()),
            Value::Entry(k, v) => format!("{{{}{}}}", k.signature(), v.signature()),
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::Path(s) | Value::Sig(s) => Some(s),
            Value::Variant(v) => v.str(),
            _ => None,
        }
    }

    pub fn u32(&self) -> Option<u32> {
        match self {
            Value::U32(n) => Some(*n),
            Value::Variant(v) => v.u32(),
            _ => None,
        }
    }

    /// The value under `key` in a dictionary (`a{s…}`), variants unwrapped.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let Value::Array(_, items) = self else { return None };
        items.iter().find_map(|e| match e {
            Value::Entry(k, v) if k.str() == Some(key) => Some(match v.as_ref() {
                Value::Variant(inner) => inner.as_ref(),
                v => v,
            }),
            _ => None,
        })
    }

    /// A dictionary of strings to variants (`a{sv}`), the portals' options.
    pub fn dict(pairs: Vec<(&str, Value)>) -> Value {
        Value::Array("{sv}".into(), pairs.into_iter().map(|(k, v)| Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Variant(Box::new(v))))).collect())
    }
}

fn alignment(t: u8) -> usize {
    match t {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        _ => 8, // x t d ( {
    }
}

/// Where the single complete type that starts at `sig[i]` ends.
fn type_end(sig: &[u8], i: usize, depth: usize) -> Result<usize, String> {
    if depth > MAX_DEPTH {
        return Err("signature nests too deep".into());
    }
    match sig.get(i) {
        Some(b'a') => type_end(sig, i + 1, depth + 1),
        Some(b'(') => {
            let mut j = i + 1;
            while sig.get(j) != Some(&b')') {
                if j >= sig.len() {
                    return Err("unclosed struct in signature".into());
                }
                j = type_end(sig, j, depth + 1)?;
            }
            Ok(j + 1)
        }
        Some(b'{') => {
            let j = type_end(sig, i + 1, depth + 1)?;
            let j = type_end(sig, j, depth + 1)?;
            match sig.get(j) {
                Some(b'}') => Ok(j + 1),
                _ => Err("bad dict entry in signature".into()),
            }
        }
        Some(c) if b"ybnqiuxtdsoghv".contains(c) => Ok(i + 1),
        _ => Err(format!("bad signature {:?}", String::from_utf8_lossy(sig))),
    }
}

/// The complete types of a signature, one by one.
fn types(sig: &str) -> Result<Vec<&str>, String> {
    let b = sig.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let j = type_end(b, i, 0)?;
        out.push(&sig[i..j]);
        i = j;
    }
    Ok(out)
}

// ======================================================================= writing

/// Writes values in D-Bus's little-endian wire format, aligned from the start of the buffer.
#[derive(Default)]
struct Writer {
    b: Vec<u8>,
}

impl Writer {
    fn pad(&mut self, n: usize) {
        while !self.b.len().is_multiple_of(n) {
            self.b.push(0);
        }
    }

    fn u32(&mut self, n: u32) {
        self.pad(4);
        self.b.extend(n.to_le_bytes());
    }

    fn put(&mut self, v: &Value) {
        match v {
            Value::Byte(x) => self.b.push(*x),
            Value::Bool(x) => self.u32(*x as u32),
            Value::I16(x) => {
                self.pad(2);
                self.b.extend(x.to_le_bytes());
            }
            Value::U16(x) => {
                self.pad(2);
                self.b.extend(x.to_le_bytes());
            }
            Value::I32(x) => {
                self.pad(4);
                self.b.extend(x.to_le_bytes());
            }
            Value::U32(x) | Value::Fd(x) => self.u32(*x),
            Value::I64(x) => {
                self.pad(8);
                self.b.extend(x.to_le_bytes());
            }
            Value::U64(x) => {
                self.pad(8);
                self.b.extend(x.to_le_bytes());
            }
            Value::F64(x) => {
                self.pad(8);
                self.b.extend(x.to_le_bytes());
            }
            Value::Str(s) | Value::Path(s) => {
                self.u32(s.len() as u32);
                self.b.extend(s.as_bytes());
                self.b.push(0);
            }
            Value::Sig(s) => {
                self.b.push(s.len() as u8);
                self.b.extend(s.as_bytes());
                self.b.push(0);
            }
            Value::Variant(inner) => {
                self.put(&Value::Sig(inner.signature()));
                self.put(inner);
            }
            Value::Array(elem, items) => {
                self.u32(0);
                let at = self.b.len() - 4;
                self.pad(alignment(elem.as_bytes().first().copied().unwrap_or(b'y')));
                let start = self.b.len();
                for i in items {
                    self.put(i);
                }
                let len = (self.b.len() - start) as u32;
                self.b[at..at + 4].copy_from_slice(&len.to_le_bytes());
            }
            Value::Struct(vs) => {
                self.pad(8);
                for v in vs {
                    self.put(v);
                }
            }
            Value::Entry(k, v) => {
                self.pad(8);
                self.put(k);
                self.put(v);
            }
        }
    }
}

// header fields
const F_PATH: u8 = 1;
const F_INTERFACE: u8 = 2;
const F_MEMBER: u8 = 3;
const F_ERROR_NAME: u8 = 4;
const F_REPLY_SERIAL: u8 = 5;
const F_DESTINATION: u8 = 6;
const F_SENDER: u8 = 7;
const F_SIGNATURE: u8 = 8;

/// A whole method call, ready to send.
pub fn method_call(serial: u32, flags: u8, dest: &str, path: &str, iface: &str, member: &str, body: &[Value]) -> Vec<u8> {
    let mut fields = vec![
        (F_PATH, Value::Path(path.into())),
        (F_INTERFACE, Value::Str(iface.into())),
        (F_MEMBER, Value::Str(member.into())),
        (F_DESTINATION, Value::Str(dest.into())),
    ];
    message(METHOD_CALL, flags, serial, &mut fields, body)
}

fn message(kind: u8, flags: u8, serial: u32, fields: &mut Vec<(u8, Value)>, body: &[Value]) -> Vec<u8> {
    let mut bw = Writer::default();
    for v in body {
        bw.put(v);
    }
    if !body.is_empty() {
        fields.push((F_SIGNATURE, Value::Sig(body.iter().map(Value::signature).collect())));
    }
    let mut w = Writer::default();
    w.b.extend([b'l', kind, flags, 1]);
    w.u32(bw.b.len() as u32);
    w.u32(serial);
    let fields = fields.iter().map(|(c, v)| Value::Struct(vec![Value::Byte(*c), Value::Variant(Box::new(v.clone()))])).collect();
    w.put(&Value::Array("(yv)".into(), fields));
    w.pad(8);
    w.b.extend(bw.b);
    w.b
}

/// A whole signal, ready to send (the tests' stand-in bus sends these).
#[cfg(test)]
pub fn signal(serial: u32, sender: &str, path: &str, iface: &str, member: &str, body: &[Value]) -> Vec<u8> {
    let mut fields = vec![(F_PATH, Value::Path(path.into())), (F_INTERFACE, Value::Str(iface.into())), (F_MEMBER, Value::Str(member.into())), (F_SENDER, Value::Str(sender.into()))];
    message(SIGNAL, 0, serial, &mut fields, body)
}

/// A whole method return or error, ready to send (the tests' stand-in bus sends these).
#[cfg(test)]
pub fn reply(serial: u32, to: u32, error: Option<&str>, body: &[Value]) -> Vec<u8> {
    reply_from(serial, to, error, "org.freedesktop.DBus", body)
}

/// The same, from `sender`.
#[cfg(test)]
pub fn reply_from(serial: u32, to: u32, error: Option<&str>, sender: &str, body: &[Value]) -> Vec<u8> {
    let mut fields = vec![(F_REPLY_SERIAL, Value::U32(to)), (F_SENDER, Value::Str(sender.into()))];
    if let Some(e) = error {
        fields.push((F_ERROR_NAME, Value::Str(e.into())));
    }
    message(if error.is_some() { ERROR } else { METHOD_RETURN }, 0, serial, &mut fields, body)
}

// ======================================================================= reading

/// Reads values in either byte order from a whole message (alignment counts from its start).
struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
    big: bool,
}

impl Reader<'_> {
    fn align(&mut self, n: usize) -> Result<(), String> {
        let p = self.pos.div_ceil(n) * n;
        if p > self.b.len() {
            return Err("message ends early".into());
        }
        self.pos = p;
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.b.len()).ok_or("message ends early")?;
        let s = &self.b[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], String> {
        self.align(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        if self.big {
            a.reverse();
        }
        Ok(a)
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.fixed::<4>()?))
    }

    fn text(&mut self, len: usize) -> Result<String, String> {
        let s = self.take(len + 1)?;
        if s[len] != 0 {
            return Err("string without its NUL".into());
        }
        String::from_utf8(s[..len].to_vec()).map_err(|_| "string isn't UTF-8".to_string())
    }

    /// One value of the single complete type `t`.
    fn read(&mut self, t: &str, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("message nests too deep".into());
        }
        let b = t.as_bytes();
        Ok(match b[0] {
            b'y' => Value::Byte(self.take(1)?[0]),
            b'b' => Value::Bool(self.u32()? != 0),
            b'n' => Value::I16(i16::from_le_bytes(self.fixed::<2>()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.fixed::<2>()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.fixed::<4>()?)),
            b'u' => Value::U32(self.u32()?),
            b'h' => Value::Fd(self.u32()?),
            b'x' => Value::I64(i64::from_le_bytes(self.fixed::<8>()?)),
            b't' => Value::U64(u64::from_le_bytes(self.fixed::<8>()?)),
            b'd' => Value::F64(f64::from_le_bytes(self.fixed::<8>()?)),
            b's' | b'o' => {
                let n = self.u32()? as usize;
                let s = self.text(n)?;
                if b[0] == b's' { Value::Str(s) } else { Value::Path(s) }
            }
            b'g' => {
                let n = self.take(1)?[0] as usize;
                Value::Sig(self.text(n)?)
            }
            b'v' => {
                let n = self.take(1)?[0] as usize;
                let sig = self.text(n)?;
                if sig.is_empty() || type_end(sig.as_bytes(), 0, 0)? != sig.len() {
                    return Err("a variant must hold one type".into());
                }
                Value::Variant(Box::new(self.read(&sig, depth + 1)?))
            }
            b'a' => {
                let n = self.u32()? as usize;
                let elem = &t[1..];
                self.align(alignment(elem.as_bytes()[0]))?;
                let end = self.pos.checked_add(n).filter(|&e| e <= self.b.len()).ok_or("array runs past the message")?;
                let mut items = vec![];
                while self.pos < end {
                    items.push(self.read(elem, depth + 1)?);
                }
                if self.pos != end {
                    return Err("array length is wrong".into());
                }
                Value::Array(elem.to_string(), items)
            }
            b'(' => {
                self.align(8)?;
                let inner = &t[1..t.len() - 1];
                let mut vs = vec![];
                for it in types(inner)? {
                    vs.push(self.read(it, depth + 1)?);
                }
                Value::Struct(vs)
            }
            b'{' => {
                self.align(8)?;
                let inner = types(&t[1..t.len() - 1])?;
                if inner.len() != 2 {
                    return Err("bad dict entry".into());
                }
                let k = self.read(inner[0], depth + 1)?;
                let v = self.read(inner[1], depth + 1)?;
                Value::Entry(Box::new(k), Box::new(v))
            }
            c => return Err(format!("unknown type {:?}", c as char)),
        })
    }
}

/// A message received.
#[derive(Debug, Default)]
pub struct Msg {
    pub kind: u8,
    /// (only the tests' stand-in bus answers calls by it)
    #[cfg_attr(not(test), allow(dead_code))]
    pub serial: u32,
    pub reply_serial: Option<u32>,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub error_name: Option<String>,
    pub sender: Option<String>,
    pub body: Vec<Value>,
}

/// How long the whole message is, from its first 16 bytes; `None` if they aren't a message's.
pub fn message_len(head: &[u8]) -> Option<usize> {
    let big = match head[0] {
        b'l' => false,
        b'B' => true,
        _ => return None,
    };
    let n = |at: usize| {
        let a: [u8; 4] = head[at..at + 4].try_into().ok()?;
        Some(if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) } as usize)
    };
    let (body, fields) = (n(4)?, n(12)?);
    Some((16 + fields).div_ceil(8) * 8 + body)
}

/// Parses one whole message.
pub fn parse(b: &[u8]) -> Result<Msg, String> {
    if b.len() < 16 {
        return Err("message too short".into());
    }
    let big = b[0] == b'B';
    let mut r = Reader { b, pos: 4, big };
    let body_len = r.u32()? as usize;
    let mut m = Msg { kind: b[1], serial: r.u32()?, ..Default::default() };
    let Value::Array(_, fields) = r.read("a(yv)", 0)? else { return Err("bad header".into()) };
    let mut sig = String::new();
    for f in fields {
        let Value::Struct(f) = f else { continue };
        let (Some(Value::Byte(code)), Some(Value::Variant(v))) = (f.first(), f.get(1)) else { continue };
        match (*code, v.as_ref()) {
            (F_PATH, Value::Path(s)) => m.path = Some(s.clone()),
            (F_INTERFACE, Value::Str(s)) => m.interface = Some(s.clone()),
            (F_MEMBER, Value::Str(s)) => m.member = Some(s.clone()),
            (F_ERROR_NAME, Value::Str(s)) => m.error_name = Some(s.clone()),
            (F_REPLY_SERIAL, Value::U32(n)) => m.reply_serial = Some(*n),
            (F_SENDER, Value::Str(s)) => m.sender = Some(s.clone()),
            (F_SIGNATURE, Value::Sig(s)) => sig = s.clone(),
            _ => {}
        }
    }
    r.align(8)?;
    if r.pos + body_len != b.len() {
        return Err("body length is wrong".into());
    }
    for t in types(&sig)? {
        m.body.push(r.read(t, 0)?);
    }
    Ok(m)
}

// ======================================================================= the connection

/// Why a call failed.
#[derive(Debug)]
pub enum CallError {
    /// The other side answered with an error.
    Error { name: String, message: String },
    /// No answer in time.
    Timeout,
    /// The connection failed.
    Io(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            CallError::Error { name, message } if message.is_empty() => write!(f, "{name}"),
            CallError::Error { name, message } => write!(f, "{name}: {message}"),
            CallError::Timeout => write!(f, "no answer in time"),
            CallError::Io(e) => write!(f, "{e}"),
        }
    }
}

/// A connection to a message bus.
pub struct Bus {
    sock: UnixStream,
    serial: u32,
    inbuf: Vec<u8>,
    /// Messages read while waiting for a reply, for [`Bus::next`].
    queue: VecDeque<Msg>,
    /// This connection's unique name on the bus (`:1.42`).
    pub name: String,
}

/// The session bus's addresses: `DBUS_SESSION_BUS_ADDRESS`, else the usual `$XDG_RUNTIME_DIR/bus`.
pub fn session_addresses(get: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    match get("DBUS_SESSION_BUS_ADDRESS").filter(|a| !a.trim().is_empty()) {
        Some(a) => a.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
        None => get("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(|d| vec![format!("unix:path={d}/bus")]).unwrap_or_default(),
    }
}

/// `%xx` escapes in an address value.
fn unescape(v: &str) -> Vec<u8> {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(x) = v.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Connects to one address (`unix:path=…` or `unix:abstract=…`).
fn connect_address(addr: &str) -> Result<UnixStream, String> {
    use std::os::unix::ffi::OsStrExt;
    let Some(rest) = addr.strip_prefix("unix:") else { return Err(format!("{addr}: only unix: addresses are supported")) };
    let mut path = None;
    let mut abstract_name = None;
    for kv in rest.split(',') {
        match kv.split_once('=') {
            Some(("path", v)) => path = Some(unescape(v)),
            Some(("abstract", v)) => abstract_name = Some(unescape(v)),
            _ => {}
        }
    }
    if let Some(p) = path {
        return UnixStream::connect(std::ffi::OsStr::from_bytes(&p)).map_err(|e| format!("{addr}: {e}"));
    }
    if let Some(name) = abstract_name {
        use std::os::linux::net::SocketAddrExt;
        let a = std::os::unix::net::SocketAddr::from_abstract_name(&name).map_err(|e| format!("{addr}: {e}"))?;
        return UnixStream::connect_addr(&a).map_err(|e| format!("{addr}: {e}"));
    }
    Err(format!("{addr}: no path in the address"))
}

impl Bus {
    /// The user's session bus.
    pub fn session(get: &dyn Fn(&str) -> Option<String>) -> Result<Bus, String> {
        let addrs = session_addresses(get);
        if addrs.is_empty() {
            return Err("no session bus (DBUS_SESSION_BUS_ADDRESS and XDG_RUNTIME_DIR aren't set)".into());
        }
        let mut why = vec![];
        for a in &addrs {
            match connect_address(a) {
                Ok(s) => return Bus::start(s),
                Err(e) => why.push(e),
            }
        }
        Err(why.join("; "))
    }

    /// Authenticates on a fresh connection and says hello.
    pub fn start(sock: UnixStream) -> Result<Bus, String> {
        let _ = sock.set_write_timeout(Some(Duration::from_secs(5)));
        let _ = sock.set_read_timeout(Some(Duration::from_secs(5)));
        let mut bus = Bus { sock, serial: 0, inbuf: vec![], queue: VecDeque::new(), name: String::new() };
        bus.auth()?;
        let reply = bus.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", &[], Duration::from_secs(5)).map_err(|e| format!("Hello: {e}"))?;
        bus.name = reply.first().and_then(Value::str).ok_or("Hello gave no name")?.to_string();
        Ok(bus)
    }

    fn auth(&mut self) -> Result<(), String> {
        // SAFETY: getuid can't fail
        let uid = unsafe { libc::getuid() }.to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        self.sock.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).map_err(|e| format!("auth: {e}"))?;
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while !line.ends_with(b"\r\n") {
            match self.sock.read(&mut byte) {
                Ok(1) => line.push(byte[0]),
                Ok(_) => return Err("the bus closed the connection".into()),
                Err(e) => return Err(format!("auth: {e}")),
            }
            if line.len() > 512 {
                return Err("auth: answer too long".into());
            }
        }
        if !line.starts_with(b"OK ") {
            return Err(format!("the bus refused: {}", String::from_utf8_lossy(&line).trim()));
        }
        self.sock.write_all(b"BEGIN\r\n").map_err(|e| format!("auth: {e}"))
    }

    fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }

    /// Sends a method call; returns its serial.
    fn send(&mut self, dest: &str, path: &str, iface: &str, member: &str, body: &[Value]) -> Result<u32, String> {
        let serial = self.next_serial();
        let msg = method_call(serial, 0, dest, path, iface, member, body);
        self.sock.write_all(&msg).map_err(|e| e.to_string())?;
        Ok(serial)
    }

    /// Calls a method and waits for its reply's body. Other messages that come meanwhile are kept
    /// for [`Bus::next`].
    pub fn call(&mut self, dest: &str, path: &str, iface: &str, member: &str, body: &[Value], timeout: Duration) -> Result<Vec<Value>, CallError> {
        self.call_msg(dest, path, iface, member, body, timeout).map(|m| m.body)
    }

    /// The same, with the whole reply (its sender is the unique name of who answered).
    pub fn call_msg(&mut self, dest: &str, path: &str, iface: &str, member: &str, body: &[Value], timeout: Duration) -> Result<Msg, CallError> {
        let serial = self.send(dest, path, iface, member, body).map_err(CallError::Io)?;
        let until = Instant::now() + timeout;
        let mut kept = VecDeque::new();
        let result = loop {
            match self.read_msg(until) {
                Ok(Some(m)) if m.reply_serial == Some(serial) && m.kind == METHOD_RETURN => break Ok(m),
                Ok(Some(m)) if m.reply_serial == Some(serial) && m.kind == ERROR => {
                    let message = m.body.first().and_then(Value::str).unwrap_or_default().to_string();
                    break Err(CallError::Error { name: m.error_name.unwrap_or_default(), message });
                }
                Ok(Some(m)) => kept.push_back(m),
                Ok(None) => break Err(CallError::Timeout),
                Err(e) => break Err(CallError::Io(e)),
            }
        };
        self.queue.append(&mut kept);
        result
    }

    /// The next message (one kept by [`Bus::call`] first); `None` if none came by `until`.
    pub fn next(&mut self, until: Instant) -> Result<Option<Msg>, String> {
        if let Some(m) = self.queue.pop_front() {
            return Ok(Some(m));
        }
        self.read_msg(until)
    }

    fn read_msg(&mut self, until: Instant) -> Result<Option<Msg>, String> {
        loop {
            if self.inbuf.len() >= 16 {
                let n = message_len(&self.inbuf[..16]).ok_or("not a D-Bus message")?;
                if n > MAX_MESSAGE {
                    return Err("message too large".into());
                }
                if self.inbuf.len() >= n {
                    let m = parse(&self.inbuf[..n]);
                    self.inbuf.drain(..n);
                    return m.map(Some);
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let _ = self.sock.set_read_timeout(Some(left.min(Duration::from_millis(200)).max(Duration::from_millis(1))));
            let mut chunk = [0u8; 64 * 1024];
            match self.sock.read(&mut chunk) {
                Ok(0) => return Err("the bus closed the connection".into()),
                Ok(n) => self.inbuf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_go_out_and_come_back() {
        let opts = Value::dict(vec![("handle_token", Value::Str("lp_1".into())), ("interactive", Value::Bool(false)), ("n", Value::U32(7))]);
        let body = vec![Value::Str(String::new()), opts.clone()];
        let wire = method_call(9, 0, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Screenshot", "Screenshot", &body);
        assert_eq!(message_len(&wire[..16]), Some(wire.len()));
        let m = parse(&wire).unwrap();
        assert_eq!((m.kind, m.serial), (METHOD_CALL, 9));
        assert_eq!(m.path.as_deref(), Some("/org/freedesktop/portal/desktop"));
        assert_eq!(m.member.as_deref(), Some("Screenshot"));
        assert_eq!(m.body, body);
        assert_eq!(m.body[1].get("handle_token").and_then(Value::str), Some("lp_1"));
        assert_eq!(m.body[1].get("interactive"), Some(&Value::Bool(false)));
        assert_eq!(m.body[1].get("n").and_then(Value::u32), Some(7));
        // nested containers and an empty array
        let odd = vec![
            Value::Array("{sas}".into(), vec![Value::Entry(Box::new(Value::Str("".into())), Box::new(Value::Array("s".into(), vec![Value::Str("no".into())])))]),
            Value::Variant(Box::new(Value::Array("y".into(), vec![]))),
            Value::Struct(vec![Value::Byte(1), Value::U64(u64::MAX), Value::I16(-2), Value::F64(0.5)]),
        ];
        let wire = reply(3, 9, None, &odd);
        let m = parse(&wire).unwrap();
        assert_eq!((m.kind, m.reply_serial), (METHOD_RETURN, Some(9)));
        assert_eq!(m.body, odd);
    }

    #[test]
    fn known_bytes_are_read() {
        // Hello to the bus, worked out by hand: four header fields end at byte 125 (109 bytes of
        // fields after the 16 fixed ones), padded to 128, no body
        let wire = method_call(1, 0, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", &[]);
        assert_eq!(&wire[..16], &[b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 109, 0, 0, 0]);
        assert_eq!(wire.len(), 128);
        assert_eq!(&wire[16..24], &[1, 1, b'o', 0, 21, 0, 0, 0]);
        // a big-endian signal with one string
        let mut b = vec![b'B', SIGNAL, 0, 1];
        let fields = {
            let mut w = Writer::default();
            w.b.extend([0u8; 12]);
            w.put(&Value::Array("(yv)".into(), vec![Value::Struct(vec![Value::Byte(F_SIGNATURE), Value::Variant(Box::new(Value::Sig("s".into())))])]));
            w.b.split_off(12)
        };
        // turn the little-endian length of the fields array around
        let mut fields = fields;
        fields[..4].reverse();
        b.extend(8u32.to_be_bytes()); // body: u32 length 3, "abc", NUL
        b.extend(5u32.to_be_bytes());
        b.extend(&fields);
        while b.len() % 8 != 0 {
            b.push(0);
        }
        b.extend(3u32.to_be_bytes());
        b.extend(b"abc\0");
        let m = parse(&b).unwrap();
        assert_eq!((m.kind, m.serial, m.body.clone()), (SIGNAL, 5, vec![Value::Str("abc".into())]));
    }

    #[test]
    fn bad_messages_are_refused_not_crashed_on() {
        let good = reply(1, 1, None, &[Value::Str("hi".into())]);
        for cut in 0..good.len() {
            assert!(parse(&good[..cut]).is_err(), "cut at {cut}");
        }
        // a variant that claims to hold two types, a signature that never closes, deep nesting
        assert!(type_end(b"(ii", 0, 0).is_err());
        assert!(type_end(b"a{s}", 0, 0).is_err());
        let deep = "a".repeat(100) + "y";
        assert!(type_end(deep.as_bytes(), 0, 0).is_err());
        assert_eq!(types("sa{sv}(uo)").unwrap(), ["s", "a{sv}", "(uo)"]);
    }

    #[test]
    fn addresses_are_found() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(session_addresses(&env(&[("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus")])), ["unix:path=/run/user/1000/bus"]);
        assert_eq!(session_addresses(&env(&[("DBUS_SESSION_BUS_ADDRESS", "unix:abstract=/tmp/x,guid=1;unix:path=/a")])), ["unix:abstract=/tmp/x,guid=1", "unix:path=/a"]);
        assert_eq!(session_addresses(&env(&[("XDG_RUNTIME_DIR", "/run/user/7")])), ["unix:path=/run/user/7/bus"]);
        assert!(session_addresses(&env(&[])).is_empty());
        assert_eq!(unescape("/tmp/a%20b%2c"), b"/tmp/a b,");
        assert_eq!(unescape("100%"), b"100%");
    }
}
