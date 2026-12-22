//! The real Glimmer through the core, as the window drives it. By hand only, on a computer that has it:
//!   GLIMMER_REAL=<its folder> cargo test --release --test glimmer_real -- --ignored --exact <name> --nocapture
//! under a fake HOME, whose local-llm/glimmer-exl3-cpp this links to that folder. It takes the graphics card, on a
//! port of its own, and refuses while something large is on the card. `GLIMMER_SHOT=<png>`: the picture to ask about.
#![cfg(target_os = "linux")]
use llm_panel_engine::core::Core;
use llm_panel_engine::glimmer;
use llm_panel_engine::proto::{Cmd, Ev, StateView};
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::server::Status;
use llm_panel_engine::store::{self, Attachment, Message, ModelProfile, Settings};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PORT: u16 = 18099;
const ME: u64 = 1;

struct T {
    core: Core,
    evs: Vec<Ev>,
    t0: Instant,
}

/// MiB of the card in use.
fn card() -> u64 {
    let o = Command::new("nvidia-smi").args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().parse().unwrap()
}

/// A program that holds `mib` of the card (libcuda through ctypes) until it's killed.
struct Held(Child);
impl Held {
    fn new(mib: u64) -> Held {
        let code = format!(
            "import ctypes,time\nc=ctypes.CDLL('libcuda.so.1')\nd=ctypes.c_int();x=ctypes.c_void_p();p=ctypes.c_uint64()\nassert c.cuInit(0)==0 and c.cuDeviceGet(ctypes.byref(d),0)==0 and c.cuCtxCreate_v2(ctypes.byref(x),0,d)==0\nassert c.cuMemAlloc_v2(ctypes.byref(p),ctypes.c_size_t({mib}<<20))==0\nprint(1,flush=True)\ntime.sleep(120)"
        );
        let mut c = Command::new("python3").args(["-I", "-c", &code]).stdout(Stdio::piped()).spawn().unwrap();
        std::io::Read::read_exact(c.stdout.as_mut().unwrap(), &mut [0]).unwrap();
        Held(c)
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl T {
    fn new(preset: &str) -> T {
        let real = std::env::var("GLIMMER_REAL").expect("GLIMMER_REAL: Glimmer's folder");
        let home = std::env::var("HOME").unwrap();
        assert!(!std::path::Path::new(&real).starts_with(format!("{home}/local-llm")), "a fake HOME, please");
        assert!(card() < 3000, "something large is on the card: {} MiB", card());
        std::fs::create_dir_all(store::root()).unwrap();
        if !glimmer::folder().exists() {
            std::os::unix::fs::symlink(&real, glimmer::folder()).unwrap();
        }
        assert_eq!(glimmer::missing(&glimmer::folder()), Vec::<&str>::new());
        let p = ModelProfile { id: "glimmer".into(), port: PORT, preset: preset.into(), ..glimmer::profile() };
        let mut core = Core::with(Settings { profiles: vec![p], idle_unload_mins: 0, auto_title: false, memory: false, ..Default::default() }, Repaint::default());
        core.own_server_only();
        core.hello(ME);
        let mut t = T { core, evs: vec![], t0: Instant::now() };
        t.say(&format!("the card has {} MiB in use", card()));
        t.pump();
        t
    }

    fn say(&self, s: &str) {
        println!("{:7.1}  {s}", self.t0.elapsed().as_secs_f64());
    }

    fn pump(&mut self) {
        self.core.tick();
        for (_, e) in self.core.take_out() {
            if let Ev::Toast { text, .. } = &e {
                println!("         toast: {text}");
            }
            self.evs.push(e);
        }
    }

    fn until(&mut self, what: &str, secs: u64, mut ok: impl FnMut(&mut T) -> bool) {
        let t0 = Instant::now();
        while !ok(self) {
            if t0.elapsed() > Duration::from_secs(secs) {
                let st = self.st();
                self.core.shutdown(true);
                self.core.wait_model_gone();
                panic!("waited for {what}: {:?} {}", st.status, st.note);
            }
            std::thread::sleep(Duration::from_millis(20));
            self.pump();
        }
    }

    fn st(&self) -> StateView {
        self.evs.iter().rev().find_map(|e| if let Ev::State(s) = e { Some(s.clone()) } else { None }).expect("a state")
    }

    fn cmd(&mut self, c: Cmd) {
        self.core.handle(ME, c);
        self.pump();
    }

    /// Start, until it's ready or has failed.
    fn start(&mut self) -> Status {
        let t = Instant::now();
        self.cmd(Cmd::StartModel);
        self.until("the start", 90, |t| matches!(t.st().status, Status::Ready | Status::Crashed));
        let s = self.st();
        self.say(&format!("{:?} after {:.1} s: {} context {} card {} MiB {}", s.status, t.elapsed().as_secs_f64(), s.preset_now, s.n_ctx, card(), s.note));
        s.status
    }

    fn stop(&mut self) {
        let t = Instant::now();
        self.cmd(Cmd::StopModel);
        self.until("the stop", 20, |t| !t.st().status.running());
        self.say(&format!("stopped in {:.1} s, card {} MiB", t.elapsed().as_secs_f64(), card()));
    }

    fn chat(&mut self) -> String {
        self.cmd(Cmd::NewChat);
        self.evs.iter().rev().find_map(|e| if let Ev::Created { id } = e { Some(id.clone()) } else { None }).unwrap()
    }

    fn ask(&mut self, id: &str, text: &str, atts: Vec<Attachment>) -> Message {
        self.core.send_with(ME, id.into(), text.into(), atts, None);
        self.pump();
        self.until("the reply's start", 10, |t| t.core.streaming());
        self.until("the reply", 120, |t| !t.core.streaming());
        let m = self.evs.iter().rev().find_map(|e| if let Ev::Chat { chat } = e { chat.messages.last().cloned() } else { None }).unwrap();
        self.say(&format!("{} tok/s, thought {} characters, answer {} characters{}", m.tps.unwrap_or(0.0).round(), m.reasoning.len(), m.content.len(), m.error.as_ref().map(|e| format!(", ERROR {e}")).unwrap_or_default()));
        m
    }

    fn think(&mut self, on: bool, level: &str) {
        self.cmd(Cmd::SetSetting { key: "thinking".into(), value: on.into() });
        self.cmd(Cmd::SetSetting { key: "think_effort".into(), value: level.into() });
    }
}

/// Chat: code, the think levels, a picture, an artifact, Stop.
#[test]
#[ignore = "takes the graphics card"]
fn chat() {
    let mut t = T::new("");
    assert_eq!(t.start(), Status::Ready);
    t.core.set_artifacts_rule(Some(std::env::var("GLIMMER_RULE").unwrap_or_default()).filter(|r| !r.is_empty()));
    let q = "A bat and a ball cost 1.10 together. The bat costs 1.00 more than the ball. A pen costs twice the ball. What do the three cost together? Answer in one line.";
    for (on, level) in [(false, "high"), (true, "low"), (true, "high"), (true, "max")] {
        t.think(on, level);
        let id = t.chat();
        println!("  think {on} {level}");
        let m = t.ask(&id, q, vec![]);
        println!("  {}", m.content.trim());
    }
    t.think(true, "low");
    let id = t.chat();
    let m = t.ask(&id, "Write a Python function that merges overlapping intervals, with three asserts. Only the code.", vec![]);
    println!("{}", m.content);
    let m = t.ask(&id, "Now the same in Rust, briefly.", vec![]);
    println!("{}", m.content);
    if let Ok(p) = std::env::var("GLIMMER_SHOT") {
        let id = t.chat();
        let pic = store::image_attachment_from_bytes(&std::fs::read(p).unwrap(), "picture".into()).unwrap();
        println!("{}", t.ask(&id, "What does this picture show? Two sentences.", vec![pic]).content);
    }
    let id = t.chat();
    println!("{}", t.ask(&id, "Make me a small tip calculator as an app I can use here.", vec![]).content);
    // Stop in the middle
    let id = t.chat();
    t.core.send_with(ME, id.clone(), "Count from 1 to 2000, one number a line.".into(), vec![], None);
    let before = t.evs.len();
    t.until("some text", 20, |t| t.evs[before..].iter().filter(|e| matches!(e, Ev::Delta { .. })).count() > 20);
    let at = Instant::now();
    t.cmd(Cmd::Stop);
    t.until("the stop", 5, |t| !t.core.streaming());
    t.say(&format!("the reply stopped in {:.2} s", at.elapsed().as_secs_f64()));
    t.ask(&id, "Say hello.", vec![]);
    t.stop();
}

/// Each preset starts, answers and gives the card back; a stop while it loads.
#[test]
#[ignore = "takes the graphics card"]
fn presets() {
    let mut t = T::new("low");
    for p in ["low", "safe", "fast"] {
        t.cmd(Cmd::SetPreset { id: "glimmer".into(), preset: p.into() });
        assert_eq!(t.start(), Status::Ready);
        let id = t.chat();
        t.think(true, "low");
        t.ask(&id, "Explain in about 200 words how a bicycle stays up.", vec![]);
        t.stop();
    }
    t.cmd(Cmd::StartModel);
    let at = Instant::now();
    t.until("some of it on the card", 60, |_| at.elapsed() > Duration::from_secs(5) && card() > 4000);
    t.say(&format!("loading, card {} MiB", card()));
    t.stop();
}

/// Too little free memory: Automatic takes Low memory, says there's no room, and falls back when the
/// card fills up while it loads.
#[test]
#[ignore = "takes the graphics card"]
fn a_full_card() {
    let mut t = T::new("");
    let h = Held::new(1200);
    t.say(&format!("1200 MiB held, card {} MiB", card()));
    assert_eq!(t.start(), Status::Ready);
    assert_eq!(t.st().preset_now, "Low memory");
    t.stop();
    drop(h);
    let h = Held::new(5000);
    assert_eq!(t.start(), Status::Crashed);
    drop(h);
    // room at the start, gone a moment later
    t.cmd(Cmd::StartModel);
    t.until("its engine", 30, |_| card() > 1500);
    let h = Held::new(1500);
    t.until("the end of it", 120, |t| matches!(t.st().status, Status::Ready | Status::Crashed));
    t.say(&format!("{:?} {} card {} MiB {}", t.st().status, t.st().preset_now, card(), t.st().note));
    t.stop();
    drop(h);
}

/// The idle stop, with a request on its way and without; a request through the share switch.
#[test]
#[ignore = "takes the graphics card"]
fn idle_and_share() {
    let mut t = T::new("");
    t.core.share_stand_in(Some("127.0.0.7".parse().unwrap()), None);
    t.cmd(Cmd::SetSetting { key: "share".into(), value: true.into() });
    assert_eq!(t.start(), Status::Ready);
    let key = t.core.share_key(false).unwrap();
    t.until("the address", 10, |_| std::net::TcpStream::connect(("127.0.0.7", PORT)).is_ok());
    let body = |n: u32| format!(r#"{{"stream":true,"reasoning_effort":"low","max_tokens":{n},"messages":[{{"role":"user","content":"Count from 1 to 3000, one number a line."}}]}}"#);
    let curl = |host: &str, key: &str, n: u32| {
        let mut c = Command::new("curl");
        c.args(["-sN", "-H", "Content-Type: application/json", "-H", &format!("Authorization: Bearer {key}"), "-d", &body(n)]).arg(format!("http://{host}:{PORT}/v1/chat/completions"));
        c
    };
    let mine = glimmer::key().unwrap();
    let mut c = curl("127.0.0.7", &key, 100).stdout(Stdio::piped()).spawn().unwrap();
    t.until("the shared answer", 30, |_| c.try_wait().unwrap().is_some());
    let o = String::from_utf8_lossy(&c.wait_with_output().unwrap().stdout).into_owned();
    assert!(o.contains("[DONE]") && !o.contains(&mine), "{o}");
    t.say("an answer went through the share switch, without Glimmer's key");
    let o = curl("127.0.0.7", &mine, 5).output().unwrap();
    assert!(!String::from_utf8_lossy(&o.stdout).contains("[DONE]"), "Glimmer's key opened it");
    // an idle minute of 5 s, and an answer that takes longer
    t.core.idle_minute = Duration::from_secs(5);
    t.cmd(Cmd::SetSetting { key: "idle_unload_mins".into(), value: 1.into() });
    let at = Instant::now();
    let mut c = curl("127.0.0.1", &mine, 4000).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = c.stdout.take().unwrap();
    let read = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    t.until("the long answer", 90, |t| {
        assert_eq!(t.st().status, Status::Ready, "stopped under a request");
        c.try_wait().unwrap().is_some()
    });
    assert!(read.join().unwrap().contains("[DONE]"));
    t.say(&format!("an answer of {:.1} s wasn't cut off by the idle stop", at.elapsed().as_secs_f64()));
    let at = Instant::now();
    t.until("the idle stop", 40, |t| t.st().status == Status::Stopped);
    t.say(&format!("left alone it stopped after {:.1} s, card {} MiB", at.elapsed().as_secs_f64(), card()));
}
