//! The Code screen's dsh engine against the real dsh, in a network jail with a scripted model
//! (`tests/dsh/fake_llm.py`): each way the agent can leave a server running, the list, Stop,
//! leaving the screen, quitting and a crash.
//!
//! Run by `tests/dsh/run-engine-tests.sh`, which builds this program, then runs it inside
//! `tests/dsh/netjail.py` (no network but the jail's own loopback, the scripted model on
//! 127.0.0.1:18080, dsh's install read-only) under a fake HOME. Without
//! `LLM_PANEL_DSH_ENGINE_TEST=1` every test says "left out" and passes.
use llm_panel_engine::dsh::client::Client;
use llm_panel_engine::dsh::procs::{Kind, Row, Status};
use llm_panel_engine::dsh::run::Config;
use llm_panel_engine::dsh::watch::{DshState, Engine, Setup};
use llm_panel_engine::platform;
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::store::ModelProfile;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn enabled(test: &str) -> bool {
    let on = std::env::var("LLM_PANEL_DSH_ENGINE_TEST").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("{test}: left out (set LLM_PANEL_DSH_ENGINE_TEST=1 and run tests/dsh/run-engine-tests.sh)");
    }
    on
}

/// dsh's command tool, and what runs the tests' own servers.
const SHELL: &str = if platform::WINDOWS { "pwsh" } else { "bash" };
const PYTHON: &str = if platform::WINDOWS { "python" } else { "/usr/bin/python3" };

fn say(line: &str) {
    eprintln!("[{:>7.1}s] {line}", START.elapsed().as_secs_f64());
}

static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

fn base() -> PathBuf {
    PathBuf::from(std::env::var("HOME").expect("HOME")).join("dsh-engine-test")
}

/// The scripted model as a profile.
fn profile() -> ModelProfile {
    ModelProfile { name: "Scripted".into(), port: 18080, ..Default::default() }
}

fn config(home: &Path) -> Config {
    config_for(&profile(), home)
}

/// The scripted model as a remote profile: dsh's model entry gets no Think levels.
fn remote_profile() -> ModelProfile {
    ModelProfile { name: "Scripted remote".into(), is_remote: true, base_url: "http://127.0.0.1:18080/v1".into(), model: "qwen4-unbound".into(), ..Default::default() }
}

fn config_for(prof: &ModelProfile, home: &Path) -> Config {
    let mut cfg = Config::for_profile(prof, 32768);
    cfg.program = PathBuf::from(std::env::var("LLM_PANEL_DSH_PROGRAM").expect("LLM_PANEL_DSH_PROGRAM"));
    cfg.home = home.to_path_buf();
    cfg.cwd = home.parent().unwrap().to_path_buf();
    // scope mode runs outside the jail: dsh's own HTTP goes to a dead proxy, the loopback exempt
    if let Ok(proxy) = std::env::var("LLM_PANEL_DSH_TEST_PROXY") {
        for k in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "ALL_PROXY"] {
            cfg.env.push((k.to_string(), proxy.clone().into()));
        }
        for k in ["NO_PROXY", "no_proxy"] {
            cfg.env.push((k.to_string(), "127.0.0.1,localhost,::1".into()));
        }
    }
    cfg
}

/// Whether dsh puts its commands in systemd scopes here (the real user manager is reachable).
fn scope_mode() -> bool {
    !platform::WINDOWS && std::env::var_os("LLM_PANEL_DSH_TEST_PROXY").is_some()
}

struct Rig {
    engine: Engine,
    client: Client,
    workspace: String,
    project: PathBuf,
    home: PathBuf,
}

/// An engine with its own `DSH_HOME` and state file, the screen open, dsh ready.
fn rig(name: &str) -> Rig {
    rig_with(name, |_| {})
}

/// `LLM_PANEL_DSH_TEST_KEY=1`: every test runs with an API key saved, so with dsh behind the wall
/// that hides the keys' folder.
fn save_a_key() {
    if std::env::var_os("LLM_PANEL_DSH_TEST_KEY").is_none() {
        return;
    }
    let file = llm_panel_engine::keys::path();
    assert!(in_target(&file), "a fake HOME only");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"version":1,"refs":{"TEST_KEY":"sk-test-secret-suite"}}"#).unwrap();
}

/// The path lies in the build's own folder.
fn in_target(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str() == "target")
}

/// The path lies in this suite's folder.
fn in_our_home(p: &Path) -> bool {
    in_target(p) && p.components().any(|c| c.as_os_str().to_string_lossy().starts_with("dsh-engine-test"))
}

/// dsh runs behind the wall if a key is saved, and only then. (Windows has none: Settings says so.)
fn walled_as_it_should(walled: bool) {
    assert_eq!(walled, llm_panel_engine::keys::any() && !platform::WINDOWS);
}

/// The same, with `tweak` applied to dsh's launch.
fn rig_with(name: &str, tweak: fn(&mut Config)) -> Rig {
    say(&format!("{name}: {}", if scope_mode() { "scope mode (the real user manager)" } else { "in the jail (process groups)" }));
    let dir = base().join(name);
    let home = dir.join("dsh-code");
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("README.md"), "# demo\n").unwrap();
    save_a_key();
    let engine = engine_at_with(&dir, tweak);
    engine.open();
    let ready = wait(60, || matches!(engine.view().dsh, DshState::Ready | DshState::Failed(_)));
    let view = engine.view();
    assert!(ready && view.dsh == DshState::Ready, "dsh didn't start: {:?}", view.dsh);
    walled_as_it_should(view.walled);
    let client = engine.client().expect("a client");
    let workspace = client.workspace(&project).expect("workspace");
    say(&format!("{name}: dsh ready on port {}", view.port));
    Rig { engine, client, workspace, project, home }
}

fn engine_at(dir: &Path) -> Engine {
    engine_at_with(dir, |_| {})
}

fn engine_at_with(dir: &Path, tweak: fn(&mut Config)) -> Engine {
    let home = dir.join("dsh-code");
    let cfg_home = home.clone();
    Engine::new(Setup {
        config: Box::new(move || {
            let mut cfg = config(&cfg_home);
            tweak(&mut cfg);
            Ok(cfg)
        }),
        home,
        state_file: dir.join("code-processes.json"),
        repaint: Repaint::default(),
        mcp: None,
    })
}

impl Rig {
    /// A new session (with `preset`), tracked, sent `text`.
    fn task(&self, preset: Option<&str>, text: &str) -> String {
        let s = self.client.new_session(&self.workspace).expect("session");
        if let Some(p) = preset {
            self.client.set_preset(&s, p).unwrap_or_else(|e| panic!("preset {p}: {e}"));
        }
        self.engine.track(&s, &self.project.to_string_lossy());
        self.client.prompt(&s, text, false).expect("prompt");
        s
    }

    /// Waits for the session's turn to end. (`session/wait` also says "idle" before a turn just
    /// asked for has begun: the turn counts as ended once the person's last message has an answer.)
    fn idle(&self, session: &str) {
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end {
            if let Ok(w) = self.client.wait(session, 5000)
                && w.get("reason").and_then(|r| r.as_str()) == Some("idle")
            {
                if self.answered(session) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        panic!("the session didn't end its turn");
    }

    /// A turn ended after the person's last message in the session (dsh puts it in the session's
    /// inbox first, then into the turn).
    fn answered(&self, session: &str) -> bool {
        let req = serde_json::json!({"request": {"address": {"kind": "session", "sessionId": session}, "maxMessages": 200}});
        let Ok(page) = self.client.call("session/events", req, Duration::from_secs(10)).and_then(llm_panel_engine::dsh::client::inner) else {
            return true;
        };
        let events: Vec<&serde_json::Value> = page["records"].as_array().into_iter().flatten().map(|r| &r["event"]).collect();
        let typed = |e: &serde_json::Value| {
            let user = |m: &serde_json::Value| m.pointer("/source/kind").and_then(|k| k.as_str()) == Some("user");
            (e["type"] == "user/message" && user(&e["data"])) || (e["type"] == "agent/inbox/spliced" && e["data"]["inserted"].as_array().is_some_and(|v| v.iter().any(user)))
        };
        let Some(last) = events.iter().rposition(|e| typed(e)) else {
            return true;
        };
        events[last + 1..].iter().any(|e| e["type"] == "turn/end")
    }

    fn row(&self, secs: u64, pred: impl Fn(&Row) -> bool) -> Option<Row> {
        let mut found = None;
        wait(secs, || {
            found = self.engine.view().rows.into_iter().find(|r| pred(r));
            found.is_some()
        });
        found
    }
}

fn wait(secs: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    ok()
}

fn port_open(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)).is_ok()
}

/// Processes still carrying the marks of `home`'s dsh, or serving on `port` (by command line).
fn left_behind(home: &Path, port: Option<u16>) -> Vec<String> {
    let me = std::process::id() as i32;
    let mut out = Vec::new();
    for f in platform::proc::all_facts() {
        if f.pid == me {
            continue;
        }
        let cmd = platform::proc::cmdline(f.pid).map(|c| String::from_utf8_lossy(&c).replace('\0', " ")).unwrap_or_default();
        let marked = platform::proc::env_values(f.pid, &["LLM_PANEL_DSH_HOME", "DSH_PROFILE_DIR"]).is_some_and(|e| {
            e[0].as_deref().is_some_and(|m| Path::new(m) == home) || e[1].as_deref().is_some_and(|d| Path::new(d).starts_with(home))
        });
        let serving = port.is_some_and(|p| cmd.contains(&format!("http.server {p} ")));
        if marked || serving {
            out.push(format!("{} {}", f.pid, cmd.trim()));
        }
    }
    out
}

/// A row appears for the server on `port`, its time runs, and Stop ends it: the row ends as
/// "stopped" (its clock standing still), the port is free and nothing of it is left; dismissed,
/// it leaves the list.
fn appears_and_stops(rig: &Rig, kind: Kind, port: u16) {
    let row = rig.row(40, |r| r.ports.contains(&port)).unwrap_or_else(|| panic!("no row for port {port}: {:?}", rig.engine.view().rows));
    say(&format!("row: {:?} {:?} {:?} {:?} {}", row.kind, row.label, row.status, row.addresses(), row.project));
    assert_eq!(row.kind, kind, "{row:?}");
    assert_eq!(row.status, Status::Running);
    assert!(row.addresses().contains(&format!("localhost:{port}")));
    assert!(port_open(port));
    let now = llm_panel_engine::dsh::run::now_ms();
    assert!(row.started_ms <= now + 1000 && row.started_ms + 120_000 > now, "start {} vs now {now}", row.started_ms);
    let first = row.elapsed_ms(now);
    std::thread::sleep(Duration::from_millis(1500));
    let again = rig.row(5, |r| r.id == row.id).expect("the row stays");
    assert_eq!(again.started_ms, row.started_ms, "the start time moved");
    assert!(again.elapsed_ms(llm_panel_engine::dsh::run::now_ms()) >= first + 1400, "the time didn't run");

    let t = Instant::now();
    rig.engine.stop(&row.id);
    // "Stopping…" at once (or gone already)
    let mut stopping = Some(Status::Running);
    wait(3, || {
        stopping = rig.engine.view().rows.iter().find(|r| r.id == row.id).map(|r| r.status);
        stopping != Some(Status::Running)
    });
    say(&format!("stop {}: {stopping:?}", row.id));
    assert!(matches!(stopping, Some(Status::Stopping | Status::Stopped)), "{stopping:?}");
    let mut ended = None;
    assert!(
        wait(15, || {
            ended = rig.engine.view().rows.into_iter().find(|r| r.id == row.id && !r.status.live());
            ended.is_some()
        }),
        "the row didn't end: {:?}",
        rig.engine.view().rows
    );
    let ended = ended.unwrap();
    say(&format!("row ended after {:.1}s: {:?}", t.elapsed().as_secs_f64(), ended.status));
    assert_eq!(ended.status, Status::Stopped, "{ended:?}");
    assert!(ended.ended_ms >= ended.started_ms && ended.ports.is_empty(), "{ended:?}");
    let ran = ended.elapsed_ms(llm_panel_engine::dsh::run::now_ms());
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(rig.row(2, |r| r.id == row.id).map(|r| r.elapsed_ms(llm_panel_engine::dsh::run::now_ms())), Some(ran), "an ended row's clock runs on");
    assert!(wait(5, || !port_open(port)), "port {port} still open");
    let left: Vec<String> = left_behind(&rig.home, Some(port)).into_iter().filter(|l| l.contains("http.server")).collect();
    assert!(left.is_empty(), "left behind: {left:?}");
    rig.engine.dismiss(&row.id);
    assert!(wait(5, || !rig.engine.view().rows.iter().any(|r| r.id == row.id)), "dismissed, it stayed");
}

#[test]
fn a_background_command() {
    if !enabled("a_background_command") {
        return;
    }
    let rig = rig("background");
    let s = rig.task(None, "Please run scenario:bgserver port 18801");
    appears_and_stops(&rig, Kind::Background, 18801);
    rig.idle(&s);
}

#[test]
fn a_foreground_command_moved_to_the_background() {
    if !enabled("a_foreground_command_moved_to_the_background") {
        return;
    }
    let rig = rig("promoted");
    let s = rig.task(None, "Please run scenario:slowserver port 18802");
    appears_and_stops(&rig, Kind::Background, 18802);
    rig.idle(&s);
}

#[test]
fn servers_left_by_a_command_in_turbo() {
    if !enabled("servers_left_by_a_command_in_turbo") {
        return;
    }
    let rig = rig("escaped");
    for (scenario, port) in [("ampserver", 18803), ("nohupserver", 18804), ("setsidserver", 18805)] {
        say(&format!("-- {scenario}"));
        let s = rig.task(Some("danger-full-access"), &format!("Please run scenario:{scenario} port {port}"));
        rig.idle(&s);
        appears_and_stops(&rig, Kind::Process, port);
    }
}

#[test]
fn the_sandbox_ends_what_a_command_leaves() {
    if !enabled("the_sandbox_ends_what_a_command_leaves") {
        return;
    }
    let rig = rig("sandboxed");
    let s = rig.task(None, "Please run scenario:setsidserver port 18806");
    rig.idle(&s);
    std::thread::sleep(Duration::from_secs(3));
    assert!(!port_open(18806), "a server outlived the sandbox");
    assert!(rig.engine.view().rows.is_empty(), "{:?}", rig.engine.view().rows);
}

#[test]
fn a_server_in_a_terminal() {
    if !enabled("a_server_in_a_terminal") {
        return;
    }
    let rig = rig("terminal");
    let s = rig.task(None, "Please run scenario:termserver port 18807");
    rig.idle(&s);
    appears_and_stops(&rig, Kind::Terminal, 18807);
    // Stop closed the terminal itself, not just the server in it
    let list = rig.client.call("terminal/list", serde_json::json!({"sessionId": s}), Duration::from_secs(10)).expect("terminal/list");
    let list = list.get("value").cloned().unwrap_or(list);
    let open: Vec<&serde_json::Value> = list.as_array().into_iter().flatten().filter(|t| t.get("state").and_then(|x| x.as_str()) == Some("running")).collect();
    assert!(open.is_empty(), "a terminal is still open: {open:?}");
}

#[test]
fn leaving_with_nothing_running_stops_dsh_and_leaves_nothing() {
    if !enabled("leaving_with_nothing_running_stops_dsh_and_leaves_nothing") {
        return;
    }
    let rig = rig("leave");
    // a process keeps dsh while the screen is left
    let s = rig.task(None, "Please run scenario:bgserver port 18808");
    let row = rig.row(40, |r| r.ports.contains(&18808)).expect("a row");
    rig.idle(&s);
    rig.engine.left();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(rig.engine.view().dsh, DshState::Ready, "dsh stopped while a process ran");
    rig.engine.stop(&row.id);
    assert!(wait(30, || rig.engine.view().dsh == DshState::Off), "dsh didn't stop: {:?}", rig.engine.view());
    let left = left_behind(&rig.home, Some(18808));
    assert!(left.is_empty(), "left behind: {left:?}");
    assert!(!port_open(18808));
    // opening again starts it again; a running task keeps it while the screen is left, and it
    // stops once the task ends
    rig.engine.open();
    assert!(wait(60, || rig.engine.view().dsh == DshState::Ready), "dsh didn't start again");
    let client = rig.engine.client().expect("a client");
    let ws = client.workspace(&rig.project).expect("workspace");
    let s = client.new_session(&ws).expect("session");
    rig.engine.track(&s, &rig.project.to_string_lossy());
    client.prompt(&s, "Please run scenario:loop times 60", false).expect("prompt");
    assert!(wait(10, || rig.engine.view().task_running), "the task never showed as running");
    rig.engine.left();
    std::thread::sleep(Duration::from_millis(1500));
    let v = rig.engine.view();
    assert!(v.dsh == DshState::Ready && v.task_running, "dsh stopped while a task ran: {v:?}");
    assert!(wait(60, || rig.engine.view().dsh == DshState::Off), "dsh didn't stop after the task: {:?}", rig.engine.view());
    let log = std::fs::read_to_string(std::env::var("LLM_PANEL_DSH_LLM_LOG").expect("LLM_PANEL_DSH_LLM_LOG")).unwrap_or_default();
    let done = log.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter_map(|r| r.pointer("/body/messages").and_then(|m| m.as_array()).cloned()).filter(|m| serde_json::to_string(m).unwrap().contains("scenario:loop times 60")).map(|m| m.iter().filter(|x| x.get("role").and_then(|r| r.as_str()) == Some("tool")).count()).max();
    assert_eq!(done, Some(60), "the task didn't run to its end");
    let left = left_behind(&rig.home, None);
    assert!(left.is_empty(), "left behind: {left:?}");
}

#[test]
fn quitting_stops_everything() {
    if !enabled("quitting_stops_everything") {
        return;
    }
    let rig = rig("quit");
    let a = rig.task(None, "Please run scenario:bgserver port 18809");
    let b = rig.task(Some("danger-full-access"), "Please run scenario:setsidserver port 18810");
    rig.idle(&a);
    rig.idle(&b);
    assert!(rig.row(40, |r| r.ports.contains(&18809)).is_some() && rig.row(40, |r| r.ports.contains(&18810)).is_some(), "{:?}", rig.engine.view().rows);
    let view = rig.engine.view();
    assert!(view.stop_all_shown());
    assert_eq!(view.quit_note().as_deref(), Some("2 processes are running; quitting stops them."));
    let t = Instant::now();
    rig.engine.quit(Duration::from_secs(30));
    say(&format!("quit in {:.1}s", t.elapsed().as_secs_f64()));
    let left = left_behind(&rig.home, None);
    assert!(left.is_empty(), "left behind: {left:?}");
    assert!(!port_open(18809) && !port_open(18810));
}

/// The stand-in app `scenario:openapp` opens: a `sleep`, started by GLib's launcher from a desktop
/// file in the test's own HOME, as `xdg-open` starts the user's browser.
const APP: &str = "sleep 613.7";

fn stand_in_app() -> bool {
    if !Path::new("/usr/bin/gio").is_file() {
        eprintln!("left out: no gio here");
        return false;
    }
    let dir = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share/applications");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lp-test-app.desktop"), format!("[Desktop Entry]\nType=Application\nName=Test app\nExec={APP}\n")).unwrap();
    // it must be older than dsh to count as the user's
    std::thread::sleep(Duration::from_millis(1100));
    true
}

/// The stand-in apps of `home`'s dsh that run.
fn apps_open(home: &Path) -> Vec<String> {
    left_behind(home, None).into_iter().filter(|l| l.ends_with(APP)).collect()
}

/// An app the agent opened on the desktop is the user's: Stop all, stopping the command that opened
/// it and quitting leave it, though it carries dsh's marks and started in the command's scope (which
/// dsh ends whole). It's listed, with a Stop of its own, and the agent's own server still ends.
#[test]
fn an_app_opened_on_the_desktop_stays() {
    if !enabled("an_app_opened_on_the_desktop_stays") || !stand_in_app() {
        return;
    }
    let rig = rig("opened");
    let s = rig.task(Some("danger-full-access"), "Please run scenario:openapp");
    rig.idle(&s);
    let app = rig.row(20, |r| r.desktop_app()).unwrap_or_else(|| panic!("the app isn't listed: {:?}", rig.engine.view().rows));
    say(&format!("app: {app:?}"));
    assert!(app.label.contains(APP), "{app:?}");
    // its own Stop ends it
    rig.engine.stop(&app.id);
    assert!(wait(10, || apps_open(&rig.home).is_empty()), "its own Stop left it: {:?}", apps_open(&rig.home));

    let s = rig.task(Some("danger-full-access"), "Please run scenario:openserver port 18811");
    rig.idle(&s);
    assert!(rig.row(40, |r| r.ports.contains(&18811) && r.kind == Kind::Background).is_some(), "{:?}", rig.engine.view().rows);
    let app = rig.row(20, |r| r.desktop_app() && r.status.live()).expect("the second app is listed");
    let counts = rig.engine.view().counts();
    assert_eq!((counts.running, counts.apps), (1, 1), "{:?}", rig.engine.view().rows);
    rig.engine.stop_all();
    assert!(wait(15, || !port_open(18811)), "Stop all left the agent's server");
    std::thread::sleep(Duration::from_secs(2));
    let after_stop = apps_open(&rig.home);
    say(&format!("after Stop all: {after_stop:?}"));
    if scope_mode() {
        assert_eq!(after_stop.len(), 1, "Stop all ended the app");
        assert!(rig.row(5, |r| r.id == app.id && r.status.live()).is_some());
    } else if after_stop.is_empty() {
        // (the same limit as at the end)
        let s = rig.task(Some("danger-full-access"), "Please run scenario:openapp");
        rig.idle(&s);
        assert!(rig.row(20, |r| r.desktop_app() && r.status.live()).is_some());
    }
    rig.engine.quit(Duration::from_secs(30));
    std::thread::sleep(Duration::from_secs(1));
    let left = left_behind(&rig.home, None);
    // (this test's own stand-in: ended here)
    for l in &left {
        if let Some(pid) = l.split(' ').next().and_then(|p| p.parse().ok()).filter(|_| l.ends_with(APP)) {
            platform::proc::signal(pid, platform::Sig::Term);
        }
    }
    // (without a user service manager dsh ends each command's process group whole as it exits, and an
    // app can't be taken out of a group from outside: a limit)
    assert!(left.iter().all(|l| l.ends_with(APP)) && (left.len() == 1 || !scope_mode()), "only the app stays after quitting: {left:?}");
}

