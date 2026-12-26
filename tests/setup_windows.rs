//! Setup on Windows (`setup::all`) from an empty home, against stand-ins for every place it fetches from
//! (`tests/glimmer/sources.py`), with the real curl, tar, uv, npm and node. Its home has a blank and an umlaut in its name.
//!
//! Only on the build machine, with `LLM_PANEL_SETUP_TEST=1`: LocalLM's own part writes a Start menu entry for the
//! account that runs it. No harness: this program is also the stand-in for programs that have to be `.exe` files.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let me = std::env::current_exe().unwrap();
    let name = me.file_stem().unwrap().to_string_lossy().to_lowercase();
    if name == "nvidia-smi" {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        return println!("{}", std::fs::read_to_string(home.join("card-is")).unwrap_or_else(|_| "NVIDIA GeForce RTX 5070 Ti, 16303, 12.0".into()));
    }
    if name == "basalt" {
        return println!("a stand-in");
    }
    windows::main();
}

#[cfg(windows)]
mod windows {
    use llm_panel_engine::platform::command;
    use llm_panel_engine::setup::all::{Choice, Ev, Part, Sources, first_page, qwen_installed, run, unfinished};
    use llm_panel_engine::setup::{CANCELLED, agent, has_qwen, needs_setup};
    use llm_panel_engine::store::Settings;
    use serde_json::Value;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    const QWEN: Choice = Choice { qwen: true, glimmer: false, agent: false, opencode: false, ctx: 65536, running: false };
    const BOTH: Choice = Choice { agent: true, ..QWEN };

    struct T {
        home: PathBuf,
        root: PathBuf,
        src: Sources,
    }

