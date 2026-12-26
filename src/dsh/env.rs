//! What dsh and the MCP servers get of LocalLM's environment: these variables and no others (each is
//! started with a cleared environment, then given these).
use crate::platform;

/// On Linux. The desktop session's variables are there so the agent's commands can open windows and
/// browsers, as from the user's own terminal.
const KEEP_ENV: [&str; 19] = [
    "HOME",
    "PATH",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
];
/// The same on Windows, where programs need more of it to run at all (an empty environment
/// breaks the C runtime's temp files, Winsock and many tools).
const KEEP_ENV_WINDOWS: [&str; 29] = [
    "HOME",
    "PATH",
    "PATHEXT",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ALLUSERSPROFILE",
    "PUBLIC",
    "PSModulePath",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "CARGO_HOME",
    "RUSTUP_HOME",
];

/// The part of LocalLM's environment dsh, its helpers and MCP servers get.
pub fn kept_env() -> impl Iterator<Item = (&'static str, std::ffi::OsString)> {
    let keep: &'static [&'static str] = if platform::WINDOWS { &KEEP_ENV_WINDOWS } else { &KEEP_ENV };
    keep.iter().filter_map(|k| std::env::var_os(k).map(|v| (*k, v)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_session_reaches_the_agent_and_nothing_that_changes_programs() {
        assert_eq!(
            KEEP_ENV,
            [
                "HOME", "PATH", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TMPDIR", "XDG_RUNTIME_DIR", "CARGO_HOME", "RUSTUP_HOME",
                // the agent's commands can open windows and browsers, as from the user's terminal
                "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP",
            ]
        );
        // dsh's and LocalLM's own settings, node's and programs loaded into every process never come in
        for k in KEEP_ENV.iter().chain(KEEP_ENV_WINDOWS.iter()) {
            assert!(!["DSH", "LLM_PANEL", "NODE_", "LD_", "GIT_"].iter().any(|p| k.starts_with(p)), "{k}");
        }
        // nothing from the test's own environment but the kept list (cargo sets CARGO_PKG_*)
        assert!(kept_env().all(|(k, _)| !k.starts_with("CARGO_PKG")));
    }
}
