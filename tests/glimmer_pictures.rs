//! What pictures cost the real Glimmer, to set `Preset::picture_blocks` (`src/glimmer.rs`) by. By hand only:
//!
//!   (from the repo, with LocalLM's own model stopped)
//!   H=$(mktemp -d) && env HOME=$H XDG_RUNTIME_DIR=$H CARGO_HOME=$HOME/.cargo RUSTUP_HOME=$HOME/.rustup \
//!     GLIMMER_REAL=$HOME/local-llm/glimmer-exl3-cpp cargo test --release --test glimmer_pictures -- --ignored --exact measure --nocapture
//!
//! About 15 minutes (reckoned, not timed); `GLIMMER_PRESETS=fast` (or low, safe) does one, about 5. It starts its own engine, on a port
//! of its own, only when none runs and the card is free, and stops only that one. The user's settings and
//! chats aren't touched: it has a HOME of its own. `GLIMMER_LOOK=1` only says whether it would start.
//!
//! For each preset, with an empty and a long conversation: pictures from 0.5 to 3.2 megapixels, wide and
//! tall, smallest first, two in one request, two requests at once, and the smallest once more after one
//! that failed; the card's free memory before and at its lowest. Then how much small text it reads
//! at each size (`tests/glimmer/small-text.png`). The table goes to HOME/pictures.tsv too.
#![cfg(target_os = "linux")]
use base64::{Engine as _, engine::general_purpose::STANDARD};
use llm_panel_engine::core::Core;
use llm_panel_engine::glimmer::{self, Preset};
use llm_panel_engine::pictures::{self, Fit};
use llm_panel_engine::proto::{Cmd, Ev, StateView};
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::server::Status;
use llm_panel_engine::store::{self, ModelProfile, Settings};
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const REAL_PORT: u16 = 18099;
const STAND_IN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/glimmer/stand_in.py");
/// Blocks of 28 x 28 pixels, across and down: 0.5, 0.94 (Fast's limit now), 1.4, 1.9, 2.5 and 3.2 megapixels.
const WIDE: [(u32, u32); 6] = [(33, 19), (46, 26), (56, 32), (65, 36), (75, 42), (85, 48)];
/// Free memory that should be left at the worst moment, MiB: a desktop takes some more now and then.
const SPARE: u64 = 200;

/// The card's free memory, MiB.
fn free() -> u64 {
    let o = Command::new("nvidia-smi").args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"]).output().expect("nvidia-smi");
    String::from_utf8_lossy(&o.stdout).trim().parse().expect("the card's free memory")
}

/// Why it may not start, looking only: an engine that runs, someone listening on its port, a full card.
fn in_the_way(stand_in: bool) -> Vec<String> {
    let mut why = Vec::new();
    // (the stand-in's test runs beside whatever the user has)
    if !stand_in {
        for p in std::fs::read_dir("/proc").unwrap().flatten() {
            let line = std::fs::read(p.path().join("cmdline")).unwrap_or_default();
            let line = String::from_utf8_lossy(&line).replace('\0', " ");
            let first = line.split(' ').next().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
            if line.contains("serve.server") || first == "glimmer-exl3-cpp" || first == "llama-server" {
                why.push(format!("a model server runs (pid {})", p.file_name().to_string_lossy()));
            }
        }
        let tcp = ["/proc/net/tcp", "/proc/net/tcp6"].map(|f| std::fs::read_to_string(f).unwrap_or_default()).concat();
        for port in [8080, 8099, REAL_PORT] {
            if tcp.lines().filter_map(|l| l.split_whitespace().nth(1).zip(l.split_whitespace().nth(3))).any(|(a, st)| st == "0A" && a.ends_with(&format!(":{port:04X}"))) {
                why.push(format!("something listens on port {port}"));
            }
        }
    }
    let f = free();
    if f < Preset::Fast.needs() {
        why.push(format!("the card has {f} MiB free, Fast wants {}", Preset::Fast.needs()));
    }
    why
}

struct T {
    core: Core,
    evs: Vec<Ev>,
    port: u16,
    out: std::fs::File,
}

struct Row {
    free: u64,
    low: u64,
    secs: f64,
    /// The answers' words, or why there's none.
    said: Vec<Result<String, String>>,
}

