// The icon and the version a program shows in Explorer, for the two programs' build scripts
// (`include!`): written as a .res file by hand and given to the linker, so no resource compiler and
// no crate is needed. Nothing on other systems.

/// `description` is what Task Manager and the firewall's question call the program.
fn windows_resource(description: &str, file: &str) {
    println!("cargo::rerun-if-changed=../packaging/windows/resource.rs");
    println!("cargo::rerun-if-changed=../assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let ico = std::fs::read("../assets/icon.ico").unwrap();
    let mut res = Vec::new();
    // (an empty entry first: that's how a 32-bit .res file is told from a 16-bit one)
    entry(&mut res, 0, 0, 0, &[]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    // the group: the .ico's own table, with each picture's id in place of where it lies in the file
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let e = &ico[6 + 16 * i..22 + 16 * i];
        let at = |n: usize| u32::from_le_bytes([e[n], e[n + 1], e[n + 2], e[n + 3]]) as usize;
        entry(&mut res, 3, i as u16 + 1, 0x0409, &ico[at(12)..at(12) + at(8)]);
        group.extend_from_slice(&e[..12]);
        group.extend_from_slice(&(i as u16 + 1).to_le_bytes());
    }
    entry(&mut res, 14, 1, 0x0409, &group);
    entry(&mut res, 16, 1, 0x0409, &version_block(&version, description, file));
    let out = std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("locallm.res");
    std::fs::write(&out, res).unwrap();
    println!("cargo::rustc-link-arg-bins={}", out.display());
}

fn entry(res: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    for (n, id) in [(0xffffu16, kind), (0xffff, name)] {
        res.extend_from_slice(&n.to_le_bytes());
        res.extend_from_slice(&id.to_le_bytes());
    }
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&(if kind == 0 { 0u16 } else { 0x1030 }).to_le_bytes());
    res.extend_from_slice(&language.to_le_bytes());
    res.extend_from_slice(&[0; 8]);
    res.extend_from_slice(data);
    pad(res);
}

fn pad(b: &mut Vec<u8>) {
    while b.len() % 4 != 0 {
        b.push(0);
    }
}

/// One node of VS_VERSIONINFO's tree: its length, its value and the nodes under it, each on 4 bytes.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend_from_slice(&((if text { value.len() / 2 } else { value.len() }) as u16).to_le_bytes());
    b.extend_from_slice(&u16::from(text).to_le_bytes());
    b.extend_from_slice(&utf16(key));
    pad(&mut b);
    b.extend_from_slice(value);
    for c in children {
        pad(&mut b);
        b.extend_from_slice(c);
    }
    let len = (b.len() as u16).to_le_bytes();
    b[..2].copy_from_slice(&len);
    b
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn version_block(version: &str, description: &str, file: &str) -> Vec<u8> {
    let n: Vec<u32> = version.split(['.', '-']).filter_map(|p| p.parse().ok()).chain([0, 0, 0]).take(3).collect();
    let (high, low) = (n[0] << 16 | n[1], n[2] << 16);
    // signature, structure version, file and product version, flags' mask, flags, NT, a program
    let fixed: Vec<u8> = [0xfeef04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
    let words = [
        ("FileDescription", description), ("FileVersion", version), ("InternalName", file), ("LegalCopyright", "MIT licence"),
        ("OriginalFilename", file), ("ProductName", "LocalLM"), ("ProductVersion", version),
    ];
    let words: Vec<Vec<u8>> = words.iter().map(|(k, v)| node(k, true, &utf16(v), &[])).collect();
    let table = node("StringFileInfo", true, &[], &[node("040904b0", true, &[], &words)]);
    let language = node("VarFileInfo", true, &[], &[node("Translation", false, &[0x09, 0x04, 0xb0, 0x04], &[])]);
    node("VS_VERSION_INFO", false, &fixed, &[table, language])
}
