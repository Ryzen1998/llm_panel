//! Test only (engine-test.py builds it with rustc): stands in for Basalt's own program on Windows.
//! As there, `serve ARGS` starts `python -m serve.server ARGS` on the same console, takes no notice
//! of Ctrl+C itself, and ends with the server's code.
use std::process::{Command, exit};

unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
}

unsafe extern "system" fn ctrl_c_is_the_servers(event: u32) -> i32 {
    (event == 0) as i32
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("serve") {
        exit(2);
    }
    // SAFETY: a handler that only compares a number
    unsafe { SetConsoleCtrlHandler(Some(ctrl_c_is_the_servers), 1) };
    let python = std::env::var_os("ENGINE_TEST_PYTHON").unwrap_or_else(|| "python".into());
    let me = std::env::current_exe().unwrap_or_default();
    let ended = Command::new(python).args(["-m", "serve.server", "--engine-bin"]).arg(me).args(&args[1..]).status();
    exit(ended.ok().and_then(|s| s.code()).unwrap_or(1));
}