impl T {
    fn new(port: u16) -> T {
        let p = ModelProfile { id: "glimmer".into(), port, ..glimmer::profile() };
        let mut core = Core::with(Settings { profiles: vec![p], idle_unload_mins: 0, auto_title: false, memory: false, ..Default::default() }, Repaint::default());
        core.own_server_only();
        core.hello(1);
        let out = std::fs::File::create(PathBuf::from(std::env::var("HOME").unwrap()).join("pictures.tsv")).unwrap();
        let mut t = T { core, evs: vec![], port, out };
        t.pump();
        t
    }

    fn say(&mut self, line: &str) {
        println!("{}", line.replace('\t', "  "));
        let _ = writeln!(self.out, "{line}");
    }

    fn pump(&mut self) {
        self.core.tick();
        self.evs.extend(self.core.take_out().into_iter().map(|(_, e)| e));
    }

    fn st(&self) -> StateView {
        self.evs.iter().rev().find_map(|e| if let Ev::State(s) = e { Some(s.clone()) } else { None }).expect("a state")
    }

    fn cmd(&mut self, c: Cmd) {
        self.core.handle(1, c);
        self.pump();
    }

    fn until(&mut self, what: &str, secs: u64, ok: impl Fn(&StateView) -> bool) {
        let t0 = Instant::now();
        while !ok(&self.st()) {
            assert!(t0.elapsed() < Duration::from_secs(secs), "waited for {what}: {}", self.st().note);
            std::thread::sleep(Duration::from_millis(50));
            self.pump();
        }
    }

    /// The requests, all at once, straight to the engine (so nothing makes the pictures smaller), and
    /// the card's free memory meanwhile.
    fn ask(&mut self, bodies: &[Value]) -> Row {
        let before = free();
        let (low, end) = (Arc::new(AtomicU64::new(before)), Arc::new(AtomicBool::new(false)));
        let looks = std::thread::spawn({
            let (low, end) = (low.clone(), end.clone());
            move || {
                while !end.load(Ordering::Relaxed) {
                    low.fetch_min(free(), Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        let key = glimmer::key().expect("Glimmer's key");
        let (t0, from) = (Instant::now(), glimmer::log_end());
        let home = std::env::var("HOME").unwrap();
        let asks: Vec<_> = bodies
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let file = format!("{home}/ask-{i}.json");
                std::fs::write(&file, serde_json::to_vec(b).unwrap()).unwrap();
                // (the key goes in by stdin: a command line can be read by anyone)
                let mut c = Command::new("curl")
                    .args(["-s", "--noproxy", "*", "--max-time", "240", "-w", "\n%{http_code}", "-H", "Content-Type: application/json", "-H", "Expect:", "-K", "-", "--data-binary", &format!("@{file}")])
                    .arg(format!("http://127.0.0.1:{}/v1/chat/completions", self.port))
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
                    .unwrap();
                writeln!(c.stdin.take().unwrap(), "header = \"Authorization: Bearer {key}\"").unwrap();
                c
            })
            .collect();
        let said: Vec<_> = asks.into_iter().map(|c| String::from_utf8_lossy(&c.wait_with_output().unwrap().stdout).into_owned()).collect();
        let secs = t0.elapsed().as_secs_f64();
        // (what it took stays taken: a peak too short to be seen shows a moment later)
        std::thread::sleep(Duration::from_millis(120));
        end.store(true, Ordering::Relaxed);
        looks.join().unwrap();
        let said = said
            .into_iter()
            .map(|s| {
                let (body, code) = s.rsplit_once('\n').unwrap_or(("", &s));
                match code {
                    "200" => Ok(serde_json::from_str::<Value>(body).ok().and_then(|v| v["choices"][0]["message"]["content"].as_str().map(String::from)).unwrap_or_default()),
                    "500" if glimmer::picture_didnt_fit(from) => Err("didn't fit".into()),
                    c => Err(format!("HTTP {c}: {}", body.chars().take(80).collect::<String>())),
                }
            })
            .collect();
        self.pump();
        Row { free: before, low: low.load(Ordering::Relaxed), secs, said }
    }
}

/// A picture of its own (no two alike, so the engine has none of them already), as a data URL.
fn picture(across: u32, down: u32, n: u32) -> String {
    let (w, h) = (across * pictures::BLOCK, down * pictures::BLOCK);
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x / 8 * 37 + n * 61) as u8, (y / 8 * 53) as u8, ((x / 40 + y / 40 + n) % 2 * 160) as u8]));
    let mut b = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut b, image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", STANDARD.encode(b.into_inner()))
}

