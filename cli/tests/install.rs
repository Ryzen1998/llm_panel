//! `packaging/linux/install-local.sh` in a home laid out like one that has LLM Panel (the egui
//! app): a first install, one over it, dry runs, `--undo`, and installing again. Everything is in
//! a folder of the test's own; the script gets no other home, and no session bus.
#![cfg(target_os = "linux")]
use std::collections::BTreeMap;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = Command::new("chmod").args(["-R", "u+w"]).arg(&self.0).status();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const STATE: &str = r#"{"profiles":[{"name":"Qwen","use_script":true}],"mystery":1}"#;

impl Home {
    /// LLM Panel as it's installed: program, link, launcher, icon, settings, a chat.
    fn new(name: &str) -> Home {
        let h = Home(std::env::temp_dir().join(format!("locallm-install-{}-{name}", std::process::id())));
        let _ = std::fs::remove_dir_all(&h.0);
        for d in ["local-llm/bin/jcode", "local-llm/chats", ".local/bin", ".local/share/applications", "Desktop", "from"] {
            std::fs::create_dir_all(h.at(d)).unwrap();
        }
        h.write("local-llm/bin/llm-panel", "#!/bin/sh\necho old\n", 0o755);
        h.write("local-llm/llm-panel.svg", "<svg/>", 0o644);
        h.write("local-llm/panel-state.json", STATE, 0o644);
        h.write("local-llm/chats/one.json", "{}", 0o644);
        h.write(".local/share/applications/llm-panel.desktop", &format!("[Desktop Entry]\nName=LLM Panel (mine)\nExec={}/local-llm/bin/llm-panel\n", h.0.display()), 0o644);
        symlink(h.at("local-llm/bin/llm-panel"), h.at(".local/bin/llm-panel")).unwrap();
        for p in ["locallm", "locallm-app"] {
            std::fs::copy(env!("CARGO_BIN_EXE_locallm"), h.at("from").join(p)).unwrap();
        }
        h
    }

    fn at(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }

    fn write(&self, p: &str, text: &str, mode: u32) {
        std::fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
        std::fs::write(self.at(p), text).unwrap();
        std::fs::set_permissions(self.at(p), std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.at(p)).unwrap_or_else(|e| panic!("{p}: {e}"))
    }

