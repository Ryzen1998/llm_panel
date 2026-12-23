//! Glimmer beside Basalt, through the core as the window drives it, against stand-ins for both engines
//! and for the graphics card (`tests/glimmer/stand_in.py`). Each test runs in a process of its own
//! with a home of its own, and ends what it started.
#![cfg(target_os = "linux")]
use llm_panel_engine::core::Core;
use llm_panel_engine::glimmer;
use llm_panel_engine::proto::{Cmd, Ev, StateView};
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::server::Status;
use llm_panel_engine::store::{self, Attachment, ModelProfile, Settings};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const KEY: &str = "stand-in-key-0123456789";
const STAND_IN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/glimmer/stand_in.py");
const ME: u64 = 1;

/// Runs `f` in a child whose HOME is a fresh stand-in home, with the stand-in `nvidia-smi` first.
fn alone(name: &str, f: impl FnOnce(&Path)) {
    if std::env::var("GLIMMER_TEST").as_deref() == Ok(name) {
        f(Path::new(&std::env::var("HOME").unwrap()));
        return;
    }
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("target/glimmer-test").join(name);
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    assert!(Command::new("python3").args(["-B", STAND_IN, "--make"]).arg(&home).status().unwrap().success());
    let path = format!("{}:{}", home.join("bin").display(), std::env::var("PATH").unwrap());
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env("GLIMMER_TEST", name)
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", &home)
        .env("PATH", path)
        .output()
        .unwrap();
    // whatever it left running from its own home
    for e in std::fs::read_dir(home.join("on-card")).into_iter().flatten().flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        if String::from_utf8_lossy(&line).contains("stand_in.py") {
            let _ = Command::new("kill").args(["-9", &pid]).status();
        }
    }
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

fn port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn basalt() -> ModelProfile {
    ModelProfile { id: "qwen".into(), name: "Qwen4".into(), model: "q.basalt".into(), use_script: true, port: port(), ..Default::default() }
}

struct T {
    core: Core,
    evs: Vec<Ev>,
}

impl T {
    /// Basalt (in use) and Glimmer, on ports of their own.
    fn new() -> T {
        T::with(Settings { profiles: vec![basalt(), ModelProfile { port: port(), ..glimmer::profile() }], idle_unload_mins: 0, auto_title: true, ..Default::default() })
    }

    fn with(s: Settings) -> T {
        let mut core = Core::with(s, Repaint::default());
        core.hello(ME);
        let mut t = T { core, evs: vec![] };
        t.pump();
        t
    }

    fn pump(&mut self) {
        self.core.tick();
        self.evs.extend(self.core.take_out().into_iter().map(|(_, e)| e));
    }

    fn until(&mut self, what: &str, mut ok: impl FnMut(&mut T) -> bool) {
        let t0 = Instant::now();
        while !ok(self) {
            assert!(t0.elapsed() < Duration::from_secs(25), "waited for {what}: {:?} {:?}", self.st(), self.toasts());
            std::thread::sleep(Duration::from_millis(20));
            self.pump();
        }
    }