fn body(before: &str, urls: &[String], words: &str, most: u32) -> Value {
    let mut parts: Vec<Value> = urls.iter().map(|u| json!({"type": "image_url", "image_url": {"url": u}})).collect();
    parts.push(json!({"type": "text", "text": words}));
    let mut m = Vec::new();
    if !before.is_empty() {
        m.push(json!({"role": "user", "content": before}));
        m.push(json!({"role": "assistant", "content": "I have read it."}));
    }
    m.push(json!({"role": "user", "content": parts}));
    json!({"messages": m, "max_tokens": most, "reasoning_effort": "low", "stream": false})
}

#[test]
#[ignore = "takes the graphics card"]
fn measure() {
    let stand_in = std::env::var("GLIMMER_STAND_IN").is_ok();
    let why = in_the_way(stand_in);
    println!("{}", if why.is_empty() { "nothing is in the way".into() } else { format!("not started: {}", why.join("; ")) });
    if std::env::var("GLIMMER_LOOK").is_ok() {
        return;
    }
    assert!(why.is_empty(), "stop LocalLM's model first");
    if !stand_in {
        let real = std::env::var("GLIMMER_REAL").expect("GLIMMER_REAL: Glimmer's folder");
        assert!(!Path::new(&real).starts_with(store::root()), "a HOME of its own, please");
        std::fs::create_dir_all(store::root()).unwrap();
        if !glimmer::folder().exists() {
            std::os::unix::fs::symlink(&real, glimmer::folder()).unwrap();
        }
    }
    let port = if stand_in { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() } else { REAL_PORT };
    let mut t = T::new(port);
    let presets = std::env::var("GLIMMER_PRESETS").unwrap_or_else(|_| "fast,low,safe".into());
    let began = Instant::now();
    let mut n = 0;
    let mut advice = Vec::new();
    t.say("preset\tconversation\tpicture\tblocks\tfree before\tlowest\tseconds\tresult");
    for name in presets.split(',') {
        let preset = Preset::parse(name);
        t.cmd(Cmd::SetPreset { id: "glimmer".into(), preset: name.into() });
        // about 60,000 and 20,000 tokens
        let words = "The library in the old town opens at nine and lends maps, books and tools. ";
        let long = words.repeat(if preset == Preset::Safe { 1_200 } else { 3_600 });
        // the largest size with which everything up to it went through, and the same with SPARE left
        let (mut through, mut roomy) = (u32::MAX, u32::MAX);
        for (what, before) in [("empty", ""), ("long", long.as_str())] {
            // (a new engine for each: one keeps the memory its largest picture took)
            t.cmd(Cmd::StartModel);
            t.until("the start", 180, |s| matches!(s.status, Status::Ready | Status::Crashed));
            assert_eq!(t.st().status, Status::Ready, "{}", t.st().note);
            if !before.is_empty() {
                let r = t.ask(&[body(before, &[], "Say yes.", 4)]);
                t.say(&format!("{name}\t{what}\tnone\t0\t{}\t{}\t{:.1}\t{}", r.free, r.low, r.secs, result(&r)));
            }
            let (mut fits, mut room) = (None, 0);
            let (mut failed, mut tight) = (false, false);
            for (a, d) in WIDE {
                for (a, d) in [(a, d), (d, a)] {
                    n += 1;
                    let r = t.ask(&[body(before, &[picture(a, d, n)], "One word: which colour is there most?", 4)]);
                    t.say(&format!("{name}\t{what}\t{} x {}\t{}\t{}\t{}\t{:.1}\t{}", a * 28, d * 28, a * d, r.free, r.low, r.secs, result(&r)));
                    failed |= r.said[0].is_err();
                    tight |= r.low < SPARE;
                }
                if !failed {
                    fits = Some((a, d));
                    if !tight {
                        room = a * d;
                    }
                }
            }
            through = through.min(fits.map_or(0, |(a, d)| a * d));
            roomy = roomy.min(room);
            let (a, d) = fits.unwrap_or(WIDE[0]);
            let mut two = |together: bool| {
                let p = [picture(a, d, n + 1), picture(d, a, n + 2)];
                n += 2;
                let bodies = if together { vec![body(before, &p, "One word: which colour is there most?", 4)] } else { p.iter().map(|u| body(before, std::slice::from_ref(u), "One word: which colour?", 4)).collect() };
                let r = t.ask(&bodies);
                t.say(&format!("{name}\t{what}\t{}\t2 x {}\t{}\t{}\t{:.1}\t{}", if together { "two in one" } else { "two at once" }, a * d, r.free, r.low, r.secs, result(&r)));
            };
            two(true);
            two(false);
            if failed {
                n += 1;
                let (a, d) = WIDE[0];
                let r = t.ask(&[body(before, &[picture(a, d, n)], "One word: which colour is there most?", 4)]);
                t.say(&format!("{name}\t{what}\tsmallest again\t{}\t{}\t{}\t{:.1}\t{}", a * d, r.free, r.low, r.secs, result(&r)));
            }
            // how much it reads (the same model in every preset: once is enough)
            if before.is_empty() && (name == "low" || !presets.contains("low")) {
                read_text(&mut t, name);
            }
            t.cmd(Cmd::StopModel);
            t.until("the stop", 60, |s| !s.status.running());
        }
        advice.push(format!("{name}: every picture up to {through} blocks went through, up to {roomy} with {SPARE} MiB or more to spare; picture_blocks is {} now", preset.picture_blocks()));
    }
    for a in advice {
        t.say(&a);
    }
    t.say(&format!("{:.0} s in all. Change `Preset::picture_blocks` in src/glimmer.rs to the sizes with {SPARE} MiB to spare.", began.elapsed().as_secs_f64()));
    t.core.shutdown(true);
    t.core.wait_model_gone();
}

