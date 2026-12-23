//! Setup as one (`setup::all`) from an empty home to models and an agent that start, against stand-ins for
//! every place it fetches from (`tests/glimmer/sources.py`): Basalt's release, cuBLAS, Qwen4's file, Glimmer's
//! repository, packages and files, and an npm registry with a made-up dsh. The real curl, git, uv, npm and
//! node run. Each test has a process and a home of its own. Without uv with a Python 3.12, npm and a Node.js
//! that's new enough, or without bwrap, they pass without doing anything.
#![cfg(target_os = "linux")]
use llm_panel_engine::setup::all::{Choice, Ev, Look, Part, Sources, first_page, run, run_with, unfinished};
use llm_panel_engine::setup::{CANCELLED, agent, glimmer, has_qwen, needs_setup};
use llm_panel_engine::store::Settings;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const QWEN: Choice = Choice { qwen: true, glimmer: false, agent: false, opencode: false, ctx: 65536, running: false };
const GLIMMER: Choice = Choice { qwen: false, glimmer: true, ..QWEN };
const AGENT: Choice = Choice { qwen: false, agent: true, ..QWEN };
const ALL: Choice = Choice { glimmer: true, agent: true, ..QWEN };

struct T {
    home: PathBuf,
    root: PathBuf,
    src: Sources,
}

fn account_home() -> PathBuf {
    let me = Command::new("id").arg("-un").output().unwrap();
    let me = String::from_utf8_lossy(&me.stdout).trim().to_string();
    let line = Command::new("getent").args(["passwd", &me]).output().unwrap();
    String::from_utf8_lossy(&line.stdout).trim().split(':').nth(5).unwrap_or("/nonexistent").into()
}