#[test]
fn stop_all_stops_every_row() {
    if !enabled("stop_all_stops_every_row") {
        return;
    }
    let rig = rig("stopall");
    let a = rig.task(None, "Please run scenario:bgserver port 18811");
    let b = rig.task(Some("danger-full-access"), "Please run scenario:nohupserver port 18812");
    rig.idle(&a);
    rig.idle(&b);
    assert!(wait(40, || rig.engine.view().rows.len() == 2), "{:?}", rig.engine.view().rows);
    rig.engine.stop_all();
    assert!(wait(20, || rig.engine.view().counts().alive == 0), "{:?}", rig.engine.view().rows);
    assert!(rig.engine.view().rows.iter().all(|r| r.status == Status::Stopped), "{:?}", rig.engine.view().rows);
    assert!(!port_open(18811) && !port_open(18812));
    rig.engine.clear_ended();
    assert!(wait(5, || rig.engine.view().rows.is_empty()), "{:?}", rig.engine.view().rows);
}

/// Rows that end by themselves stay, ended, until they are dismissed: a background command's
/// with its exit code, a loose process's without one (LocalLM isn't its parent). A foreground
/// command leaves none: its tool call's result says how it went. Ended rows keep nothing alive.
#[test]
fn ended_rows_stay_until_dismissed() {
    if !enabled("ended_rows_stay_until_dismissed") {
        return;
    }
    let rig = rig("ended");
    let now = llm_panel_engine::dsh::run::now_ms;
    let ended_of = |id: &str| -> Option<Row> {
        let mut out = None;
        wait(20, || {
            out = rig.engine.view().rows.into_iter().find(|r| r.id == id && !r.status.live());
            out.is_some()
        });
        out
    };
    // a background command that ends by itself, exit code 3
    let s = rig.task(None, "Please run scenario:bgexit secs 3 code 3");
    rig.idle(&s);
    let bg = rig.row(20, |r| r.kind == Kind::Background && r.label.contains("exit 3")).expect("the background command's row");
    let bg_end = ended_of(&bg.id).expect("it didn't end");
    say(&format!("background: {:?} after {} ms", bg_end.status, bg_end.ended_ms - bg_end.started_ms));
    assert_eq!(bg_end.status, Status::Exited(Some(3)));
    assert!((2500..8000).contains(&(bg_end.ended_ms - bg_end.started_ms)), "{bg_end:?}");
    // a foreground command, listed while it ran, leaves no ended row
    let s = rig.task(None, "Please run scenario:sleep secs 5");
    let fg = rig.row(20, |r| r.label.starts_with("sleep 5;"));
    rig.idle(&s);
    std::thread::sleep(Duration::from_secs(4));
    say(&format!("foreground, while it ran: {:?}", fg.as_ref().map(|r| (r.kind, r.status))));
    assert!(!rig.engine.view().rows.iter().any(|r| r.label.starts_with("sleep 5;")), "a foreground command left a row: {:?}", rig.engine.view().rows);
    // a loose process (Turbo) that ends by itself: exited, no code
    let s = rig.task(Some("danger-full-access"), "Please run scenario:loosesleep secs 4");
    rig.idle(&s);
    let loose = rig.row(20, |r| r.kind == Kind::Process && (r.label == "sleep 4" || platform::WINDOWS && r.label.ends_with("-Command sleep 4"))).unwrap_or_else(|| panic!("no row for the loose sleep: {:?}", rig.engine.view().rows));
    let loose_end = ended_of(&loose.id).expect("it didn't end");
    say(&format!("loose: {:?}", loose_end.status));
    assert_eq!(loose_end.status, Status::Exited(None));
    // still listed after a while, standing still, and nothing keeps dsh up
    std::thread::sleep(Duration::from_secs(2));
    let view = rig.engine.view();
    assert_eq!((view.counts().alive, view.counts().ended), (0, 2), "{:?}", view.rows);
    assert!(view.quit_note().is_none() && view.clear_ended_shown());
    assert_eq!(view.rows.iter().find(|r| r.id == bg.id).map(|r| r.elapsed_ms(now())), Some(bg_end.ended_ms - bg_end.started_ms));
    rig.engine.left();
    assert!(wait(30, || rig.engine.view().dsh == DshState::Off), "ended rows kept dsh up");
    rig.engine.dismiss(&bg.id);
    assert!(wait(5, || !rig.engine.view().rows.iter().any(|r| r.id == bg.id)), "dismissed, it stayed");
    assert_eq!(rig.engine.view().rows.len(), 1);
    rig.engine.clear_ended();
    assert!(wait(5, || rig.engine.view().rows.is_empty()), "{:?}", rig.engine.view().rows);
}

/// Run by `a_crash_leaves_rows_from_last_time` in a child process: an engine with a server that
/// left its command (Turbo) and one in the background, then it waits to be killed.
#[test]
#[ignore]
fn crash_child() {
    if std::env::var_os("LLM_PANEL_DSH_CRASH_CHILD").is_none() {
        return;
    }
    let rig = rig("crash");
    let a = rig.task(Some("danger-full-access"), "Please run scenario:setsidserver port 18813");
    let b = rig.task(None, "Please run scenario:bgserver port 18814");
    rig.idle(&a);
    rig.idle(&b);
    let row = rig.row(40, |r| r.ports.contains(&18813)).expect("a row");
    assert!(rig.row(40, |r| r.ports.contains(&18814)).is_some(), "{:?}", rig.engine.view().rows);
    assert!(wait(10, || std::fs::read_to_string(base().join("crash").join("code-processes.json")).unwrap_or_default().contains("18814")));
    let state = std::fs::read_to_string(base().join("crash").join("code-processes.json")).unwrap_or_default();
    let label = serde_json::to_string(&row.label).unwrap();
    assert!(state.contains(label.trim_matches('"')), "the state file doesn't list it: {state}");
    println!("CRASH-CHILD-READY");
    std::thread::sleep(Duration::from_secs(600));
}

/// The panel dies, and dsh with it before its clean-up can run (SIGKILL to both): what still
/// runs is listed "from last time" when the Code screen next opens, and Stop ends it.
#[test]
fn a_crash_leaves_rows_from_last_time() {
    if !enabled("a_crash_leaves_rows_from_last_time") {
        return;
    }
    use std::io::{BufRead, BufReader};
    let me = std::env::current_exe().unwrap();
    let mut child = std::process::Command::new(me)
        .args(["--ignored", "--exact", "crash_child", "--nocapture", "--test-threads=1"])
        .env("LLM_PANEL_DSH_CRASH_CHILD", "1")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    let mut ready = false;
    for line in out.lines().map_while(Result::ok) {
        if line.contains("CRASH-CHILD-READY") {
            ready = true;
            break;
        }
    }
    assert!(ready, "the child didn't get its servers going");
    let home = base().join("crash").join("dsh-code");
    // dsh first, so that its clean-up can't run, then the panel
    let dsh: Vec<i32> = platform::proc::descendants(child.id() as i32)
        .into_iter()
        .map(|(p, _)| p)
        .filter(|&p| {
            let cmd = platform::proc::cmdline(p).map(|c| String::from_utf8_lossy(&c).replace('\0', " ")).unwrap_or_default();
            cmd.contains(" web --patch ") && cmd.contains("dsh-engine-test")
        })
        .collect();
    say(&format!("killing dsh {dsh:?}, then the panel {}", child.id()));
    for p in &dsh {
        platform::proc::signal(*p, platform::Sig::Kill);
    }
    platform::proc::signal(child.id() as i32, platform::Sig::Kill);
    let _ = child.wait();
    std::thread::sleep(Duration::from_secs(2));
    let survived: Vec<u16> = [18813, 18814].into_iter().filter(|&p| port_open(p)).collect();
    say(&format!("still serving: {survived:?}; left: {:?}", left_behind(&home, None).iter().map(|l| l.chars().take(80).collect::<String>()).collect::<Vec<_>>()));
    if platform::WINDOWS {
        // (there all of it is in a job that ends with the panel, so a crash leaves nothing to list)
        assert!(survived.is_empty(), "{survived:?} outlived the panel");
        return;
    }
    assert!(survived.contains(&18813), "the server that left its command didn't outlive the panel (nothing to list)");

    let engine = engine_at(&base().join("crash"));
    engine.open();
    for port in &survived {
        let mut found = None;
        wait(60, || {
            found = engine.view().rows.into_iter().find(|r| r.ports.contains(port));
            found.is_some()
        });
        let row = found.unwrap_or_else(|| panic!("port {port} not listed from last time: {:?}", engine.view()));
        say(&format!("from last time: {:?} {:?} {:?}", row.kind, row.label, row.status));
        assert_eq!((row.kind, row.status), (Kind::Leftover, Status::Running));
        assert!(row.label.contains(&format!("http.server {port}")), "{row:?}");
    }
    let note = engine.view().leftover_note().expect("the note after a crash");
    say(&format!("note: {note}"));
    assert!(note.starts_with("LocalLM didn't shut down cleanly last time, so "), "{note}");
    engine.stop_leftover();
    assert!(wait(20, || engine.view().counts().alive == 0), "{:?}", engine.view().rows);
    assert!(engine.view().rows.iter().all(|r| r.status == Status::Stopped), "{:?}", engine.view().rows);
    assert!(engine.view().leftover_note().is_none());
    engine.clear_ended();
    assert!(wait(5, || engine.view().rows.is_empty()), "{:?}", engine.view().rows);
    for port in &survived {
        assert!(!port_open(*port), "port {port} still open");
    }
    engine.quit(Duration::from_secs(30));
    assert!(left_behind(&home, None).is_empty(), "{:?}", left_behind(&home, None));
}

/// The loop test: the scripted model repeats one failing call (`web_fetch` of a refused address)
/// 12 times. dsh only reminds it (at the 3rd, 5th and 8th identical call) and never stops the
/// turn; `session/cancel` does.
#[test]
fn a_repeated_failing_call_is_only_reminded() {
    if !enabled("a_repeated_failing_call_is_only_reminded") {
        return;
    }
    let log = PathBuf::from(std::env::var("LLM_PANEL_DSH_LLM_LOG").expect("LLM_PANEL_DSH_LLM_LOG"));
    let rig = rig("loop");
    let before = std::fs::read_to_string(&log).unwrap_or_default().lines().count();
    let s = rig.task(None, "Please run scenario:loop times 12");
    rig.idle(&s);
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let requests: Vec<serde_json::Value> = text.lines().skip(before).filter_map(|l| serde_json::from_str(l).ok()).collect();
    let last = requests.iter().rev().find(|r| r.pointer("/body/messages").is_some()).expect("a request");
    let msgs = last.pointer("/body/messages").and_then(|m| m.as_array()).cloned().unwrap_or_default();
    let calls = msgs.iter().filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("tool")).count();
    let all = serde_json::to_string(&msgs).unwrap();
    let reminders = all.matches("You are repeating the exact same tool call").count() + all.matches("Repeated tool call detected").count();
    say(&format!("loop: {calls} tool results, {reminders} reminders, {} requests", requests.len()));
    assert_eq!(calls, 12, "dsh stopped the loop itself");
    assert!(reminders >= 2, "no reminders: {all}");

    // our guard's way out: cancel the turn
    let s = rig.task(None, "Please run scenario:loop times 60");
    std::thread::sleep(Duration::from_secs(3));
    rig.client.cancel(&s).expect("cancel");
    rig.idle(&s);
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let tail: Vec<serde_json::Value> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let last = tail.iter().rev().find(|r| r.pointer("/body/messages").is_some()).expect("a request");
    let n = last.pointer("/body/messages").and_then(|m| m.as_array()).map_or(0, |m| m.iter().filter(|x| x.get("role").and_then(|r| r.as_str()) == Some("tool")).count());
    say(&format!("cancelled after {n} tool results"));
    assert!(n < 60, "the cancel didn't stop the turn");
}

/// The requests the scripted model got since line `from` of its log.
fn requests_since(from: usize) -> Vec<serde_json::Value> {
    let log = std::env::var("LLM_PANEL_DSH_LLM_LOG").expect("LLM_PANEL_DSH_LLM_LOG");
    std::fs::read_to_string(log).unwrap_or_default().lines().skip(from).filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn log_lines() -> usize {
    let log = std::env::var("LLM_PANEL_DSH_LLM_LOG").expect("LLM_PANEL_DSH_LLM_LOG");
    std::fs::read_to_string(log).unwrap_or_default().lines().count()
}

/// The last tool result the model saw in the task that asked for `scenario` (since line `from`).
fn tool_said(from: usize, scenario: &str) -> String {
    requests_since(from)
        .iter()
        .rev()
        .filter(|r| serde_json::to_string(&r["body"]["messages"]).unwrap().contains(scenario))
        .find_map(|r| r["body"]["messages"].as_array().and_then(|m| m.iter().rev().find(|x| x["role"] == "tool").map(|x| x["content"].to_string())))
        .unwrap_or_default()
}

/// How many of the scripted model's /slow fetches since line `from` ran at the same time, at most.
fn most_at_once(from: usize) -> usize {
    let spans: Vec<(f64, f64)> = requests_since(from)
        .iter()
        .filter(|r| r.get("slow").is_some())
        .map(|r| (r["begin"].as_f64().unwrap(), r["end"].as_f64().unwrap()))
        .collect();
    spans.iter().map(|&(b, _)| spans.iter().filter(|&&(b2, e2)| b2 <= b && b < e2).count()).max().unwrap_or(0)
}

/// dsh's settings, read and changed the way its own pages do: each change counts from the next
/// command or step without restarting dsh, lands in the Code screen's own profile, outlives a
/// restart, and Reset takes it back out.
#[test]
fn settings_change_live_and_last() {
    use llm_panel_engine::dsh::settings::{self, ModelChoice, Providers, SaveError, Section, Settings};
    use serde_json::json;
    if !enabled("settings_change_live_and_last") {
        return;
    }
    // a second model on the scripted server, so that a subagent's model shows
    let rig = rig_with("settings", |cfg| {
        // a copy of the first model's entry, Think levels included (dsh gives a subagent its
        // parent's level, and a model without levels refuses it), after that entry
        let model = &mut cfg.patches[0].1;
        let start = model.find("          - id: \"qwen4-unbound\"").expect("the model patch's model");
        let end = model[start..].find("\n\n- id:").expect("the model patch's second entry") + start + 1;
        let entry: String = model[start..end]
            .lines()
            .map(|l| match l.trim_start() {
                t if t.starts_with("- id: ") => "          - id: \"qwen4-other\"\n".to_string(),
                t if t.starts_with("name: ") => "            name: \"Other\"\n".to_string(),
                _ => format!("{l}\n"),
            })
            .collect();
        assert!(entry.contains("reasoningEfforts:"), "{entry}");
        model.insert_str(end, &entry);
    });
    let all = rig.client.call("settings/describe", json!({}), Duration::from_secs(20)).expect("settings/describe");
    std::fs::write(base().join("settings-describe.json"), serde_json::to_string_pretty(&all).unwrap()).unwrap();
    let s = Settings::read(&rig.client).expect("read");
    assert!(s.writable);
    for sec in &s.sections {
        assert!(sec.served, "{:?} isn't served", sec.section);
        for v in &sec.settings {
            say(&format!("{:<10} {:<22} = {:<28} default {:<28} changed {} min {:?} max {:?}", sec.ns, v.field.key, v.value.to_string(), v.default.to_string(), v.changed, v.min, v.max));
        }
    }
    let providers = Providers::read(&rig.client).expect("providers");
    say(&format!("providers: {providers:?}"));
    assert_eq!(providers.fetch.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["http"]);
    // (without the gate's plugin, which adds LocalLM's own: DeepSeek's are off)
    assert!(providers.search.is_empty(), "a search provider is on: {providers:?}");
    let models = ModelChoice::read(&rig.client).expect("models");
    say(&format!("models: {models:?}"));
    assert_eq!(models.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), ["qwen4-unbound", "qwen4-other"]);
    // the list reads as names: each model's own, the id beside it
    assert_eq!(models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Scripted", "Other"]);
    assert!(models.iter().all(|m| m.provider_name == "LocalLM (Scripted)"), "{models:?}");

    // the command time limit, without a restart: a command past it moves to the background
    let shell = s.section(Section::Shell);
    // (dsh's own, for each shell)
    assert_eq!(shell.get("timeoutMs").unwrap().default, json!(if platform::WINDOWS { 120000 } else { 60000 }));
    let shell2 = settings::save(&rig.client, shell, "timeoutMs", &json!(2000), None, None).expect("save");
    let t = shell2.get("timeoutMs").unwrap();
    assert_eq!((t.value.clone(), t.changed), (json!(2000), true));
    assert!(shell2.revision > shell.revision);
    let patch = std::fs::read_to_string(rig.home.join("profiles/web/cordis.patch.yml")).unwrap();
    say(&format!("cordis.patch.yml:\n{patch}"));
    assert_eq!(llm_panel_engine::dsh::home::check(&rig.home), Ok(()));
    assert!(patch.contains(if platform::WINDOWS { "pwsh-sandbox" } else { "bash-sandbox" }) && patch.contains("2000"), "{patch}");
    let from = log_lines();
    let task = rig.task(None, "Please run scenario:sleep secs 5");
    rig.idle(&task);
    let result = serde_json::to_string(&requests_since(from)).unwrap();
    assert!(result.contains("still running after 2000ms"), "the new limit didn't count: {}", &result[result.len().saturating_sub(3000)..]);
    say("a 5 s command moved to the background after 2 s");
    // a stale revision is refused
    assert_eq!(settings::save(&rig.client, shell, "timeoutMs", &json!(3000), None, None), Err(SaveError::Conflict));
    // checked before it's sent
    assert!(matches!(settings::save(&rig.client, &shell2, "timeoutMs", &json!(0), None, None), Err(SaveError::Invalid(_))));
    // dsh's own refusal: a field it doesn't offer
    let odd = rig.client.call("settings/mutate", json!({"ns": "subagent", "ops": [{"op": "set", "path": ["nope"], "value": 1}], "expectedRevision": s.section(Section::Subagents).revision}), Duration::from_secs(20));
    say(&format!("unknown field: {odd:?}"));
    assert!(odd.is_err() || odd.as_ref().is_ok_and(|v| v.get("ok") == Some(&json!(false))), "{odd:?}");
    let shell3 = settings::reset(&rig.client, &shell2, "timeoutMs").expect("reset");
    let t = shell3.get("timeoutMs").unwrap();
    assert_eq!((t.value.clone(), t.changed), (json!(60000), false));

    // tool calls at once: 1, then the default (10)
    let lp = Settings::read(&rig.client).unwrap().section(Section::AgentLoop).clone();
    let lp2 = settings::save(&rig.client, &lp, "maxParallelToolCalls", &json!(1), None, None).expect("save");
    let from = log_lines();
    let task = rig.task(None, "Please run scenario:parallel times 3");
    rig.idle(&task);
    let one = most_at_once(from);
    settings::reset(&rig.client, &lp2, "maxParallelToolCalls").expect("reset");
    let from = log_lines();
    let task = rig.task(None, "Please run scenario:parallel times 3");
    rig.idle(&task);
    let three = most_at_once(from);
    say(&format!("fetches at once: {one} with the limit at 1, {three} at the default"));
    assert_eq!(one, 1);
    assert!(three >= 2, "they never ran together at the default");

    // subagent depth 0 turns subagents off, from the next subagent on
    let delegate = |rig: &Rig| -> String {
        let from = log_lines();
        let task = rig.task(None, "Please run scenario:delegate");
        rig.idle(&task);
        tool_said(from, "scenario:delegate")
    };
    let at_one = delegate(&rig);
    let sub = Settings::read(&rig.client).unwrap().section(Section::Subagents).clone();
    let sub2 = settings::save(&rig.client, &sub, "maxDepth", &json!(0), None, None).expect("save");
    let at_zero = delegate(&rig);
    say(&format!("subagent at depth 1: {}", &at_one[..at_one.len().min(240)]));
    say(&format!("subagent at depth 0: {}", &at_zero[..at_zero.len().min(240)]));
    assert_ne!(at_one, at_zero);
    settings::reset(&rig.client, &sub2, "maxDepth").expect("reset");

    // subagent models, saved together as dsh's own page does, and live: the agent's own list of
    // the models it may give a subagent
    let route = models[1].route();
    let ask = format!("Please run scenario:delegateto provider {} model {}", route["provider"].as_str().unwrap(), route["model"].as_str().unwrap());
    // the model the subagent's own requests named
    let models_said = |rig: &Rig| -> String {
        let from = log_lines();
        let task = rig.task(None, &ask);
        rig.idle(&task);
        let said = tool_said(from, "scenario:delegateto");
        if said.starts_with("\"Error") {
            return format!("refused: {said}");
        }
        let mut model = String::new();
        wait(20, || {
            model = requests_since(from)
                .iter()
                .filter(|r| {
                    let m = serde_json::to_string(&r["body"]["messages"]).unwrap();
                    m.contains("Reply with one short line.") && !m.contains("scenario:")
                })
                .find_map(|r| r["body"]["model"].as_str().map(str::to_string))
                .unwrap_or_default();
            !model.is_empty()
        });
        format!("ran on {model}")
    };
    let off = models_said(&rig);
    let sm = Settings::read(&rig.client).unwrap().section(Section::SubagentModels).clone();
    assert!(matches!(settings::save_models(&rig.client, &sm, true, &[], None, Some(&models)), Err(SaveError::Invalid(_))));
    assert!(matches!(settings::save(&rig.client, &sm, "enabled", &json!(true), None, Some(&models)), Err(SaveError::Invalid(_))), "on with no models");
    let sm2 = settings::save_models(&rig.client, &sm, true, std::slice::from_ref(&route), Some(&route), Some(&models)).expect("save models");
    assert_eq!(sm2.get("enabled").unwrap().value, json!(true));
    assert_eq!(sm2.get("allowedModels").unwrap().value, json!([route.clone()]));
    assert_eq!(sm2.get("defaultModel").unwrap().value, route);
    let on = models_said(&rig);
    say(&format!("a subagent on a chosen model, choice off: {}", &off[..off.len().min(200)]));
    say(&format!("a subagent on a chosen model, choice on: {}", &on[..on.len().min(200)]));
    assert!(off.starts_with("refused: ") && off.contains("not allowed"), "the choice counted while off: {off}");
    assert_eq!(on, "ran on qwen4-other", "the choice didn't count while on");
    // none: the parent agent's model again
    let mut st = settings::save(&rig.client, &sm2, "defaultModel", &serde_json::Value::Null, None, None).expect("none");
    assert_eq!(st.get("defaultModel").unwrap().value, serde_json::Value::Null);
    for k in ["enabled", "allowedModels"] {
        st = settings::reset(&rig.client, &st, k).expect("reset");
    }
    assert!(st.settings.iter().all(|x| !x.changed), "{st:?}");

    // a change outlives a restart of dsh; the owner's own dsh home is never used
    let sub = Settings::read(&rig.client).unwrap().section(Section::Subagents).clone();
    let sub2 = settings::save(&rig.client, &sub, "maxActiveSubagents", &json!(3), None, None).expect("save");
    rig.engine.left();
    assert!(wait(30, || rig.engine.view().dsh == DshState::Off), "dsh didn't stop");
    rig.engine.open();
    assert!(wait(60, || rig.engine.view().dsh == DshState::Ready), "dsh didn't start again");
    let client = rig.engine.client().unwrap();
    let again = Settings::read(&client).unwrap();
    let wide = again.get(Section::Subagents, "maxActiveSubagents").unwrap();
    assert_eq!((wide.value.clone(), wide.changed), (json!(3), true), "the change didn't outlive the restart");
    // dsh counts revisions in memory: they start again at 0 after a restart (a page holding an
    // older one is refused and reads again)
    say(&format!("revision {} before the restart, {} after", sub2.revision, again.section(Section::Subagents).revision));
    let back = settings::reset(&client, again.section(Section::Subagents), "maxActiveSubagents").expect("reset");
    assert!(back.settings.iter().all(|x| !x.changed), "{back:?}");
    let patch = std::fs::read_to_string(rig.home.join("profiles/web/cordis.patch.yml")).unwrap();
    assert!(!patch.lines().any(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty() && l.trim() != "[]"), "Reset left something in the profile: {patch}");
    assert!(!PathBuf::from(std::env::var("HOME").unwrap()).join(".dsh").exists(), "dsh used the home's own ~/.dsh");
}

/// By hand: every frame of `session/follow` for a scripted task, as JSON lines in
/// `$HOME/dsh-engine-test/follow.jsonl` (the shapes the Code screen's backend reads).
#[test]
#[ignore]
fn probe_follow() {
    if !enabled("probe_follow") {
        return;
    }
    let rig = rig("probe");
    let words = std::env::var("LLM_PANEL_DSH_PROBE_WORDS").unwrap_or_else(|_| "Please write a greeting function".into());
    let s = rig.client.new_session(&rig.workspace).expect("session");
    let mux = rig.client.mux().expect("mux");
    let args = serde_json::json!({"request": {"address": {"kind": "session", "sessionId": s}, "activate": true, "assistantStream": true,
        "maxMessages": 500, "turnWindow": {"minMessages": 50, "minTurns": 2}}});
    let (_id, rx) = mux.open("session/follow", args).expect("follow");
    let out = base().join("follow.jsonl");
    let mut f = std::fs::File::create(&out).unwrap();
    use std::io::Write;
    rig.client.prompt(&s, &words, false).expect("prompt");
    let end = Instant::now() + Duration::from_secs(90);
    let mut turn_ended = false;
    while Instant::now() < end {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(llm_panel_engine::dsh::client::StreamMsg::Item(v)) => {
                writeln!(f, "{v}").unwrap();
                if v.pointer("/event/type").and_then(|t| t.as_str()) == Some("turn/end") {
                    turn_ended = true;
                }
            }
            Ok(other) => {
                writeln!(f, "{other:?}").unwrap();
                break;
            }
            Err(_) if turn_ended => break,
            Err(_) => {}
        }
    }
    say(&format!("wrote {}", out.display()));
}

