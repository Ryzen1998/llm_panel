//! The program's icon and version on Windows.
include!("../packaging/windows/resource.rs");

fn main() {
    windows_resource("LocalLM (command)", "locallm.exe");
}