fn alone(name: &str, f: impl FnOnce(&mut T)) {
    if std::env::var("SETUP_TEST").as_deref() == Ok(name) {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        let src = Sources::here().unwrap();
        assert!(src.qwen.model.starts_with("http://127.0.0.1:"), "stand-ins only");
        f(&mut T { root: home.join("local-llm"), home, src });
        return;
    }
    if llm_panel_engine::platform::sys::which("bwrap").is_none() {
        return println!("left out: it wants bwrap");
    }
    let pythons = Command::new("uv").args(["python", "dir"]).env("HOME", account_home()).env_remove("XDG_DATA_HOME").output().ok().map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    let pythons = pythons.filter(|p| std::fs::read_dir(p).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().starts_with("cpython-3.12")));
    let (Some(pythons), agent::Node::Ok(_)) = (pythons, agent::node()) else {
        println!("left out: it wants uv with a Python 3.12, npm and a Node.js for dsh");
        return;
    };
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("target/setup-test").join(name);
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut server = Command::new("python3").args(["-B", concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/glimmer/sources.py")]).arg(&home).spawn().unwrap();
    let t0 = Instant::now();
    while !home.join("sources.json").exists() {
        assert!(t0.elapsed() < Duration::from_secs(20), "the stand-ins didn't start");
        std::thread::sleep(Duration::from_millis(30));
    }
    let said: Value = serde_json::from_str(&std::fs::read_to_string(home.join("sources.json")).unwrap()).unwrap();
    let web = format!("http://127.0.0.1:{}", said["port"]);
    // the card and the account's programs, and nothing of the account's own settings
    write(&home.join("bin/nvidia-smi"), CARD);
    let uv = llm_panel_engine::platform::sys::which("uv").unwrap();
    let _ = std::os::unix::fs::symlink(uv, home.join("bin/uv"));
    let run = home.join("run");
    std::fs::create_dir(&run).unwrap();
    // LocalLM as it was unpacked: setup copies the two programs from beside the one that runs
    let me = home.join("unpacked/setup-test");
    write(&home.join("unpacked/locallm"), "#!/bin/sh\n");
    write(&home.join("unpacked/locallm-app"), "#!/bin/sh\n");
    // (a link: a copy just written can be "busy" while another test starts its own)
    std::fs::hard_link(std::env::current_exe().unwrap(), &me).unwrap();
    // a process list of its own: in there the account's own model server isn't seen, which couldn't be told
    // from one of this home's, and setup leaves a running one alone
    let mut cmd = Command::new("bwrap");
    cmd.args(["--dev-bind", "/", "/", "--die-with-parent", "--unshare-pid", "--proc", "/proc"]);
    if name == "a_disk_that_fills_up_is_said" {
        // (3 MB for LocalLM's folder; the made-up model alone has 4)
        std::fs::create_dir(home.join("local-llm")).unwrap();
        cmd.args(["--size", "3000000", "--tmpfs"]).arg(home.join("local-llm"));
    }
    cmd.arg("--").arg(&me);
    let out = cmd
        .args(["--exact", name, "--nocapture"])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", home.join("bin").display()))
        .env("LANG", "C.UTF-8")
        .env("SETUP_TEST", name)
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", &run)
        .env("CUDA_HOME", home.join("cuda"))
        .env("STAND_IN", &web)
        .env("LLM_PANEL_SETUP_SOURCES", home.join("all.json"))
        .env("UV_PYTHON_INSTALL_DIR", pythons)
        .env("UV_PYTHON_DOWNLOADS", "never")
        .env("UV_CACHE_DIR", home.join("uv-cache"))
        .output()
        .unwrap();
    let _ = server.kill();
    let _ = server.wait();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// HOME/card-is holds "NAME, MiB, capability"; "none": no card.
const CARD: &str = r#"#!/bin/sh
c=$(cat "$HOME/card-is" 2>/dev/null || echo "NVIDIA GeForce RTX 5070 Ti, 16303, 12.0")
[ "$c" = none ] && exit 9
echo "$c"
"#;

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
    std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

struct Ran {
    fine: bool,
    ends: Vec<(Part, Result<(), String>)>,
    log: Vec<String>,
}

impl Ran {
    fn of(&self, p: Part) -> &Result<(), String> {
        &self.ends.iter().find(|e| e.0 == p).unwrap_or_else(|| panic!("{p:?} never ended: {:?}\n{:#?}", self.ends, self.log)).1
    }
}

impl T {
    /// Runs it as the window does: settings are saved as each model comes. `stop` sees each event in words.
    fn run(&self, c: &Choice, mut stop: impl FnMut(&str) -> bool) -> Ran {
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
                    llm_panel_engine::setup::all::qwen_installed(&mut s, p, ctx);
                    s.save().unwrap();
                    "qwen is here".into()
                }
                Ev::Glimmer => {
                    let mut s = Settings::load();
                    glimmer::installed(&mut s);
                    s.save().unwrap();
                    "glimmer is here".into()
                }
                Ev::Finished => "finished".into(),
            };
            if stop(&w) {
                cancel.store(true, Ordering::Relaxed);
            }
            log.push(w);
        }
        Ran { fine: h.join().unwrap(), ends, log }
    }

    fn asked(&self) -> Vec<String> {
        let t = std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default();
        t.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).map(|v| format!("{} {}", v["path"].as_str().unwrap(), v["range"].as_str().unwrap_or(""))).collect()
    }

    fn forget(&self) {
        let _ = std::fs::remove_file(self.home.join("requests.jsonl"));
    }

    fn card(&self, is: &str) {
        std::fs::write(self.home.join("card-is"), is).unwrap();
    }

    /// A program of another kind first on the PATH.
    fn fake(&self, name: &str, script: &str) {
        write(&self.home.join("bin").join(name), script);
    }
}

fn dsh_version(root: &Path) -> String {
    let o = Command::new(root.join("dsh/node_modules/.bin/dsh")).arg("--version").output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().into()
}

#[test]
fn glimmer_alone_is_a_whole_locallm() {
    alone("glimmer_alone_is_a_whole_locallm", |t| {
        assert!(needs_setup() && first_page());
        let r = t.run(&Choice { agent: true, ..GLIMMER }, |_| false);
        assert!(r.fine, "{:#?}", r.log);
        // the menu entry with its icon
        let entry = std::fs::read_to_string(t.home.join(".local/share/applications/locallm.desktop")).unwrap();
        let icon = entry.lines().find_map(|l| l.strip_prefix("Icon=")).unwrap();
        assert!(std::fs::read_to_string(icon).unwrap().starts_with("<svg"), "{entry}");
        // no Qwen4 anywhere, and Glimmer is the one in use
        assert!(!t.root.join("basalt").exists() && !t.root.join("start-server.sh").exists());
        let s = Settings::load();
        assert_eq!((s.profiles.len(), s.profile().is_glimmer()), (1, true), "{:?}", s.profiles);
        assert!(!needs_setup() && !first_page() && unfinished().is_none());
        assert_eq!(dsh_version(&t.root), agent::VERSION);
        assert!(!t.home.join("script-ran").exists(), "no package's install script runs");
        assert!(!t.root.join(".dsh-setup").exists());
        assert!(!t.asked().iter().any(|a| a.contains("basalt") || a.contains("qwen")), "{:?}", t.asked());
        // Qwen4 added later is the one in use then, and Glimmer stays
        let r = t.run(&QWEN, |_| false);
        assert!(r.fine, "{:#?}", r.log);
        let s = Settings::load();
        assert_eq!((s.profiles.len(), s.profile().is_glimmer(), s.ctx), (2, false, 65536));
    });
}