    fn settle(&mut self, ms: u64) {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(ms) {
            self.pump();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn st(&self) -> StateView {
        self.evs.iter().rev().find_map(|e| if let Ev::State(s) = e { Some(s.clone()) } else { None }).expect("a state")
    }

    fn ready(&mut self, name: &str) {
        self.until(name, |t| t.st().status == Status::Ready && t.st().profile.contains(name));
    }

    fn toasts(&self) -> Vec<String> {
        self.evs.iter().filter_map(|e| if let Ev::Toast { text, .. } = e { Some(text.clone()) } else { None }).collect()
    }

    fn asked(&self) -> Vec<(String, String)> {
        self.evs.iter().filter_map(|e| if let Ev::AskSwitch { id, why, .. } = e { Some((id.clone(), why.clone())) } else { None }).collect()
    }

    fn cmd(&mut self, c: Cmd) {
        self.core.handle(ME, c);
        self.pump();
    }

    fn send(&mut self, text: &str) {
        self.cmd(Cmd::NewChat);
        let id = self.evs.iter().rev().find_map(|e| if let Ev::Created { id } = e { Some(id.clone()) } else { None }).unwrap();
        self.core.send_with(ME, id, text.into(), vec![], None);
        self.pump();
    }

    /// The reply begins, and ends.
    fn ended(&mut self) {
        self.until("the reply", |t| t.core.live_chat().is_some());
        self.until("the reply's end", |t| t.core.live_chat().is_none());
        self.settle(100);
    }

    fn stop(&mut self) {
        self.cmd(Cmd::StopModel);
        self.until("the model to stop", |t| !t.st().status.running());
    }
}

fn lines(home: &Path, file: &str) -> Vec<Value> {
    std::fs::read_to_string(home.join(file)).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

/// The engines started so far, and that no two ever ran at once.
fn starts(home: &Path) -> Vec<String> {
    let s = lines(home, "starts.jsonl");
    assert!(s.iter().all(|s| s["others"].as_array().unwrap().is_empty()), "two models at once: {s:?}");
    s.iter().map(|s| if s["kind"] == "basalt" { "basalt".into() } else { format!("glimmer {} {}", s["ctx"], s["draft"].as_str().unwrap()) }).collect()
}

fn put(home: &Path, file: &str, text: &str) {
    std::fs::write(home.join(file), text).unwrap();
}

#[test]
fn it_is_in_the_list_when_its_folder_is_whole() {
    alone("it_is_in_the_list_when_its_folder_is_whole", |home| {
        let file = home.join("local-llm/panel-state.json");
        std::fs::write(&file, r#"{"profiles":[{"id":"qwen","name":"Qwen4","model":"q.basalt","use_script":true,"port":8080}],"active_profile":0,"ctx":131072}"#).unwrap();
        let shard = home.join("local-llm/glimmer-exl3-cpp/models/honkware-uncensored-sc/model-2.safetensors");
        let whole = std::fs::read(&shard).unwrap();
        std::fs::write(&shard, b"half").unwrap();
        assert_eq!(Settings::load().profiles.len(), 1, "an incomplete folder isn't offered");
        std::fs::write(&shard, whole).unwrap();
        let s = Settings::load();
        assert_eq!((s.profiles.len(), s.profiles[1].name.as_str(), s.active_profile, s.ctx), (2, glimmer::NAME, 0, 131072));
        // taken out, it stays out, also after a restart
        let mut t = T::with(s);
        let keep = vec![t.core.profiles().0[0].clone()];
        t.core.set_profiles(keep, 0).unwrap();
        assert_eq!(Settings::load().profiles.len(), 1);
        // added again, it's back for good
        let both = vec![t.core.profiles().0[0].clone(), glimmer::profile()];
        t.core.set_profiles(both, 0).unwrap();
        assert_eq!(Settings::load().profiles.len(), 2);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("glimmer_removed"));
    });
}

#[test]
fn it_starts_answers_and_stops() {
    alone("it_starts_answers_and_stops", |home| {
        let mut t = T::new();
        t.cmd(Cmd::SelectProfile { idx: 1 });
        assert_eq!((t.st().n_ctx, t.st().ctx_sel, t.st().preset.as_deref()), (262144, 262144, Some("")));
        t.cmd(Cmd::StartModel);
        // a second start changes nothing
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        assert_eq!((t.st().preset_now.as_str(), t.st().n_ctx), ("Fast", 262144));
        assert_eq!(starts(home), ["glimmer 262144 7"]);
        t.send("Hello");
        t.until("a reply", |t| t.evs.iter().any(|e| matches!(e, Ev::Chat { chat } if chat.messages.last().is_some_and(|m| m.role == "assistant" && m.content.contains("Hello there.")))));
        t.until("the title", |_| lines(home, "requests.jsonl").len() >= 2);
        t.settle(200);
        for r in lines(home, "requests.jsonl") {
            assert_eq!((r["auth"].as_str(), r["body"]["reasoning_effort"].is_string()), (Some(format!("Bearer {KEY}").as_str()), true), "{r}");
            assert!(r["body"].get("chat_template_kwargs").is_none(), "{r}");
            // its own sampling in a reply (a title has LocalLM's, as with every model)
            assert!(r["body"]["stream"] == false || r["body"].get("temperature").is_none() && r["body"].get("top_p").is_none() && r["body"].get("min_p").is_none(), "{r}");
        }
        // its presets wait for a stop
        t.cmd(Cmd::SetPreset { id: "glimmer".into(), preset: "safe".into() });
        assert_eq!(t.st().preset.as_deref(), Some(""));
        t.stop();
        t.cmd(Cmd::SetPreset { id: "glimmer".into(), preset: "safe".into() });
        t.settle(50);
        assert_eq!((t.st().ctx_sel, t.st().preset.as_deref()), (32768, Some("safe")));
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        assert_eq!((t.st().n_ctx, t.st().preset_now.as_str()), (32768, "Safe"));
        t.stop();
        // the key is nowhere but in the engine's own file
        let out = Command::new("grep").args(["-rl", KEY]).arg(home.join("local-llm")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), home.join("local-llm/glimmer-exl3-cpp/.work/tabby/api_tokens.yml").display().to_string());
        assert!(!format!("{:?}", t.evs).contains(KEY));
    });
}

#[test]
fn automatic_takes_what_fits() {
    alone("automatic_takes_what_fits", |home| {
        let mut t = T::new();
        t.cmd(Cmd::SelectProfile { idx: 1 });
        put(home, "card", "13500");
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        assert_eq!((t.st().preset_now.as_str(), t.st().n_ctx), ("Low memory", 262144));
        assert!(t.toasts().iter().any(|t| t == "Glimmer starts in Low memory: 13.2 GB of the card is free. It writes slower."), "{:?}", t.toasts());
        t.stop();
        put(home, "card", "9000");
        t.cmd(Cmd::StartModel);
        t.until("the reason", |t| t.st().status == Status::Crashed);
        assert!(t.st().note.starts_with("Not enough memory on the graphics card: Low memory needs about 12.4 GB and 8.8 GB is free."), "{}", t.st().note);
        // it looked as if Fast fitted, and didn't: once more in Low memory
        put(home, "card", "15000");
        put(home, "behave", "oom=fast");
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        assert_eq!(t.st().preset_now, "Low memory");
        assert!(t.toasts().iter().any(|t| t.contains("too full for Glimmer in Fast")));
        t.stop();
        // not a third time
        put(home, "behave", "oom=all");
        t.cmd(Cmd::StartModel);
        t.until("the reason", |t| t.st().status == Status::Crashed);
        assert!(t.st().note.contains("Low memory needs about"), "{}", t.st().note);
        t.settle(1000);
        assert_eq!(starts(home), ["glimmer 262144 0", "glimmer 262144 7", "glimmer 262144 0", "glimmer 262144 7", "glimmer 262144 0"]);
        // one the user picked isn't changed for them
        put(home, "behave", "oom=fast");
        t.cmd(Cmd::SetPreset { id: "glimmer".into(), preset: "fast".into() });
        t.cmd(Cmd::StartModel);
        t.until("the start", |_| starts(home).len() == 6);
        t.until("the reason", |t| t.st().status == Status::Crashed);
        assert!(t.st().note.contains("Fast needs about") && t.st().note.contains("pick Low memory"), "{}", t.st().note);
        t.settle(1000);
        assert_eq!(starts(home).len(), 6);
    });
}

#[test]
fn what_keeps_it_from_starting_is_said() {
    alone("what_keeps_it_from_starting_is_said", |home| {
        let mut t = T::new();
        t.cmd(Cmd::SelectProfile { idx: 1 });
        let p = t.core.profiles().0[1].port;
        let other = std::net::TcpListener::bind(("127.0.0.1", p)).unwrap();
        t.cmd(Cmd::StartModel);
        t.until("the reason", |t| t.st().status == Status::Crashed);
        assert_eq!(t.st().note, format!("Port {p} is taken by another program. Stop it, or give Glimmer another port in Settings."));
        drop(other);
        // a port nobody listens on that can't be had yet is waited for, and Stop ends the wait
        let mut holds = Command::new("python3").args(["-c", &format!("import socket,sys;s=socket.socket();s.bind(('127.0.0.1',{p}));print(1,flush=True);sys.stdin.read()")]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        std::io::Read::read_exact(holds.stdout.as_mut().unwrap(), &mut [0]).unwrap();
        t.cmd(Cmd::StartModel);
        t.until("the wait", |t| t.st().status == Status::Loading && t.st().note.contains("waiting for its port"));
        t.cmd(Cmd::StopModel);
        t.until("the stop", |t| t.st().status == Status::Stopped);
        t.cmd(Cmd::StartModel);
        t.settle(700);
        drop(holds.stdin.take());
        holds.wait().unwrap();
        t.ready("Glimmer");
        assert_eq!(starts(home).len(), 1);
        t.stop();
        put(home, "behave", "silent");
        t.send("Hello");
        t.until("the message back", |t| t.evs.iter().any(|e| matches!(e, Ev::SendRejected { .. })));
        let why = t.evs.iter().rev().find_map(|e| if let Ev::SendRejected { reason, .. } = e { Some(reason.clone()) } else { None }).unwrap();
        assert_eq!(why, "Glimmer stopped while it was loading. The log says why.");
        std::fs::remove_file(home.join("local-llm/glimmer-exl3-cpp/drafts/assistant/model.safetensors")).unwrap();
        t.cmd(Cmd::StartModel);
        t.settle(100);
        assert!(t.toasts().iter().any(|t| t.contains("the drafter is missing")), "{:?}", t.toasts());
    });
}

#[test]
fn one_model_makes_room_for_the_other() {
    alone("one_model_makes_room_for_the_other", |home| {
        let mut t = T::new();
        t.cmd(Cmd::StartModel);
        t.ready("Qwen4");
        t.cmd(Cmd::SelectProfile { idx: 1 });
        // nothing is told before it's known that nobody uses it
        t.until("the switch", |t| t.st().profile.contains("Glimmer"));
        assert_eq!(t.st().status, Status::Loading);
        // a message meanwhile waits for it, and a second start changes nothing
        t.send("Hello");
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        assert!(t.asked().is_empty());
        assert!(t.toasts().iter().any(|t| t == "Qwen4 stops, then Muse Glimmer 1.5 30B starts."), "{:?}", t.toasts());
        t.until("the reply", |t| t.evs.iter().any(|e| matches!(e, Ev::Chat { chat } if chat.messages.last().is_some_and(|m| m.content.contains("Hello there.")))));
        assert_eq!(starts(home), ["basalt", "glimmer 262144 7"]);
        t.settle(300);
        // and back
        t.cmd(Cmd::SelectProfile { idx: 0 });
        t.ready("Qwen4");
        assert_eq!(starts(home), ["basalt", "glimmer 262144 7", "basalt"]);
        // Stop during the change takes the start back
        put(home, "behave", "stubborn load=0.1");
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.until("the switch", |t| t.st().profile.contains("Glimmer"));
        t.cmd(Cmd::StopModel);
        t.settle(2500);
        assert_eq!((t.st().status, starts(home).len()), (Status::Stopped, 3));
    });
}

#[test]
fn a_model_in_use_is_asked_about_first() {
    alone("a_model_in_use_is_asked_about_first", |home| {
        let mut t = T::new();
        t.cmd(Cmd::StartModel);
        t.ready("Qwen4");
        let at = t.core.profiles().0[0].port;
        // the chat's own reply
        t.send("[[slow]]");
        t.until("the reply to start", |t| t.core.streaming() && !lines(home, "requests.jsonl").is_empty());
        t.cmd(Cmd::SelectProfile { idx: 1 });
        assert_eq!(t.asked(), [("glimmer".to_string(), "It's answering in Chat.".to_string())]);
        t.settle(500);
        assert!(t.core.streaming() && t.st().profile == "Qwen4" && starts(home).len() == 1);
        t.until("its end", |t| !t.core.streaming());
        t.settle(500);
        // another program's
        let client = std::thread::spawn(move || {
            let r = Command::new("curl").args(["-sN", "-d", r#"{"stream":true,"messages":[{"role":"user","content":"[[slow]]"}]}"#]).arg(format!("http://127.0.0.1:{at}/v1/chat/completions")).output().unwrap();
            String::from_utf8_lossy(&r.stdout).contains("[DONE]")
        });
        let n = lines(home, "requests.jsonl").len();
        t.until("its request", |_| lines(home, "requests.jsonl").len() > n);
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.until("the question", |t| t.asked().len() == 2);
        assert_eq!(t.asked()[1].1, "Another program on this computer is using it.");
        assert_eq!((t.st().profile.as_str(), t.st().status), ("Qwen4", Status::Ready));
        assert!(client.join().unwrap(), "the answer it was giving was cut off");
        // the agent's task
        t.core.agent.set(true, true);
        t.cmd(Cmd::SelectProfile { idx: 1 });
        assert_eq!(t.asked()[2].1, "The coding agent is using it.");
        // yes
        t.cmd(Cmd::SwitchModel { id: "glimmer".into() });
        t.ready("Glimmer");
        assert_eq!(starts(home), ["basalt", "glimmer 262144 7"]);
        t.stop();
    });
}

#[test]
fn one_started_by_hand_is_found() {
    alone("one_started_by_hand_is_found", |home| {
        let mut t = T::new();
        let p = t.core.profiles().0[1].port;
        // something that only bears its name
        let mut names = Command::new("bash").args(["-c", "exec -a glimmer-exl3-cpp sleep 60"]).spawn().unwrap();
        let mut by_hand = Command::new(home.join("local-llm/glimmer-exl3-cpp/start-glimmer.sh")).env("PORT", p.to_string()).env("DRAFT_MAX", "0").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        // (its parent takes note of its end at once, as a terminal does)
        let ended = std::thread::spawn(move || by_hand.wait().unwrap());
        // starting the other one finds it, and it makes room
        t.until("it", |_| glimmer::key().is_some());
        t.cmd(Cmd::StartModel);
        t.ready("Qwen4");
        ended.join().unwrap();
        assert_eq!(starts(home), ["glimmer 262144 0", "basalt"]);
        t.stop();
        let mut by_hand = Command::new(home.join("local-llm/glimmer-exl3-cpp/start-glimmer.sh")).env("PORT", p.to_string()).env("CTX", "32768").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.ready("Glimmer");
        assert_eq!((t.st().n_ctx, t.st().preset_now.as_str()), (32768, "Safe"));
        let reaped = std::thread::spawn(move || by_hand.wait().unwrap());
        t.stop();
        reaped.join().unwrap();
        assert!(names.try_wait().unwrap().is_none(), "a program that only bears its name was stopped");
        names.kill().unwrap();
        names.wait().unwrap();
    });
}

#[test]
fn it_is_not_unloaded_while_a_program_uses_it() {
    alone("it_is_not_unloaded_while_a_program_uses_it", |home| {
        let mut t = T::new();
        t.core.idle_minute = Duration::from_millis(1500);
        t.cmd(Cmd::SetSetting { key: "idle_unload_mins".into(), value: 1.into() });
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        let at = t.core.profiles().0[1].port;
        let client = std::thread::spawn(move || {
            let r = Command::new("curl").args(["-sN", "-H", &format!("Authorization: Bearer {KEY}"), "-d", r#"{"stream":true,"messages":[{"role":"user","content":"[[slow]]"}]}"#]).arg(format!("http://127.0.0.1:{at}/v1/chat/completions")).output().unwrap();
            String::from_utf8_lossy(&r.stdout).contains("[DONE]")
        });
        t.until("the request", |_| !lines(home, "requests.jsonl").is_empty());
        while !client.is_finished() {
            t.settle(100);
            assert_eq!(t.st().status, Status::Ready, "it was stopped under a request");
        }
        assert!(client.join().unwrap());
        // left alone it goes
        t.until("the idle stop", |t| t.st().status == Status::Stopped);
    });
}

#[test]
fn another_device_uses_it_with_its_own_key() {
    alone("another_device_uses_it_with_its_own_key", |home| {
        let mut t = T::new();
        t.core.share_stand_in(Some("127.0.0.7".parse().unwrap()), None);
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.cmd(Cmd::SetSetting { key: "share".into(), value: true.into() });
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        let (key, at) = (t.core.share_key(false).unwrap(), t.core.profiles().0[1].port);
        t.until("the address", |_| std::net::TcpStream::connect(("127.0.0.7", at)).is_ok());
        let ask = |key: &str, path: &str, body: Option<&str>| {
            let mut c = Command::new("curl");
            c.args(["-si", "-H", &format!("Authorization: Bearer {key}")]).arg(format!("http://127.0.0.7:{at}{path}"));
            if let Some(b) = body {
                c.args(["-H", "Content-Type: application/json", "-d", b]);
            }
            let out = String::from_utf8_lossy(&c.output().unwrap().stdout).into_owned();
            assert!(!out.contains(KEY), "Glimmer's key went out: {out}");
            out
        };
        let chat = Some(r#"{"stream":true,"messages":[{"role":"user","content":"hi"}]}"#);
        assert!(ask(&key, "/v1/chat/completions", chat).contains("there."));
        let r = lines(home, "requests.jsonl");
        assert_eq!(r.last().unwrap()["auth"], format!("Bearer {KEY}"));
        assert!(!format!("{r:?}").contains(&key), "the share key went to the engine");
        // Glimmer's own key opens nothing from outside
        assert!(ask(KEY, "/v1/chat/completions", chat).starts_with("HTTP/1.1 401"));
        assert!(ask(&key, "/v1/models", None).contains("honkware-uncensored-sc"));
        let no = ask(&key, "/v1/messages", Some("{}"));
        assert!(no.starts_with("HTTP/1.1 404") && no.contains("OpenAI"), "{no}");
        assert_eq!(lines(home, "requests.jsonl").len(), r.len());
        t.stop();
    });
}

/// What another device is told of the model in use, and Settings shows: its name and context, the same
/// whether it runs or not, and never a number that isn't so.
#[test]
fn another_device_is_told_the_models_name_and_context() {
    alone("another_device_is_told_the_models_name_and_context", |home| {
        const QWEN: &str = "qwen4-unbound";
        const GLIMMER: &str = "honkware-uncensored-sc";
        let mut t = T::new();
        t.core.share_stand_in(Some("127.0.0.9".parse().unwrap()), None);
        t.cmd(Cmd::SetSetting { key: "auto_start".into(), value: true.into() });
        t.cmd(Cmd::SetSetting { key: "share".into(), value: true.into() });
        let key = t.core.share_key(false).unwrap();
        let ports: Vec<u16> = t.core.profiles().0.iter().map(|p| p.port).collect();
        // the list as a device gets it, held against what Settings shows
        let told = |t: &mut T, at: u16, id: &str, ctx: u64| {
            t.until("the address", |t| t.st().share.state == "on" && t.st().share.url.contains(&at.to_string()) && std::net::TcpStream::connect(("127.0.0.9", at)).is_ok());
            let out = Command::new("curl").args(["-s", "--noproxy", "*", "-H", &format!("Authorization: Bearer {key}")]).arg(format!("http://127.0.0.9:{at}/v1/models")).output().unwrap();
            let v: Value = serde_json::from_slice(&out.stdout).unwrap();
            let r = &v["data"][0];
            let was = (t.st().status, t.st().preset_now);
            assert_eq!(v["data"].as_array().unwrap().len(), 1, "{v}");
            assert_eq!((r["id"].as_str(), r["context_length"].as_u64(), r["max_model_len"].as_u64(), r["meta"]["n_ctx"].as_u64()), (Some(id), Some(ctx), Some(ctx), Some(ctx)), "{was:?}");
            assert_eq!((t.st().share.model.as_str(), t.st().share.context), (id, ctx), "{was:?}");
        };
        // Qwen: the size picked, also one picked while it's stopped
        let first = t.st().ctx_sel;
        told(&mut t, ports[0], QWEN, first);
        t.cmd(Cmd::SetCtx { ctx: 65536 });
        told(&mut t, ports[0], QWEN, 65536);
        std::fs::write(home.join("behave"), "load=1.5").unwrap();
        t.cmd(Cmd::StartModel);
        t.until("loading", |t| t.st().status == Status::Loading);
        told(&mut t, ports[0], QWEN, 65536);
        t.ready("Qwen4");
        told(&mut t, ports[0], QWEN, 65536);
        t.stop();
        // Glimmer, stopped: each preset's (Automatic's two choices have the same), not Qwen's
        t.cmd(Cmd::SelectProfile { idx: 1 });
        for (preset, ctx) in [("", 262144), ("safe", 32768), ("low", 262144), ("", 262144)] {
            t.cmd(Cmd::SetPreset { id: "glimmer".into(), preset: preset.into() });
            told(&mut t, ports[1], GLIMMER, ctx);
        }
        // Automatic, which goes on in Low memory: the same all along
        std::fs::write(home.join("behave"), "load=1 oom=fast").unwrap();
        t.cmd(Cmd::StartModel);
        t.until("loading", |t| t.st().status == Status::Loading);
        told(&mut t, ports[1], GLIMMER, 262144);
        t.ready("Glimmer");
        assert_eq!(starts(home), ["basalt", "glimmer 262144 7", "glimmer 262144 0"]);
        told(&mut t, ports[1], GLIMMER, 262144);
        // it answers nobody while it reads: it's told all the same
        let asks = std::thread::spawn({
            let at = ports[1];
            move || Command::new("curl").args(["-sN", "-H", &format!("Authorization: Bearer {KEY}"), "-d", r#"{"stream":true,"messages":[{"role":"user","content":"[[read]]"}]}"#]).arg(format!("http://127.0.0.1:{at}/v1/chat/completions")).output().unwrap()
        });
        t.until("the request", |_| !lines(home, "requests.jsonl").is_empty());
        told(&mut t, ports[1], GLIMMER, 262144);
        asks.join().unwrap();
        t.stop();
        // failed: what it would start with
        std::fs::write(home.join("behave"), "load=0.2 oom=all").unwrap();
        t.cmd(Cmd::StartModel);
        t.until("failed", |t| t.st().status == Status::Crashed);
        told(&mut t, ports[1], GLIMMER, 262144);
        // asking never started it
        assert_eq!(starts(home).len(), 5);
        // one started by hand with a size of its own: that one, from its command line while it loads or
        // reads, not the setting's nor a preset's
        for (i, id, script, load) in [(0, QWEN, "start-server.sh", "load=3"), (1, GLIMMER, "glimmer-exl3-cpp/start-glimmer.sh", "load=3")] {
            t.cmd(Cmd::SelectProfile { idx: i });
            std::fs::write(home.join("behave"), load).unwrap();
            let mut c = Command::new(home.join("local-llm").join(script)).env("PORT", ports[i].to_string()).env("CTX", "98304").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            t.until("seen loading", |t| t.st().status == Status::Loading);
            told(&mut t, ports[i], id, 98304);
            t.until("ready", |t| t.st().status == Status::Ready);
            told(&mut t, ports[i], id, 98304);
            c.kill().unwrap();
            c.wait().unwrap();
            t.until("gone", |t| !t.st().status.running());
            told(&mut t, ports[i], id, if i == 0 { 65536 } else { 262144 });
        }
        // llama.cpp may give less than it's asked for: said once it's up, and not before
        let mut p = t.core.profiles().0;
        p.truncate(1);
        (p[0].use_script, p[0].model) = (false, "x.gguf".into());
        t.core.set_profiles(p, 0).unwrap();
        t.until("the change", |t| t.st().share.model == "x.gguf");
        assert_eq!(t.st().share.context, 0);
        t.cmd(Cmd::SetSetting { key: "share".into(), value: false.into() });
        t.settle(100);
        assert_eq!((t.st().share.model.as_str(), t.st().share.context), ("", 0));
    });
}

/// Chat on a model elsewhere, Code on one here: a change of the Code screen's pick changes the local
/// model that runs, never two at once.
#[test]
fn the_code_screens_local_model_takes_turns_too() {
    alone("the_code_screens_local_model_takes_turns_too", |home| {
        let local = |t: &T| t.st().local.map(|l| l.status);
        let far = ModelProfile { id: "far".into(), name: "Far".into(), is_remote: true, base_url: "http://127.0.0.1:9/v1".into(), model: "x".into(), ..Default::default() };
        let s = Settings { profiles: vec![far, basalt(), ModelProfile { port: port(), ..glimmer::profile() }], code_build_model: Some("qwen".into()), idle_unload_mins: 0, ..Default::default() };
        let mut t = T::with(s);
        t.cmd(Cmd::StartModel);
        t.until("Qwen4", |t| local(t) == Some(Status::Ready));
        assert_eq!(starts(home), ["basalt"]);
        t.core.set_code_models(None, Some("glimmer".into()));
        t.until("Glimmer", |t| { t.cmd(Cmd::StartModel); starts(home).len() == 2 && local(t) == Some(Status::Ready) });
        assert_eq!(starts(home), ["basalt", "glimmer 262144 7"]);
        t.cmd(Cmd::StopModel);
        t.until("the stop", |t| local(t) == Some(Status::Stopped));
    });
}

/// Chat is with a company's model and Code's own runs here: the other local one, picked in the list, is
/// Chat's from then on, asked about or not.
#[test]
fn a_local_model_picked_over_the_code_screens_one_is_chats() {
    alone("a_local_model_picked_over_the_code_screens_one_is_chats", |home| {
        let far = ModelProfile { id: "far".into(), name: "Far".into(), is_remote: true, base_url: "http://127.0.0.1:9/v1".into(), model: "x".into(), ..Default::default() };
        let s = Settings { profiles: vec![far, basalt(), ModelProfile { port: port(), ..glimmer::profile() }], code_build_model: Some("qwen".into()), idle_unload_mins: 0, ..Default::default() };
        let mut t = T::with(s);
        let local = |t: &T| t.st().local.map(|l| (l.id, l.status));
        t.cmd(Cmd::StartModel);
        t.until("Qwen4", |t| local(t) == Some(("qwen".into(), Status::Ready)));
        t.cmd(Cmd::SelectProfile { idx: 2 });
        t.until("Glimmer", |t| local(t) == Some(("glimmer".into(), Status::Ready)));
        assert_eq!((t.st().profile.as_str(), t.st().active_profile), (glimmer::NAME, 2));
        // back to the company's: the one here has nothing to do and is stopped by hand first
        t.stop();
        t.cmd(Cmd::SelectProfile { idx: 0 });
        t.cmd(Cmd::StartModel);
        t.until("Qwen4 again", |t| local(t) == Some(("qwen".into(), Status::Ready)));
        t.core.agent.set(true, true);
        t.cmd(Cmd::SelectProfile { idx: 2 });
        assert_eq!((t.asked().len(), t.st().active_profile), (1, 0));
        t.cmd(Cmd::SwitchModel { id: "glimmer".into() });
        t.until("Glimmer again", |t| local(t) == Some(("glimmer".into(), Status::Ready)));
        assert_eq!(t.st().active_profile, 2);
        assert_eq!(starts(home), ["basalt", "glimmer 262144 7", "basalt", "glimmer 262144 7"]);
        t.stop();
    });
}

/// A settings file with Glimmer's parts in it is an ordinary one: nothing an older LocalLM can't read.
#[test]
fn new_settings_have_only_plain_additions() {
    alone("new_settings_have_only_plain_additions", |home| {
        let mut t = T::with(Settings { profiles: vec![basalt(), glimmer::profile()], idle_unload_mins: 0, ..Default::default() });
        t.cmd(Cmd::SetPreset { id: "glimmer".into(), preset: "low".into() });
        t.settle(100);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(home.join("local-llm/panel-state.json")).unwrap()).unwrap();
        let g = &v["profiles"][1];
        assert_eq!((g["preset"].as_str(), g["is_remote"].as_bool(), g["use_script"].as_bool(), g["port"].as_u64()), (Some("low"), Some(false), Some(false), Some(8099)));
        assert_eq!(v["profiles"][0].get("preset"), None, "{v}");
        assert!(!v.to_string().contains(KEY));
    });
}

/// While it reads a long prompt it answers nobody: that isn't "loading" (the agent's task would end).
#[test]
fn busy_is_not_loading() {
    alone("busy_is_not_loading", |home| {
        let mut t = T::new();
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        let from = t.evs.len();
        t.send("[[read]]");
        t.until("the reply", |t| t.evs.iter().any(|e| matches!(e, Ev::Chat { chat } if chat.messages.last().is_some_and(|m| m.content.contains("Hello there.")))));
        t.settle(300);
        assert!(!lines(home, "requests.jsonl").is_empty());
        assert!(t.evs[from..].iter().all(|e| !matches!(e, Ev::State(s) if s.status != Status::Ready)), "it was said to be loading");
        t.stop();
        assert_eq!(t.st().status, Status::Stopped);
    });
}

/// Think Off: the scrap of a thought Glimmer can't leave out isn't shown, live or later, unless it's
/// all there is.
#[test]
fn with_think_off_its_scrap_of_a_thought_stays_away() {
    alone("with_think_off_its_scrap_of_a_thought_stays_away", |_| {
        let mut t = T::new();
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        let last = |t: &T| t.evs.iter().rev().find_map(|e| if let Ev::Chat { chat } = e { chat.messages.last().filter(|m| m.role == "assistant").cloned() } else { None });
        let thought = |t: &T, from: usize| t.evs[from..].iter().any(|e| matches!(e, Ev::Delta { reasoning, .. } if !reasoning.is_empty()));
        t.cmd(Cmd::SetSetting { key: "thinking".into(), value: false.into() });
        let from = t.evs.len();
        t.send("Hello");
        t.ended();
        let m = last(&t).unwrap();
        assert_eq!((m.content.as_str(), m.reasoning.as_str(), m.think_secs, m.error), ("Hello there.", "", None, None));
        assert!(!thought(&t, from), "it showed while it came");
        // nothing but the thought: it's shown, and said
        t.send("[[only thinks]] Hello");
        t.ended();
        let m = last(&t).unwrap();
        assert_eq!((m.content.as_str(), m.reasoning.as_str()), ("", "Hm."));
        assert!(m.error.unwrap().contains("only thought"));
        // Think on: as ever
        t.cmd(Cmd::SetSetting { key: "thinking".into(), value: true.into() });
        t.send("Hello again");
        t.ended();
        assert_eq!(last(&t).unwrap().reasoning, "Hm.");
        t.stop();
    });
}

/// Each reply keeps the name of the model that wrote it: in the file, after a switch, for each
/// version, and in an export.
#[test]
fn a_reply_keeps_the_name_of_its_model() {
    alone("a_reply_keeps_the_name_of_its_model", |home| {
        let mut t = T::new();
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        t.send("Hello");
        t.ended();
        let id = t.evs.iter().rev().find_map(|e| if let Ev::Created { id } = e { Some(id.clone()) } else { None }).unwrap();
        t.stop();
        t.cmd(Cmd::SelectProfile { idx: 0 });
        t.cmd(Cmd::StartModel);
        t.ready("Qwen4");
        t.cmd(Cmd::Retry { chat_id: id.clone(), idx: 1 });
        t.ended();
        t.settle(300);
        let file = home.join(format!("local-llm/chats/{id}.json"));
        let c: llm_panel_engine::store::Chat = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let mut names: Vec<&str> = c.messages.iter().chain(c.messages.iter().flat_map(|m| m.siblings.iter().flatten())).filter(|m| m.role == "assistant").map(|m| m.by()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names, ["Glimmer", "Qwen4"], "{}", std::fs::read_to_string(&file).unwrap());
        assert!(c.messages.iter().all(|m| m.role == "assistant" || m.model.is_empty()));
        // a chat from before says no name, and its file gets none
        let old: llm_panel_engine::store::Message = serde_json::from_str(r#"{"role":"assistant","content":"Hi"}"#).unwrap();
        assert_eq!(old.by(), "Assistant");
        assert!(!serde_json::to_string(&old).unwrap().contains("model"));
        t.stop();
    });
}

/// The pictures (their addresses) of the last request the engine got.
fn last_pictures(home: &Path) -> Vec<String> {
    let r = lines(home, "requests.jsonl");
    let parts = r.last().unwrap()["body"]["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_array()).flatten();
    parts.filter_map(|p| p["image_url"]["url"].as_str()).map(String::from).collect()
}

fn read_picture(url: &str) -> (u32, u32, String) {
    use base64::Engine as _;
    let (head, data) = url.split_once(',').unwrap();
    let img = image::load_from_memory(&base64::engine::general_purpose::STANDARD.decode(data).unwrap()).unwrap();
    (img.width(), img.height(), head.to_string())
}

fn drawn(w: u32, h: u32) -> image::DynamicImage {
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, ((x / 9 + y / 9) % 2 * 200) as u8])))
}

fn png(w: u32, h: u32) -> String {
    use base64::Engine as _;
    let mut b = std::io::Cursor::new(Vec::new());
    drawn(w, h).write_to(&mut b, image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(b.into_inner()))
}

fn chat_picture(w: u32, h: u32) -> Attachment {
    store::image_attachment(drawn(w, h), "p.png".into()).unwrap()
}

/// A request through the share switch: the whole answer.
fn from_a_device(home: &Path, at: &str, key: &str, body: &str) -> String {
    std::fs::write(home.join("body.json"), body).unwrap();
    let mut c = Command::new("curl");
    c.args(["-si", "--noproxy", "*", "-H", &format!("Authorization: Bearer {key}"), "-H", "Content-Type: application/json", "-H", "Expect:", "--data-binary"]).arg(format!("@{}", home.join("body.json").display()));
    String::from_utf8_lossy(&c.arg(format!("http://{at}/v1/chat/completions")).output().unwrap().stdout).into_owned()
}

/// Chat's and another device's pictures are within Glimmer's limit when it gets them, the same ones
/// each time; the other model's are as they were sent.
#[test]
fn pictures_are_made_to_fit_glimmer() {
    alone("pictures_are_made_to_fit_glimmer", |home| {
        std::fs::write(home.join("behave"), "pictures=1200").unwrap();
        let mut t = T::new();
        t.cmd(Cmd::SetSetting { key: "auto_title".into(), value: false.into() });
        t.core.share_stand_in(Some("127.0.0.11".parse().unwrap()), None);
        t.cmd(Cmd::SetSetting { key: "share".into(), value: true.into() });
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        // Chat: a square one of its largest size, and one that fits already
        let (large, small) = (chat_picture(1280, 1280), chat_picture(800, 600));
        t.cmd(Cmd::NewChat);
        let id = t.evs.iter().rev().find_map(|e| if let Ev::Created { id } = e { Some(id.clone()) } else { None }).unwrap();
        t.core.send_with(ME, id.clone(), "What is this?".into(), vec![large.clone(), small.clone()], None);
        t.ended();
        let first = last_pictures(home);
        assert_eq!(read_picture(&first[0]), (34 * 28, 34 * 28, "data:image/jpeg;base64".into()));
        assert_eq!(first[1], format!("data:image/jpeg;base64,{}", small.data));
        t.core.send_with(ME, id.clone(), "And now?".into(), vec![], None);
        t.ended();
        assert_eq!(last_pictures(home), first, "the picture changed on its second way");
        // the summary's request has the same ones
        t.cmd(Cmd::Compact { chat_id: id.clone() });
        t.until("the summary", |t| lines(home, "requests.jsonl").len() == 3 && t.core.compacting_chat().is_none());
        assert_eq!(last_pictures(home), first);
        // what's kept is the picture as it was attached
        let c: store::Chat = serde_json::from_str(&std::fs::read_to_string(home.join(format!("local-llm/chats/{id}.json"))).unwrap()).unwrap();
        assert!(c.messages.iter().flat_map(|m| &m.attachments).any(|a| a.data == large.data));

        // another device: in a message and in a tool's result, wide and tall; the rest of the request
        // stays letter for letter
        let (key, port) = (t.core.share_key(false).unwrap(), t.core.profiles().0[1].port);
        let at = format!("127.0.0.11:{port}");
        t.until("the address", |_| std::net::TcpStream::connect(&at).is_ok());
        let (wide, tall, fits) = (png(2560, 1440), png(1290, 2796), png(640, 480));
        let body = format!(
            r#"{{"tools":[{{"type":"function","function":{{"name":"z","description":"a","parameters":{{"type":"object","properties":{{"z":{{}},"a":{{}}}}}}}}}}],"messages":[{{"role":"user","content":[{{"type":"text","text":"hi"}},{{"type":"image_url","image_url":{{"url":"{wide}"}}}}]}},{{"role":"tool","tool_call_id":"c","content":[{{"type":"image_url","image_url":{{"url":"{tall}"}}}},{{"type":"image_url","image_url":{{"url":"{fits}"}}}}]}}]}}"#
        );
        for _ in 0..2 {
            let a = from_a_device(home, &at, &key, &body);
            assert!(a.starts_with("HTTP/1.1 200") && a.contains("A short answer"), "{a}");
        }
        let r = lines(home, "requests.jsonl");
        assert_eq!(r[r.len() - 2]["body"], r[r.len() - 1]["body"]);
        let got = last_pictures(home);
        assert_eq!(read_picture(&got[0]), (46 * 28, 26 * 28, "data:image/png;base64".into()));
        assert_eq!(read_picture(&got[1]), (23 * 28, 50 * 28, "data:image/png;base64".into()));
        assert_eq!(got[2], fits);
        // a file of a few bytes that unfolds to gigabytes, and one that can't be read
        let mut huge = png(1, 1).into_bytes();
        let ihdr = {
            use base64::Engine as _;
            let mut b = base64::engine::general_purpose::STANDARD.decode(&huge[22..]).unwrap();
            b[16..24].copy_from_slice(&[0, 0, 0x9c, 0x40, 0, 0, 0x9c, 0x40]);
            let crc = !b[12..29].iter().fold(!0u32, |c, x| (0..8).fold(c ^ *x as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
            b[29..33].copy_from_slice(&crc.to_be_bytes());
            base64::engine::general_purpose::STANDARD.encode(b)
        };
        huge.truncate(22);
        let one = |u: &str| format!(r#"{{"messages":[{{"role":"user","content":[{{"type":"image_url","image_url":{{"url":"{u}"}}}}]}}]}}"#);
        let n = lines(home, "requests.jsonl").len();
        let a = from_a_device(home, &at, &key, &one(&(String::from_utf8(huge).unwrap() + &ihdr)));
        assert!(a.starts_with("HTTP/1.1 400") && a.contains("40000 x 40000 pixels"), "{a}");
        assert_eq!(lines(home, "requests.jsonl").len(), n);
        t.stop();

        // the other model gets them as they are
        t.cmd(Cmd::SelectProfile { idx: 0 });
        t.cmd(Cmd::StartModel);
        t.ready("Qwen4");
        t.core.send_with(ME, id, "Once more".into(), vec![], None);
        t.ended();
        let got = last_pictures(home);
        assert!(got.is_empty() || got[0] == format!("data:image/jpeg;base64,{}", large.data));
        t.cmd(Cmd::NewChat);
        let id = t.evs.iter().rev().find_map(|e| if let Ev::Created { id } = e { Some(id.clone()) } else { None }).unwrap();
        t.core.send_with(ME, id, "Look".into(), vec![large.clone()], None);
        t.ended();
        assert_eq!(last_pictures(home), [format!("data:image/jpeg;base64,{}", large.data)]);
        let at = format!("127.0.0.11:{}", t.core.profiles().0[0].port);
        t.until("the address", |_| std::net::TcpStream::connect(&at).is_ok());
        assert!(from_a_device(home, &at, &key, &body).starts_with("HTTP/1.1 200"));
        assert_eq!(last_pictures(home), [wide, tall, fits]);
        t.stop();
    });
}

/// One the card has no room for all the same: said in words, and to another device as an error its
/// program doesn't try again. Any other failure stays what it is, and the log has them all.
#[test]
fn a_picture_that_does_not_fit_is_said() {
    alone("a_picture_that_does_not_fit_is_said", |home| {
        std::fs::write(home.join("behave"), "pictures=300").unwrap();
        let mut t = T::new();
        t.core.share_stand_in(Some("127.0.0.12".parse().unwrap()), None);
        t.cmd(Cmd::SetSetting { key: "share".into(), value: true.into() });
        t.cmd(Cmd::SelectProfile { idx: 1 });
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        let ask = |t: &mut T| {
            t.cmd(Cmd::NewChat);
            let id = t.evs.iter().rev().find_map(|e| if let Ev::Created { id } = e { Some(id.clone()) } else { None }).unwrap();
            t.core.send_with(ME, id, "What is this?".into(), vec![chat_picture(1200, 900)], None);
            t.ended();
            t.evs.iter().rev().find_map(|e| if let Ev::Chat { chat } = e { chat.messages.last().and_then(|m| m.error.clone()) } else { None }).unwrap_or_default()
        };
        let said = ask(&mut t);
        println!("{said}");
        assert!(said.contains("This picture needs more memory on the graphics card than Glimmer has left.") && said.contains("Low memory") && !said.contains("500"), "{said}");
        assert_eq!(lines(home, "requests.jsonl").len(), 1);
        let (key, port) = (t.core.share_key(false).unwrap(), t.core.profiles().0[1].port);
        let at = format!("127.0.0.12:{port}");
        t.until("the address", |_| std::net::TcpStream::connect(&at).is_ok());
        for stream in ["true", "false"] {
            let body = format!(r#"{{"stream":{stream},"messages":[{{"role":"user","content":[{{"type":"image_url","image_url":{{"url":"{}"}}}}]}}]}}"#, png(1200, 900));
            let a = from_a_device(home, &at, &key, &body);
            assert!(a.starts_with("HTTP/1.1 400") && a.contains("X-Should-Retry: false") && a.contains("invalid_request_error") && a.contains("This picture needs more memory"), "{a}");
        }
        let log = || std::fs::read_to_string(home.join("local-llm/server.log")).unwrap();
        assert_eq!(log().matches("OutOfMemoryError: CUDA").count(), 3);
        t.stop();
        // another failure, with a picture in the request
        std::fs::write(home.join("behave"), "pictures=broken").unwrap();
        t.cmd(Cmd::StartModel);
        t.ready("Glimmer");
        let said = ask(&mut t);
        assert!(said.contains("HTTP 500: Internal Server Error"), "{said}");
        t.until("the address", |_| std::net::TcpStream::connect(&at).is_ok());
        let a = from_a_device(home, &at, &key, &format!(r#"{{"messages":[{{"role":"user","content":[{{"type":"image_url","image_url":{{"url":"{}"}}}}]}}]}}"#, png(300, 200)));
        assert!(a.starts_with("HTTP/1.1 500") && a.ends_with("Internal Server Error"), "{a}");
        // and none at all without one
        assert!(from_a_device(home, &at, &key, r#"{"messages":[{"role":"user","content":"hi"}]}"#).starts_with("HTTP/1.1 200"));
        t.stop();
    });
}