    /// The script's exit and all it said.
    fn run(&self, args: &[&str]) -> (bool, String) {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../packaging/linux/install-local.sh");
        let mut c = Command::new("bash");
        c.arg(script).args(args);
        if !args.contains(&"--undo") && !args.contains(&"--from") {
            c.arg("--from").arg(self.at("from"));
        }
        c.env_clear().env("HOME", &self.0).env("PATH", "/usr/bin:/bin").env("LOCALLM_TEST_FAVORITES", "[]");
        let o = c.output().expect("bash runs the script");
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, said) = self.run(args);
        assert!(ok, "{args:?}: {said}");
        said
    }

    /// Every file but the backups: its mode and what's in it, or where it links.
    fn files(&self) -> BTreeMap<String, String> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let (p, name) = (e.path(), e.path().strip_prefix(root).unwrap().to_string_lossy().into_owned());
                // (the menu's caches are the desktop's own)
                if name == "local-llm/backup" || name == "from" || (name.starts_with(".local/share/applications/") && name.ends_with(".cache")) {
                    continue;
                }
                let m = std::fs::symlink_metadata(&p).unwrap();
                if m.is_symlink() {
                    out.insert(name, format!("-> {}", std::fs::read_link(&p).unwrap().display()));
                } else if m.is_dir() {
                    walk(root, &p, out);
                } else {
                    out.insert(name, format!("{:o} {:?}", m.permissions().mode() & 0o777, std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.0, &self.0, &mut out);
        out
    }

    fn backups(&self) -> Vec<PathBuf> {
        let mut v: Vec<_> = std::fs::read_dir(self.at("local-llm/backup")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v
    }

    /// What LocalLM leaves beside it: an app in the menu and on the desktop, the daemon's service
    /// (on at login), keys where they are and where they were at first, a company's model.
    fn use_locallm(&self) {
        let exec = self.at("local-llm/bin/locallm").display().to_string();
        let entry = format!("[Desktop Entry]\nName=Notes\nExec={exec} --app notes-ab12\nX-LLM-Panel-App=notes-ab12\n");
        self.write("local-llm/apps/notes-ab12/app.json", "{}", 0o644);
        self.write(".local/share/applications/llm-panel-app-notes-ab12.desktop", &entry, 0o644);
        self.write("Desktop/llm-panel-app-notes-ab12.desktop", &entry, 0o755);
        self.write(".config/systemd/user/locallm.service", &format!("[Service]\nExecStart=\"{exec}\" daemon\n"), 0o644);
        std::fs::create_dir_all(self.at(".config/systemd/user/default.target.wants")).unwrap();
        symlink(self.at(".config/systemd/user/locallm.service"), self.at(".config/systemd/user/default.target.wants/locallm.service")).unwrap();
        self.write("local-llm/.keys.json", r#"{"version":1,"refs":{"ANTHROPIC_API_KEY":"made-up"}}"#, 0o600);
        self.write("local-llm/.keys/keys.json", r#"{"version":1,"refs":{"OPENAI_API_KEY":"made-up-too"}}"#, 0o600);
        std::fs::set_permissions(self.at("local-llm/.keys"), std::fs::Permissions::from_mode(0o700)).unwrap();
        self.write("local-llm/panel-state.json", r#"{"profiles":[{"id":"p1","name":"Claude","vendor":"anthropic"}]}"#, 0o644);
    }
}

#[test]
fn install_undo_and_install_again() {
    let h = Home::new("whole");
    let before = h.files();
    let said = h.ok(&["--dry-run"]);
    assert!(said.contains("Dry run: nothing was changed.") && h.files() == before && h.backups().is_empty(), "{said}");

    // over LLM Panel
    let said = h.ok(&[]);
    assert!(said.contains("Done: LocalLM is in the app menu"), "{said}");
    assert_eq!(std::fs::read_link(h.at(".local/bin/locallm")).unwrap(), h.at("local-llm/bin/locallm"));
    assert!(!h.at(".local/bin/llm-panel").exists() && !h.at(".local/share/applications/llm-panel.desktop").exists());
    assert_eq!((h.read("local-llm/bin/llm-panel").as_str(), h.read("local-llm/panel-state.json").as_str()), ("#!/bin/sh\necho old\n", STATE));
    assert!(Command::new(h.at("local-llm/bin/locallm")).arg("--version").output().unwrap().status.success());

    // over itself, with what LocalLM made since
    h.use_locallm();
    let used = h.files();
    h.ok(&["--dry-run"]);
    assert_eq!(h.files(), used);
    h.ok(&[]);
    assert_eq!(h.files(), used, "the same programs again change nothing");

    // undo: all as it was, and nothing left that starts a program that's gone
    let n = h.backups().len();
    let said = h.ok(&["--undo", "--dry-run"]);
    assert!(h.files() == used && h.backups().len() == n && said.contains("Dry run"), "{said}");
    let said = h.ok(&["--undo"]);
    for words in ["Your chats and settings stay", "doesn't see API keys", "work again when you install LocalLM again", "no longer starts at login", "come back when you install"] {
        assert!(said.contains(words), "{words}: {said}");
    }
    let now = h.files();
    let mine = ["local-llm/apps/notes-ab12/app.json", "local-llm/.keys.json", "local-llm/.keys/keys.json", "local-llm/panel-state.json"];
    for (f, x) in &now {
        assert!(before.get(f) == Some(x) || mine.contains(&f.as_str()), "left or changed: {f}");
    }
    assert!(before.keys().all(|f| now.contains_key(f)));
    assert!(mine.iter().all(|f| now[*f] == used[*f]), "the keys, the settings and the app stay as they were");
    assert_eq!(std::fs::metadata(h.at("local-llm/.keys")).unwrap().permissions().mode() & 0o777, 0o700);
    // the settings as LocalLM had them, for it to read again
    let kept = h.backups().into_iter().map(|d| d.join("panel-state.json")).find(|f| f.exists()).expect("a copy of the settings");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), h.read("local-llm/panel-state.json"));
    assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);

    // undone twice does no harm; installed again, the apps are back (the daemon's service isn't)
    h.ok(&["--undo"]);
    assert_eq!(h.files(), now);
    h.ok(&[]);
    let mut again = h.files();
    for f in [".config/systemd/user/locallm.service", ".config/systemd/user/default.target.wants/locallm.service"] {
        assert!(!again.contains_key(f));
        again.insert(f.into(), used[f].clone());
    }
    assert_eq!(again, used);
    // a launcher the user takes away after that stays away
    std::fs::remove_file(h.at("Desktop/llm-panel-app-notes-ab12.desktop")).unwrap();
    h.ok(&[]);
    assert!(!h.at("Desktop/llm-panel-app-notes-ab12.desktop").exists());
}

#[test]
fn it_says_why_it_stops() {
    let h = Home::new("stops");
    let before = h.files();
    // a window ldd can't read
    h.write("from/locallm-app", "#!/bin/sh\n", 0o755);
    let (ok, said) = h.run(&[]);
    assert!(!ok && said.contains("can't run on this computer") && said.contains("Nothing was changed"), "{said:?}");
    assert_eq!(h.files(), before);
    std::fs::copy(env!("CARGO_BIN_EXE_locallm"), h.at("from/locallm-app")).unwrap();
    // half way: the menu's folder can't be written
    let apps = h.at(".local/share/applications");
    std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o500)).unwrap();
    let (ok, said) = h.run(&[]);
    assert!(!ok && said.contains("the last step above failed") && said.contains("Run this again"), "{said:?}");
    std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o755)).unwrap();
    h.ok(&[]);
    // a program of the folder runs, also when ~/local-llm is a link
    let sleeps = |from: PathBuf| {
        std::fs::copy("/usr/bin/sleep", h.at("local-llm/bin/helper")).unwrap();
        let mut c = Command::new(from.join("helper")).arg("30").spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let (ok, said) = h.run(&[]);
        c.kill().unwrap();
        c.wait().unwrap();
        assert!(!ok && said.contains("is running") && said.contains("Nothing was changed"), "{said:?}");
    };
    sleeps(h.at("local-llm/bin"));
    std::fs::rename(h.at("local-llm"), h.at("elsewhere")).unwrap();
    symlink(h.at("elsewhere"), h.at("local-llm")).unwrap();
    sleeps(h.at("local-llm/bin"));
    std::fs::remove_file(h.at("local-llm")).unwrap();
    std::fs::rename(h.at("elsewhere"), h.at("local-llm")).unwrap();
    std::fs::remove_file(h.at("local-llm/bin/helper")).unwrap();
    // no LLM Panel to go back to
    std::fs::remove_file(h.at("local-llm/bin/llm-panel")).unwrap();
    let (ok, said) = h.run(&["--undo"]);
    assert!(!ok && said.contains("no LLM Panel to put back") && h.at("local-llm/bin/locallm").exists(), "{said}");
}