#[test]
fn qwen_alone_needs_nothing_else() {
    alone("qwen_alone_needs_nothing_else", |t| {
        let r = t.run(&QWEN, |_| false);
        assert!(r.fine, "{:#?}", r.log);
        assert!(has_qwen() && !needs_setup());
        let s = Settings::load();
        assert_eq!((s.profiles.len(), s.profile().is_glimmer(), s.profile().model.as_str()), (1, false, "Qwen4-35B-A3B-Unbound-NVFP4.basalt"));
        assert!(!t.root.join("glimmer-exl3-cpp").exists() && !t.root.join("dsh").exists());
        // again: nothing is fetched
        t.forget();
        assert!(t.run(&QWEN, |_| false).fine);
        assert_eq!(t.asked().iter().filter(|a| a.contains("basalt-linux") || a.contains("cublas")).count(), 0, "{:?}", t.asked());
    });
}

#[test]
fn all_of_it_stopped_in_each_part_and_carried_on() {
    alone("all_of_it_stopped_in_each_part_and_carried_on", |t| {
        std::fs::write(t.home.join("build"), "slow").unwrap();
        // in Basalt's environment, in Glimmer's build, in the agent's packages
        for (at, left) in [("log Running uv sync", (true, true, true)), ("log [2/4]", (false, true, true)), ("log npm ci", (false, false, true))] {
            let r = t.run(&unfinished().unwrap_or(ALL), |w| w.starts_with(at));
            assert!(!r.fine && r.log.iter().any(|w| w.starts_with(at)), "{at}: {:#?}", r.log);
            assert_eq!(r.ends.last().unwrap().1, Err(CANCELLED.to_string()), "{at}");
            let c = unfinished().unwrap();
            assert_eq!((c.qwen, c.glimmer, c.agent, c.running), (left.0, left.1, left.2, false), "{at}");
            let _ = std::fs::remove_file(t.home.join("build"));
            if at.contains("uv") {
                std::fs::write(t.home.join("build"), "slow").unwrap();
            }
        }
        assert!(t.run(&unfinished().unwrap(), |_| false).fine);
        assert!(unfinished().is_none());
        // both are here: Qwen4 is in use
        let s = Settings::load();
        assert_eq!((s.profiles.iter().filter(|p| p.is_glimmer()).count(), s.profile().is_glimmer()), (1, false));
        // LocalLM closed in the middle opens on setup again, though a model is here
        std::fs::write(t.root.join(".setup.json"), r#"{"agent": true, "running": true}"#).unwrap();
        assert!(!needs_setup() && first_page());
    });
}

#[test]
fn what_fails_in_one_doesnt_spoil_the_other() {
    alone("what_fails_in_one_doesnt_spoil_the_other", |t| {
        // Qwen4's download breaks off, Glimmer's file isn't the listed one, a package isn't the locked one
        std::fs::write(t.home.join("cut"), "/qwen/Qwen4-35B-A3B-Unbound-NVFP4.basalt").unwrap();
        let good = t.src.clone();
        t.src.agent.lock = t.src.agent.lock.replacen("sha512-", "sha512-AAAA", 1);
        let r = t.run(&ALL, |_| false);
        assert!(!r.fine);
        assert!(r.of(Part::Qwen).is_err(), "{:?}", r.ends);
        assert_eq!(r.of(Part::Glimmer), &Ok(()));
        let e = r.of(Part::Agent).clone().unwrap_err();
        assert!(e.contains("integrity") || e.contains("EINTEGRITY"), "{e}");
        assert!(!t.root.join("dsh").exists(), "nothing half is in its place");
        assert!(Settings::load().profile().is_glimmer(), "the one that's here is in use meanwhile");
        let c = unfinished().unwrap();
        assert_eq!((c.qwen, c.glimmer, c.agent), (true, false, true));
        // and on: from the byte it had
        t.src = good.clone();
        t.src.glimmer.model_files[0].sha256 = "0".repeat(64); // (done already: not looked at again)
        t.forget();
        let r = t.run(&c, |_| false);
        assert!(r.fine, "{:#?}", r.log);
        assert!(t.asked().iter().any(|a| a.starts_with("/qwen/") && a.contains("bytes=")), "{:?}", t.asked());
        assert!(!Settings::load().profile().is_glimmer());
    });
}

#[test]
fn no_network_and_wrong_sums_are_said_plainly() {
    alone("no_network_and_wrong_sums_are_said_plainly", |t| {
        let good = t.src.clone();
        let gone = |s: &str| s.replacen("127.0.0.1", "nowhere.invalid", 1);
        t.src.qwen.basalt = gone(&good.qwen.basalt);
        t.src.agent.registry = good.agent.registry.as_deref().map(gone);
        t.src.glimmer.torch = gone(&good.glimmer.torch);
        let r = t.run(&ALL, |_| false);
        for p in [Part::Qwen, Part::Glimmer, Part::Agent] {
            assert!(r.of(p).as_ref().unwrap_err().starts_with("There's no connection to the internet"), "{p:?}: {:?}", r.of(p));
        }
        // a Basalt archive that isn't the published one
        t.src = good;
        let said = std::fs::read_to_string(t.home.join("web/basalt.json")).unwrap();
        let mut v: Value = serde_json::from_str(&said).unwrap();
        v["assets"][0]["digest"] = format!("sha256:{}", "0".repeat(64)).into();
        std::fs::write(t.home.join("web/basalt.json"), v.to_string()).unwrap();
        let r = t.run(&QWEN, |_| false);
        assert!(r.of(Part::Qwen).as_ref().unwrap_err().contains("failed its checksum"), "{:?}", r.of(Part::Qwen));
        std::fs::write(t.home.join("web/basalt.json"), said).unwrap();
        assert!(t.run(&QWEN, |_| false).fine);
    });
}

#[test]
fn a_disk_that_fills_up_is_said() {
    alone("a_disk_that_fills_up_is_said", |t| {
        let r = t.run(&ALL, |_| false);
        assert_eq!(r.of(Part::Qwen).as_ref().unwrap_err(), "The disk is full. Make room, then try again: it carries on from here.");
        assert!(!has_qwen() && t.root.join("models/Qwen4-35B-A3B-Unbound-NVFP4.basalt.part").metadata().unwrap().len() > 0, "what came is kept");
        for p in [Part::Glimmer, Part::Agent] {
            assert!(r.of(p).is_err());
        }
        // nothing half counts as installed
        assert!(needs_setup() && !t.root.join("dsh").exists());
        let c = unfinished().unwrap();
        assert!(c.qwen && c.glimmer && c.agent);
    });
}

#[test]
fn node_missing_old_or_without_npm() {
    alone("node_missing_old_or_without_npm", |t| {
        t.fake("node", "#!/bin/sh\necho v22.4.0\n");
        assert_eq!(agent::node(), agent::Node::Old("22.4.0".into()));
        let r = t.run(&Choice { qwen: true, ..AGENT }, |_| false);
        assert_eq!(r.of(Part::Qwen), &Ok(()), "a model doesn't wait for Node.js");
        assert!(r.of(Part::Agent).as_ref().unwrap_err().contains("22.4.0 is too old"), "{:?}", r.of(Part::Agent));
        assert_eq!(t.asked().iter().filter(|a| a.contains("/npm/")).count(), 0);
        t.fake("node", "#!/bin/sh\nexit 1\n");
        assert_eq!(agent::node(), agent::Node::Missing);
        std::fs::remove_file(t.home.join("bin/node")).unwrap();
        assert!(t.run(&AGENT, |_| false).fine);
        // installed, and then Node.js goes back
        let dsh = t.root.join("dsh/node_modules/.bin/dsh");
        let path = std::env::var_os("PATH").unwrap();
        assert_eq!(agent::cant_run(&dsh, Some(&path)), None);
        t.fake("node", "#!/bin/sh\necho v22.4.0\n");
        assert!(agent::cant_run(&dsh, Some(&path)).unwrap().contains("needs Node.js"));
        assert!(agent::cant_run(&dsh, Some(std::ffi::OsStr::new("/nonexistent"))).unwrap().contains("isn't installed"));
    });
}

#[test]
fn what_somebody_else_made_is_left_alone() {
    alone("what_somebody_else_made_is_left_alone", |t| {
        let theirs = |p: &str, text: &str| write(&t.root.join(p), text);
        theirs("basalt/notes.txt", "mine");
        theirs("glimmer-exl3-cpp/scripts/serve.py", "mine");
        theirs("dsh/package.json", "mine");
        let l = Look::now(&t.src);
        for p in [Part::Qwen, Part::Glimmer, Part::Agent] {
            assert!(l.refused(p).contains("ove"), "{p:?}: {}", l.refused(p));
        }
        assert!(l.first_choice().is_empty());
        let r = t.run(&ALL, |_| false);
        for p in [Part::Qwen, Part::Glimmer, Part::Agent] {
            assert!(r.of(p).is_err(), "{p:?}");
        }
        for f in ["basalt/notes.txt", "glimmer-exl3-cpp/scripts/serve.py", "dsh/package.json"] {
            assert_eq!(std::fs::read_to_string(t.root.join(f)).unwrap(), "mine");
            assert_eq!(std::fs::read_dir(t.root.join(f).parent().unwrap()).unwrap().count(), 1, "{f}");
        }
        assert_eq!(t.asked(), Vec::<String>::new());
        // a dsh that works, of another version, stays that version
        std::fs::remove_dir_all(t.root.join("dsh")).unwrap();
        theirs("dsh/node_modules/.bin/dsh", "#!/bin/sh\necho 0.2.9\n");
        assert!(t.run(&AGENT, |_| false).fine);
        assert_eq!((dsh_version(&t.root), t.asked().len()), ("0.2.9".into(), 0));
    });
}

#[test]
fn a_card_that_wont_do_is_named() {
    alone("a_card_that_wont_do_is_named", |t| {
        let refused = || {
            let l = Look::now(&t.src);
            (l.refused(Part::Qwen), l.refused(Part::Glimmer))
        };
        t.card("none");
        assert!(refused().0.contains("None was found") && refused().1.contains("None was found"));
        t.card("NVIDIA GeForce RTX 5070, 12227, 12.0");
        assert_eq!(refused().0, "");
        assert!(refused().1.contains("16 GB"));
        t.card("NVIDIA GeForce RTX 3090, 24576, 8.6");
        assert!(refused().0.contains("RTX 3090"));
        assert_eq!(refused().1, "");
        // that card's engine wants CUDA 12.8, and 13 is here: said with NVIDIA's page, no command
        let l = Look::now(&t.src);
        let need = l.missing(&GLIMMER);
        assert_eq!((need.len(), need[0].key, need[0].fix.as_str()), (1, "cuda", ""));
        assert!(need[0].detail.contains("12.8") && l.blocked(&GLIMMER));
    });
}

#[test]
fn the_terminal_installs_the_same() {
    alone("the_terminal_installs_the_same", |t| {
        let go = |a: &str, said: &str| run_with(&a.split_whitespace().map(String::from).collect::<Vec<_>>(), &t.src, &mut said.as_bytes());
        assert!(go("", "").unwrap_err().contains("--model"));
        assert_eq!(go("--model qwen", "n\n"), Ok(()));
        assert!(!t.root.join("basalt").exists(), "no is no");
        // Glimmer and the agent, then the rest by its number
        assert_eq!(go("", "2\ny\n"), Ok(()));
        assert!(Settings::load().profile().is_glimmer());
        assert_eq!(dsh_version(&t.root), agent::VERSION);
        assert_eq!(go("--ctx 65536", "1\n\n"), Ok(()));
        let s = Settings::load();
        assert_eq!((s.profile().is_glimmer(), s.ctx, s.profiles.len()), (false, 65536, 2));
        assert!(t.home.join(".local/share/applications/locallm.desktop").is_file());
        assert_eq!(go("--yes", ""), Ok(()), "nothing left to do");
    });
}