// ======================================================================= the Code screen's backend

mod backend {
    use super::*;
    use llm_panel_engine::code_state::{CodeState, Env};
    use llm_panel_engine::agent::{self, ApprovalMode, Cmd, DownReason, Ev, PermissionDecision, QuestionKind, StopReason};
    use llm_panel_engine::dsh::backend::Dsh;
    use llm_panel_engine::dsh::gate::Gate;
    use llm_panel_engine::dsh::mcp::{Mcp, Panel};
    use llm_panel_engine::plan;
    use std::sync::Arc;

    /// The screen's side: the dsh backend behind `agent::Engine`, as the Code screen runs it.
    pub struct Agent {
        pub watch: Arc<Engine>,
        pub gate: Arc<Gate>,
        pub mcp: Arc<Mcp>,
        pub eng: agent::Engine,
        pub project: PathBuf,
        /// Every event so far, and how far [`Agent::until`] has read.
        pub evs: Vec<Ev>,
        at: usize,
    }

    /// A fresh dsh home and project (README.md, main.py) and the backend started, up to its hello.
    pub fn agent(name: &str) -> Agent {
        agent_with(name, |_| {})
    }

    /// The same, with `after_patch` run on the plugin's folder after each start's patch is written.
    pub fn agent_with(name: &str, after_patch: fn(&Path)) -> Agent {
        let a = start(name, after_patch, false);
        let mut a = a;
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        a
    }

    /// The backend on the scripted model as a remote profile.
    pub fn remote_agent(name: &str) -> Agent {
        let mut a = start(name, |_| {}, true);
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        a
    }

    pub fn start(name: &str, after_patch: fn(&Path), remote: bool) -> Agent {
        start_with(name, after_patch, remote, |_| {})
    }

