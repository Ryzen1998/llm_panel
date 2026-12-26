//! Tests that need a process of their own: run with what they print in files. A pipe would stay open as
//! long as anything the test started holds it (on Windows children get every handle), and nothing here
//! waits for ever.
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Whether it ended well within three minutes, and what it printed (`out`, `err`).
pub fn run(cmd: &mut Command) -> (bool, String, String) {
    let at = std::env::temp_dir().join(format!("lp-child-{}-{:08x}", std::process::id(), fastrand::u32(..)));
    let (o, e) = (at.with_extension("out"), at.with_extension("err"));
    let mut child = cmd.stdin(Stdio::null()).stdout(std::fs::File::create(&o).unwrap()).stderr(std::fs::File::create(&e).unwrap()).spawn().unwrap();
    let end = Instant::now() + Duration::from_secs(180);
    let mut late = "";
    let ok = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s.success();
        }
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            late = "\nnot done after 3 minutes: ended";
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let read = |p| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let said = (ok, read(&o), read(&e) + late);
    let _ = std::fs::remove_file(o);
    let _ = std::fs::remove_file(e);
    said
}
