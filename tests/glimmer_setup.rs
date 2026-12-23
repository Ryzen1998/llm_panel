//! Glimmer's setup from the first byte to a whole folder, against stand-ins for GitHub, the package
//! lists and Hugging Face (`tests/glimmer/sources.py`), with the real git, curl and uv. Each test runs
//! in a process of its own with a home of its own. Without uv and a Python 3.12 of its they pass
//! without doing anything.
#![cfg(target_os = "linux")]
use llm_panel_engine::glimmer::missing;
use llm_panel_engine::setup::CANCELLED;
use llm_panel_engine::setup::glimmer::{Event, File, MARK, Plan, Source, State, run, state};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

struct T {
    home: PathBuf,
    src: Source,
    plan: Plan,
    dir: PathBuf,
}

fn alone(name: &str, f: impl FnOnce(&mut T)) {
    if std::env::var("GLIMMER_TEST").as_deref() == Ok(name) {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        f(&mut T::new(home));
        return;
    }
    let pythons = Command::new("uv").args(["python", "dir"]).env("HOME", account_home()).env_remove("XDG_DATA_HOME").output().ok().map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    let Some(pythons) = pythons.filter(|p| std::fs::read_dir(p).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().starts_with("cpython-3.12"))) else {
        println!("left out: no uv with a Python 3.12");
        return;
    };
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("target/glimmer-setup-test").join(name);
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut server = Command::new("python3").args(["-B", concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/glimmer/sources.py")]).arg(&home).spawn().unwrap();
    let t0 = Instant::now();
    while !home.join("sources.json").exists() {
        assert!(t0.elapsed() < Duration::from_secs(20), "the stand-ins didn't start");
        std::thread::sleep(Duration::from_millis(30));
    }
    let said: Value = serde_json::from_str(&std::fs::read_to_string(home.join("sources.json")).unwrap()).unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env("GLIMMER_TEST", name)
        .env("HOME", &home)
        .env("STAND_IN", format!("http://127.0.0.1:{}", said["port"]))
        .env("UV_PYTHON_INSTALL_DIR", pythons)
        .env("UV_PYTHON_DOWNLOADS", "never")
        .env("UV_CACHE_DIR", home.join("uv-cache"))
        .output()
        .unwrap();
    let _ = server.kill();
    let _ = server.wait();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// The account's home, where uv keeps its Pythons (only read).
fn account_home() -> PathBuf {
    let me = Command::new("id").arg("-un").output().unwrap();
    let me = String::from_utf8_lossy(&me.stdout).trim().to_string();
    let line = Command::new("getent").args(["passwd", &me]).output().unwrap();
    String::from_utf8_lossy(&line.stdout).trim().split(':').nth(5).unwrap_or("/nonexistent").into()
}

impl T {
    fn new(home: PathBuf) -> T {
        let said: Value = serde_json::from_str(&std::fs::read_to_string(home.join("sources.json")).unwrap()).unwrap();
        let web = std::env::var("STAND_IN").unwrap();
        let files = |p: &str| said[p].as_array().unwrap().iter().map(|f| File { path: f["path"].as_str().unwrap().into(), bytes: f["bytes"].as_u64().unwrap(), sha256: f["sha256"].as_str().unwrap().into() }).collect();
        let src = Source {
            engine: home.join("repo").display().to_string(),
            commit: said["commit"].as_str().unwrap().into(),
            torch: format!("{web}/torch"),
            packages: Some(format!("{web}/pypi")),
            model: format!("{web}/model"),
            drafter: format!("{web}/drafter"),
            model_files: files("model"),
            drafter_files: files("drafter"),
            python_bytes: 1000,
            build_bytes: 1000,
        };
        let plan = Plan { backend: "src", torch: "cu130", arch: "12.0".into(), cuda: home.join("cuda") };
        let dir = home.join("local-llm/glimmer-exl3-cpp");
        T { home, src, plan, dir }
    }

    /// Runs the install; every event in words. `at` sees each one and may ask to stop.
    fn run(&self, mut at: impl FnMut(&str) -> bool) -> (Result<(), String>, Vec<String>) {
        let (tx, rx) = channel();
        let stop = AtomicBool::new(false);
        let mut all = vec![];
        let r = std::thread::scope(|s| {
            let h = s.spawn(|| {
                let tx = tx;
                run(&self.src, &self.plan, &self.dir, &tx, &stop)
            });
            for ev in rx {
                let w = match ev {
                    Event::Row(i) => format!("row {i}"),
                    Event::Log(l) => format!("log {l}"),
                    Event::Progress(f, d) => format!("at {f:.2} {d}"),
                    Event::Done(_) => unreachable!(),
                };
                if at(&w) {
                    stop.store(true, Ordering::Relaxed);
                }
                all.push(w);
            }
            h.join().unwrap()
        });
        (r, all)
    }

    fn asked(&self) -> Vec<(String, Option<String>)> {
        let t = std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default();
        t.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).map(|v| (v["path"].as_str().unwrap().to_string(), v["range"].as_str().map(String::from))).collect()
    }

    fn forget(&self) {
        let _ = std::fs::remove_file(self.home.join("requests.jsonl"));
    }
}

/// Every file under a folder, with its bytes and its time.
fn listing(dir: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                stack.push(e.path());
            }
            out.push((e.path(), if m.is_file() { std::fs::read(e.path()).unwrap() } else { vec![] }, m.modified().unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn it_installs_all_of_it_and_only_once() {
    alone("it_installs_all_of_it_and_only_once", |t| {
        assert_eq!(state(&t.dir), State::Absent);
        let (r, evs) = t.run(|_| false);
        assert_eq!(r, Ok(()), "{evs:#?}");
        assert_eq!((missing(&t.dir), state(&t.dir)), (vec![], State::Installed));
        let rows: Vec<&String> = evs.iter().filter(|e| e.starts_with("row ")).collect();
        assert_eq!(rows, ["row 0", "row 1", "row 2", "row 3", "row 4"]);
        // the commit asked for, not the newest; with the one line
        let serve = std::fs::read_to_string(t.dir.join("scripts/serve.py")).unwrap();
        assert!(serve.contains("        s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\n        s.bind("), "{serve}");
        // the toolkit, the card and PyTorch's kind reach the build
        let cuda = t.home.join("cuda");
        assert!(evs.iter().any(|e| *e == format!("log arch 12.0 cuda {} jobs 2 torch 2.10.0+cu130", cuda.display())), "{evs:#?}");
        assert!(evs.iter().any(|e| e.starts_with("at 1.00 Building") || e.starts_with("at 0.") && e.contains("Building")), "{evs:#?}");
        let start = std::fs::read_to_string(t.dir.join("start-glimmer.sh")).unwrap();
        assert!(start.contains(&format!("${{CUDA_HOME:-{}}}", cuda.display())));
        assert!(std::os::unix::fs::PermissionsExt::mode(&t.dir.join("start-glimmer.sh").metadata().unwrap().permissions()) & 0o111 == 0o111);
        let all = listing(&t.dir);
        assert!(all.iter().all(|f| f.0.extension().is_none_or(|e| e != "part")), "nothing half is left");
        assert!(!t.home.join("local-llm/.glimmer-setup-try").exists());
        // again: nothing is fetched or changed
        t.forget();
        assert_eq!(t.run(|_| false).0, Ok(()));
        assert_eq!((t.asked(), listing(&t.dir) == all), (vec![], true));
    });
}

#[test]
fn a_download_cut_off_carries_on_from_its_byte() {
    alone("a_download_cut_off_carries_on_from_its_byte", |t| {
        std::fs::write(t.home.join("cut"), "/model/m1.safetensors").unwrap();
        let (r, _) = t.run(|_| false);
        let e = r.unwrap_err();
        assert!(e.contains("try again to carry on"), "{e}");
        assert_eq!(state(&t.dir), State::Begun);
        let half = t.dir.join("models/honkware-uncensored-sc/m1.safetensors.part").metadata().unwrap().len();
        assert!(half > 1_000_000 && half < 3_000_000, "{half}");
        t.forget();
        assert_eq!(t.run(|_| false).0, Ok(()));
        let asked = t.asked();
        assert_eq!(asked[0], ("/model/m1.safetensors".into(), Some(format!("bytes={half}-"))), "from there, and nothing before it again: {asked:?}");
        assert_eq!(state(&t.dir), State::Installed);
    });
}

#[test]
fn cancel_ends_the_build_and_it_carries_on_later() {
    alone("cancel_ends_the_build_and_it_carries_on_later", |t| {
        std::fs::write(t.home.join("build"), "slow").unwrap();
        let mut since = None;
        let (r, _) = t.run(|e| {
            let now = e.contains("[2/4]");
            if now {
                since = Some(Instant::now());
            }
            now
        });
        assert_eq!(r.unwrap_err(), CANCELLED);
        assert!(since.unwrap().elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(200));
        let left = std::fs::read_dir("/proc").unwrap().flatten().filter(|e| std::fs::read_link(e.path().join("cwd")).is_ok_and(|c| c.starts_with(&t.dir))).count();
        assert_eq!(left, 0, "nothing of the build runs on");
        assert_eq!(state(&t.dir), State::Begun);
        std::fs::remove_file(t.home.join("build")).unwrap();
        t.forget();
        let (r, evs) = t.run(|_| false);
        assert_eq!(r, Ok(()), "{evs:#?}");
        assert!(!t.asked().iter().any(|a| a.0.contains("torch") || a.0.contains("pypi")), "the packages were there: {:?}", t.asked());
    });
}

#[test]
fn what_goes_wrong_is_said_and_leaves_nothing_half() {
    alone("what_goes_wrong_is_said_and_leaves_nothing_half", |t| {
        // no room
        t.src.python_bytes = u64::MAX / 4;
        assert!(t.run(|_| false).0.unwrap_err().contains("Make room first"));
        t.src.python_bytes = 1000;
        // a compiler the toolkit doesn't take: known before anything is fetched
        std::fs::write(t.home.join("nvcc-broken"), "").unwrap();
        let e = t.run(|_| false).0.unwrap_err();
        assert!(e.contains("unsupported GNU version"), "{e}");
        assert_eq!((t.asked(), state(&t.dir)), (vec![], State::Absent));
        std::fs::remove_file(t.home.join("nvcc-broken")).unwrap();
        // the build's own words
        std::fs::write(t.home.join("build"), "fail").unwrap();
        let e = t.run(|_| false).0.unwrap_err();
        assert!(e.starts_with("Building the engine failed:") && e.contains("round.cpp:12: error"), "{e}");
        std::fs::remove_file(t.home.join("build")).unwrap();
        // a file that isn't the one in the list
        let good = std::mem::replace(&mut t.src.model_files[0].sha256, "0".repeat(64));
        let e = t.run(|_| false).0.unwrap_err();
        assert!(e.contains("failed its checksum"), "{e}");
        let model = t.dir.join("models/honkware-uncensored-sc");
        assert_eq!(std::fs::read_dir(&model).unwrap().count(), 0, "it isn't kept");
        t.src.model_files[0].sha256 = good;
        assert_eq!(t.run(|_| false).0, Ok(()));
    });
}

#[test]
fn a_folder_setup_didnt_make_is_left_alone() {
    alone("a_folder_setup_didnt_make_is_left_alone", |t| {
        std::fs::create_dir_all(t.dir.join("scripts")).unwrap();
        std::fs::write(t.dir.join("scripts/serve.py"), "theirs").unwrap();
        for mark in [None, Some("{}"), Some("not json")] {
            if let Some(m) = mark {
                std::fs::write(t.dir.join(MARK), m).unwrap();
            }
            let before = listing(&t.dir);
            let State::Foreign(lacks) = state(&t.dir) else { panic!("{:?}", state(&t.dir)) };
            assert!(lacks.contains(&"the model") && !lacks.contains(&"the engine's files"), "{lacks:?}");
            let e = t.run(|_| false).0.unwrap_err();
            assert!(e.contains("the model") && e.contains("changes nothing there"), "{e}");
            assert!(listing(&t.dir) == before);
        }
        assert_eq!(t.asked(), vec![]);
    });
}