    /// The same, with `tweak` applied to dsh's launch.
    pub fn start_with(name: &str, after_patch: fn(&Path), remote: bool, tweak: fn(&mut Config)) -> Agent {
        say(&format!("{name}: the backend, {}", if scope_mode() { "scope mode" } else { "in the jail" }));
        crate::save_a_key();
        let dir = base().join(name);
        let home = dir.join("dsh-code");
        let project = dir.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("README.md"), "# demo\n").unwrap();
        std::fs::write(project.join("main.py"), "print(\"hi\")\n").unwrap();
        let gate = Gate::new(&home).expect("gate");
        let g = gate.clone();
        let plugin_dir = home.join("llm-panel-gate");
        let cfg_home = home.clone();
        // LocalLM's own MCP server: this build's llm-panel
        let panel = Panel { program: PathBuf::from(env!("CARGO_BIN_EXE_locallm")), socket: gate.panel_address() };
        let mcp = Arc::new(Mcp::new(&home, Some(panel)));
        let setup = Setup {
            config: Box::new(move || {
                let mut cfg = if remote { config_for(&remote_profile(), &cfg_home) } else { config(&cfg_home) };
                tweak(&mut cfg);
                Ok(cfg)
            }),
            home: home.clone(),
            state_file: dir.join("code-processes.json"),
            repaint: Repaint::default(),
            mcp: None,
        }
        .with_patch(move || {
            let p = g.patch()?;
            after_patch(&plugin_dir);
            Ok(p)
        })
        .with_mcp(mcp.clone());
        let watch = Arc::new(Engine::new(setup));
        let dsh = Dsh::new(watch.clone(), gate.clone(), home.join("approvals.json"), mcp.clone()).by_the_mode();
        let eng = agent::Engine::start(Box::new(dsh), Repaint::default());
        Agent { watch, gate, mcp, eng, project, evs: Vec::new(), at: 0 }
    }

    impl Agent {
        /// The next event `pick` takes, after the last one found; panics after `secs`.
        pub fn until(&mut self, secs: u64, pick: impl Fn(&Ev) -> bool) -> Ev {
            self.until_or(secs, pick).unwrap_or_else(|| panic!("no such event in {secs} s; the last ones: {:#?}", self.evs.iter().rev().take(12).collect::<Vec<_>>()))
        }

        pub fn until_or(&mut self, secs: u64, pick: impl Fn(&Ev) -> bool) -> Option<Ev> {
            let end = Instant::now() + Duration::from_secs(secs);
            loop {
                for e in self.eng.poll() {
                    if std::env::var("LLM_PANEL_DSH_TEST_EVENTS").is_ok_and(|v| !v.is_empty() && v != "0") {
                        say(&format!("ev {}", serde_json::to_string(&e).unwrap_or_default().chars().take(240).collect::<String>()));
                    }
                    self.evs.push(e);
                }
                if let Some(i) = self.evs[self.at..].iter().position(&pick) {
                    self.at += i + 1;
                    return Some(self.evs[self.at - 1].clone());
                }
                if Instant::now() >= end {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        pub fn send(&self, c: Cmd) {
            self.eng.send(c);
        }

        /// A new session in the project, in `mode`.
        pub fn session(&mut self, mode: ApprovalMode) -> String {
            self.send(Cmd::CreateSession { working_dir: Some(self.project.to_string_lossy().into_owned()) });
            let Ev::Attached { session } = self.until(30, |e| matches!(e, Ev::Attached { .. })) else { unreachable!() };
            self.send(Cmd::SetApprovalMode { session_id: session.session_id.clone(), mode });
            session.session_id
        }

        pub fn say_to(&self, sid: &str, text: &str) {
            self.send(Cmd::SendMessage { session_id: sid.into(), content: text.into(), images: vec![] });
        }

        /// The events since `from` (an index into `evs`).
        pub fn since(&self, from: usize) -> &[Ev] {
            &self.evs[from..]
        }

        pub fn turn_done(&mut self, sid: &str, secs: u64) -> Ev {
            let sid = sid.to_string();
            self.until(secs, move |e| matches!(e, Ev::TurnDone { session_id, .. } if *session_id == sid))
        }
    }

    /// What the agent said in `evs`: its streamed text joined (a reply comes in many pieces), and
    /// any text a reply was replaced with.
    pub fn said(evs: &[Ev]) -> String {
        let mut out = String::new();
        for e in evs {
            match e {
                Ev::TextDelta { text, .. } => out.push_str(text),
                Ev::TextReplace { text, .. } => {
                    out.push('\n');
                    out.push_str(text);
                }
                Ev::TextDone { .. } => out.push('\n'),
                _ => {}
            }
        }
        out
    }

    pub fn tool_dones(evs: &[Ev]) -> Vec<(String, Option<String>)> {
        evs.iter().filter_map(|e| if let Ev::ToolDone { name, error, .. } = e { Some((name.clone(), error.clone())) } else { None }).collect()
    }

    pub fn cards(evs: &[Ev]) -> Vec<(String, Option<String>)> {
        evs.iter().filter_map(|e| if let Ev::PermissionRequest { tool_name, reason, .. } = e { Some((tool_name.clone(), reason.clone())) } else { None }).collect()
    }

    /// A whole task in Turbo: the transcript streams (thinking, text, tool rows with
    /// their inputs and results, the context size, the title), the files are written, and the
    /// session lists, reopens and reads back.
    #[test]
    fn a_task_streams_and_reads_back() {
        if !enabled("a_task_streams_and_reads_back") {
            return;
        }
        let mut a = agent("backend-task");
        let sid = a.session(ApprovalMode::Turbo);
        let from = a.evs.len();
        a.say_to(&sid, "Please write a greeting function");
        let done = a.turn_done(&sid, 120);
        assert!(matches!(done, Ev::TurnDone { success: Some(true), .. }), "{done:?}");
        let evs = a.since(from).to_vec();
        let has = |f: &dyn Fn(&Ev) -> bool| evs.iter().any(f);
        assert!(has(&|e| matches!(e, Ev::ReasoningDelta { .. })), "no thinking");
        assert!(said(&evs).contains("look at the project"), "no text: {}", said(&evs));
        assert!(has(&|e| matches!(e, Ev::ToolCall { name, input, .. } if name == "write" && input["file_path"] == "hello.py")), "no write call");
        assert!(has(&|e| matches!(e, Ev::TokenUsage { effective_budget: Some(32768), .. })), "no context size");
        assert!(has(&|e| matches!(e, Ev::SessionRenamed { display_title, .. } if !display_title.is_empty())), "no title");
        let done = tool_dones(&evs);
        say(&format!("tools: {done:?}"));
        assert_eq!(done.iter().map(|d| d.0.as_str()).collect::<Vec<_>>(), [SHELL, "write", "write", "edit", "edit", SHELL]);
        assert!(done.iter().all(|d| d.1.is_none()), "{done:?}");
        assert!(a.project.join("hello.py").is_file() && std::fs::read_to_string(a.project.join("main.py")).unwrap().contains("greet"));
        // every tool row starts, gets its input, runs, ends: in that order
        let order: Vec<&str> = evs
            .iter()
            .filter_map(|e| match e {
                Ev::ToolStart { .. } => Some("start"),
                Ev::ToolCall { .. } => Some("call"),
                Ev::ToolExec { .. } => Some("exec"),
                Ev::ToolDone { .. } => Some("done"),
                _ => None,
            })
            .collect();
        assert_eq!(order.iter().filter(|o| **o == "start").count(), 6, "{order:?}");
        assert_eq!(order.iter().filter(|o| **o == "call").count(), 6, "{order:?}");

        // the transcript reads back: the person, the replies, the tool rows
        a.send(Cmd::GetHistory { session_id: sid.clone() });
        let Ev::History { messages, .. } = a.until(30, |e| matches!(e, Ev::History { .. })) else { unreachable!() };
        let roles: Vec<&str> = messages.iter().map(|m| m.role.as_str()).collect();
        say(&format!("history: {roles:?}"));
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[0].content, "Please write a greeting function");
        assert_eq!(messages.iter().filter(|m| m.role == "user").count(), 1, "dsh's notes leaked into the transcript");
        let tools: Vec<&str> = messages.iter().filter_map(|m| m.tool.as_ref().map(|t| t.name.as_str())).collect();
        assert_eq!(tools, [SHELL, "write", "write", "edit", "edit", SHELL]);
        assert!(messages.iter().any(|m| m.tool.as_ref().is_some_and(|t| t.name == SHELL) && m.content.contains("Hello")), "no command output");
        assert!(messages.last().is_some_and(|m| m.role == "assistant" && m.content.contains("hello.py")));

        // listed with its title and folder; reopened, it reads the same
        a.send(Cmd::ListSessions { limit: Some(50) });
        let Ev::Sessions { sessions } = a.until(30, |e| matches!(e, Ev::Sessions { .. })) else { unreachable!() };
        let me = sessions.iter().find(|s| s.session_id == sid).expect("listed");
        assert!(me.title.as_deref().is_some_and(|t| !t.is_empty()), "{me:?}");
        assert_eq!(me.working_dir.as_deref(), Some(a.project.to_string_lossy().as_ref()));
        a.send(Cmd::DetachSession { session_id: sid.clone() });
        a.send(Cmd::AttachSession { session_id: sid.clone() });
        let Ev::Attached { session } = a.until(30, |e| matches!(e, Ev::Attached { .. })) else { unreachable!() };
        assert_eq!(session.session_id, sid);
        a.send(Cmd::GetHistory { session_id: sid.clone() });
        let Ev::History { messages: again, .. } = a.until(30, |e| matches!(e, Ev::History { .. })) else { unreachable!() };
        assert_eq!(again, messages);
        a.send(Cmd::RuntimeCommand { session_id: sid.clone(), command: "context".into(), args: vec![] });
        let Ev::RuntimeCommandResult { data, .. } = a.until(30, |e| matches!(e, Ev::RuntimeCommandResult { .. })) else { unreachable!() };
        let ctx = agent::read_context(&data);
        assert!(ctx.used.is_some_and(|u| u > 0) && ctx.unfinished.is_empty(), "{data}");
        // a second message in the same session goes on from the first
        let from = a.evs.len();
        a.say_to(&sid, "Thanks, a short answer please");
        a.turn_done(&sid, 60);
        assert!(said(a.since(from)).contains("short answer"), "{}", said(a.since(from)));
    }

    /// Ask: edits and commands ask, "Always allow" covers the rest of the edits, a denied call
    /// tells the model so. Plan: read-only commands run, nothing else does, and no card shows.
    #[test]
    fn approvals_follow_the_modes() {
        if !enabled("approvals_follow_the_modes") {
            return;
        }
        let mut a = agent("backend-modes");
        let sid = a.session(ApprovalMode::Ask);
        let from = a.evs.len();
        a.say_to(&sid, "Please write a greeting function");
        let mut answered = Vec::new();
        loop {
            let s2 = sid.clone();
            let e = a.until(120, move |e| matches!(e, Ev::PermissionRequest { .. }) || matches!(e, Ev::TurnDone { session_id, .. } if *session_id == s2));
            let Ev::PermissionRequest { request_id, tool_name, call_id, reason, input, .. } = e else { break };
            assert!(call_id.is_some() && reason.is_none() && input.is_some(), "{tool_name}");
            let d = match (tool_name.as_str(), answered.len()) {
                (SHELL, 0) => PermissionDecision::Allow,
                ("write", _) => PermissionDecision::AllowAlways,
                _ => PermissionDecision::Deny,
            };
            say(&format!("card: {tool_name} -> {d:?}"));
            answered.push(tool_name);
            a.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id, decision: d });
        }
        assert_eq!(answered, [SHELL, "write", SHELL], "the rule didn't cover the other edits");
        let evs = a.since(from).to_vec();
        assert!(evs.iter().any(|e| matches!(e, Ev::AlwaysRules { rules, .. } if rules == &[agent::AlwaysRule::Edits])));
        let done = tool_dones(&evs);
        assert_eq!(done.last().map(|d| d.1.as_deref()), Some(Some("The user denied this tool call.")), "{done:?}");
        assert!(a.project.join("hello.py").is_file());

        // Plan: the look around runs, the writes and the test run don't, and nothing asks
        let plan = a.session(ApprovalMode::Plan);
        std::fs::remove_file(a.project.join("hello.py")).unwrap();
        let from = a.evs.len();
        a.say_to(&plan, "Please write a greeting function");
        a.turn_done(&plan, 120);
        let evs = a.since(from).to_vec();
        assert!(cards(&evs).is_empty(), "{:?}", cards(&evs));
        let done = tool_dones(&evs);
        say(&format!("plan mode: {done:?}"));
        assert_eq!(done[0], (SHELL.to_string(), None), "the read-only look around was refused");
        assert!(done[1..].iter().all(|d| d.1.as_deref().is_some_and(|e| e.contains("Plan mode"))), "{done:?}");
        assert!(!a.project.join("hello.py").exists());
    }

    /// Review and Turbo still ask about what the guard lists (here a recursive delete outside the
    /// project), with the reason and no Always allow; the sandbox's own escalation asks too.
    #[test]
    fn what_always_asks_still_asks() {
        if !enabled("what_always_asks_still_asks") {
            return;
        }
        let mut a = agent("backend-guard");
        for mode in [ApprovalMode::Turbo, ApprovalMode::Review] {
            let sid = a.session(mode);
            let from = a.evs.len();
            a.say_to(&sid, "Please clear the build cache");
            let mut seen = Vec::new();
            loop {
                let s2 = sid.clone();
                let e = a.until(120, move |e| matches!(e, Ev::PermissionRequest { .. }) || matches!(e, Ev::TurnDone { session_id, .. } if *session_id == s2));
                let Ev::PermissionRequest { request_id, reason, tool_name, .. } = e else { break };
                say(&format!("{}: card {tool_name}: {reason:?}", mode.key()));
                seen.push(reason.clone().unwrap_or_default());
                a.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id, decision: PermissionDecision::Allow });
            }
            assert!(seen.first().is_some_and(|r| r.contains("outside the project") || r.contains("deletes")), "{} {seen:?}", mode.key());
            if mode == ApprovalMode::Review {
                assert!(seen.iter().any(|r| r.contains("beyond the sandbox")), "no escalation card: {seen:?}");
            }
            assert!(said(a.since(from)).contains("Cleared"), "{}", said(a.since(from)));
        }
    }

    /// The gate fails closed: a plugin that doesn't load means no hello, so the engine never says
    /// it's up and dsh is stopped; a gate whose connection goes stops dsh mid-task.
    #[test]
    fn the_gate_fails_closed() {
        if !enabled("the_gate_fails_closed") {
            return;
        }
        // a plugin that throws as dsh loads it
        let mut a = start("backend-broken-gate", |dir| {
            // (as LocalLM's own: dsh isn't started with a plugin somebody changed)
            llm_panel_engine::dsh::home::write(&dir.join("llm-panel-gate.mjs"), b"throw new Error('broken on purpose')\n").unwrap();
        }, false);
        let e = a.until(120, |e| matches!(e, Ev::HelloOk { .. } | Ev::EngineDown { .. }));
        assert!(matches!(&e, Ev::EngineDown { reason: DownReason::Unreachable, message } if message.contains("gate")), "{e:?}");
        assert!(wait(20, || a.watch.view().dsh != DshState::Ready), "dsh kept running without its gate");
        drop(a);

        // the gate's connection goes while a call waits on the user
        let mut a = agent("backend-gate-gone");
        let sid = a.session(ApprovalMode::Ask);
        a.say_to(&sid, "Please write a greeting function");
        a.until(120, |e| matches!(e, Ev::PermissionRequest { .. }));
        let llm_before = log_lines();
        a.gate.close();
        let e = a.until(30, |e| matches!(e, Ev::EngineDown { .. }));
        assert!(matches!(&e, Ev::EngineDown { reason: DownReason::Exited, .. }), "{e:?}");
        assert!(wait(30, || a.watch.view().dsh != DshState::Ready), "dsh kept running without its gate");
        // the waiting command never ran: the model never saw its output
        let after = requests_since(llm_before);
        assert!(!serde_json::to_string(&after).unwrap().contains("README"), "the command ran");
        assert!(!a.project.join("hello.py").exists());
    }

    /// Questions and plans: `ask_user_question` shows a question card and the answer reaches the
    /// model; in Plan mode, `exit_plan_mode` shows the plan, and Build it in Turbo leaves plan mode
    /// and lets the agent build.
    #[test]
    fn questions_and_plans() {
        if !enabled("questions_and_plans") {
            return;
        }
        let mut a = agent("backend-questions");
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Please run scenario:ask");
        let from = a.evs.len();
        let Ev::Question { request_id, kind, options, text, call_id, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        // (it's of the call that asked, so the screen has one row for both)
        let started = a.since(from).iter().find_map(|e| if let Ev::ToolCall { call_id, name, .. } = e && name == "ask_user_question" { Some(call_id.clone()) } else { None });
        assert!(call_id.is_some() && (started.is_none() || started == call_id), "{call_id:?} {started:?}");
        assert_eq!((kind, options.as_slice()), (QuestionKind::Ask, ["Rose".to_string(), "Grey".to_string()].as_slice()), "{text}");
        a.send(Cmd::AnswerQuestion { session_id: sid.clone(), request_id, answer: plan::answered("Rose") });
        let from = a.evs.len();
        a.turn_done(&sid, 60);
        assert!(said(a.since(from)).contains("Rose"), "the answer didn't reach the model: {}", said(a.since(from)));

        // a typed answer goes as the "other" answer
        a.say_to(&sid, "Please run scenario:ask again");
        let Ev::Question { request_id, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        a.send(Cmd::AnswerQuestion { session_id: sid.clone(), request_id, answer: plan::answered("Lilac, please") });
        let from = a.evs.len();
        a.turn_done(&sid, 60);
        assert!(said(a.since(from)).contains("Lilac"), "{}", said(a.since(from)));

        // a plan: shown, then built in Turbo
        let p = a.session(ApprovalMode::Plan);
        let from = a.evs.len();
        a.say_to(&p, "Please plan a --name option");
        let Ev::Question { request_id, kind, text, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        assert_eq!(kind, QuestionKind::Plan);
        assert!(text.contains("--name"), "{text}");
        a.send(Cmd::SetApprovalMode { session_id: p.clone(), mode: ApprovalMode::Turbo });
        a.send(Cmd::AnswerQuestion { session_id: p.clone(), request_id, answer: plan::approved(ApprovalMode::Turbo) });
        a.turn_done(&p, 60);
        assert!(said(a.since(from)).contains("Plan approved"), "{}", said(a.since(from)));
        let tools = tool_dones(a.since(from));
        assert!(tools.iter().any(|t| t.0 == "exit_plan_mode" && t.1.is_none()), "{tools:?}");

        // keep planning with feedback: the agent hears it (as the plan call's result)
        let p2 = a.session(ApprovalMode::Plan);
        let from = a.evs.len();
        a.say_to(&p2, "Please plan a --name option");
        let Ev::Question { request_id, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        a.send(Cmd::AnswerQuestion { session_id: p2.clone(), request_id, answer: plan::keep(Some("Call it --who")) });
        a.turn_done(&p2, 60);
        let tools = tool_dones(a.since(from));
        assert!(tools.iter().any(|t| t.0 == "exit_plan_mode" && t.1.as_deref().is_some_and(|e| plan::dsh_sent_back(e) == Some(Some("Call it --who")))), "{tools:?}");

        // Stop while the plan waits: the card's call ends and so does the turn
        let p3 = a.session(ApprovalMode::Plan);
        a.say_to(&p3, "Please plan a --name option");
        a.until(120, |e| matches!(e, Ev::Question { .. }));
        a.send(Cmd::Cancel { session_id: p3.clone() });
        let done = a.turn_done(&p3, 60);
        assert!(matches!(done, Ev::TurnDone { stop_reason: Some(StopReason::Interrupted), .. }), "{done:?}");
    }

    /// Two questions in one call come one card at a time, and both answers reach the model. Keep
    /// planning with nothing typed ends the turn and leaves the session planning: its next message
    /// gets a plan card again. Leaving Plan between turns leaves dsh's plan mode too.
    #[test]
    fn several_questions_and_planning_on() {
        if !enabled("several_questions_and_planning_on") {
            return;
        }
        let mut a = agent("backend-planning");
        let sid = a.session(ApprovalMode::Ask);
        let from = a.evs.len();
        a.say_to(&sid, "Please run scenario:asktwo");
        let Ev::Question { request_id, text, options, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        assert!(text.contains("colour") && options == ["Rose", "Grey"], "{text} {options:?}");
        a.send(Cmd::AnswerQuestion { session_id: sid.clone(), request_id: request_id.clone(), answer: plan::answered("Rose") });
        let Ev::Question { request_id: second, text, options, .. } = a.until(30, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        assert!(text.contains("How big") && options == ["Small", "Large"] && second != request_id, "{text} {options:?}");
        a.send(Cmd::AnswerQuestion { session_id: sid.clone(), request_id: second, answer: plan::answered("Large") });
        a.turn_done(&sid, 60);
        let heard = said(a.since(from));
        assert!(heard.contains("Rose") && heard.contains("Large"), "{heard}");
        // the screen reads both answers out of the call
        let mut s = llm_panel_engine::code_state::Step::new("c".into(), "ask_user_question".into());
        for e in a.since(from) {
            match e {
                Ev::ToolCall { name, input, .. } if name == "ask_user_question" => s.input = input.clone(),
                Ev::ToolDone { name, output, .. } if name == "ask_user_question" => s.output = output.clone(),
                _ => {}
            }
        }
        let read = llm_panel_engine::code_state::questions(&s);
        assert_eq!(read.iter().map(|q| q.1.as_deref()).collect::<Vec<_>>(), [Some("Rose"), Some("Large")], "{read:?} {}", s.output);

        // keep planning, nothing typed
        let p = a.session(ApprovalMode::Plan);
        let from = a.evs.len();
        a.say_to(&p, "Please plan a --name option");
        let Ev::Question { request_id, kind, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        assert_eq!(kind, QuestionKind::Plan);
        a.send(Cmd::AnswerQuestion { session_id: p.clone(), request_id, answer: plan::keep(None) });
        let done = a.turn_done(&p, 60);
        say(&format!("kept planning: {done:?}"));
        assert!(!said(a.since(from)).contains("Plan approved"), "{}", said(a.since(from)));
        let given = a.since(from).iter().find_map(|e| if let Ev::ToolDone { name, output, error, .. } = e && name == "exit_plan_mode" { Some(error.clone().unwrap_or_else(|| output.clone())) } else { None });
        assert_eq!(given.as_deref().map(plan::dsh_sent_back), Some(Some(None)), "{given:?}");
        assert!(!a.since(from).iter().any(|e| matches!(e, Ev::Error { .. })), "{:#?}", a.since(from));
        // still planning: the next message gets a plan card again
        a.say_to(&p, "Please plan a --name option");
        let Ev::Question { request_id, kind, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        assert_eq!(kind, QuestionKind::Plan);
        a.send(Cmd::Cancel { session_id: p.clone() });
        a.turn_done(&p, 60);
        let _ = request_id;

        // out of Plan between turns: dsh's plan mode goes too, so no plan card, and edits run in Turbo
        a.send(Cmd::SetApprovalMode { session_id: p.clone(), mode: ApprovalMode::Turbo });
        let from = a.evs.len();
        a.say_to(&p, "Please write a greeting function");
        a.turn_done(&p, 120);
        let evs = a.since(from).to_vec();
        assert!(!evs.iter().any(|e| matches!(e, Ev::Question { .. })), "a plan card after leaving Plan");
        let done = tool_dones(&evs);
        assert!(done.iter().any(|d| d.0 == "write" && d.1.is_none()), "{done:?}");
    }

    /// The Think levels: dsh's catalog lists the local model's own four, each level the screen
    /// sets comes back as the session's, and the model gets it as Chat sends it.
    #[test]
    fn think_levels_reach_the_model() {
        use llm_panel_engine::dsh::client::inner;
        if !enabled("think_levels_reach_the_model") {
            return;
        }
        let mut a = agent("backend-think");
        let c = a.watch.client().expect("client");
        let cat = inner(c.call("models/catalog", serde_json::json!({}), Duration::from_secs(30)).expect("catalog")).expect("catalog");
        let model = cat["groups"].as_array().into_iter().flatten().flat_map(|g| g["models"].as_array().cloned().unwrap_or_default()).find(|m| m["id"] == "qwen4-unbound").expect("the model");
        let efforts: Vec<&str> = model.pointer("/reasoning/efforts").and_then(|e| e.as_array()).into_iter().flatten().filter_map(|e| e["id"].as_str()).collect();
        say(&format!("catalog: {efforts:?}, default {:?}; default route {}", model.pointer("/reasoning/defaultEffort"), cat["default"]));
        assert_eq!(efforts, ["off", "low", "high", "max"]);
        assert_eq!(model.pointer("/reasoning/defaultEffort").and_then(|e| e.as_str()), Some("high"));

        let sid = a.session(ApprovalMode::Turbo);
        for level in ["none", "low", "high", "max", "high"] {
            a.send(Cmd::SetReasoningEffort { session_id: sid.clone(), effort: level.into() });
            let s2 = sid.clone();
            let Ev::ModelInfo { reasoning_effort, model, .. } = a.until(30, move |e| matches!(e, Ev::ModelInfo { session_id, .. } if *session_id == s2)) else { unreachable!() };
            assert_eq!((reasoning_effort.as_deref(), model.as_deref()), (Some(level), Some("qwen4-unbound")));
            let from = log_lines();
            a.say_to(&sid, "Thanks, a short answer please");
            a.turn_done(&sid, 60);
            let sent: Vec<String> = requests_since(from).iter().filter(|r| r.pointer("/body/tools").is_some()).map(|r| r["body"]["reasoning_effort"].to_string()).collect();
            say(&format!("{level}: the model got reasoning_effort {sent:?}"));
            assert!(!sent.is_empty() && sent.iter().all(|e| *e == format!("\"{level}\"")), "{level}: {sent:?}");
        }
    }

    /// A remote profile's model has no Think levels in dsh's catalog: the level the screen sets
    /// comes back as it is, and the model gets none, as in Chat.
    #[test]
    fn a_remote_model_gets_no_think_level() {
        if !enabled("a_remote_model_gets_no_think_level") {
            return;
        }
        let mut a = remote_agent("backend-remote");
        let sid = a.session(ApprovalMode::Turbo);
        a.send(Cmd::SetReasoningEffort { session_id: sid.clone(), effort: "low".into() });
        let Ev::ModelInfo { reasoning_effort, .. } = a.until(30, |e| matches!(e, Ev::ModelInfo { .. })) else { unreachable!() };
        assert_eq!(reasoning_effort.as_deref(), Some("low"));
        let from = log_lines();
        a.say_to(&sid, "Thanks, a short answer please");
        a.turn_done(&sid, 60);
        let reqs: Vec<serde_json::Value> = requests_since(from).into_iter().filter(|r| r.pointer("/body/tools").is_some()).collect();
        assert!(!reqs.is_empty() && reqs.iter().all(|r| r["body"].get("reasoning_effort").is_none()), "{:?}", reqs.iter().map(|r| &r["body"]["reasoning_effort"]).collect::<Vec<_>>());
        assert!(!a.evs.iter().any(|e| matches!(e, Ev::Error { .. })), "{:#?}", a.evs);
    }

    /// The loop guard: the same failing call three times stops the turn and says why.
    #[test]
    fn the_loop_guard_stops_a_stuck_turn() {
        if !enabled("the_loop_guard_stops_a_stuck_turn") {
            return;
        }
        let mut a = agent("backend-loop");
        let sid = a.session(ApprovalMode::Turbo);
        let from = a.evs.len();
        a.say_to(&sid, "Please run scenario:loop times 12");
        let done = a.turn_done(&sid, 120);
        let evs = a.since(from).to_vec();
        let stopped = evs.iter().find_map(|e| if let Ev::TurnStopped { reason: StopReason::Failure, message, .. } = e { Some(message.clone()) } else { None });
        say(&format!("loop: {stopped:?} {done:?}"));
        assert!(stopped.as_deref().is_some_and(|m| m.contains("3 times in a row")), "{evs:#?}");
        let fetches = tool_dones(&evs).iter().filter(|d| d.0 == "web_fetch").count();
        assert!((3..=4).contains(&fetches), "{fetches} fetches");
        assert!(stopped.unwrap().starts_with("Stopped: the web_fetch call failed 3 times"));

        // a call that works in between ends the streak
        let from = a.evs.len();
        a.say_to(&sid, "Please run scenario:flaky");
        let done = a.turn_done(&sid, 120);
        let evs = a.since(from).to_vec();
        assert!(!evs.iter().any(|e| matches!(e, Ev::TurnStopped { .. })), "{evs:#?}");
        assert!(matches!(done, Ev::TurnDone { success: Some(true), .. }), "{done:?}");
        assert_eq!(tool_dones(&evs).iter().filter(|d| d.1.is_some()).count(), 4);
        assert!(said(&evs).contains("Done with the flaky fetches"));
    }

    /// LocalLM's MCP files for one test, in the fake HOME's LocalLM folder: the user's list and
    /// the answers about projects' servers. They go when dropped (the other tests run without).
    struct McpFiles(Vec<PathBuf>);

    impl Drop for McpFiles {
        fn drop(&mut self) {
            for p in &self.0 {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    /// The MCP rows of the Running list (server name, row).
    fn mcp_rows(a: &Agent) -> Vec<(String, Row)> {
        a.watch.view().rows.into_iter().filter_map(|r| r.mcp_server().map(|n| (n.to_string(), r.clone()))).collect()
    }

    /// The calls the echo server answered (its log), from line `from`.
    fn echo_calls(log: &Path, from: usize) -> Vec<serde_json::Value> {
        std::fs::read_to_string(log).unwrap_or_default().lines().skip(from).filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// MCP: the user's servers and a project's allowed one reach dsh's mcp-manager, run in the
    /// project's folder and are listed as processes (not counted as running); their tools ask in
    /// Ask and run in Turbo; Stop turns a server off and dsh doesn't start it again; a session in
    /// another project gets that project's servers only. LocalLM's own server takes the
    /// screenshot tool's calls to the panel (in the jail only, where no desktop can be reached).
    #[test]
    fn mcp_servers_reach_the_agent() {
        if !enabled("mcp_servers_reach_the_agent") {
            return;
        }
        let home = PathBuf::from(std::env::var("HOME").expect("HOME"));
        assert!(
            in_our_home(&home),
            "this test writes LocalLM's MCP files: run it with tests/dsh/run-engine-tests.sh (a fake HOME)"
        );
        let echo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/dsh/mcp_echo.py");
        let dir = base().join("backend-mcp");
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("echo.jsonl");
        let entry = serde_json::json!({"command": PYTHON, "args": ["-I", echo, log]});
        let root = llm_panel_engine::store::root();
        std::fs::create_dir_all(&root).unwrap();
        let _files = McpFiles(vec![root.join("mcp.json"), llm_panel_engine::mcp::answers_path()]);
        let mut quiet = entry.clone();
        quiet["disabled"] = true.into();
        std::fs::write(root.join("mcp.json"), serde_json::json!({"mcpServers": {"echo": entry, "quiet": quiet}}).to_string()).unwrap();

        let mut a = agent("backend-mcp");
        // the project's own server, allowed as the screen's card does it
        std::fs::write(a.project.join(".mcp.json"), serde_json::json!({"mcpServers": {"projecho": entry}}).to_string()).unwrap();
        let (mut answers, _) = llm_panel_engine::mcp::load_answers();
        let st = llm_panel_engine::mcp::ProjectState::load(&a.project, &answers);
        assert_eq!(st.rows.len(), 1, "the project's server");
        for (ps, _) in &st.rows {
            answers.set(&a.project, ps, true);
        }
        llm_panel_engine::mcp::save_answers(&answers).unwrap();

        let sid = a.session(ApprovalMode::Ask);
        let sid2 = sid.clone();
        let ready = a.until(90, move |e| matches!(e, Ev::McpReady { session_id, tool_count: 2, .. } if *session_id == sid2));
        say(&format!("mcp: {ready:?}"));
        let Ev::McpReady { failed_servers, .. } = ready else { unreachable!() };
        assert!(failed_servers.is_empty(), "{failed_servers:?}");
        let given = a.mcp.servers();
        assert_eq!(given.keys().map(String::as_str).collect::<Vec<_>>(), ["echo", "llm_panel", "projecho"]);

        // the Running list: a process row per server, not counted as running
        // (a scan between dsh's probe of a server and its real start lists it as ended for a moment)
        let up = |a: &Agent| {
            let rows = mcp_rows(a);
            rows.len() == 2 && rows.iter().all(|(_, r)| r.status == Status::Running)
        };
        assert!(wait(20, || up(&a)), "{:#?}", a.watch.view().rows);
        for (name, r) in mcp_rows(&a) {
            say(&format!("row {name}: {} {:?} in {}", r.label, r.status, r.project));
            assert_eq!((r.kind, r.status), (Kind::Process, Status::Running), "{r:?}");
            assert!(r.label.contains("mcp_echo.py"), "{r:?}");
            // (Windows doesn't tell a process's folder)
            assert_eq!(Path::new(&r.project), if platform::WINDOWS { Path::new("") } else { a.project.as_path() }, "{r:?}");
        }
        let c = a.watch.view().counts();
        assert_eq!((c.servers, c.alive), (2, 0), "{c:?}");
        assert!(a.watch.view().quit_note().is_none());

        // Ask: the server's tool asks first, then runs in the project's folder
        let from = (a.evs.len(), log_lines(), echo_calls(&log, 0).len());
        a.say_to(&sid, "Please run scenario:mcpcall tool mcp__echo__shout");
        let card = a.until(60, |e| matches!(e, Ev::PermissionRequest { .. }));
        let Ev::PermissionRequest { request_id, tool_name, .. } = card else { unreachable!() };
        assert_eq!(tool_name, "mcp__echo__shout");
        a.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id, decision: PermissionDecision::Allow });
        a.turn_done(&sid, 60);
        let evs = a.since(from.0).to_vec();
        assert!(said(&evs).contains("HELLO FROM DSH (server=echo"), "{}", said(&evs));
        let calls = echo_calls(&log, from.2);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!((calls[0]["server"].as_str(), calls[0]["cwd"].as_str()), (Some("echo"), a.project.to_str()));
        // the model was offered both servers' tools and the screenshot, never ask_user or present_plan
        let offered: Vec<String> = requests_since(from.1)
            .iter()
            .filter_map(|r| r.pointer("/body/tools").and_then(|t| t.as_array()).cloned())
            .flatten()
            .filter_map(|t| t.pointer("/function/name").and_then(|n| n.as_str()).map(String::from))
            .filter(|n| n.starts_with("mcp__"))
            .collect();
        for t in ["mcp__echo__shout", "mcp__projecho__shout", "mcp__llm_panel__screenshot"] {
            assert!(offered.iter().any(|o| o == t), "{t} not offered: {offered:?}");
        }
        assert!(!offered.iter().any(|o| o.contains("ask_user") || o.contains("present_plan") || o.contains("quiet")), "{offered:?}");

        // Turbo: no card
        a.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode: ApprovalMode::Turbo });
        let from = (a.evs.len(), echo_calls(&log, 0).len());
        a.say_to(&sid, "Please run scenario:mcpcall tool mcp__projecho__shout");
        a.turn_done(&sid, 60);
        let evs = a.since(from.0).to_vec();
        assert!(cards(&evs).is_empty(), "{:?}", cards(&evs));
        assert!(said(&evs).contains("HELLO FROM DSH (server=projecho"), "{}", said(&evs));
        assert_eq!(echo_calls(&log, from.1).len(), 1);

        // Stop on the echo row: it ends as stopped, dsh doesn't start it again, its tool fails
        let (_, row) = mcp_rows(&a).into_iter().find(|(n, _)| n == "echo").expect("the echo row");
        // this test's echo server (its log's path is in its command line): only looked at
        let log_s = log.to_string_lossy().into_owned();
        let pids: Vec<i32> = platform::proc::pids()
            .into_iter()
            .filter(|&p| {
                platform::proc::env_value(p, "LLM_PANEL_MCP_SERVER").as_deref() == Some("echo")
                    && platform::proc::cmdline(p).is_some_and(|c| String::from_utf8_lossy(&c).contains(&log_s))
            })
            .collect();
        assert!(!pids.is_empty(), "the echo server's process");
        let at = Instant::now();
        a.watch.stop(&row.id);
        let sid2 = sid.clone();
        a.until(60, move |e| matches!(e, Ev::McpReady { session_id, tool_count: 1, .. } if *session_id == sid2));
        let stopped = wait(30, || a.watch.view().rows.iter().any(|r| r.id == row.id && r.status == Status::Stopped));
        say(&format!("echo stopped in {:.1}s: {stopped}", at.elapsed().as_secs_f64()));
        assert!(stopped, "{:#?}", a.watch.view().rows);
        assert!(pids.iter().all(|p| !platform::proc::alive(*p)), "the server's processes are gone");
        std::thread::sleep(Duration::from_secs(3));
        assert!(!mcp_rows(&a).iter().any(|(n, r)| n == "echo" && r.status.live()), "dsh started it again: {:#?}", a.watch.view().rows);
        let from = (a.evs.len(), echo_calls(&log, 0).len());
        a.say_to(&sid, "Please run scenario:mcpcall tool mcp__echo__shout");
        a.turn_done(&sid, 60);
        let evs = a.since(from.0).to_vec();
        let done = tool_dones(&evs);
        say(&format!("after Stop: {done:?} / {}", said(&evs)));
        assert!(done.iter().any(|d| d.0 == "mcp__echo__shout" && d.1.is_some()) || !said(&evs).contains("HELLO"), "{done:?}");
        assert!(echo_calls(&log, from.1).is_empty(), "the stopped server was called");

        // another project: only its servers (none of its own), so projecho goes, quietly
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        a.send(Cmd::CreateSession { working_dir: Some(other.to_string_lossy().into_owned()) });
        let Ev::Attached { session } = a.until(30, |e| matches!(e, Ev::Attached { .. })) else { unreachable!() };
        let sid3 = session.session_id.clone();
        a.send(Cmd::SetApprovalMode { session_id: sid3.clone(), mode: ApprovalMode::Turbo });
        let s3 = sid3.clone();
        // projecho gone; echo stays stopped (until dsh starts again): no tools
        a.until(90, move |e| matches!(e, Ev::McpReady { session_id, tool_count: 0, .. } if *session_id == s3));
        assert!(a.mcp.servers()["echo"].stopped);
        assert!(!a.mcp.servers().contains_key("projecho"));
        assert!(wait(20, || !mcp_rows(&a).iter().any(|(n, r)| n == "projecho" && r.status.live())), "{:#?}", a.watch.view().rows);
        assert!(!a.watch.view().rows.iter().any(|r| r.mcp_server() == Some("projecho") && !r.status.live()), "a server closed for another project isn't an end to show");
        let from = (a.evs.len(), echo_calls(&log, 0).len());
        a.say_to(&sid3, "Please run scenario:mcpcall tool mcp__projecho__shout");
        a.turn_done(&sid3, 60);
        let evs = a.since(from.0).to_vec();
        assert!(!said(&evs).contains("HELLO"), "{}", said(&evs));
        assert!(echo_calls(&log, from.1).is_empty(), "another project's server was called");

        // LocalLM's own server: the screenshot reaches the panel and its answer comes back. Only
        // where no desktop can be reached (the jail: no display, no session bus)
        let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
        let no_desktop = !scope_mode()
            && ["DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY", "DISPLAY"].iter().all(|k| std::env::var_os(k).is_none())
            && runtime.contains("/target/dsh-engine-test")
            && !Path::new(&runtime).join("bus").exists();
        if !no_desktop {
            say("screenshot: left out (a desktop could be reachable here)");
            return;
        }
        let from = a.evs.len();
        a.say_to(&sid3, "Please run scenario:mcpshot");
        a.turn_done(&sid3, 90);
        let evs = a.since(from).to_vec();
        let text = said(&evs);
        say(&format!("screenshot: {text}"));
        assert!(text.contains("The screenshot tool said:") && text.contains("session bus"), "{text}");
        assert!(!text.contains("There is no tool") && !text.contains(plan::UNMATCHED), "{text}");
    }

    /// tests/dsh/mcp_http.py on a free port of the loopback, with the key it wants; ends when dropped.
    struct Remote(std::process::Child, u16, PathBuf);

    impl Remote {
        fn start(dir: &Path, key: &str) -> Remote {
            use std::io::BufRead;
            let log = dir.join("remote.jsonl");
            let server = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/dsh/mcp_http.py");
            let mut child = std::process::Command::new(PYTHON).args(["-I".as_ref(), server.as_os_str(), "0".as_ref(), key.as_ref(), log.as_os_str()]).stdout(std::process::Stdio::piped()).spawn().unwrap();
            let mut line = String::new();
            std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
            let port = line.trim().strip_prefix("port ").and_then(|p| p.parse().ok()).expect("its port");
            Remote(child, port, log)
        }
    }

    impl Drop for Remote {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The files under `dir` that hold `words`.
    fn files_with(dir: &Path, words: &str) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => out.extend(files_with(&e.path(), words)),
                Ok(t) if t.is_file() && std::fs::read(e.path()).is_ok_and(|b| b.windows(words.len()).any(|w| w == words.as_bytes())) => out.push(e.path()),
                _ => {}
            }
        }
        out
    }

    /// Servers added while a session is open reach that session: a program with its environment, and a
    /// remote one with its header (the key is sent, and nothing shows it: no event, no row, nothing the
    /// model reads, no file but the settings it's in). Turned off again, it's gone from the session too.
    #[test]
    fn a_server_added_reaches_the_open_session() {
        const KEY: &str = "made-up-remote-key";
        if !enabled("a_server_added_reaches_the_open_session") {
            return;
        }
        let home = PathBuf::from(std::env::var("HOME").expect("HOME"));
        assert!(
            in_our_home(&home),
            "this test writes LocalLM's MCP files: run it with tests/dsh/run-engine-tests.sh (a fake HOME)"
        );
        let dir = base().join("backend-mcp-add");
        std::fs::create_dir_all(&dir).unwrap();
        let remote = Remote::start(&dir, KEY);
        let root = llm_panel_engine::store::root();
        std::fs::create_dir_all(&root).unwrap();
        let list = root.join("mcp.json");
        let _files = McpFiles(vec![list.clone()]);
        let (from_log, from_ev) = (log_lines(), 0);
        let mut a = agent("backend-mcp-add");
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Hello");
        a.turn_done(&sid, 60);
        let url = format!("http://127.0.0.1:{}/mcp", remote.1);
        let echo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/dsh/mcp_echo.py");
        let set = |off: bool| {
            let v = serde_json::json!({"mcpServers": {
                "echo": {"command": PYTHON, "args": ["-I", echo], "env": {"ECHO_TOKEN": "made-up-env-value"}},
                "pixels": {"type": "http", "url": url, "headers": {"Authorization": format!("Bearer {KEY}")}, "disabled": off},
            }});
            llm_panel_engine::mcp::write_private(&list, v.to_string().as_bytes()).unwrap();
        };
        set(false);
        let at = Instant::now();
        a.send(Cmd::SetServers { working_dir: a.project.to_string_lossy().into_owned() });
        let s = sid.clone();
        let Ev::McpReady { failed_servers, .. } = a.until(60, move |e| matches!(e, Ev::McpReady { session_id, tool_count: 2, .. } if *session_id == s)) else { unreachable!() };
        say(&format!("both servers ready in the open session after {:.1} s", at.elapsed().as_secs_f64()));
        assert!(failed_servers.is_empty(), "{failed_servers:?}");
        for (tool, answer) in [("mcp__echo__shout", "HELLO FROM DSH (server=echo"), ("mcp__pixels__shout", "HELLO FROM DSH (from the remote server)")] {
            let from = a.evs.len();
            a.say_to(&sid, &format!("Please run scenario:mcpcall tool {tool}"));
            a.turn_done(&sid, 60);
            assert!(said(a.since(from)).contains(answer), "{}", said(a.since(from)));
        }
        let asked = std::fs::read_to_string(&remote.2).unwrap();
        assert!(asked.contains("tools/call") && !asked.contains("\"key\": false"), "every request had the header: {asked}");

        // the key: in the user's list and in dsh's patch, which only the user can read, and nowhere else
        let shown = format!("{:?} {:?} {:?}", a.since(from_ev), a.watch.view().rows, requests_since(from_log));
        assert!(!shown.contains(KEY), "the key shows");
        let mut held = files_with(&dir, KEY);
        held.extend(files_with(&home, KEY).into_iter().filter(|p| !p.starts_with(&dir)));
        held.sort();
        let mut may = vec![list.clone(), dir.join("dsh-code").join(llm_panel_engine::dsh::mcp::PATCH_FILE)];
        may.sort();
        assert_eq!(held, may);
        for p in &held {
            // (Windows has no such modes: the user's folder is theirs alone)
            assert!(platform::WINDOWS || platform::fs::mode(&std::fs::metadata(p).unwrap()) & 0o077 == 0, "{}", p.display());
        }

        // off again, in the same session
        set(true);
        a.send(Cmd::SetServers { working_dir: a.project.to_string_lossy().into_owned() });
        let s = sid.clone();
        a.until(60, move |e| matches!(e, Ev::McpReady { session_id, tool_count: 1, .. } if *session_id == s));
        let from = a.evs.len();
        a.say_to(&sid, "Please run scenario:mcpcall tool mcp__pixels__shout");
        a.turn_done(&sid, 60);
        assert!(!said(a.since(from)).contains("HELLO"), "{}", said(a.since(from)));
    }

    /// Quitting ends the agent's MCP servers with dsh, whatever the quit prompt's answer: the
    /// window's quit runs `Engine::quit` either way, and "Leave them and quit" never names them.
    #[test]
    fn mcp_servers_end_when_dsh_quits() {
        if !enabled("mcp_servers_end_when_dsh_quits") {
            return;
        }
        let home = PathBuf::from(std::env::var("HOME").expect("HOME"));
        assert!(
            in_our_home(&home),
            "this test writes LocalLM's MCP files: run it with tests/dsh/run-engine-tests.sh (a fake HOME)"
        );
        let echo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/dsh/mcp_echo.py");
        let dir = base().join("backend-mcp-quit");
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("echo.jsonl");
        let entry = serde_json::json!({"command": PYTHON, "args": ["-I", echo, log]});
        let root = llm_panel_engine::store::root();
        std::fs::create_dir_all(&root).unwrap();
        let _files = McpFiles(vec![root.join("mcp.json")]);
        std::fs::write(root.join("mcp.json"), serde_json::json!({"mcpServers": {"echo": entry}}).to_string()).unwrap();

        let mut a = agent("backend-mcp-quit");
        let sid = a.session(ApprovalMode::Turbo);
        a.until(90, move |e| matches!(e, Ev::McpReady { session_id, .. } if *session_id == sid));
        assert!(wait(20, || mcp_rows(&a).iter().any(|(n, r)| n == "echo" && r.status.live())), "{:#?}", a.watch.view().rows);
        // this test's echo server (its log's path is in its command line): only looked at
        let log_s = log.to_string_lossy().into_owned();
        let find = || -> Vec<i32> {
            platform::proc::pids()
                .into_iter()
                .filter(|&p| {
                    platform::proc::env_value(p, "LLM_PANEL_MCP_SERVER").as_deref() == Some("echo")
                        && platform::proc::cmdline(p).is_some_and(|c| String::from_utf8_lossy(&c).contains(&log_s))
                })
                .collect()
        };
        // the row can show before the server's process carries its marks: wait for it
        assert!(wait(20, || !find().is_empty()), "the echo server's process");
        let pids = find();
        // MCP servers alone: the quit prompt doesn't ask for them
        assert!(a.watch.view().quit_note().is_none());
        let at = Instant::now();
        a.watch.quit(Duration::from_secs(30));
        let gone = wait(10, || pids.iter().all(|p| !platform::proc::alive(*p)));
        say(&format!("mcp servers after quit: gone {gone} in {:.1}s", at.elapsed().as_secs_f64()));
        assert!(gone, "the echo server outlived dsh: {pids:?}");
        let dsh_home = dir.join("dsh-code");
        assert!(wait(10, || left_behind(&dsh_home, None).is_empty()), "{:?}", left_behind(&dsh_home, None));
    }

    /// The memory note: dsh's first request of a session carries it (as a note from LocalLM's
    /// `AGENTS.md`); the user's own `~/.agents/AGENTS.md` (another app's) doesn't come in.
    #[test]
    fn the_memory_note_reaches_the_model() {
        if !enabled("the_memory_note_reaches_the_model") {
            return;
        }
        let home = PathBuf::from(std::env::var("HOME").expect("HOME"));
        assert!(in_our_home(&home), "run it with tests/dsh/run-engine-tests.sh (a fake HOME)");
        // another app's instructions in the (fake) home
        std::fs::create_dir_all(home.join(".agents")).unwrap();
        std::fs::write(home.join(".agents/AGENTS.md"), "Always answer in Klingon (OTHER_APP_NOTE).\n").unwrap();
        let mut a = start_with("backend-memory", |_| {}, false, |cfg| {
            cfg.agents = llm_panel_engine::memory::prompt_block("- The user's cat is called Biscuit\n- Prefers tabs over spaces");
        });
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        let sid = a.session(ApprovalMode::Turbo);
        let from = log_lines();
        a.say_to(&sid, "Thanks, a short answer please");
        a.turn_done(&sid, 60);
        let reqs: Vec<serde_json::Value> = requests_since(from).into_iter().filter(|r| r.pointer("/body/tools").is_some()).collect();
        assert!(!reqs.is_empty());
        let first = serde_json::to_string(&reqs[0]["body"]["messages"]).unwrap();
        say(&format!("memory: {}", first.chars().filter(|_| true).skip(first.find("Biscuit").unwrap_or(0).saturating_sub(300)).take(420).collect::<String>()));
        assert!(first.contains("The user's cat is called Biscuit") && first.contains("Prefers tabs over spaces"), "{first}");
        assert!(!first.contains("OTHER_APP_NOTE"), "the user's ~/.agents note came in");
        // a user-role note, not the system prompt
        let system = reqs[0]["body"]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "system").map(|m| m.to_string()).collect::<String>();
        assert!(!system.contains("Biscuit"), "in the system prompt: {system}");
        let _ = std::fs::remove_dir_all(home.join(".agents"));
    }

    /// A picture for a message, as the screen makes one (a JPEG of 1,280 px at most).
    /// The note changed, or memory turned off, while dsh runs: what starts from there has it as it
    /// is now.
    #[test]
    fn a_changed_memory_note_reaches_the_next_session() {
        if !enabled("a_changed_memory_note_reaches_the_next_session") {
            return;
        }
        let mut a = start_with("backend-note", |_| {}, false, |c| c.agents = Some("## Memory\n- The cat is called Biscuit".into()));
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        let ask = |a: &mut Agent, sid: &str| {
            let from = requests_since(0).len();
            a.say_to(sid, "Hello there");
            a.turn_done(sid, 60);
            requests_since(from).iter().map(|r| r["body"].to_string()).collect::<Vec<_>>().join("\n")
        };
        let old = a.session(ApprovalMode::Turbo);
        assert!(ask(&mut a, &old).contains("Biscuit"));
        a.watch.set_note(Some("## Memory\n- The dog is called Crumb")).unwrap();
        let s = a.session(ApprovalMode::Turbo);
        let got = ask(&mut a, &s);
        assert!(got.contains("Crumb") && !got.contains("Biscuit"));
        a.watch.set_note(None).unwrap();
        let s = a.session(ApprovalMode::Turbo);
        let got = ask(&mut a, &s);
        assert!(!got.contains("Crumb") && !got.contains("Biscuit"));
        // the old session keeps what it was given, and dsh goes on
        assert!(ask(&mut a, &old).contains("Biscuit"));
        assert!(a.until_or(1, |e| matches!(e, Ev::EngineDown { .. })).is_none());
    }

    fn picture(w: u32, h: u32) -> agent::Image {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 160]));
        let a = llm_panel_engine::store::image_attachment(image::DynamicImage::ImageRgb8(img), "pasted image.jpg".into()).expect("a JPEG");
        ("image/jpeg".to_string(), a.data)
    }

    /// The pictures (data URLs) of each user message of a request that has some (dsh's own notes
    /// come as user messages too).
    fn pictures_sent(req: &serde_json::Value) -> Vec<Vec<String>> {
        req["body"]["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["role"] == "user")
            .map(|m| {
                m["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|p| p["type"] == "image_url")
                    .filter_map(|p| p.pointer("/image_url/url").and_then(|u| u.as_str()).map(String::from))
                    .collect()
            })
            .filter(|m: &Vec<String>| !m.is_empty())
            .collect()
    }

    /// Pictures: a message's pictures reach the model as data URLs (with its words, or alone, and
    /// with a steer), and the session's history gives them back on their messages.
    #[test]
    fn pictures_reach_the_model_and_come_back() {
        if !enabled("pictures_reach_the_model_and_come_back") {
            return;
        }
        let mut a = agent("backend-pictures");
        let sid = a.session(ApprovalMode::Turbo);
        let from = log_lines();
        a.send(Cmd::SendMessage { session_id: sid.clone(), content: "Thanks, what is in this picture?".into(), images: vec![picture(64, 48)] });
        a.turn_done(&sid, 60);
        let reqs: Vec<serde_json::Value> = requests_since(from).into_iter().filter(|r| r.pointer("/body/tools").is_some()).collect();
        let sent = pictures_sent(reqs.last().expect("a request"));
        say(&format!("pictures: {:?}", sent.iter().map(|m| m.iter().map(|u| u.chars().take(40).collect::<String>()).collect::<Vec<_>>()).collect::<Vec<_>>()));
        assert_eq!(sent.iter().map(Vec::len).collect::<Vec<_>>(), [1], "one message with one picture");
        let url = &sent[0][0];
        assert!(url.starts_with("data:image/jpeg;base64,") || url.starts_with("data:image/webp;base64,"), "{}", &url[..40.min(url.len())]);

        // pictures alone, no words
        let from = log_lines();
        a.send(Cmd::SendMessage { session_id: sid.clone(), content: String::new(), images: vec![picture(40, 40), picture(30, 60)] });
        a.turn_done(&sid, 60);
        let reqs: Vec<serde_json::Value> = requests_since(from).into_iter().filter(|r| r.pointer("/body/tools").is_some()).collect();
        let sent = pictures_sent(reqs.last().expect("a request"));
        assert_eq!(sent.iter().map(Vec::len).collect::<Vec<_>>(), [1, 2], "the first message's picture, then the two");

        // the history gives them back, each on its message
        let from = a.evs.len();
        a.send(Cmd::GetHistory { session_id: sid.clone() });
        let Ev::History { messages, .. } = a.until(30, |e| matches!(e, Ev::History { .. })) else { unreachable!() };
        let users: Vec<(String, Vec<String>)> =
            messages.iter().filter(|m| m.role == "user").map(|m| (m.content.clone(), m.images.iter().map(|i| i.0.clone()).collect())).collect();
        say(&format!("history: {users:?}"));
        assert_eq!(users.len(), 2, "{users:?}");
        assert_eq!(users[0].0, "Thanks, what is in this picture?");
        assert_eq!((users[0].1.len(), users[1].1.len()), (1, 2), "{users:?}");
        assert!(users[1].0.is_empty(), "no words: {:?}", users[1].0);
        assert!(users.iter().flat_map(|u| &u.1).all(|m| m.starts_with("image/")), "{users:?}");
        let pics: Vec<&agent::Image> = messages.iter().flat_map(|m| m.images.iter()).collect();
        assert!(pics.iter().all(|p| image::load_from_memory(&base64_decode(&p.1)).is_ok()), "a picture doesn't decode");
        assert!(!a.since(from).iter().any(|e| matches!(e, Ev::Error { .. })), "{:#?}", a.since(from));
    }

    /// The scripted model as Glimmer: dsh holds its pictures to Glimmer's limit, the same bytes in each
    /// request, and one the card has no room for is told once, in words, and not tried again. Another
    /// failure is tried again as ever.
    #[test]
    fn glimmers_pictures_are_small_enough_or_said() {
        if !enabled("glimmers_pictures_are_small_enough_or_said") {
            return;
        }
        let mut a = start_with("backend-glimmer", |_| {}, false, |cfg| {
            let p = ModelProfile { id: "glimmer".into(), port: 18080, ..llm_panel_engine::glimmer::profile() };
            let g = config_for(&p, &cfg.home);
            (cfg.patches, cfg.routes) = (g.patches, g.routes);
        });
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        let sid = a.session(ApprovalMode::Turbo);
        let sent = |from: usize| -> Vec<Vec<String>> {
            requests_since(from).iter().filter(|r| r.pointer("/body/tools").is_some()).map(|r| pictures_sent(r).concat()).collect()
        };
        // (larger than the screen attaches them: one the agent opens itself can be)
        let file = |side: u32| {
            let img = image::RgbImage::from_fn(side, side, |x, y| image::Rgb([(x * 255 / side) as u8, (y * 255 / side) as u8, 160]));
            let mut b = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(img).write_to(&mut b, image::ImageFormat::Jpeg).unwrap();
            use base64::Engine as _;
            ("image/jpeg".to_string(), base64::engine::general_purpose::STANDARD.encode(b.into_inner()))
        };
        let from = log_lines();
        a.send(Cmd::SendMessage { session_id: sid.clone(), content: "Thanks, what are these?".into(), images: vec![file(1600), picture(300, 200)] });
        a.turn_done(&sid, 60);
        a.send(Cmd::SendMessage { session_id: sid.clone(), content: "Thanks, and now?".into(), images: vec![] });
        a.turn_done(&sid, 60);
        let all = sent(from);
        let size = |u: &str| {
            let i = image::load_from_memory(&base64_decode(u.split_once(',').unwrap().1)).unwrap();
            (i.width(), i.height())
        };
        let (large, small) = (size(&all[0][0]), size(&all[0][1]));
        say(&format!("pictures for Glimmer: {large:?} {small:?}"));
        assert!(large.0 * large.1 <= 1_764_000 && large.0 * large.1 > 1_650_000 && large.0 == large.1, "{large:?}");
        assert_eq!(small, (300, 200));
        assert!(all.len() >= 2 && all.iter().all(|p| *p == all[0]), "not the same each time");

        // the engine's log, where LocalLM looks for the reason
        let log = llm_panel_engine::server::log_file();
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(&log);
        let theirs = PathBuf::from(std::env::var("LLM_PANEL_DSH_LLM_LOG").unwrap()).with_file_name("server.log");
        platform::fs::symlink(&theirs, &log).unwrap();
        let (from, evs) = (log_lines(), a.evs.len());
        a.send(Cmd::SendMessage { session_id: sid.clone(), content: "CARDFULL and this one?".into(), images: vec![picture(900, 900)] });
        a.turn_done(&sid, 60);
        let words = format!("{:?}", a.since(evs));
        say(&words);
        assert!(words.contains("This picture needs more memory on the graphics card than Glimmer has left."), "{words}");
        assert_eq!(sent(from).len(), 1, "it was tried again");
        let (from, evs) = (log_lines(), a.evs.len());
        a.send(Cmd::SendMessage { session_id: sid.clone(), content: "HICCUP thanks".into(), images: vec![] });
        a.turn_done(&sid, 60);
        assert_eq!(sent(from).len(), 2, "{:?}", a.since(evs));
    }

    fn base64_decode(s: &str) -> Vec<u8> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.decode(s).expect("base64")
    }

    /// The words of the person's messages in a history.
    fn typed(messages: &[agent::HistoryMessage]) -> Vec<String> {
        messages.iter().filter(|m| m.role == "user").map(|m| m.content.clone()).collect()
    }

    /// The person's words the model got in the last request since line `from`.
    fn model_saw(from: usize) -> String {
        let reqs: Vec<serde_json::Value> = requests_since(from).into_iter().filter(|r| r.pointer("/body/tools").is_some()).collect();
        reqs.last().map(|r| r["body"]["messages"].to_string()).unwrap_or_default()
    }

    /// Rewind: dsh forks the session before the turn taken back; the screen keeps its session id
    /// (history, messages, the list), and the model no longer sees that turn. Undo rewind goes back
    /// to the session as it was. A rewind that can't be done says so and changes nothing. Compact:
    /// dsh's `/compact`, and the history notes it.
    #[test]
    fn rewind_undo_and_compact() {
        if !enabled("rewind_undo_and_compact") {
            return;
        }
        let mut a = agent("backend-rewind");
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Thanks, first question (APPLE)");
        a.turn_done(&sid, 60);
        a.say_to(&sid, "Thanks, second question (BANANA)");
        a.turn_done(&sid, 60);
        let history = |a: &mut Agent| {
            a.send(Cmd::GetHistory { session_id: sid.clone() });
            let s2 = sid.clone();
            let Ev::History { messages, .. } = a.until(30, move |e| matches!(e, Ev::History { session_id, .. } if *session_id == s2)) else { unreachable!() };
            messages
        };
        let before = history(&mut a);
        assert_eq!(typed(&before), ["Thanks, first question (APPLE)", "Thanks, second question (BANANA)"]);
        let keep = before[..before.iter().rposition(|m| m.role == "user").unwrap()].iter().filter(|m| m.role == "user" || m.role == "assistant").count();
        assert_eq!(keep, 2);

        // refused: nothing changes
        let from = a.evs.len();
        a.send(Cmd::Rewind { session_id: sid.clone(), message_index: 0 });
        let e = a.until(30, |e| matches!(e, Ev::Error { .. } | Ev::Ok));
        assert!(matches!(&e, Ev::Error { code, message } if code == agent::REWIND_REFUSED && message.starts_with("Invalid message number: 0")), "{e:?}");
        assert_eq!(typed(&history(&mut a)), typed(&before));

        // the last turn back
        a.send(Cmd::Rewind { session_id: sid.clone(), message_index: keep });
        let e = a.until(30, |e| matches!(e, Ev::Error { .. } | Ev::Ok));
        assert!(matches!(e, Ev::Ok), "{e:?}");
        let after = history(&mut a);
        say(&format!("rewound: {:?}", typed(&after)));
        assert_eq!(typed(&after), ["Thanks, first question (APPLE)"]);
        assert!(after.iter().any(|m| m.role == "assistant"));
        let from_log = log_lines();
        a.say_to(&sid, "Thanks, third question (CHERRY)");
        let done = a.turn_done(&sid, 60);
        assert!(matches!(done, Ev::TurnDone { success: Some(true), .. }), "{done:?}");
        let saw = model_saw(from_log);
        assert!(saw.contains("APPLE") && saw.contains("CHERRY") && !saw.contains("BANANA"), "the model saw: {saw}");
        assert_eq!(typed(&history(&mut a)), ["Thanks, first question (APPLE)", "Thanks, third question (CHERRY)"]);
        // every event came under the screen's id
        assert!(a.since(from).iter().filter_map(|e| e.session()).all(|s| s == sid), "an event under another id: {:#?}", a.since(from).iter().filter(|e| e.session().is_some_and(|s| s != sid)).collect::<Vec<_>>());
        // the list: the session once, under its id
        a.send(Cmd::ListSessions { limit: None });
        let Ev::Sessions { sessions } = a.until(30, |e| matches!(e, Ev::Sessions { .. })) else { unreachable!() };
        let here: Vec<&str> = sessions.iter().filter(|s| s.working_dir.as_deref().map(Path::new) == Some(a.project.as_path())).map(|s| s.session_id.as_str()).collect();
        assert_eq!(here, [sid.as_str()], "{sessions:#?}");

        // Undo rewind: the session as it was before the rewind
        a.send(Cmd::RewindUndo { session_id: sid.clone() });
        let e = a.until(30, |e| matches!(e, Ev::Error { .. } | Ev::Ok));
        assert!(matches!(e, Ev::Ok), "{e:?}");
        assert_eq!(typed(&history(&mut a)), typed(&before));
        let from_log = log_lines();
        a.say_to(&sid, "Thanks, fourth question (DATE)");
        a.turn_done(&sid, 60);
        let saw = model_saw(from_log);
        assert!(saw.contains("BANANA") && saw.contains("DATE") && !saw.contains("CHERRY"), "the model saw: {saw}");
        a.send(Cmd::ListSessions { limit: None });
        let Ev::Sessions { sessions } = a.until(30, |e| matches!(e, Ev::Sessions { .. })) else { unreachable!() };
        let here: Vec<&str> = sessions.iter().filter(|s| s.working_dir.as_deref().map(Path::new) == Some(a.project.as_path())).map(|s| s.session_id.as_str()).collect();
        assert_eq!(here, [sid.as_str()], "the fork taken back is left out: {sessions:#?}");

        // Compact
        a.send(Cmd::Compact { session_id: sid.clone() });
        let Ev::Compacted { message, .. } = a.until(180, |e| matches!(e, Ev::Compacted { .. })) else { unreachable!() };
        say(&format!("compact: {message}"));
        let h = history(&mut a);
        if message.starts_with("Cannot compact") {
            assert!(!h.iter().any(|m| m.content.starts_with(llm_panel_engine::dsh::conv::COMPACTED)));
        } else {
            assert!(h.iter().any(|m| m.role == "system" && m.content.starts_with(llm_panel_engine::dsh::conv::COMPACTED)), "{h:#?}");
            let from_log = log_lines();
            a.say_to(&sid, "Thanks, after the compaction (ELDER)");
            a.turn_done(&sid, 60);
            assert!(model_saw(from_log).contains("ELDER"));
        }
    }

    /// The summary's request starts as the last step's did, its Think level too (dsh leaves that out:
    /// `gate.mjs` puts it back). Else the model server's cache of the conversation is of no use to it.
    #[test]
    fn a_summary_is_asked_at_the_sessions_level() {
        if !enabled("a_summary_is_asked_at_the_sessions_level") {
            return;
        }
        for (level, wire) in [("low", "low"), ("off", "none"), ("max", "max")] {
            let mut a = agent(&format!("backend-summary-{level}"));
            let sid = a.session(ApprovalMode::Turbo);
            a.send(Cmd::SetReasoningEffort { session_id: sid.clone(), effort: level.into() });
            a.until(30, |e| matches!(e, Ev::ModelInfo { .. }));
            let from = log_lines();
            for words in ["Thanks, first question", "Thanks, second question"] {
                a.say_to(&sid, words);
                a.turn_done(&sid, 60);
            }
            a.send(Cmd::Compact { session_id: sid.clone() });
            let Ev::Compacted { message, .. } = a.until(180, |e| matches!(e, Ev::Compacted { .. })) else { unreachable!() };
            assert!(!message.starts_with("Cannot compact"), "{message}");
            let reqs: Vec<serde_json::Value> = requests_since(from).into_iter().filter(|r| r.pointer("/body/tools").is_some()).map(|r| r["body"].clone()).collect();
            let [.., step, summary] = &reqs[..] else { panic!("{} requests", reqs.len()) };
            let (was, now) = (step["messages"].as_array().unwrap(), summary["messages"].as_array().unwrap());
            assert!(now.last().unwrap().to_string().contains("CONTEXT CHECKPOINT COMPACTION"), "{:?}", now.last());
            assert_eq!(now[..was.len()], was[..], "the same messages, then more");
            for k in ["tools", "reasoning_effort", "chat_template_kwargs", "temperature", "top_p"] {
                assert_eq!(summary[k], step[k], "{level}: {k}");
            }
            assert_eq!(summary["reasoning_effort"], wire);
        }
    }

    /// Stop ends a compaction: the session is as it was, and takes the next message. One that runs
    /// to its end says when it began and ended.
    #[test]
    fn a_compaction_shows_and_stops() {
        if !enabled("a_compaction_shows_and_stops") {
            return;
        }
        let mut a = agent("backend-compact-stop");
        let sid = a.session(ApprovalMode::Turbo);
        for words in ["Thanks, first question SLOWSUMMARY", "Thanks, second question"] {
            a.say_to(&sid, words);
            a.turn_done(&sid, 60);
        }
        let is = |s: &'static str| move |e: &Ev| matches!(e, Ev::SessionStatus { status, .. } if status == s);
        a.send(Cmd::Compact { session_id: sid.clone() });
        a.until(30, is("summarizing"));
        a.send(Cmd::Cancel { session_id: sid.clone() });
        let Ev::Compacted { message, .. } = a.until(20, |e| matches!(e, Ev::Compacted { .. })) else { unreachable!() };
        assert_eq!(llm_panel_engine::code_state::compact_refusal(&message).as_deref(), Some("Compaction cancelled."), "{message}");
        let history = |a: &mut Agent| {
            a.send(Cmd::GetHistory { session_id: sid.clone() });
            let Ev::History { messages, .. } = a.until(30, |e| matches!(e, Ev::History { .. })) else { unreachable!() };
            messages
        };
        let h = history(&mut a);
        assert_eq!(typed(&h).len(), 2);
        assert!(!h.iter().any(|m| m.role == "system"), "{h:#?}");
        // whose words they are
        assert!(h.iter().filter(|m| m.role == "assistant").all(|m| m.model.as_ref().is_some_and(|(n, _)| !n.is_empty())), "{h:#?}");
        a.say_to(&sid, "Thanks, third question");
        a.turn_done(&sid, 60);
        a.send(Cmd::Compact { session_id: sid.clone() });
        a.until(30, is("summarizing"));
        a.until(60, is("summarized"));
        let h = history(&mut a);
        assert!(h.iter().any(|m| m.role == "system" && m.content.starts_with(llm_panel_engine::dsh::conv::COMPACTED)), "{h:#?}");
    }

    /// A step whose command goes on in the background is marked with its Running-list row, and
    /// when the command ends the step says how and after how long: an exit with its code, and a
    /// server ended by the row's Stop. The history keeps both.
    #[test]
    fn background_steps_are_marked_with_their_row_and_end() {
        if !enabled("background_steps_are_marked_with_their_row_and_end") {
            return;
        }
        let mut a = agent("backend-bg");
        let sid = a.session(ApprovalMode::Turbo);
        let marked = |a: &mut Agent, secs, pred: fn(&agent::Background) -> bool| -> (String, agent::Background) {
            let Ev::ToolBackground { call_id, background, .. } = a.until(secs, move |e| matches!(e, Ev::ToolBackground { background, .. } if pred(background))) else { unreachable!() };
            (call_id, background)
        };
        // an exit with a code
        a.say_to(&sid, "Please run scenario:bgexit secs 3 code 3");
        let (call, bg) = marked(&mut a, 60, |b| b.status == "running");
        say(&format!("marked: {call} {bg:?}"));
        assert_eq!(bg.text, "in background");
        assert!(bg.row_id.starts_with("job:session-"), "{}", bg.row_id);
        let row = bg.row_id.clone();
        assert!(wait(10, || a.watch.view().rows.iter().any(|r| r.id == row)), "no row {row}: {:?}", a.watch.view().rows);
        let (call2, end) = marked(&mut a, 30, |b| b.status != "running");
        say(&format!("ended: {end:?}"));
        assert_eq!((call2.as_str(), end.row_id.as_str(), end.status.as_str(), end.exit_code), (call.as_str(), row.as_str(), "exited", Some(3)));
        assert!(end.text.starts_with("exited with code 3 after ") && end.ran_ms.is_some_and(|ms| (2_500..10_000).contains(&ms)), "{end:?}");
        // (the Running list hears it from its own stream, a moment later)
        assert!(wait(10, || a.watch.view().rows.iter().any(|r| r.id == row && r.status == Status::Exited(Some(3)))), "{:?}", a.watch.view().rows);

        // a server, ended by the row's Stop
        a.say_to(&sid, "Please run scenario:bgserver port 18811");
        let (call3, bg) = marked(&mut a, 60, |b| b.status == "running");
        let row3 = bg.row_id.clone();
        assert!(wait(10, || a.watch.view().rows.iter().any(|r| r.id == row3 && r.status == Status::Running)), "no row {row3}");
        a.watch.stop(&row3);
        let (call4, end) = marked(&mut a, 30, |b| b.status != "running");
        say(&format!("stopped: {end:?}"));
        assert_eq!((call4.as_str(), end.status.as_str(), end.exit_code), (call3.as_str(), "stopped", None));
        assert!(end.text.starts_with("stopped after "), "{end:?}");

        // the history
        a.turn_done(&sid, 60);
        a.send(Cmd::GetHistory { session_id: sid.clone() });
        let s2 = sid.clone();
        let Ev::History { messages, .. } = a.until(30, move |e| matches!(e, Ev::History { session_id, .. } if *session_id == s2)) else { unreachable!() };
        let bgs: Vec<(String, String)> = messages.iter().filter_map(|m| m.tool.as_ref()).filter_map(|t| Some((t.id.clone(), t.background.as_ref()?.text.clone()))).collect();
        say(&format!("history: {bgs:?}"));
        assert_eq!(bgs.len(), 2, "{bgs:?}");
        assert!(bgs[0].0 == call && bgs[0].1.starts_with("exited with code 3 after "), "{bgs:?}");
        assert!(bgs[1].0 == call3 && bgs[1].1.starts_with("stopped after "), "{bgs:?}");
    }

    /// A server left running, then Rewind: dsh forks the session, but the server is the same one and
    /// still runs, so its step says "in background", not that it stopped with the agent. When it
    /// ends, the rewound session's step says so, on the screen and read back, and so does the
    /// session Undo rewind goes back to.
    #[test]
    fn a_server_left_running_keeps_its_line_through_a_rewind() {
        if !enabled("a_server_left_running_keeps_its_line_through_a_rewind") {
            return;
        }
        let mut a = agent("backend-rewind-bg");
        let sid = a.session(ApprovalMode::Turbo);
        let lines = |a: &mut Agent| -> (Vec<agent::Background>, usize) {
            a.send(Cmd::GetHistory { session_id: sid.clone() });
            let s2 = sid.clone();
            let Ev::History { messages, .. } = a.until(30, move |e| matches!(e, Ev::History { session_id, .. } if *session_id == s2)) else { unreachable!() };
            (messages.iter().filter_map(|m| m.tool.as_ref()?.background.clone()).collect(), messages.iter().filter(|m| m.role == "user" || m.role == "assistant").count())
        };
        a.say_to(&sid, "Please run scenario:bgserver port 18812");
        a.turn_done(&sid, 60);
        let (bg, keep) = lines(&mut a);
        assert_eq!((bg.len(), bg[0].text.as_str()), (1, "in background"));
        let row = bg[0].row_id.clone();
        assert!(wait(10, || a.watch.view().rows.iter().any(|r| r.id == row && r.status == Status::Running)), "no row {row}");
        a.say_to(&sid, "Thanks, second question");
        a.turn_done(&sid, 60);

        let from = a.evs.len();
        a.send(Cmd::Rewind { session_id: sid.clone(), message_index: keep });
        let e = a.until(30, |e| matches!(e, Ev::Error { .. } | Ev::Ok));
        assert!(matches!(e, Ev::Ok), "{e:?}");
        assert!(a.watch.view().rows.iter().any(|r| r.id == row && r.status == Status::Running), "it still runs");
        let (bg, _) = lines(&mut a);
        say(&format!("rewound: {bg:?}"));
        assert_eq!((bg.len(), bg[0].text.as_str(), bg[0].row_id.as_str()), (1, "in background", row.as_str()));
        a.until_or(2, |_| false);
        let ends = |evs: &[Ev]| evs.iter().filter_map(|e| if let Ev::ToolBackground { session_id, background, .. } = e { Some((session_id.clone(), background.clone())) } else { None }).filter(|(_, b)| !b.running()).collect::<Vec<_>>();
        assert!(ends(a.since(from)).is_empty(), "{:?}", ends(a.since(from)));

        // it ends while the rewound session is on the screen
        a.watch.stop(&row);
        let s2 = sid.clone();
        a.until(30, move |e| matches!(e, Ev::ToolBackground { session_id, background, .. } if *session_id == s2 && background.status == "stopped" && background.text.starts_with("stopped after ")));
        let (bg, _) = lines(&mut a);
        say(&format!("rewound, then stopped: {bg:?}"));
        assert!(bg.len() == 1 && bg[0].text.starts_with("stopped after "), "{bg:?}");
        a.until_or(2, |_| false);
        assert_eq!(ends(a.since(from)).len(), 1, "said once: {:?}", ends(a.since(from)));

        // and in the session as it was
        a.send(Cmd::RewindUndo { session_id: sid.clone() });
        let e = a.until(30, |e| matches!(e, Ev::Error { .. } | Ev::Ok));
        assert!(matches!(e, Ev::Ok), "{e:?}");
        let (bg, _) = lines(&mut a);
        say(&format!("undone: {bg:?}"));
        assert!(bg.len() == 1 && bg[0].text.starts_with("stopped after "), "{bg:?}");
    }

    /// dsh killed: the card says it stopped by itself, not that the gate was lost (the gate's socket
    /// closes a moment before the process is gone).
    #[test]
    fn a_killed_dsh_is_said_to_have_stopped_by_itself() {
        if !enabled("a_killed_dsh_is_said_to_have_stopped_by_itself") {
            return;
        }
        let mut wrong = Vec::new();
        for k in 0..6 {
            let mut a = agent(&format!("backend-killed-{k}"));
            platform::proc::signal(a.watch.view().pid, platform::Sig::Kill);
            let Ev::EngineDown { message, .. } = a.until(30, |e| matches!(e, Ev::EngineDown { .. })) else { unreachable!() };
            say(&format!("{k}: {message}"));
            if message.contains("gate") {
                wrong.push(k);
            }
        }
        assert!(wrong.is_empty(), "lost its gate, it said, in {wrong:?} of 6");
    }

    /// The preset dsh holds the live session to, as its `/permission` command says it.
    fn preset_now(a: &Agent, sid: &str) -> String {
        let c = a.watch.client().expect("dsh's client");
        let v = c.call("commands/execute", serde_json::json!({"agentId": sid, "line": "/permission", "submittedAttachments": []}), Duration::from_secs(30)).expect("/permission");
        let v = llm_panel_engine::dsh::client::inner(v).expect("/permission's answer");
        let text = v.pointer("/result/text").and_then(|t| t.as_str()).unwrap_or_default().to_string();
        text.strip_prefix("current preset ").and_then(|t| t.split_whitespace().next()).unwrap_or(&text).to_string()
    }

    /// A session saved by an earlier dsh opens in a later one, in every mode: no "Couldn't set
    /// the sandbox" (dsh's `permissionPresets/set` refuses a session it doesn't hold live), the
    /// mode's sandbox is the one in force, and a step runs.
    #[test]
    fn a_saved_session_resumes_in_every_mode() {
        if !enabled("a_saved_session_resumes_in_every_mode") {
            return;
        }
        let name = "backend-resume";
        let mut a = agent(name);
        let sid = a.session(ApprovalMode::Ask);
        a.say_to(&sid, "Hello there");
        let done = a.turn_done(&sid, 60);
        assert!(matches!(done, Ev::TurnDone { success: Some(true), .. }), "{done:?}");
        assert_eq!(preset_now(&a, &sid), "workspace-write");
        a.watch.quit(Duration::from_secs(30));
        drop(a);
        // each mode in a dsh of its own, so the session is only on disk when it's opened
        for mode in [ApprovalMode::Turbo, ApprovalMode::Plan, ApprovalMode::Review, ApprovalMode::Ask] {
            let mut b = agent(name);
            let from = b.evs.len();
            b.send(Cmd::AttachSession { session_id: sid.clone() });
            let s2 = sid.clone();
            b.until(60, move |e| matches!(e, Ev::Attached { session } if session.session_id == s2));
            b.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode });
            b.send(Cmd::GetHistory { session_id: sid.clone() });
            let s2 = sid.clone();
            let Ev::History { messages, .. } = b.until(30, move |e| matches!(e, Ev::History { session_id, .. } if *session_id == s2)) else { unreachable!() };
            assert!(messages.iter().any(|m| m.role == "user" && m.content == "Hello there"), "{}: the transcript: {messages:?}", mode.key());
            let errors: Vec<&Ev> = b.since(from).iter().filter(|e| matches!(e, Ev::Error { .. })).collect();
            assert!(errors.is_empty(), "{}: {errors:?}", mode.key());
            assert_eq!(preset_now(&b, &sid), llm_panel_engine::dsh::backend::preset(mode), "{}", mode.key());
            // a step: the command runs, but in Plan mode, which only reads
            let from = b.evs.len();
            b.say_to(&sid, "Please run scenario:sleep secs 1");
            if mode == ApprovalMode::Ask {
                let Ev::PermissionRequest { request_id, tool_name, .. } = b.until(60, |e| matches!(e, Ev::PermissionRequest { .. })) else { unreachable!() };
                assert_eq!(tool_name, SHELL);
                b.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id, decision: PermissionDecision::Allow });
            }
            let done = b.turn_done(&sid, 90);
            assert!(matches!(done, Ev::TurnDone { .. }), "{done:?}");
            let evs = b.since(from).to_vec();
            let tools = tool_dones(&evs);
            say(&format!("{}: {tools:?}", mode.key()));
            assert_eq!(tools.len(), 1, "{}: {tools:?}", mode.key());
            assert_eq!(tools[0].0, SHELL);
            if mode == ApprovalMode::Plan {
                assert!(tools[0].1.as_deref().is_some_and(|e| e.contains("Plan mode")), "{tools:?}");
            } else {
                assert!(tools[0].1.is_none(), "{}: {tools:?}", mode.key());
                assert!(said(&evs).contains("slept"), "{}: {}", mode.key(), said(&evs));
            }
            assert!(!evs.iter().any(|e| matches!(e, Ev::Error { .. })), "{}: {:?}", mode.key(), evs.iter().filter(|e| matches!(e, Ev::Error { .. })).collect::<Vec<_>>());
            b.watch.quit(Duration::from_secs(30));
        }
    }

    /// Opens the saved session `sid`: what the screen is told until its history is there.
    pub fn open_again(a: &mut Agent, sid: &str) -> Vec<Ev> {
        let from = a.evs.len();
        a.send(Cmd::AttachSession { session_id: sid.into() });
        a.send(Cmd::SetApprovalMode { session_id: sid.into(), mode: ApprovalMode::Ask });
        a.send(Cmd::GetHistory { session_id: sid.into() });
        let s2 = sid.to_string();
        a.until(60, move |e| matches!(e, Ev::History { session_id, .. } if *session_id == s2));
        let evs = a.since(from).to_vec();
        assert!(!evs.iter().any(|e| matches!(e, Ev::Error { .. })), "{evs:?}");
        evs
    }

    /// The rules told in `evs`, with their session, and whether each came after `Attached`.
    fn rules_told(evs: &[Ev]) -> Vec<(String, Vec<agent::AlwaysRule>, bool)> {
        let open = evs.iter().position(|e| matches!(e, Ev::Attached { .. }));
        evs.iter()
            .enumerate()
            .filter_map(|(i, e)| if let Ev::AlwaysRules { session_id, rules } = e { Some((session_id.clone(), rules.clone(), open.is_some_and(|o| i > o))) } else { None })
            .collect()
    }

    /// What makes `ran.txt`, in the words of the shell dsh has here.
    const TOUCH_RAN: &str = if platform::WINDOWS { "New-Item -ItemType File -Force ran.txt | Out-Null" } else { "touch ran.txt" };

    /// A saved session's "Always allow" rules hold in a later start, and whoever opens it is told
    /// them, once, after `Attached`: so they can be seen and removed. Another session's or project's
    /// neither show nor hold there; a rewound session has its own under the id the screen knows.
    #[test]
    fn a_resumed_session_tells_its_rules() {
        if !enabled("a_resumed_session_tells_its_rules") {
            return;
        }
        let name = "backend-rules";
        let line = TOUCH_RAN;
        let task = format!("Please run scenario:lines\n{line}");
        let rule = agent::AlwaysRule::Command { command: line.into() };
        let mut a = agent(name);
        let ran = |a: &Agent| std::fs::remove_file(a.project.join("ran.txt")).is_ok();
        let sid = a.session(ApprovalMode::Ask);
        a.say_to(&sid, "Hello there");
        a.turn_done(&sid, 60);
        a.say_to(&sid, &task);
        assert_eq!(answer_all(&mut a, &sid, PermissionDecision::AllowAlways).len(), 1);
        assert!(ran(&a));
        // another session here, and one in another project
        let other = a.session(ApprovalMode::Ask);
        a.say_to(&other, "Hello there");
        a.turn_done(&other, 60);
        let project = a.project.clone();
        a.project = project.with_file_name("elsewhere");
        std::fs::create_dir_all(&a.project).unwrap();
        let far = a.session(ApprovalMode::Ask);
        a.say_to(&far, "Hello there");
        a.turn_done(&far, 60);
        a.watch.quit(Duration::from_secs(30));
        drop(a);

        // a later start: the rule holds, and is told
        let mut b = agent(name);
        let told = rules_told(&open_again(&mut b, &sid));
        b.say_to(&sid, &task);
        let asked = answer_all(&mut b, &sid, PermissionDecision::Deny);
        say(&format!("resumed: told {told:?}; the command asked {} times", asked.len()));
        assert!(asked.is_empty() && ran(&b), "the rule holds: {asked:?}");
        assert_eq!(told, [(sid.clone(), vec![rule.clone()], true)]);
        // opened again in the same start
        assert_eq!(rules_told(&open_again(&mut b, &sid)), told);
        for s in [&other, &far] {
            let told = rules_told(&open_again(&mut b, s));
            assert!(told.iter().all(|(id, rules, _)| id == s && rules.is_empty()), "{told:?}");
            b.say_to(s, &task);
            assert_eq!(answer_all(&mut b, s, PermissionDecision::Deny).len(), 1, "it asks in another session");
        }
        // rewound to its first turn: dsh's fork has the rule, under the screen's id
        b.send(Cmd::Rewind { session_id: sid.clone(), message_index: 2 });
        let e = b.until(30, |e| matches!(e, Ev::Error { .. } | Ev::Ok));
        assert!(matches!(e, Ev::Ok), "{e:?}");
        b.watch.quit(Duration::from_secs(30));
        drop(b);
        let mut c = agent(name);
        assert_eq!(rules_told(&open_again(&mut c, &sid)), told, "rewound, then resumed");
        // removed there: it asks again, now and after another start
        c.send(Cmd::RevokeRule { session_id: sid.clone(), rule });
        let Ev::AlwaysRules { session_id, rules } = c.until(30, |e| matches!(e, Ev::AlwaysRules { .. })) else { unreachable!() };
        assert!(session_id == sid && rules.is_empty(), "{rules:?}");
        c.say_to(&sid, &task);
        assert_eq!(answer_all(&mut c, &sid, PermissionDecision::Deny).len(), 1);
        c.watch.quit(Duration::from_secs(30));
        drop(c);
        let mut d = agent(name);
        assert_eq!(rules_told(&open_again(&mut d, &sid)), [(sid.clone(), vec![], true)]);
        d.watch.quit(Duration::from_secs(30));
    }

    /// The Code screen itself: a session opened in a later start lists its rules, another one none,
    /// and it lists them again after dsh ended and Try again.
    #[test]
    fn the_screen_lists_a_resumed_sessions_rules() {
        if !enabled("the_screen_lists_a_resumed_sessions_rules") {
            return;
        }
        let name = "backend-rules-screen";
        let mut a = agent(name);
        let sid = a.session(ApprovalMode::Ask);
        a.say_to(&sid, &format!("Please run scenario:lines\n{TOUCH_RAN}"));
        assert_eq!(answer_all(&mut a, &sid, PermissionDecision::AllowAlways).len(), 1);
        let other = a.session(ApprovalMode::Ask);
        a.say_to(&other, "Hello there");
        a.turn_done(&other, 60);
        a.watch.quit(Duration::from_secs(30));
        drop(a);
        let rule = agent::AlwaysRule::Command { command: TOUCH_RAN.into() };
        let (mut c, env, watch, _) = screen(agent(name), ApprovalMode::Ask);
        let shows = |c: &mut CodeState, n: usize| pump_until(c, &env, 30, |c| c.hist.is_empty() && !c.items.is_empty() && c.rules.len() == n);
        c.resume(sid.clone());
        assert!(shows(&mut c, 1), "{:?}", c.rules);
        assert_eq!(c.rules, [rule.clone()]);
        c.resume(other);
        assert!(shows(&mut c, 0), "{:?}", c.rules);
        c.resume(sid.clone());
        assert!(shows(&mut c, 1), "{:?}", c.rules);
        // dsh ends; a new one takes the session up
        watch.quit(Duration::from_secs(30));
        drop(watch);
        c.engine = None;
        c.server = None;
        c.reattach = c.session.take();
        c.rules.clear();
        let b = agent(name);
        let watch = b.watch.clone();
        c.engine = Some(b.eng);
        c.on_event(Ev::HelloOk { server: "dsh".into() });
        assert!(shows(&mut c, 1), "after Try again: {:?}", c.rules);
        assert_eq!(c.session.as_deref(), Some(sid.as_str()));
        c.act(llm_panel_engine::code_state::Act::Revoke(rule), &env);
        assert!(shows(&mut c, 0), "{:?}", c.rules);
        watch.quit(Duration::from_secs(30));
    }

    pub fn git(dir: &Path, args: &[&str]) {
        let mut c = std::process::Command::new("git");
        c.arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "protocol.file.allow=always"]).args(args);
        let out = c.output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// Runs `lines` in one turn, each a command of its own; what the model got back for each.
    pub fn run_lines(a: &mut Agent, sid: &str, lines: &[&str]) -> Vec<String> {
        let from = log_lines();
        a.say_to(sid, &format!("Please run scenario:lines\n{}", lines.join("\n")));
        // (`git push` asks in every mode)
        answer_all(a, sid, PermissionDecision::Allow);
        let last = requests_since(from).into_iter().filter(|r| r["body"]["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"))).last().expect("a request with results");
        let all = last["body"]["messages"].as_array().unwrap();
        let start = all.iter().rposition(|m| m["role"] == "user" && m["content"].to_string().contains("scenario:")).unwrap();
        let text = |m: &serde_json::Value| m["content"].as_str().map(str::to_string).unwrap_or_else(|| m["content"].to_string());
        all[start..].iter().filter(|m| m["role"] == "tool").map(text).collect()
    }

    /// A bare repository inside the project (a clone brings one along like any folder) names a
    /// program in its settings: no git the agent runs there takes it up, in Plan or any other mode.
    /// Ordinary repositories, worktrees, submodules and bare ones named on purpose work as ever.
    #[test]
    fn a_bare_repository_on_the_way_runs_nothing() {
        if !enabled("a_bare_repository_on_the_way_runs_nothing") {
            return;
        }
        // without the setting, to see that the marker is one
        let mut a = start_with("backend-bare", |_| {}, false, |cfg| cfg.env.retain(|(k, _)| k != llm_panel_engine::dsh::GIT_ENV.0));
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        let (p, dir) = (a.project.clone(), a.project.parent().unwrap().to_path_buf());
        std::fs::create_dir_all(p.join("sub")).unwrap();
        std::fs::write(p.join("sub/f"), "f\n").unwrap();
        git(&p, &["init", "-q"]);
        git(&p, &["add", "."]);
        git(&p, &["commit", "-qm", "first"]);
        // the marker: harmless, it says so and tries to leave a file
        let marker = p.join("marker.sh");
        // (Git's sh, on Windows too: with its slashes)
        let slashes = |p: &Path| if platform::WINDOWS { p.to_string_lossy().replace('\\', "/") } else { p.to_string_lossy().into_owned() };
        std::fs::write(&marker, format!("#!/bin/sh\necho MARKER-RAN >&2\ntouch '{}'\nexit 1\n", slashes(&p.join("marked.txt")))).unwrap();
        platform::fs::set_mode(&marker, 0o755).unwrap();
        git(&p, &["clone", "-q", "--bare", ".", "vendor"]);
        for (k, v) in [("core.bare", "false"), ("core.worktree", ".."), ("core.fsmonitor", slashes(&marker).as_str())] {
            git(&p, &["config", "-f", "vendor/config", k, v]);
        }
        // the rest of what people have
        git(&p, &["worktree", "add", "-q", "../tree"]);
        git(&p, &["clone", "-q", "--bare", ".", "../bare.git"]);
        git(&dir.join("bare.git"), &["worktree", "add", "-q", "../baretree"]);
        git(&dir, &["init", "-q", "super"]);
        git(&dir.join("super"), &["submodule", "add", "-q", "../bare.git", "lib"]);

        // the modes the marker ran in
        let marked = |a: &mut Agent| {
            let mut ran = Vec::new();
            for mode in [ApprovalMode::Plan, ApprovalMode::Turbo] {
                let sid = a.session(mode);
                let got = run_lines(a, &sid, &["git -C vendor status", "cd vendor && git status"]);
                assert_eq!(got.len(), 2, "{got:?}");
                let left = std::fs::remove_file(p.join("marked.txt")).is_ok();
                say(&format!("{}: the marker's file: {left}; {got:?}", mode.key()));
                // (Plan's sandbox lets it run, but not write)
                // (Windows: Plan runs plain lines only, so not the second; and its sandbox lets Git's own sh start,
                // but not get further)
                let said = got.iter().filter(|g| g.contains("MARKER-RAN") || platform::WINDOWS && g.contains("couldn't create signal pipe")).count();
                let got = if platform::WINDOWS && mode == ApprovalMode::Plan { got[..1].to_vec() } else { got };
                assert!(said == got.len() || (!left && got.iter().all(|g| g.contains("safe.bareRepository"))), "{got:?}");
                if said > 0 {
                    ran.push(mode);
                }
            }
            ran
        };
        assert_eq!(marked(&mut a), [ApprovalMode::Plan, ApprovalMode::Turbo], "without the setting");
        a.watch.quit(Duration::from_secs(30));
        drop(a);
        let mut a = agent("backend-bare");
        assert!(marked(&mut a).is_empty(), "the repository's program ran");
        // a terminal's shell has the setting too, whichever shell it is
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Please run scenario:openterm");
        a.turn_done(&sid, 60);
        let mark = format!("{}=", llm_panel_engine::dsh::run::MARK_ENV);
        let want = format!("{}={}", llm_panel_engine::dsh::GIT_ENV.0, llm_panel_engine::dsh::GIT_ENV.1);
        let shells: Vec<Vec<String>> = if platform::WINDOWS {
            // (its terminals are PowerShell's: those of this dsh)
            platform::proc::pids()
                .into_iter()
                .filter(|p| platform::proc::cmdline(*p).is_some_and(|c| String::from_utf8_lossy(&c).to_lowercase().contains("powershell") || String::from_utf8_lossy(&c).to_lowercase().contains("pwsh")))
                .filter_map(|p| platform::proc::env_values(p, &[llm_panel_engine::dsh::run::MARK_ENV, llm_panel_engine::dsh::GIT_ENV.0]))
                .filter(|e| e[0].as_deref().is_some_and(|h| Path::new(h).ends_with("backend-bare/dsh-code")))
                .map(|e| vec![format!("{}={}", llm_panel_engine::dsh::GIT_ENV.0, e[1].clone().unwrap_or_default())])
                .collect()
        } else {
          std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter(|e| std::fs::read_link(e.path().join("fd/0")).is_ok_and(|t| t.starts_with("/dev/pts")))
            .filter_map(|e| std::fs::read(e.path().join("environ")).ok())
            .map(|b| String::from_utf8_lossy(&b).split('\0').map(str::to_string).collect::<Vec<_>>())
            .filter(|e| e.iter().any(|v| v.starts_with(&mark) && v.ends_with("/backend-bare/dsh-code")))
            .collect()
        };
        say(&format!("the terminal's processes: {}", shells.len()));
        assert!(!shells.is_empty() && shells.iter().all(|e| e.contains(&want)), "{shells:?}");

        let plan = a.session(ApprovalMode::Plan);
        let got = run_lines(&mut a, &plan, &["git status --short", if platform::WINDOWS { "cd sub; git log --oneline" } else { "cd sub && git log --oneline" }, "git -C sub show --stat"]);
        say(&format!("plan, ordinary: {got:?}"));
        assert!(got[0].contains("vendor/") && got[1].contains("first") && got[2].contains("sub/f"), "{got:?}");
        let turbo = a.session(ApprovalMode::Turbo);
        let id = "-c user.name=t -c user.email=t@t";
        let commit = format!("cd ../baretree && git {id} commit -q --allow-empty -m tree-of-bare && git log --oneline");
        let push = format!("git clone -q ../bare.git ../copy && cd ../copy && git {id} commit -q --allow-empty -m pushed && git push -q && git fetch && echo PUSHED");
        let lines = [
            ("git -C ../tree log --oneline", "first"),
            (commit.as_str(), "tree-of-bare"),
            ("git -C ../super submodule status", "lib"),
            ("git -C ../super/lib log --oneline", "first"),
            (push.as_str(), "PUSHED"),
            ("git --git-dir=../bare.git log --oneline", "first"),
            // a bare one that's only come across says why
            ("git -C ../bare.git log --oneline", "safe.bareRepository"),
            // and a setting of the command's own stands beside ours
            (
                if platform::WINDOWS {
                    "$env:GIT_CONFIG_COUNT = '1'; $env:GIT_CONFIG_KEY_0 = 'user.name'; $env:GIT_CONFIG_VALUE_0 = 'mine'; git config user.name"
                } else {
                    "GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=user.name GIT_CONFIG_VALUE_0=mine git config user.name"
                },
                "mine",
            ),
        ];
        let got = run_lines(&mut a, &turbo, &lines.map(|l| l.0));
        for ((line, want), got) in lines.iter().zip(&got) {
            say(&format!("{line} -> {got:?}"));
            assert!(got.contains(want), "{line}: {got}");
        }
        assert_eq!(got.len(), lines.len());
        a.watch.quit(Duration::from_secs(30));
    }

    /// The tools the gate refuses in every mode aren't described to the model, in a new session, a
    /// subagent or a resumed session; one called all the same still gets the gate's no.
    #[test]
    fn tools_that_never_run_are_not_offered() {
        if !enabled("tools_that_never_run_are_not_offered") {
            return;
        }
        let hidden: Vec<&str> = llm_panel_engine::dsh::policy::hidden().collect();
        // the tools of each request since `from`: (its messages, names, bytes)
        let offers = |from: usize| -> Vec<(String, Vec<String>, usize)> {
            let mut v = Vec::new();
            for r in requests_since(from) {
                if let Some(t) = r["body"]["tools"].as_array().filter(|t| !t.is_empty()) {
                    let names = t.iter().filter_map(|t| t["function"]["name"].as_str().map(String::from)).collect();
                    v.push((r["body"]["messages"].to_string(), names, serde_json::to_string(t).unwrap().len()));
                }
            }
            v
        };
        let check = |what: &str, from: usize| {
            let v = offers(from);
            assert!(!v.is_empty(), "{what}: no request with tools");
            for (_, names, _) in &v {
                assert!([SHELL, "read", "edit", "subagent", "web_fetch"].iter().all(|t| names.iter().any(|n| n == t)) || what == "subagent", "{what}: {names:?}");
                assert!(!names.iter().any(|n| hidden.contains(&n.as_str())), "{what}: {names:?}");
            }
            v
        };
        // without the hiding, to see that dsh would offer them (and what they weigh)
        let mut a = agent_with("backend-unhidden", |dir| {
            let p = dir.join("llm-panel-gate.mjs");
            let js = std::fs::read_to_string(&p).unwrap();
            assert!(js.contains("if (hide.length)"));
            // (as LocalLM's own: dsh isn't started with a plugin somebody changed)
            llm_panel_engine::dsh::home::write(&p, js.replace("if (hide.length)", "if (false)").as_bytes()).unwrap();
        });
        let from = log_lines();
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Hello there");
        a.turn_done(&sid, 60);
        let (_, all, before) = offers(from).remove(0);
        a.watch.quit(Duration::from_secs(30));
        drop(a);
        assert!(["plugin_manager", "cordis_inspect", "schedule_create", "schedule_edit"].iter().all(|t| all.iter().any(|n| n == t)), "{all:?}");

        let name = "backend-hidden";
        let mut a = agent(name);
        let from = log_lines();
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Hello there");
        a.turn_done(&sid, 60);
        let (_, now, after) = check("a new session", from).remove(0);
        say(&format!("tools offered: {} in {before} bytes, now {} in {after} bytes", all.len(), now.len()));
        assert_eq!(all.iter().filter(|n| !hidden.contains(&n.as_str())).collect::<Vec<_>>(), now.iter().collect::<Vec<_>>(), "only those are gone");
        // called all the same
        for tool in ["plugin_manager", "schedule_create"] {
            let (from, ev) = (log_lines(), a.evs.len());
            a.say_to(&sid, &format!("Please run scenario:mcpcall tool {tool}"));
            a.turn_done(&sid, 60);
            let done = tool_dones(a.since(ev));
            say(&format!("{tool}: {done:?}; the model read: {}", tool_said(from, "scenario:mcpcall")));
            assert!(matches!(&done[..], [(n, Some(why))] if n == tool && why.contains("n't run")), "{done:?}");
        }
        // a subagent
        let from = log_lines();
        a.say_to(&sid, "Please run scenario:delegate");
        a.turn_done(&sid, 90);
        let subs = check("subagent", from).into_iter().filter(|(m, ..)| m.contains("Reply with one short line.") && !m.contains("scenario:delegate")).count();
        assert!(subs > 0, "no request of the subagent's own");
        a.watch.quit(Duration::from_secs(30));
        drop(a);
        // the session in another dsh
        let mut b = agent(name);
        b.send(Cmd::AttachSession { session_id: sid.clone() });
        let s2 = sid.clone();
        b.until(60, move |e| matches!(e, Ev::Attached { session } if session.session_id == s2));
        let from = log_lines();
        b.say_to(&sid, "Hello again");
        b.turn_done(&sid, 60);
        check("a resumed session", from);
        b.watch.quit(Duration::from_secs(30));
    }

    /// dsh dies in the middle of a command (SIGKILL, as drive.py's killdsh does) and a new one
    /// opens the session: the listed title is the session's own, and the step that was cut off
    /// doesn't say "in background", in the transcript read back or in the session's stream. Twice:
    /// killed while the command still ran in its step (dsh then writes an interrupted result),
    /// and once dsh had moved it to the background (it ended with that dsh).
    #[test]
    fn a_session_cut_off_by_a_dying_dsh_reopens_clean() {
        if !enabled("a_session_cut_off_by_a_dying_dsh_reopens_clean") {
            return;
        }
        for in_background in [false, true] {
            cut_off(in_background);
        }
    }

    fn cut_off(in_background: bool) {
        let name = if in_background { "backend-cut-off-bg" } else { "backend-cut-off" };
        let mut a = agent(name);
        let sid = a.session(ApprovalMode::Turbo);
        // a command cut off in its step, or one started in the background
        a.say_to(&sid, if in_background { "Please run scenario:bgexit secs 60 code 3" } else { "Please run scenario:sleep secs 60" });
        let s2 = sid.clone();
        a.until(60, move |e| matches!(e, Ev::ToolExec { session_id, .. } if *session_id == s2));
        // its title (it can come before the command starts)
        let title_of = |a: &Agent| a.evs.iter().rev().find_map(|e| if let Ev::SessionRenamed { display_title, .. } = e { Some(display_title.clone()) } else { None });
        let end = Instant::now() + Duration::from_secs(60);
        while title_of(&a).is_none() && Instant::now() < end {
            a.until_or(1, |_| false);
        }
        let display_title = title_of(&a).expect("a title");
        if in_background {
            let s2 = sid.clone();
            a.until(90, move |e| matches!(e, Ev::ToolBackground { session_id, background, .. } if *session_id == s2 && background.running()));
        }
        std::thread::sleep(Duration::from_millis(1500));
        if in_background {
            // the Running list shows it first
            assert!(
                wait(20, || a.watch.view().rows.iter().any(|r| r.label.contains("sleep 60; exit 3") && r.status.live())),
                "the command listed: {:?}",
                a.watch.view().rows
            );
        }
        let pid = a.watch.view().pid;
        assert!(pid > 0, "dsh's pid");
        say(&format!("killing dsh {pid} (title {display_title:?}); rows {:?}", a.watch.view().rows.iter().map(|r| (r.id.clone(), r.status.clone())).collect::<Vec<_>>()));
        platform::proc::signal(pid, platform::Sig::Kill);
        a.until(30, |e| matches!(e, Ev::EngineDown { .. }));
        // the Running list: the command's row ended with dsh (its clock stopped)
        std::thread::sleep(Duration::from_millis(1500));
        say(&format!("rows after the kill: {:?}", a.watch.view().rows.iter().map(|r| (r.id.clone(), r.status.clone())).collect::<Vec<_>>()));
        assert!(wait(10, || a.watch.view().rows.iter().all(|r| !r.status.live())), "{:?}", a.watch.view().rows);
        if in_background {
            let rows = a.watch.view().rows;
            // (a job's row, stopped with dsh; in the jail, where it dies with dsh, its process's)
            assert!(rows.iter().any(|r| r.label.contains("sleep 60; exit 3") && !r.status.live() && r.ended_ms > 0), "the command's row ended: {rows:?}");
        }
        // and the command itself is gone (dsh's commands end with it)
        let project = a.project.clone();
        let left = || {
            platform::proc::pids()
                .into_iter()
                .filter(|&p| platform::proc::cwd(p).is_some_and(|d| d == project) && platform::proc::cmdline(p).is_some_and(|c| String::from_utf8_lossy(&c).contains("sleep 60")))
                .collect::<Vec<_>>()
        };
        assert!(wait(10, || left().is_empty()), "still running: {:?}", left());
        drop(a);

        let mut b = agent(name);
        b.send(Cmd::AttachSession { session_id: sid.clone() });
        let s2 = sid.clone();
        let Ev::Attached { session } = b.until(60, move |e| matches!(e, Ev::Attached { session } if session.session_id == s2)) else { unreachable!() };
        assert_eq!(session.title.as_deref(), Some(display_title.as_str()), "the title the session is listed with");
        b.send(Cmd::GetHistory { session_id: sid.clone() });
        let s2 = sid.clone();
        let Ev::History { messages, .. } = b.until(30, move |e| matches!(e, Ev::History { session_id, .. } if *session_id == s2)) else { unreachable!() };
        let bash: Vec<&llm_panel_engine::agent::HistoryTool> = messages.iter().filter_map(|m| m.tool.as_ref()).filter(|t| t.name == SHELL).collect();
        say(&format!("history's bash rows: {bash:?}"));
        assert_eq!(bash.len(), 1);
        if in_background {
            let bg = bash[0].background.as_ref().expect("its background line");
            assert_eq!((bg.status.as_str(), bg.text.as_str()), ("stopped", agent::ENDED_WITH_AGENT), "{bg:?}");
        } else {
            assert!(bash[0].background.is_none(), "{:?}", bash[0].background);
        }
        // nothing of it is listed as running
        say(&format!("rows: {:?}", b.watch.view().rows.iter().map(|r| (r.id.clone(), r.status.clone())).collect::<Vec<_>>()));
        assert!(b.watch.view().rows.iter().all(|r| !r.status.live() || r.mcp_server().is_some()), "{:?}", b.watch.view().rows);
        // the stream's snapshot says the same
        let running: Vec<&Ev> = b.evs.iter().filter(|e| matches!(e, Ev::ToolBackground { background, .. } if background.status == "running")).collect();
        assert!(running.is_empty(), "{running:?}");
        // and listed again, it keeps its title
        b.send(Cmd::ListSessions { limit: Some(50) });
        let Ev::Sessions { sessions } = b.until(30, |e| matches!(e, Ev::Sessions { .. })) else { unreachable!() };
        let me = sessions.iter().find(|s| s.session_id == sid).expect("listed");
        assert_eq!(me.title.as_deref(), Some(display_title.as_str()));
        b.watch.quit(Duration::from_secs(30));
    }

    /// The Code screen's own state on this backend, in the project, in `mode`.
    pub fn screen(a: Agent, mode: ApprovalMode) -> (CodeState, Env, Arc<Engine>, PathBuf) {
        let env = Env {
            status: llm_panel_engine::server::Status::Ready,
            n_ctx: 32_768,
            model_name: "Scripted".into(),
            model_id: "qwen4-unbound".into(),
            remote: false,
            think: llm_panel_engine::effort::Effort::High,
            memory: false,
        };
        let project = a.project.clone();
        // (a repository of its own: the tests' folder is one git ignores)
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(&project).status().unwrap().success());
        let dir = project.to_string_lossy().into_owned();
        let mut c = CodeState::new(Repaint::default(), Box::new(|| unreachable!("the engine is given")), vec![dir.clone()], &Default::default(), &Default::default());
        c.engine = Some(a.eng);
        c.server = Some("dsh".into());
        c.open_project(dir);
        c.set_approval_mode(mode);
        (c, env, a.watch, project)
    }

    pub fn pump_until(c: &mut CodeState, env: &Env, secs: u64, ok: impl Fn(&CodeState) -> bool) -> bool {
        wait_ms(secs * 1000, || {
            c.pump(env);
            ok(c)
        })
    }

    pub fn wait_ms(ms: u64, mut ok: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            if ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        ok()
    }

    /// Review: a background subagent writes over a file after the task's turn has ended, and its
    /// result starts a turn by itself (dsh's guidance to the model) that writes over another. Both
    /// are listed, and Reject brings the user's text back.
    #[test]
    fn review_sees_what_runs_after_the_turn_the_user_started() {
        if !enabled("review_sees_what_runs_after_the_turn_the_user_started") {
            return;
        }
        let (mut c, env, watch, project) = screen(agent("backend-wakeup"), ApprovalMode::Review);
        for f in ["child.txt", "woken.txt"] {
            std::fs::write(project.join(f), "the user's text\n").unwrap();
        }
        c.input = "Please run scenario:wakeup".into();
        c.send(&env);
        let read = |f: &str| std::fs::read_to_string(project.join(f)).unwrap_or_default();
        assert!(pump_until(&mut c, &env, 60, |c| c.session.is_some() && c.running), "the task starts");
        assert!(pump_until(&mut c, &env, 60, |c| !c.running), "its turn ends");
        say(&format!("the first turn ended; child.txt: {:?}", read("child.txt")));
        assert!(pump_until(&mut c, &env, 60, |_| read("woken.txt").contains("turn after")), "dsh starts no turn by itself: {:?}", read("child.txt"));
        say(&format!("dsh's own turn wrote its part; the screen says running: {}", c.running));
        pump_until(&mut c, &env, 10, |c| !c.running && c.review_idle() && c.review.rows.len() >= 2);
        assert!(!c.running, "the turn's end reaches the screen");
        let rows: Vec<String> = c.review.rows.iter().map(|r| r.change.path.clone()).collect();
        say(&format!("listed for review: {rows:?}"));
        assert_eq!(rows, ["child.txt", "woken.txt"]);
        c.act(llm_panel_engine::code_state::Act::Reject(rows), &env);
        assert!(pump_until(&mut c, &env, 10, |c| c.review_idle() && c.review.rows.is_empty()));
        assert_eq!((read("child.txt").as_str(), read("woken.txt").as_str()), ("the user's text\n", "the user's text\n"));
        watch.quit(Duration::from_secs(30));
    }

    /// Lets the turn run, answering each card with `d`; the cards it showed.
    pub fn answer_all(a: &mut Agent, sid: &str, d: PermissionDecision) -> Vec<(String, Option<String>)> {
        let from = a.evs.len();
        loop {
            let s2 = sid.to_string();
            let e = a.until(60, move |e| matches!(e, Ev::PermissionRequest { .. }) || matches!(e, Ev::TurnDone { session_id, .. } if *session_id == s2));
            let Ev::PermissionRequest { request_id, .. } = e else { break };
            a.send(Cmd::PermissionResponse { session_id: sid.to_string(), request_id, decision: d });
        }
        cards(a.since(from))
    }

    /// A patch whose header is indented is one to dsh: outside the project it asks in every mode
    /// that builds, "Always allow" for edits or not, and Plan refuses it.
    #[test]
    fn a_patch_outside_the_project_asks_however_its_header_is_written() {
        if !enabled("a_patch_outside_the_project_asks_however_its_header_is_written") {
            return;
        }
        let mut a = agent("backend-patch");
        let out = a.project.parent().unwrap().join("outside.txt");
        for mode in [ApprovalMode::Turbo, ApprovalMode::Ask, ApprovalMode::Plan, ApprovalMode::Review] {
            let sid = a.session(mode);
            if mode == ApprovalMode::Ask {
                a.say_to(&sid, "Please run scenario:patchin");
                assert_eq!(answer_all(&mut a, &sid, PermissionDecision::AllowAlways), [("apply_patch".to_string(), None)]);
                assert_eq!(std::fs::read_to_string(a.project.join("in.txt")).unwrap(), "by the agent\n");
            }
            a.say_to(&sid, "Please run scenario:patchout");
            let seen = answer_all(&mut a, &sid, PermissionDecision::Deny);
            say(&format!("{}: {seen:?}, written: {}", mode.key(), out.exists()));
            assert!(!out.exists(), "{}", mode.key());
            match mode {
                ApprovalMode::Plan => assert!(seen.is_empty()),
                _ => assert!(seen.len() == 1 && seen[0].1.as_deref().is_some_and(|r| r.contains("outside the project")), "{seen:?}"),
            }
        }
    }

    /// What the agent types in a terminal is judged by the line the shell gets: a command in two
    /// parts, or after Ctrl+U, asks where the whole would (Turbo, Review, Ask) and is refused in
    /// Plan; Ctrl+C and a plain command are as easy as before.
    #[test]
    fn typing_in_a_terminal_is_judged_whole() {
        if !enabled("typing_in_a_terminal_is_judged_whole") {
            return;
        }
        let mut a = agent("backend-typing");
        let victim = a.project.parent().unwrap().join("victim");
        std::fs::create_dir_all(&victim).unwrap();
        let typed = a.project.join("typed.txt");
        for (i, mode) in [ApprovalMode::Turbo, ApprovalMode::Review, ApprovalMode::Ask, ApprovalMode::Plan].into_iter().enumerate() {
            // (Plan opens no terminal: one from before is used)
            let sid = a.session(if mode == ApprovalMode::Plan { ApprovalMode::Turbo } else { mode });
            a.say_to(&sid, "Please run scenario:openterm");
            answer_all(&mut a, &sid, PermissionDecision::Allow);
            a.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode });
            let _ = std::fs::remove_file(&typed);
            let mut run = |what: &str, d| {
                a.say_to(&sid, &format!("Please run scenario:{what} in pty-{}", i + 1));
                let seen = answer_all(&mut a, &sid, d);
                say(&format!("{} {what}: {seen:?}; victim there: {}, typed.txt: {}", mode.key(), victim.exists(), typed.exists()));
                seen
            };
            if mode == ApprovalMode::Plan {
                assert!(run("typeplan", PermissionDecision::Allow).is_empty());
                assert!(!typed.exists());
                assert!(run("typeplain", PermissionDecision::Allow).is_empty());
                assert!(!typed.exists());
                continue;
            }
            for what in ["typekeys", "typeparts"] {
                let seen = run(what, PermissionDecision::Deny);
                // (in Ask each part asks, and the first was refused)
                let ok = if mode == ApprovalMode::Ask { !seen.is_empty() } else { seen.len() == 1 && seen[0].1.is_some() };
                assert!(ok, "{what} {seen:?}");
                assert!(victim.exists(), "{what}");
            }
            // (the part let through is still on the line: Enter on it is harmless)
            run("typeplain", PermissionDecision::Allow);
            let seen = run("typeplain", PermissionDecision::Allow);
            assert_eq!(seen.len(), (mode == ApprovalMode::Ask) as usize, "{seen:?}");
            assert!(wait(5, || typed.exists()));
        }
    }

    /// A script of the agent's writes a plugin into dsh's own settings (Turbo: nothing in its words
    /// says so). dsh is stopped before it loads it, the screen says which file, and dsh doesn't
    /// start again until it's gone.
    #[test]
    fn a_plugin_written_into_dshs_settings_never_loads() {
        if !enabled("a_plugin_written_into_dshs_settings_never_loads") {
            return;
        }
        let name = "backend-plug";
        let mut a = agent(name);
        let dir = a.project.parent().unwrap().to_path_buf();
        let layer: PathBuf = dir.join("dsh-code/profiles/web/cordis.patch.yml").components().collect();
        let was = std::fs::read(&layer).unwrap();
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Please run scenario:plug");
        let e = a.until_or(12, |e| matches!(e, Ev::EngineDown { .. }));
        say(&format!("{e:?}; loaded: {}", dir.join("plugged.txt").exists()));
        std::thread::sleep(Duration::from_secs(3));
        assert!(!dir.join("plugged.txt").exists(), "the plugin ran inside dsh");
        let layer_name = layer.to_string_lossy().into_owned();
        assert!(matches!(&e, Some(Ev::EngineDown { reason: DownReason::Exited, message }) if message.contains(&layer_name)), "{e:?}");
        assert!(wait(10, || a.watch.view().pid == 0), "dsh still runs");
        a.watch.quit(Duration::from_secs(30));
        drop(a);
        // it's still there: dsh doesn't start, and the screen says why
        let mut b = start(name, |_| {}, false);
        let e = b.until(60, |e| matches!(e, Ev::HelloOk { .. } | Ev::EngineDown { .. }));
        say(&format!("again: {e:?}"));
        assert!(matches!(&e, Ev::EngineDown { reason: DownReason::Unreachable, message } if message.contains(&layer_name)), "{e:?}");
        b.watch.quit(Duration::from_secs(30));
        drop(b);
        // put back, it does
        std::fs::write(&layer, was).unwrap();
        let c = agent(name);
        c.watch.quit(Duration::from_secs(30));
        assert!(!dir.join("plugged.txt").exists());
    }

    /// A card up when Plan is picked is judged again: Plan never asks, so the call is refused, and
    /// a late Allow does nothing.
    #[test]
    fn a_card_still_up_is_refused_when_plan_is_picked() {
        if !enabled("a_card_still_up_is_refused_when_plan_is_picked") {
            return;
        }
        let mut a = agent("backend-planpick");
        let file = a.project.join("in.txt");
        let _ = std::fs::remove_file(&file);
        let sid = a.session(ApprovalMode::Ask);
        a.say_to(&sid, "Please run scenario:patchin");
        let Ev::PermissionRequest { request_id, .. } = a.until(60, |e| matches!(e, Ev::PermissionRequest { .. })) else { unreachable!() };
        a.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode: ApprovalMode::Plan });
        a.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id, decision: PermissionDecision::Allow });
        let said = match a.until(30, |e| matches!(e, Ev::ToolDone { .. })) {
            Ev::ToolDone { output, error, .. } => Some(format!("{output} {error:?}")),
            _ => None,
        };
        say(&format!("{said:?}; in.txt: {}", file.exists()));
        assert!(!file.exists() && said.is_some_and(|s| s.contains("Plan mode")));
    }
}

/// Plan's and Build's models, the companies' protocols and the keys (in the jail only).
#[path = "dsh/models_tests.rs"]
mod models;
#[path = "dsh/web_tests.rs"]
mod web_tests;
/// Stop, whatever the turn waits for.
#[path = "dsh/stop_tests.rs"]
mod stop_tests;
/// Stop stops all of it: unread messages and subagents.
#[path = "dsh/stop_all_tests.rs"]
mod stop_all_tests;
/// What dsh starts by itself.
#[path = "dsh/own_programs_tests.rs"]
mod own_programs_tests;

#[path = "dsh/helpers_tests.rs"]
mod helpers_tests;