fn result(r: &Row) -> String {
    r.said.iter().map(|s| s.as_ref().map_or_else(|e| e.clone(), |_| "ok".into())).collect::<Vec<_>>().join(", ")
}

/// A screen of 2560 x 1440 with codes in letters of 40 down to 13 pixels, made smaller as LocalLM does.
fn read_text(t: &mut T, name: &str) {
    let url = format!("data:image/png;base64,{}", STANDARD.encode(include_bytes!("glimmer/small-text.png")));
    let rows: Vec<Value> = serde_json::from_str(include_str!("glimmer/small-text.json")).unwrap();
    for most in [618, 1200, 1800, 2400, 3150, 4050] {
        let Fit::Smaller(small) = pictures::fit(&url, most) else { panic!("{most}") };
        let r = t.ask(&[body("", &[small.to_string()], "Write down every code of five characters in the upper part of this picture, row by row from the top. Only the codes.", 900)]);
        let line = match &r.said[0] {
            Err(e) => e.clone(),
            Ok(s) => {
                let s = s.to_uppercase();
                let read = |v: &Value| v["codes"].as_array().unwrap().iter().filter(|c| s.contains(c.as_str().unwrap())).count();
                rows.iter().map(|v| format!("{} px: {}/6", v["px"], read(v))).collect::<Vec<_>>().join(", ")
            }
        };
        t.say(&format!("{name}\ttext\tat most\t{most}\t{}\t{}\t{:.1}\t{line}", r.free, r.low, r.secs));
    }
}

/// The measurement itself, on the stand-in: it tells what fits from what doesn't, and leaves nothing.
#[test]
fn the_measurement_works_on_a_stand_in() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("target/glimmer-test/measure");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    assert!(Command::new("python3").args(["-B", STAND_IN, "--make"]).arg(&home).status().unwrap().success());
    std::fs::write(home.join("behave"), "load=0.1 pictures=2500").unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "measure", "--nocapture"])
        .env("GLIMMER_STAND_IN", "1")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", &home)
        .env("PATH", format!("{}:{}", home.join("bin").display(), std::env::var("PATH").unwrap()))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    println!("{said}");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let table = std::fs::read_to_string(home.join("pictures.tsv")).unwrap();
    let is = |start: &str, end: &str| table.lines().any(|l| l.starts_with(start) && l.ends_with(end));
    for p in ["fast", "low", "safe"] {
        for c in ["empty", "long"] {
            assert!(is(&format!("{p}\t{c}\t1820 x 1008\t2340\t"), "\tok") && is(&format!("{p}\t{c}\t1176 x 2100\t3150\t"), "\tdidn't fit"), "{p} {c}");
            assert!(is(&format!("{p}\t{c}\ttwo at once\t2 x 2340\t"), "\tok, ok") && is(&format!("{p}\t{c}\tsmallest again\t"), "\tok"));
        }
        assert!(table.contains(&format!("{p}: every picture up to 2340 blocks went through")));
    }
    assert!(table.lines().filter(|l| l.starts_with("low\ttext\t")).count() == 6);
    for e in std::fs::read_dir(home.join("on-card")).into_iter().flatten().flatten() {
        assert!(!Path::new("/proc").join(e.file_name()).exists(), "the engine still runs");
    }
}