    type Test = (&'static str, fn(&T));
    const TESTS: [Test; 5] = [
        ("qwen_and_the_agent_from_nothing", from_nothing),
        ("stopped_and_carried_on", stopped),
        ("wrong_sums_are_said_and_nothing_is_kept", wrong_sums),
        ("somebody_elses_folder_is_left_alone", foreign),
        ("glimmer_says_what_it_needs", glimmer_needs),
    ];

    pub fn main() {
        if let Ok(name) = std::env::var("SETUP_TEST") {
            let home = PathBuf::from(std::env::var_os("HOME").unwrap());
            let src = Sources::here().unwrap();
            assert!(src.qwen.model.starts_with("http://127.0.0.1:"), "stand-ins only");
            let test = TESTS.iter().find(|t| t.0 == name).unwrap();
            return test.1(&T { root: home.join("local-llm"), home, src });
        }
        if std::env::var_os("LLM_PANEL_SETUP_TEST").is_none() {
            return println!("left out: only on the build machine (LLM_PANEL_SETUP_TEST=1)");
        }
        let (mut fine, only) = (true, std::env::args().nth(1).filter(|a| !a.starts_with('-')));
        for (name, _) in TESTS.iter().filter(|t| only.as_ref().is_none_or(|o| t.0.contains(o.as_str()))) {
            let ok = alone(name);
            println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
            fine &= ok;
        }
        println!("\ntest result: {}.", if fine { "ok" } else { "FAILED" });
        std::process::exit(i32::from(!fine));
    }

    /// The test in a process and a home of its own; whether it passed.
    fn alone(name: &str) -> bool {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let base = std::env::temp_dir().join(format!("lp-setup-{}", std::process::id())).join(name);
        let home = base.join("Zoë Test");
        let me = std::env::current_exe().unwrap();
        for d in ["bin", "run", "unpacked", "tmp"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        let copy = |to: &str| std::fs::copy(&me, home.join(to)).map(drop).unwrap();
        copy("bin/nvidia-smi.exe");
        // LocalLM as it was unpacked: setup copies the programs from beside the one that runs
        for p in ["setup-test.exe", "locallm.exe", "locallm-app.exe"] {
            copy(&format!("unpacked/{p}"));
        }
        let mut server = command("python").arg("-B").arg(repo.join("tests/glimmer/sources.py")).arg(&home).env("STAND_IN_EXE", &me).spawn().unwrap();
        let t0 = Instant::now();
        while !home.join("sources.json").exists() {
            assert!(t0.elapsed() < Duration::from_secs(40), "the stand-ins didn't start");
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut path = vec![home.join("bin")];
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let out = command(home.join("unpacked/setup-test.exe"))
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("SETUP_TEST", name)
            .env("HOME", &home)
            .env("XDG_RUNTIME_DIR", home.join("run"))
            .env("TEMP", home.join("tmp"))
            .env("TMP", home.join("tmp"))
            .env("LLM_PANEL_SETUP_SOURCES", home.join("all.json"))
            .env("UV_CACHE_DIR", home.join("uv-cache"))
            .env("npm_config_cache", home.join("npm-cache-own"))
            .output()
            .unwrap();
        let _ = server.kill();
        let _ = server.wait();
        if !out.status.success() {
            println!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        }
        let _ = std::fs::remove_dir_all(&base);
        out.status.success()
    }

    struct Ran {
        fine: bool,
        ends: Vec<(Part, Result<(), String>)>,
        log: Vec<String>,
    }

    impl Ran {
        fn why(&self, p: Part) -> &str {
            self.ends.iter().find(|e| e.0 == p).and_then(|e| e.1.as_ref().err()).unwrap_or_else(|| panic!("{p:?} didn't fail: {:?}\n{:#?}", self.ends, self.log))
        }
    }

    impl T {
        /// Runs it as the window does. `stop` sees each event in words.
        fn run(&self, c: &Choice, stop: impl Fn(&str) -> bool) -> Ran {
            let (tx, rx) = channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let (choice, src, flag) = (c.clone(), self.src.clone(), cancel.clone());
            let h = std::thread::spawn(move || run(&choice, &Choice::default(), &src, &tx, &flag));
            let (mut ends, mut log) = (vec![], vec![]);
            for ev in rx {
                let w = match ev {
                    Ev::Began(p) => format!("began {}", p.key()),
                    Ev::At(p, f, d) => format!("at {} {f:.2} {d}", p.key()),
                    Ev::Log(l) => format!("log {l}"),
                    Ev::Ended(p, r) => {
                        let w = format!("ended {} {r:?}", p.key());
                        ends.push((p, r));
                        w
                    }
                    Ev::Qwen(p, ctx) => {
                        let mut s = Settings::load();
                        qwen_installed(&mut s, p, ctx);
                        s.save().unwrap();
                        "qwen is here".into()
                    }
                    Ev::Glimmer => "glimmer is here".into(),
                    Ev::Finished => "finished".into(),
                };
                if stop(&w) {
                    cancel.store(true, Ordering::Relaxed);
                }
                log.push(w);
            }
            Ran { fine: h.join().unwrap(), ends, log }
        }

        fn asked(&self) -> String {
            std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default()
        }

        fn dsh_version(&self) -> String {
            let o = llm_panel_engine::dsh::command(&llm_panel_engine::dsh::program(), std::env::var_os("PATH").as_deref()).arg("--version").output().unwrap();
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        }
    }

    fn holds(p: &Path, words: &[&str]) {
        let t = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(words.iter().all(|w| t.contains(w)), "{}: {t}", p.display());
    }

    fn from_nothing(t: &T) {
        assert!(needs_setup() && first_page());
        let r = t.run(&BOTH, |_| false);
        assert!(r.fine, "{:#?}", r.log);
        assert!(has_qwen() && !needs_setup() && !first_page() && unfinished().is_none());
        for f in ["bin/locallm.exe", "bin/locallm-app.exe", "bin/locallm.ico", "basalt/bin/basalt.exe", "basalt/bin/cublas64_13.dll", "basalt/bin/cublasLt64_13.dll", "basalt/.venv/Scripts/python.exe", "models/Qwen4-35B-A3B-Unbound-NVFP4.basalt"] {
            assert!(t.root.join(f).is_file(), "{f}\n{:#?}", r.log);
        }
        // the config names the model by a path with a blank and an umlaut; the script starts the same engine
        let cfg: Value = serde_json::from_str(&std::fs::read_to_string(t.root.join("basalt/basalt_config.json")).unwrap()).unwrap();
        println!("{cfg:#}");
        assert!(cfg.to_string().contains("Zoë Test"), "{cfg}");
        holds(&t.root.join("start-server.cmd"), &["basalt.exe", "CTX=65536", "\r\n"]);
        let s = Settings::load();
        assert_eq!((s.profiles.len(), s.profile().model.as_str(), s.ctx), (1, "Qwen4-35B-A3B-Unbound-NVFP4.basalt", 65536));
        assert_eq!(t.dsh_version(), agent::VERSION);
        assert!(!t.home.join("script-ran").exists(), "no package's install script runs");
        assert!(!r.log.iter().any(|l| l.contains("Linux")), "words for Linux: {:#?}", r.log);
        // again: nothing is fetched
        let before = t.asked().lines().count();
        assert!(t.run(&BOTH, |_| false).fine);
        assert_eq!(t.asked().lines().count(), before, "{}", t.asked());
    }

    fn stopped(t: &T) {
        for (at, left) in [("log Running uv sync", (true, true)), ("log npm ci", (false, true))] {
            let r = t.run(&unfinished().unwrap_or(BOTH), |w| w.starts_with(at));
            assert!(!r.fine && r.log.iter().any(|w| w.starts_with(at)), "{at}: {:#?}", r.log);
            assert_eq!(r.ends.last().unwrap().1, Err(CANCELLED.to_string()), "{at}");
            let c = unfinished().unwrap();
            assert_eq!((c.qwen, c.agent, c.running), (left.0, left.1, false), "{at}");
        }
        let r = t.run(&unfinished().unwrap(), |_| false);
        assert!(r.fine, "{:#?}", r.log);
        assert!(unfinished().is_none() && has_qwen());
        assert_eq!(t.dsh_version(), agent::VERSION);
        assert!(!t.root.join(".dsh-setup").exists());
    }

    fn wrong_sums(t: &T) {
        let api = t.home.join("web/basalt.json");
        let right = std::fs::read_to_string(&api).unwrap();
        let at = right.find("sha256:").unwrap() + 7;
        std::fs::write(&api, format!("{}{}{}", &right[..at], "0".repeat(64), &right[at + 64..])).unwrap();
        let r = t.run(&QWEN, |_| false);
        assert!(r.why(Part::Qwen).contains("checksum"), "{:?}", r.ends);
        assert!(!has_qwen() && !t.root.join("basalt/bin/basalt.exe").exists() && !t.root.join("basalt-windows-x64.zip").exists());
        std::fs::write(&api, right).unwrap();
        let r = t.run(&unfinished().unwrap(), |_| false);
        assert!(r.fine, "{:#?}", r.log);
    }

    fn foreign(t: &T) {
        for f in ["basalt/README.md", "dsh/notes.txt"] {
            std::fs::create_dir_all(t.root.join(f).parent().unwrap()).unwrap();
            std::fs::write(t.root.join(f), "mine").unwrap();
        }
        let r = t.run(&BOTH, |_| false);
        println!("{:?}", r.ends);
        assert!(!r.fine);
        for (p, f) in [(Part::Qwen, "basalt"), (Part::Agent, "dsh")] {
            assert!(!r.why(p).is_empty());
            assert_eq!(std::fs::read_dir(t.root.join(f)).unwrap().count(), 1, "{f} is as it was");
        }
    }

    /// Glimmer's engine is built on the computer: without CUDA's toolkit or a compiler setup says so, each with
    /// where to get it, and fetches nothing.
    fn glimmer_needs(t: &T) {
        let r = t.run(&Choice { qwen: false, glimmer: true, ..QWEN }, |_| false);
        println!("{:?}", r.ends);
        let why = r.why(Part::Glimmer);
        assert!(!why.is_empty() && !why.contains("pacman") && !why.contains("apt"), "{why}");
        assert!(!t.asked().contains("/model/"), "{}", t.asked());
    }
}
