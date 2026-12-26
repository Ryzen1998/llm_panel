//! Artifacts installed as apps of their own (the Qt app's "Install as app"). An installed app is a
//! copy of the artifact in a folder of its own, launchers that start it (`llm-panel-qt --app <id>`)
//! from the desktop's app menu and, if the user wants, from the desktop, and the data the app saves
//! (its pages' local storage and IndexedDB), kept in the same folder:
//!
//! ```text
//! ~/local-llm/apps/<id>/
//!   app.json          the manifest (Manifest)
//!   artifact.<ext>    the copy: the artifact's source as it was installed
//!   previous.<ext>    the copy before the last update, for Undo
//!   icon/<n>.png      the icon at each of ICON_SIZES, as the Qt side drew it; icon/app.ico on Windows
//!   web/              what the app saves (Qt WebEngine's storage for the app's own profile)
//!   lock              held while the app's window is open: one window per app
//! ```
//!
//! Launchers ([`Places`] says where they go):
//! - Linux: `$XDG_DATA_HOME/applications/llm-panel-app-<id>.desktop` and the icon in
//!   `$XDG_DATA_HOME/icons/hicolor/<n>x<n>/apps/`, under that same name. The app's window takes the
//!   name as its Wayland app id and X11 class, so the desktop shows the app's own name and icon and
//!   can pin it. On the desktop, a copy of the `.desktop` file, executable, as desktops want it.
//! - Windows: a shortcut in the Start menu's "LLM Panel apps" folder (and one on the desktop), with
//!   the app's `.ico` and its own AppUserModelID (`LLMPanel.App.<id>`), which the app's process
//!   takes too, so the taskbar shows its window under its own icon and name, and pins it.
//!
//! Nothing here runs a desktop tool (`update-desktop-database`, `gtk-update-icon-cache`,
//! `xdg-desktop-menu`): desktops watch these folders themselves, and a stale icon cache is passed
//! over by touching the icon theme's folder. Nothing outside the app's folder is ever removed but
//! the launchers it made, by their own names, in the places it makes them.
//!
//! The icon is drawn by the Qt side (its look is the design system's) and handed in as PNGs. This
//! module never draws and never names a UI toolkit.
//!
//! Each app has an internet switch ([`Manifest::internet`], off unless the user turns it on). Off,
//! the app's window has the pane's wall: no network at all. On, it reaches the public internet
//! through [`crate::app_net`]'s proxy, never this computer or the local network.
use crate::platform;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The sizes the icon is needed at, in pixels: the Qt side draws one PNG of each.
pub const ICON_SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 128, 256, 512];
/// The sizes the desktop's icon theme gets (hicolor's own folders).
const HICOLOR_SIZES: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];
/// The sizes in the Windows `.ico` (100 % to 250 % scaling, and the big one Explorer shows).
const ICO_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
/// The longest name an app may have, in characters.
pub const NAME_MAX: usize = 60;
/// The biggest artifact that installs (a page with its scripts inline is rarely over 1 MB).
const SOURCE_MAX: usize = 16 << 20;
/// What `app.json` says about its own layout.
const FORMAT: u32 = 1;
/// The kinds of artifact that install, with the extension their copy is saved under.
const KINDS: [(&str, &str); 5] = [("html", "html"), ("react", "jsx"), ("svg", "svg"), ("mermaid", "mmd"), ("markdown", "md")];
/// The Start menu folder the shortcuts go in (Windows).
const MENU_FOLDER: &str = "LocalLM apps";
/// What a launcher says about the app (a menu's tooltip, a shortcut's comment).
const COMMENT: &str = "An app made in LocalLM";
/// A removal the app's folder couldn't finish yet (files still open): `list` leaves it out and
/// `sweep` finishes it.
const REMOVED_MARK: &str = ".removed";

/// How this system starts apps from its menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// `.desktop` files and an icon theme.
    Linux,
    /// `.lnk` shortcuts and `.ico` files.
    Windows,
}

/// Where the apps and their launchers go. [`Places::here`] for the user's own; tests use
/// [`Places::under`] a folder of their own, so they never touch the user's menu or desktop.
#[derive(Clone, Debug)]
pub struct Places {
    /// The apps' own folders (`~/local-llm/apps`).
    pub apps: PathBuf,
    pub system: System,
    /// The menu's folder: `$XDG_DATA_HOME/applications` on Linux, the Start menu's
    /// `Programs\LLM Panel apps` on Windows.
    pub menu: PathBuf,
    /// The icon theme the launchers name their icon in (`$XDG_DATA_HOME/icons/hicolor`); Linux only.
    pub icons: PathBuf,
    /// The desktop's folder, when there is one.
    pub desktop: Option<PathBuf>,
}

impl Places {
    /// The places of the user LocalLM runs as, on this system.
    pub fn here() -> Result<Places, String> {
        let apps = crate::store::root().join("apps");
        if platform::WINDOWS {
            let (programs, desktop) = platform::launcher::known_folders();
            let programs = programs.ok_or("Windows didn't say where the Start menu's folder is.")?;
            return Ok(Places { apps, system: System::Windows, menu: programs.join(MENU_FOLDER), icons: PathBuf::new(), desktop });
        }
        let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).ok_or("HOME isn't set.")?;
        Ok(linux_places(apps, &home, xdg_dir("XDG_DATA_HOME"), xdg_dir("XDG_CONFIG_HOME")))
    }

    /// Everything inside `root`, laid out as on `system` (for tests and trials).
    pub fn under(root: &Path, system: System) -> Places {
        let menu = match system {
            System::Linux => root.join("share/applications"),
            System::Windows => root.join("Start Menu/Programs").join(MENU_FOLDER),
        };
        Places { apps: root.join("local-llm/apps"), system, menu, icons: root.join("share/icons/hicolor"), desktop: Some(root.join("Desktop")) }
    }

    /// An app's own folder.
    pub fn dir(&self, id: &str) -> PathBuf {
        self.apps.join(id)
    }

    /// Where an app's pages keep what they save (its web profile's storage).
    pub fn web_dir(&self, id: &str) -> PathBuf {
        self.dir(id).join("web")
    }

    /// The app's icon at one of [`ICON_SIZES`], as a PNG file.
    pub fn icon(&self, id: &str, size: u32) -> PathBuf {
        self.dir(id).join("icon").join(format!("{size}.png"))
    }

    /// The app's `.ico` (written on Windows only).
    pub fn ico(&self, id: &str) -> PathBuf {
        self.dir(id).join("icon").join("app.ico")
    }
}

/// An absolute folder named by an XDG variable.
fn xdg_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// The Linux places for a home folder and the XDG variables' values.
fn linux_places(apps: PathBuf, home: &Path, data_home: Option<PathBuf>, config_home: Option<PathBuf>) -> Places {
    let data = data_home.unwrap_or_else(|| home.join(".local/share"));
    let config = config_home.unwrap_or_else(|| home.join(".config"));
    let desktop = match std::fs::read_to_string(config.join("user-dirs.dirs")) {
        Ok(t) => desktop_in_user_dirs(&t, home),
        Err(_) => Some(home.join("Desktop")),
    }
    .filter(|d| d.is_dir());
    Places { apps, system: System::Linux, menu: data.join("applications"), icons: data.join("icons/hicolor"), desktop }
}

/// The desktop folder `user-dirs.dirs` names (`XDG_DESKTOP_DIR="$HOME/Desktop"`); none when it
/// names the home folder itself, which is how a desktop folder is turned off.
fn desktop_in_user_dirs(text: &str, home: &Path) -> Option<PathBuf> {
    let line = text.lines().map(str::trim).find(|l| l.starts_with("XDG_DESKTOP_DIR="))?;
    let value = line["XDG_DESKTOP_DIR=".len()..].trim();
    let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
    let mut plain = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            plain.extend(chars.next());
        } else {
            plain.push(c);
        }
    }
    let path = match plain.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(&plain),
    };
    (path.is_absolute() && path != home).then_some(path)
}

/// Where an installed app came from.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The chat's id (`store::Chat::id`).
    pub chat: String,
    /// The artifact's id in that chat (the block's `id`): its versions share it.
    pub artifact: String,
    /// The chat's title when the app was installed, to show where it came from.
    #[serde(default)]
    pub chat_title: String,
}

/// What an earlier copy was, for Undo after an update.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub kind: String,
    pub title: String,
    pub version: u32,
    pub hash: String,
}

/// An installed app (`app.json`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub format: u32,
    pub id: String,
    /// The name the user gave it: its menu entry, window title and shortcuts.
    pub name: String,
    /// The artifact's kind (`html`, `react`, `svg`, `mermaid`, `markdown`).
    pub kind: String,
    /// The artifact's own title.
    pub title: String,
    /// Which version of the artifact in its chat this is (1 is the first); 0 when not known.
    pub version: u32,
    /// The copy's SHA-256, in hex: two versions with the same contents are one.
    pub hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// When it was installed and last updated, in seconds since 1970.
    pub installed: i64,
    pub updated: i64,
    /// Whether it has a launcher on the desktop too.
    pub desktop: bool,
    /// The program its launchers start.
    pub program: String,
    /// Every file made for it outside its own folder (launchers, icons), so removing it removes them.
    #[serde(default)]
    pub launchers: Vec<String>,
    /// The copy before the last update, kept for Undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Snapshot>,
    /// Whether it may use the internet (public addresses only: [`crate::app_net`]). Off unless the
    /// user turned it on; apps installed before the switch existed have it off.
    #[serde(default)]
    pub internet: bool,
}

impl Manifest {
    /// Whether `version` of the artifact the app was made from, with this source, would update it:
    /// a later version, with other contents.
    pub fn updates_to(&self, version: u32, source: &str) -> bool {
        version > self.version && hash(source) != self.hash
    }

    /// The `.desktop` file's name without `.desktop`: also the window's Wayland app id and X11 class
    /// and the icon's name.
    pub fn desktop_id(&self) -> String {
        desktop_id(&self.id)
    }
}

/// The name an app's launchers and window go by on Linux (see [`Manifest::desktop_id`]).
pub fn desktop_id(id: &str) -> String {
    format!("llm-panel-app-{id}")
}

/// The AppUserModelID of an app on Windows: its shortcuts carry it and its process takes it.
pub fn windows_app_id(id: &str) -> String {
    format!("LLMPanel.App.{id}")
}

/// The SHA-256 of an artifact's source, in hex.
pub fn hash(source: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(source.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The extension of a kind's copy; `None` for a kind that doesn't install.
fn ext(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, e)| *e)
}

/// The name as it will be used (spaces trimmed and runs of white space made one space, control
/// characters gone), or what to say under the field when it can't be.
pub fn check_name(name: &str) -> Result<String, String> {
    let clean: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).collect();
    if clean.is_empty() {
        return Err("Give it a name.".into());
    }
    if clean.chars().count() > NAME_MAX {
        return Err(format!("A name can be {NAME_MAX} characters at most."));
    }
    Ok(clean)
}

/// An app id: lower-case ASCII letters, digits and `-`, 1 to 48 of them, no `-` at either end.
pub fn valid_id(id: &str) -> bool {
    (1..=48).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

/// The name in lower-case ASCII letters and digits joined by `-`, at most 32 long ("app" when
/// nothing of it is ASCII).
fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            s.push(c);
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    s.truncate(32);
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "app".into() } else { s }
}

/// A new id for an app of this name: its [`slug`], `-`, and four random letters or digits, so two
/// apps of one name are two apps.
pub fn new_id(name: &str) -> String {
    const ALNUM: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let tail: String = (0..4).map(|_| ALNUM[fastrand::usize(..ALNUM.len())] as char).collect();
    format!("{}-{tail}", slug(name))
}

/// A Windows file name for a shortcut to the app (without `.lnk`): no characters Windows refuses,
/// no trailing dots or spaces, never a device name.
fn file_name(name: &str) -> String {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4",
        "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let spaced: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let mut s: String = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = s.chars().take(80).collect();
    s = cut.trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        s = "App".into();
    }
    // Windows reads the part before the first dot as the device's name, whatever follows
    let stem = &s[..s.find('.').unwrap_or(s.len())];
    if RESERVED.contains(&stem.trim().to_ascii_uppercase().as_str()) {
        let at = stem.trim_end().len();
        s.insert_str(at, " app");
    }
    s
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// What to install: the artifact, the name the user gave it, and the program its launchers start.
pub struct NewApp<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub title: &'a str,
    pub source: &'a str,
    /// Which version of the artifact in its chat (1 is the first); 0 when not known.
    pub version: u32,
    pub origin: Option<Origin>,
    /// A launcher on the desktop too.
    pub desktop: bool,
    /// The internet switch, as the user set it in the install dialog (off by default).
    pub internet: bool,
    /// The program the launchers start (`llm-panel-qt`), by its absolute path.
    pub program: &'a Path,
}

fn check_source(kind: &str, source: &str) -> Result<&'static str, String> {
    let ext = ext(kind).ok_or_else(|| format!("A {kind} artifact can't be installed as an app."))?;
    if source.trim().is_empty() {
        return Err("The artifact is empty.".into());
    }
    if source.len() > SOURCE_MAX {
        return Err(format!("The artifact is {} MB; an app can be {} MB at most.", source.len() >> 20, SOURCE_MAX >> 20));
    }
    Ok(ext)
}

fn check_program(p: &Path) -> Result<String, String> {
    let s = p.to_str().ok_or_else(|| format!("LocalLM's path isn't valid text, so a launcher can't name it: {}", p.display()))?;
    if !p.is_absolute() || s.chars().any(char::is_control) {
        return Err(format!("LocalLM's path can't go in a launcher: {s}"));
    }
    if !p.is_file() {
        return Err(format!("LocalLM's program isn't at {s}."));
    }
    Ok(s.to_string())
}

/// The icon at every size, each a PNG of that size.
fn check_icons(icons: &[(u32, Vec<u8>)]) -> Result<BTreeMap<u32, &[u8]>, String> {
    let mut by_size = BTreeMap::new();
    for (size, png) in icons {
        let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| format!("The {size} px icon isn't a PNG: {e}"))?;
        if (img.width(), img.height()) != (*size, *size) {
            return Err(format!("The {size} px icon is {}×{}.", img.width(), img.height()));
        }
        by_size.insert(*size, png.as_slice());
    }
    if let Some(missing) = ICON_SIZES.iter().find(|s| !by_size.contains_key(s)) {
        return Err(format!("The icon is missing at {missing} px."));
    }
    Ok(by_size)
}

fn io(what: &str, e: impl std::fmt::Display) -> String {
    format!("{what}: {e}")
}

/// Installs an artifact as an app: its folder (the copy, the icon, the manifest), then its
/// launchers. Nothing is left behind when any of it fails.
pub fn install(places: &Places, new: &NewApp, icons: &[(u32, Vec<u8>)]) -> Result<Manifest, String> {
    let name = check_name(new.name)?;
    let ext = check_source(new.kind, new.source)?;
    let program = check_program(new.program)?;
    let pngs = check_icons(icons)?;
    if new.desktop && places.desktop.is_none() {
        return Err("There's no desktop folder to put it on.".into());
    }
    std::fs::create_dir_all(&places.apps).map_err(|e| io("Couldn't make the apps folder", e))?;
    let id = (0..100)
        .map(|_| new_id(&name))
        .find(|id| !places.dir(id).exists() && !places.apps.join(format!(".new-{id}")).exists())
        .ok_or("Couldn't find a free name for the app's folder.")?;
    let t = now();
    let mut m = Manifest {
        format: FORMAT,
        id: id.clone(),
        name,
        kind: new.kind.to_string(),
        title: new.title.trim().to_string(),
        version: new.version,
        hash: hash(new.source),
        origin: new.origin.clone(),
        installed: t,
        updated: t,
        desktop: new.desktop,
        program,
        launchers: Vec::new(),
        previous: None,
        internet: new.internet,
    };

    // the folder is made under another name and renamed when whole, so nobody sees half an app
    let stage = places.apps.join(format!(".new-{id}"));
    let made = (|| -> Result<(), String> {
        let icon_dir = stage.join("icon");
        std::fs::create_dir_all(&icon_dir).map_err(|e| io("Couldn't make the app's folder", e))?;
        std::fs::write(stage.join(format!("artifact.{ext}")), new.source).map_err(|e| io("Couldn't save the artifact", e))?;
        for (size, png) in &pngs {
            std::fs::write(icon_dir.join(format!("{size}.png")), png).map_err(|e| io("Couldn't save the icon", e))?;
        }
        if places.system == System::Windows {
            let bytes = ico(&ICO_SIZES.iter().map(|s| (*s, pngs[s])).collect::<Vec<_>>())?;
            std::fs::write(icon_dir.join("app.ico"), bytes).map_err(|e| io("Couldn't save the icon", e))?;
        }
        write_manifest(&stage, &m)?;
        std::fs::rename(&stage, places.dir(&id)).map_err(|e| io("Couldn't put the app's folder in place", e))
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(e);
    }

    let launched = write_menu_launchers(places, &mut m, &[]).and_then(|()| if m.desktop { write_desktop_launcher(places, &mut m, &[]) } else { Ok(()) });
    if let Err(e) = launched.and_then(|()| write_manifest(&places.dir(&id), &m)) {
        remove_launchers(places, &m, |_| true);
        let _ = std::fs::remove_dir_all(places.dir(&id));
        return Err(e);
    }
    Ok(m)
}

fn write_manifest(dir: &Path, m: &Manifest) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(m).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&dir.join("app.json"), &json).map_err(|e| io("Couldn't save the app's details", e))
}

fn read_manifest(dir: &Path) -> Result<Manifest, String> {
    let bytes = std::fs::read(dir.join("app.json")).map_err(|e| io("Couldn't read the app's details", e))?;
    serde_json::from_slice(&bytes).map_err(|e| io("The app's details are damaged", e))
}

/// The `.desktop` file that starts the app (Desktop Entry Specification 1.5).
fn desktop_entry(m: &Manifest) -> String {
    let did = m.desktop_id();
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.5\nName={}\nComment={}\nExec={} --app {}\nIcon={did}\nTerminal=false\n\
         Categories=Utility;\nStartupNotify=true\nStartupWMClass={did}\nSingleMainWindow=true\nX-LLM-Panel-App={}\n",
        entry_text(&m.name),
        entry_text(COMMENT),
        exec_arg(&m.program),
        m.id,
        m.id
    )
}

/// A string value for a `.desktop` file: backslashes, line breaks and tabs escaped, and a space
/// at the start kept.
fn entry_text(s: &str) -> String {
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            ' ' if i == 0 => o.push_str("\\s"),
            c => o.push(c),
        }
    }
    o
}

/// One argument of an `Exec=` line, always quoted: inside the quotes `"`, `` ` ``, `$` and `\` take
/// a backslash, `%` is doubled (field codes), and then the value's own escaping doubles every
/// backslash again, as the specification has it.
fn exec_arg(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                q.push('\\');
                q.push(c);
            }
            '%' => q.push_str("%%"),
            c => q.push(c),
        }
    }
    q.push('"');
    q.replace('\\', "\\\\")
}

/// Makes a folder's change time now: a desktop that keeps an icon cache older than its icon
/// theme's folder reads the folder again instead (GTK compares the two).
fn touch(dir: &Path) {
    if let Ok(f) = std::fs::File::open(dir) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

/// Writes `bytes` to `path`, making its folder, and records it among the app's launchers.
fn put(m: &mut Manifest, path: PathBuf, bytes: &[u8], mode: u32) -> Result<(), String> {
    crate::store::write_atomic(&path, bytes).map_err(|e| io(&format!("Couldn't write {}", path.display()), e))?;
    m.launchers.push(path.to_string_lossy().into_owned());
    let _ = platform::fs::set_mode(&path, mode);
    Ok(())
}

/// A shortcut's path in `dir` for the app's name that no other file has (`Name (2).lnk`…); a
/// path in `ours` counts as free (the app's own, being made again).
fn free_lnk(dir: &Path, name: &str, ours: &[String]) -> PathBuf {
    let base = file_name(name);
    (1..1000)
        .map(|n| dir.join(if n == 1 { format!("{base}.lnk") } else { format!("{base} ({n}).lnk") }))
        .find(|p| !p.exists() || ours.iter().any(|o| Path::new(o) == p))
        .unwrap_or_else(|| dir.join(format!("{base} ({}).lnk", fastrand::u32(1000..))))
}

/// A shortcut to the app at `lnk` (Windows).
fn put_lnk(places: &Places, m: &mut Manifest, lnk: PathBuf) -> Result<(), String> {
    if let Some(d) = lnk.parent() {
        std::fs::create_dir_all(d).map_err(|e| io(&format!("Couldn't make {}", d.display()), e))?;
    }
    let dir = places.dir(&m.id);
    platform::launcher::shortcut(&lnk, Path::new(&m.program), &format!("--app {}", m.id), &dir, &places.ico(&m.id), COMMENT, &windows_app_id(&m.id))
        .map_err(|e| io(&format!("Couldn't make the shortcut {}", lnk.display()), e))?;
    m.launchers.push(lnk.to_string_lossy().into_owned());
    Ok(())
}

/// The app's place in the menu: on Linux its icon in every hicolor size and its `.desktop` file,
/// on Windows a Start menu shortcut. `ours`: files of the app's that may be written over.
fn write_menu_launchers(places: &Places, m: &mut Manifest, ours: &[String]) -> Result<(), String> {
    match places.system {
        System::Linux => {
            let did = m.desktop_id();
            for size in HICOLOR_SIZES {
                let png = std::fs::read(places.icon(&m.id, size)).map_err(|e| io("Couldn't read the app's icon", e))?;
                put(m, places.icons.join(format!("{size}x{size}/apps/{did}.png")), &png, 0o644)?;
            }
            touch(&places.icons);
            put(m, places.menu.join(format!("{did}.desktop")), desktop_entry(m).as_bytes(), 0o644)
        }
        System::Windows => {
            let lnk = free_lnk(&places.menu, &m.name, ours);
            put_lnk(places, m, lnk)
        }
    }
}

/// The app's launcher on the desktop: a `.desktop` file desktops will run (executable), or a
/// shortcut.
fn write_desktop_launcher(places: &Places, m: &mut Manifest, ours: &[String]) -> Result<(), String> {
    let Some(desk) = places.desktop.clone() else { return Err("There's no desktop folder to put it on.".into()) };
    match places.system {
        System::Linux => {
            let path = desk.join(format!("{}.desktop", m.desktop_id()));
            put(m, path, desktop_entry(m).as_bytes(), 0o755)
        }
        System::Windows => {
            let lnk = free_lnk(&desk, &m.name, ours);
            put_lnk(places, m, lnk)
        }
    }
}

/// Whether `path`, listed among the app's launchers, is one this module made for it: in one of
/// the places launchers go, under the app's own name, a `.desktop` file still marked as the app's,
/// a shortcut that still starts it. Only those are ever removed.
fn is_ours(places: &Places, id: &str, path: &Path) -> bool {
    let did = desktop_id(id);
    let parent = path.parent();
    let in_menu_or_desktop = parent == Some(places.menu.as_path()) || (places.desktop.is_some() && parent == places.desktop.as_deref());
    match path.extension().and_then(|e| e.to_str()) {
        Some("desktop") => {
            in_menu_or_desktop
                && path.file_stem().is_some_and(|s| *s == *did)
                && std::fs::read_to_string(path).is_ok_and(|t| t.lines().any(|l| l.trim() == format!("X-LLM-Panel-App={id}")))
        }
        Some("png") => path.starts_with(&places.icons) && path.file_stem().is_some_and(|s| *s == *did),
        Some("lnk") => in_menu_or_desktop && starts_app(path, id),
        _ => false,
    }
}

/// Whether the shortcut at `path` runs `--app <id>`: its arguments as a shell link stores them, a
/// count of UTF-16 units and then the units (Wine counts a closing NUL too, and writes it). A
/// shortcut of the user's that took the name of one of ours since, or another app's, doesn't.
fn starts_app(path: &Path, id: &str) -> bool {
    let args: Vec<u8> = format!("--app {id}").encode_utf16().flat_map(u16::to_le_bytes).collect();
    let n = (args.len() / 2) as u16;
    let Ok(b) = std::fs::read(path) else { return false };
    b.windows(args.len() + 2).enumerate().any(|(i, w)| {
        let count = u16::from_le_bytes([w[0], w[1]]);
        let end = i + 2 + args.len();
        w[2..] == args[..] && (count == n || (count == n + 1 && b.get(end..end + 2) == Some(&[0, 0][..])))
    })
}

/// Removes the app's launchers that `which` picks, and forgets them.
fn remove_launchers(places: &Places, m: &Manifest, which: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut kept = Vec::new();
    let mut icons = false;
    for l in &m.launchers {
        let p = Path::new(l);
        if !which(p) {
            kept.push(l.clone());
            continue;
        }
        if is_ours(places, &m.id, p) {
            icons |= p.extension().is_some_and(|e| e == "png");
            let _ = std::fs::remove_file(p);
        }
    }
    if icons {
        touch(&places.icons);
    }
    kept
}

fn on_desktop(places: &Places, path: &Path) -> bool {
    places.desktop.as_deref().is_some_and(|d| path.parent() == Some(d))
}

/// The installed apps, by name. Apps whose folder or details are damaged, and apps being removed,
/// are left out.
pub fn list(places: &Places) -> Vec<Manifest> {
    let Ok(rd) = std::fs::read_dir(&places.apps) else { return Vec::new() };
    let mut out: Vec<Manifest> = rd
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().into_string().ok()?;
            let dir = e.path();
            if !valid_id(&id) || !dir.is_dir() || dir.join(REMOVED_MARK).exists() {
                return None;
            }
            read_manifest(&dir).ok().filter(|m| m.id == id && ext(&m.kind).is_some())
        })
        .collect();
    out.sort_by_key(|m| (m.name.to_lowercase(), m.id.clone()));
    out
}

/// An installed app and its copy of the artifact (what `--app <id>` shows).
pub fn load(places: &Places, id: &str) -> Result<(Manifest, String), String> {
    if !valid_id(id) {
        return Err(format!("“{id}” isn't an app's id."));
    }
    let dir = places.dir(id);
    if !dir.is_dir() || dir.join(REMOVED_MARK).exists() {
        return Err("This app isn't installed any more.".into());
    }
    let m = read_manifest(&dir)?;
    let ext = ext(&m.kind).filter(|_| m.id == id).ok_or("The app's details are damaged.")?;
    let source = std::fs::read_to_string(dir.join(format!("artifact.{ext}"))).map_err(|e| io("Couldn't read the app's artifact", e))?;
    Ok((m, source))
}

/// The app made from this artifact of this chat, if one is installed.
pub fn find(places: &Places, chat: &str, artifact: &str) -> Option<Manifest> {
    list(places).into_iter().find(|m| m.origin.as_ref().is_some_and(|o| o.chat == chat && o.artifact == artifact))
}

/// Replaces the app's copy with another version of the artifact. What the app saved stays, and so
/// does the copy it had, for [`undo_update`].
pub fn update(places: &Places, id: &str, kind: &str, title: &str, source: &str, version: u32) -> Result<Manifest, String> {
    let (mut m, old) = load(places, id)?;
    let ext_new = check_source(kind, source)?;
    let dir = places.dir(id);
    let ext_old = ext(&m.kind).unwrap_or("txt");
    for (_, e) in KINDS {
        let _ = std::fs::remove_file(dir.join(format!("previous.{e}")));
    }
    crate::store::write_atomic(&dir.join(format!("previous.{ext_old}")), old.as_bytes()).map_err(|e| io("Couldn't keep the old copy", e))?;
    crate::store::write_atomic(&dir.join(format!("artifact.{ext_new}")), source.as_bytes()).map_err(|e| io("Couldn't save the new version", e))?;
    if ext_new != ext_old {
        let _ = std::fs::remove_file(dir.join(format!("artifact.{ext_old}")));
    }
    m.previous = Some(Snapshot { kind: m.kind.clone(), title: m.title.clone(), version: m.version, hash: m.hash.clone() });
    m.kind = kind.to_string();
    m.title = title.trim().to_string();
    m.version = version;
    m.hash = hash(source);
    m.updated = now();
    write_manifest(&dir, &m)?;
    Ok(m)
}

/// Puts back the copy the last [`update`] replaced.
pub fn undo_update(places: &Places, id: &str) -> Result<Manifest, String> {
    let (mut m, _) = load(places, id)?;
    let prev = m.previous.clone().ok_or("There's no earlier version to go back to.")?;
    let dir = places.dir(id);
    let (ext_now, ext_prev) = (ext(&m.kind).unwrap_or("txt"), ext(&prev.kind).ok_or("The earlier version's kind is damaged.")?);
    let old = std::fs::read(dir.join(format!("previous.{ext_prev}"))).map_err(|e| io("Couldn't read the earlier version", e))?;
    crate::store::write_atomic(&dir.join(format!("artifact.{ext_prev}")), &old).map_err(|e| io("Couldn't put the earlier version back", e))?;
    if ext_now != ext_prev {
        let _ = std::fs::remove_file(dir.join(format!("artifact.{ext_now}")));
    }
    let _ = std::fs::remove_file(dir.join(format!("previous.{ext_prev}")));
    m.kind = prev.kind;
    m.title = prev.title;
    m.version = prev.version;
    m.hash = prev.hash;
    m.previous = None;
    m.updated = now();
    write_manifest(&dir, &m)?;
    Ok(m)
}

/// Puts a launcher on the desktop, or takes it away.
pub fn set_desktop(places: &Places, id: &str, on: bool) -> Result<Manifest, String> {
    let (mut m, _) = load(places, id)?;
    if m.desktop == on {
        return Ok(m);
    }
    if on {
        let ours = m.launchers.clone();
        write_desktop_launcher(places, &mut m, &ours)?;
    } else {
        m.launchers = remove_launchers(places, &m, |p| on_desktop(places, p));
    }
    m.desktop = on;
    write_manifest(&places.dir(id), &m)?;
    Ok(m)
}

/// Turns the app's internet on or off. A window of the app that's open learns of it from its own
/// side (the Qt app); a window started with the internet off gets it at its next start.
pub fn set_internet(places: &Places, id: &str, on: bool) -> Result<Manifest, String> {
    let (mut m, _) = load(places, id)?;
    if m.internet != on {
        m.internet = on;
        m.updated = now();
        write_manifest(&places.dir(id), &m)?;
    }
    Ok(m)
}

/// Removes an app: its launchers and icons, then its folder with its copy and everything it saved.
/// `Ok(false)` when the folder couldn't all go yet (on Windows, while the app is still open): it is
/// already out of the list, and [`sweep`] finishes it later.
pub fn remove(places: &Places, id: &str) -> Result<bool, String> {
    if !valid_id(id) {
        return Err(format!("“{id}” isn't an app's id."));
    }
    let dir = places.dir(id);
    if !dir.is_dir() {
        return Err("This app isn't installed.".into());
    }
    match read_manifest(&dir) {
        Ok(m) if m.id == id => {
            remove_launchers(places, &m, |_| true);
        }
        // damaged details: the launchers that would have its name, wherever they can be known
        _ => {
            let did = desktop_id(id);
            let mut known: Vec<String> = HICOLOR_SIZES.iter().map(|s| places.icons.join(format!("{s}x{s}/apps/{did}.png")).to_string_lossy().into_owned()).collect();
            known.push(places.menu.join(format!("{did}.desktop")).to_string_lossy().into_owned());
            if let Some(d) = &places.desktop {
                known.push(d.join(format!("{did}.desktop")).to_string_lossy().into_owned());
            }
            let stub = Manifest {
                format: FORMAT,
                id: id.into(),
                name: String::new(),
                kind: String::new(),
                title: String::new(),
                version: 0,
                hash: String::new(),
                origin: None,
                installed: 0,
                updated: 0,
                desktop: false,
                program: String::new(),
                launchers: known,
                previous: None,
                internet: false,
            };
            remove_launchers(places, &stub, |_| true);
        }
    }
    // out of the way first (under another name, or marked), so nothing finds half an app
    let gone = places.apps.join(format!(".gone-{id}-{:04x}", fastrand::u16(..)));
    let target = if std::fs::rename(&dir, &gone).is_ok() {
        gone
    } else {
        std::fs::write(dir.join(REMOVED_MARK), b"").map_err(|e| io("Couldn't remove the app", e))?;
        dir
    };
    Ok(std::fs::remove_dir_all(&target).is_ok())
}

/// Finishes what was left half done: removals whose folder couldn't all go, and installs that
/// stopped before their folder was in place (an hour old at least, so a running install is left
/// alone). For LocalLM's start.
pub fn sweep(places: &Places) {
    let Ok(rd) = std::fs::read_dir(&places.apps) else { return };
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        let stale = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < hour_ago);
        if name.starts_with(".gone-") || p.join(REMOVED_MARK).exists() || (name.starts_with(".new-") && stale) {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

/// Makes the launchers of apps whose program is gone (LocalLM moved, or was installed somewhere
/// else) start `program` instead. The ids of the apps it changed.
pub fn repair(places: &Places, program: &Path) -> Vec<String> {
    let Ok(program) = check_program(program) else { return Vec::new() };
    let mut fixed = Vec::new();
    for mut m in list(places) {
        if Path::new(&m.program).is_file() || m.program == program {
            continue;
        }
        let ours = m.launchers.clone();
        m.launchers = remove_launchers(places, &m, |_| true);
        m.program = program.clone();
        let ok = write_menu_launchers(places, &mut m, &ours).and_then(|()| if m.desktop { write_desktop_launcher(places, &mut m, &ours) } else { Ok(()) });
        if write_manifest(&places.dir(&m.id), &m).is_ok() && ok.is_ok() {
            fixed.push(m.id);
        }
    }
    fixed
}

/// Takes every app's launchers away and leaves the apps with what they saved, for LocalLM's
/// uninstaller: [`repair`] makes them again at the first start after LocalLM is back.
pub fn rest(places: &Places) {
    for mut m in list(places) {
        remove_launchers(places, &m, |_| true);
        m.launchers.clear();
        m.program.clear();
        let _ = write_manifest(&places.dir(&m.id), &m);
    }
}

/// The app's window, while it's open: holds the app's lock, so a second window of the same app
/// (whose web storage the first has open) isn't started.
pub struct Running {
    _lock: std::fs::File,
}

/// Takes the app's lock for its window; `None` when another window of the app holds it.
pub fn hold(places: &Places, id: &str) -> Result<Option<Running>, String> {
    if !valid_id(id) {
        return Err(format!("“{id}” isn't an app's id."));
    }
    let path = places.dir(id).join("lock");
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| io("Couldn't open the app's lock", e))?;
    match platform::fs::try_lock(&f, true) {
        Ok(true) => Ok(Some(Running { _lock: f })),
        Ok(false) => Ok(None),
        Err(e) => Err(io("Couldn't take the app's lock", e)),
    }
}

/// How many bytes the app has saved (its web storage), for the list.
pub fn data_size(places: &Places, id: &str) -> u64 {
    fn walk(p: &Path) -> u64 {
        let Ok(rd) = std::fs::read_dir(p) else { return 0 };
        rd.flatten()
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path()),
                Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => 0,
            })
            .sum()
    }
    if valid_id(id) { walk(&places.web_dir(id)) } else { 0 }
}

/// An `.ico` file of these PNGs: below 256 px as 32-bit bitmaps (with the mask old readers want),
/// which every Windows reads; 256 px as the PNG itself, as Windows' own icons have it.
pub fn ico(pngs: &[(u32, &[u8])]) -> Result<Vec<u8>, String> {
    let mut images: Vec<(u32, Vec<u8>)> = Vec::new();
    for (size, png) in pngs {
        if !(1..=256).contains(size) {
            return Err(format!("An icon can't be {size} px."));
        }
        if *size == 256 {
            images.push((*size, png.to_vec()));
            continue;
        }
        let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| format!("The {size} px icon isn't a PNG: {e}"))?.to_rgba8();
        if img.dimensions() != (*size, *size) {
            return Err(format!("The {size} px icon is {}×{}.", img.width(), img.height()));
        }
        let (w, h) = (*size as usize, *size as usize);
        let mask_row = w.div_ceil(32) * 4;
        let mut bmp = Vec::with_capacity(40 + w * h * 4 + mask_row * h);
        // BITMAPINFOHEADER: the height counts the colour rows and the mask's
        for v in [40u32, w as u32, (h * 2) as u32] {
            bmp.extend_from_slice(&v.to_le_bytes());
        }
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        for v in [0u32, (w * h * 4 + mask_row * h) as u32, 0, 0, 0, 0] {
            bmp.extend_from_slice(&v.to_le_bytes());
        }
        // rows bottom up, BGRA
        for y in (0..h).rev() {
            for x in 0..w {
                let [r, g, b, a] = img.get_pixel(x as u32, y as u32).0;
                bmp.extend_from_slice(&[b, g, r, a]);
            }
        }
        // the AND mask: 1 where the picture is fully clear
        for y in (0..h).rev() {
            let mut row = vec![0u8; mask_row];
            for x in 0..w {
                if img.get_pixel(x as u32, y as u32).0[3] == 0 {
                    row[x / 8] |= 0x80 >> (x % 8);
                }
            }
            bmp.extend_from_slice(&row);
        }
        images.push((*size, bmp));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, data) in &images {
        let d = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[d, d, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &images {
        out.extend_from_slice(data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A folder of the test's own (never the user's menu, icons or desktop), removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            static N: AtomicUsize = AtomicUsize::new(0);
            let d = std::env::temp_dir().join(format!("lp-apps-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Scratch(d)
        }

        fn places(&self, system: System) -> Places {
            Places::under(&self.0, system)
        }

        /// A stand-in for LocalLM's program.
        fn program(&self) -> PathBuf {
            let p = self.0.join("bin dir/llm-panel-qt");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"#!/bin/sh\n").unwrap();
            p
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn png(size: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut img = image::RgbaImage::from_pixel(size, size, image::Rgba(rgba));
        // a clear corner, and one pixel that tells rows apart
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        if size > 2 {
            img.put_pixel(1, size - 1, image::Rgba([10, 20, 30, 255]));
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn icons() -> Vec<(u32, Vec<u8>)> {
        ICON_SIZES.iter().map(|s| (*s, png(*s, [110, 139, 255, 255]))).collect()
    }

    fn origin() -> Option<Origin> {
        Some(Origin { chat: "20261221-140212-abc123".into(), artifact: "pomodoro-timer".into(), chat_title: "Pomodoro timer for deep work".into() })
    }

    fn new_app<'a>(program: &'a Path, desktop: bool) -> NewApp<'a> {
        NewApp {
            name: "  Pomodoro   Timer ",
            kind: "react",
            title: "Pomodoro Timer",
            source: "export default function App() { return <p>25:00</p>; }",
            version: 2,
            origin: origin(),
            desktop,
            internet: false,
            program,
        }
    }

    /// Every file under `root`, as paths relative to it.
    fn files(root: &Path) -> Vec<String> {
        fn walk(root: &Path, p: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                let q = e.path();
                if q.is_dir() {
                    walk(root, &q, out);
                } else {
                    out.push(q.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn ids_come_from_the_name_and_are_safe_as_file_names() {
        let id = new_id("Pomodoro Timer");
        assert!(id.starts_with("pomodoro-timer-") && id.len() == "pomodoro-timer-".len() + 4, "{id}");
        assert!(valid_id(&id));
        let some: std::collections::HashSet<String> = (0..20).map(|_| new_id("Pomodoro Timer")).collect();
        assert!(some.len() > 1, "two apps of one name get two ids");
        assert!(new_id("Таймер 🍅").starts_with("app-"));
        assert!(new_id("--Habit  tracker!!--").starts_with("habit-tracker-"));
        let long = new_id(&"word ".repeat(30));
        assert!(valid_id(&long) && long.len() <= 32 + 5, "{long}");
        for bad in ["", "-a", "a-", "A", "a/b", "../x", "a b", "a.b", &"a".repeat(49)] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert_eq!(desktop_id("todo-x1y2"), "llm-panel-app-todo-x1y2");
        assert_eq!(windows_app_id("todo-x1y2"), "LLMPanel.App.todo-x1y2");
    }

    #[test]
    fn names_are_tidied_and_checked() {
        assert_eq!(check_name("  Pomodoro \t Timer\n").unwrap(), "Pomodoro Timer");
        assert_eq!(check_name("").unwrap_err(), "Give it a name.");
        assert_eq!(check_name(" \n\t ").unwrap_err(), "Give it a name.");
        assert!(check_name(&"x".repeat(NAME_MAX)).is_ok());
        assert_eq!(check_name(&"x".repeat(NAME_MAX + 1)).unwrap_err(), "A name can be 60 characters at most.");
        assert_eq!(check_name("Ünïcode 🍅 ok").unwrap(), "Ünïcode 🍅 ok");
        // Windows file names
        assert_eq!(file_name("Pomodoro Timer"), "Pomodoro Timer");
        assert_eq!(file_name("a/b:c*d?\"e\"<f>|g\\h"), "a b c d e f g h");
        assert_eq!(file_name("Notes..."), "Notes");
        assert_eq!(file_name("con"), "con app");
        assert_eq!(file_name("LPT1.txt"), "LPT1 app.txt");
        assert_eq!(file_name("Nul . notes"), "Nul app . notes");
        assert_eq!(file_name("???"), "App");
    }

    #[test]
    fn a_desktop_entry_quotes_the_program_and_escapes_the_name() {
        assert_eq!(exec_arg("/opt/llm panel/llm-panel-qt"), "\"/opt/llm panel/llm-panel-qt\"");
        // inside quotes: \$ (one backslash), then the value's escaping doubles it
        assert_eq!(exec_arg("/a$b"), "\"/a\\\\$b\"");
        assert_eq!(exec_arg("/a\"b"), "\"/a\\\\\"b\"");
        assert_eq!(exec_arg("/a\\b"), "\"/a\\\\\\\\b\"");
        assert_eq!(exec_arg("/100%/x"), "\"/100%%/x\"");
        assert_eq!(entry_text(" lead\\back"), "\\slead\\\\back");
        let m = Manifest {
            format: FORMAT,
            id: "pomodoro-timer-ab12".into(),
            name: "Pomodoro Timer".into(),
            kind: "react".into(),
            title: "Pomodoro Timer".into(),
            version: 2,
            hash: hash("x"),
            origin: None,
            installed: 0,
            updated: 0,
            desktop: false,
            program: "/home/me/local-llm/bin/llm-panel-qt".into(),
            launchers: vec![],
            previous: None,
            internet: false,
        };
        let e = desktop_entry(&m);
        for line in [
            "[Desktop Entry]",
            "Type=Application",
            "Name=Pomodoro Timer",
            "Exec=\"/home/me/local-llm/bin/llm-panel-qt\" --app pomodoro-timer-ab12",
            "Icon=llm-panel-app-pomodoro-timer-ab12",
            "StartupWMClass=llm-panel-app-pomodoro-timer-ab12",
            "Terminal=false",
            "X-LLM-Panel-App=pomodoro-timer-ab12",
        ] {
            assert!(e.lines().any(|l| l == line), "{line} in:\n{e}");
        }
        assert!(e.ends_with('\n') && !e.contains("\n\n"));
    }

    #[test]
    fn the_desktop_folder_comes_from_user_dirs() {
        if platform::WINDOWS {
            // user-dirs.dirs is Linux's; Windows says where its desktop is (known_folders)
            return;
        }
        let s = Scratch::new();
        let home = s.0.join("home");
        let desk = home.join("Schreibtisch");
        std::fs::create_dir_all(&desk).unwrap();
        let text = "# written by xdg-user-dirs-update\nXDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\n";
        assert_eq!(desktop_in_user_dirs(text, &home), Some(desk.clone()));
        assert_eq!(desktop_in_user_dirs("XDG_DESKTOP_DIR=\"/srv/desk\"", &home), Some(PathBuf::from("/srv/desk")));
        assert_eq!(desktop_in_user_dirs("XDG_DESKTOP_DIR=\"$HOME/\"", &home), None, "the home folder itself turns the desktop off");
        assert_eq!(desktop_in_user_dirs("XDG_DESKTOP_DIR=\"$HOME\"", &home), None);
        assert_eq!(desktop_in_user_dirs("XDG_MUSIC_DIR=\"$HOME/Music\"", &home), None);

        let config = s.0.join("config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("user-dirs.dirs"), text).unwrap();
        let p = linux_places(s.0.join("apps"), &home, Some(s.0.join("data")), Some(config.clone()));
        assert_eq!(p.system, System::Linux);
        assert_eq!(p.menu, s.0.join("data/applications"));
        assert_eq!(p.icons, s.0.join("data/icons/hicolor"));
        assert_eq!(p.desktop, Some(desk));
        // no user-dirs.dirs: ~/Desktop if there is one; a desktop folder that isn't there is none
        let p = linux_places(s.0.join("apps"), &home, None, Some(s.0.join("nowhere")));
        assert_eq!(p.menu, home.join(".local/share/applications"));
        assert_eq!(p.desktop, None);
        std::fs::create_dir_all(home.join("Desktop")).unwrap();
        assert_eq!(linux_places(s.0.join("apps"), &home, None, Some(s.0.join("nowhere"))).desktop, Some(home.join("Desktop")));
    }

    #[test]
    fn install_makes_the_folder_the_menu_entry_and_the_icons() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, false), &icons()).unwrap();
        assert_eq!(m.name, "Pomodoro Timer");
        assert!(m.id.starts_with("pomodoro-timer-"));
        assert_eq!((m.kind.as_str(), m.version, m.desktop), ("react", 2, false));
        assert_eq!(m.program, program.to_str().unwrap());
        assert_eq!(m.origin, origin());
        assert_eq!(m.hash, hash("export default function App() { return <p>25:00</p>; }"));

        let did = format!("llm-panel-app-{}", m.id);
        let mut want: Vec<String> = HICOLOR_SIZES.iter().map(|n| format!("share/icons/hicolor/{n}x{n}/apps/{did}.png")).collect();
        want.push(format!("share/applications/{did}.desktop"));
        let mut app_files: Vec<String> = ICON_SIZES.iter().map(|n| format!("local-llm/apps/{}/icon/{n}.png", m.id)).collect();
        app_files.push(format!("local-llm/apps/{}/app.json", m.id));
        app_files.push(format!("local-llm/apps/{}/artifact.jsx", m.id));
        want.extend(app_files);
        want.push("bin dir/llm-panel-qt".into());
        want.sort();
        assert_eq!(files(&s.0), want);
        assert_eq!(m.launchers.len(), HICOLOR_SIZES.len() + 1);

        let entry = std::fs::read_to_string(places.menu.join(format!("{did}.desktop"))).unwrap();
        assert!(entry.contains(&format!("Exec={} --app {}\n", exec_arg(program.to_str().unwrap()), m.id)), "{entry}");
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&std::fs::metadata(places.menu.join(format!("{did}.desktop"))).unwrap()) & 0o777, 0o644);
        }
        assert_eq!(std::fs::read(places.icons.join(format!("48x48/apps/{did}.png"))).unwrap(), png(48, [110, 139, 255, 255]));

        assert_eq!(list(&places), vec![m.clone()]);
        let (loaded, source) = load(&places, &m.id).unwrap();
        assert_eq!(loaded, m);
        assert_eq!(source, "export default function App() { return <p>25:00</p>; }");
        assert_eq!(find(&places, "20261221-140212-abc123", "pomodoro-timer"), Some(m.clone()));
        assert_eq!(find(&places, "20261221-140212-abc123", "other"), None);
    }

    #[test]
    fn the_desktop_gets_an_executable_launcher_only_when_asked() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, true), &icons()).unwrap();
        let on_desk = places.desktop.as_ref().unwrap().join(format!("{}.desktop", m.desktop_id()));
        assert!(m.launchers.contains(&on_desk.to_string_lossy().into_owned()));
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&std::fs::metadata(&on_desk).unwrap()) & 0o777, 0o755, "desktops run only executable launchers");
        }
        assert_eq!(std::fs::read_to_string(&on_desk).unwrap(), desktop_entry(&m));

        let off = set_desktop(&places, &m.id, false).unwrap();
        assert!(!off.desktop && !on_desk.exists());
        assert!(places.menu.join(format!("{}.desktop", m.desktop_id())).exists(), "the menu entry stays");
        assert_eq!(off.launchers.len(), HICOLOR_SIZES.len() + 1);
        let on = set_desktop(&places, &m.id, true).unwrap();
        assert!(on.desktop && on_desk.exists());
        assert_eq!(load(&places, &m.id).unwrap().0, on);

        let mut no_desk = places.clone();
        no_desk.desktop = None;
        let e = install(&no_desk, &new_app(&program, true), &icons()).unwrap_err();
        assert_eq!(e, "There's no desktop folder to put it on.");
    }

    #[test]
    fn a_bad_install_leaves_nothing_behind() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let mut short = icons();
        short.retain(|(n, _)| *n != 40);
        assert_eq!(install(&places, &new_app(&program, false), &short).unwrap_err(), "The icon is missing at 40 px.");
        let mut wrong = icons();
        wrong[3].1 = png(31, [0, 0, 0, 255]);
        assert_eq!(install(&places, &new_app(&program, false), &wrong).unwrap_err(), "The 32 px icon is 31×31.");
        let mut garbage = icons();
        garbage[0].1 = b"GIF89a".to_vec();
        assert!(install(&places, &new_app(&program, false), &garbage).unwrap_err().starts_with("The 16 px icon isn't a PNG"));
        let mut bad = new_app(&program, false);
        bad.kind = "pdf";
        assert_eq!(install(&places, &bad, &icons()).unwrap_err(), "A pdf artifact can't be installed as an app.");
        bad = new_app(&program, false);
        bad.name = "   ";
        assert_eq!(install(&places, &bad, &icons()).unwrap_err(), "Give it a name.");
        bad = new_app(&program, false);
        bad.source = " \n ";
        assert_eq!(install(&places, &bad, &icons()).unwrap_err(), "The artifact is empty.");
        let gone = s.0.join("not/there");
        bad = new_app(&gone, false);
        assert!(install(&places, &bad, &icons()).unwrap_err().starts_with("LocalLM's program isn't at"));
        assert_eq!(files(&s.0), vec!["bin dir/llm-panel-qt".to_string()]);

        // a launcher that can't be written: the folder and the launchers already made go again
        std::fs::create_dir_all(places.menu.parent().unwrap()).unwrap();
        std::fs::write(&places.menu, b"a file where the menu's folder should be").unwrap();
        let e = install(&places, &new_app(&program, false), &icons()).unwrap_err();
        assert!(e.starts_with("Couldn't write"), "{e}");
        assert!(list(&places).is_empty());
        assert!(std::fs::read_dir(&places.apps).unwrap().next().is_none(), "no app folder left");
        assert!(files(&places.icons).is_empty(), "no icon left: {:?}", files(&places.icons));
    }

    #[test]
    fn the_internet_switch_is_off_unless_turned_on_and_is_kept() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, false), &icons()).unwrap();
        assert!(!m.internet, "off by default");
        let on = install(&places, &NewApp { internet: true, ..new_app(&program, false) }, &icons()).unwrap();
        assert!(on.internet && load(&places, &on.id).unwrap().0.internet);
        assert!(set_internet(&places, &m.id, true).unwrap().internet);
        assert!(load(&places, &m.id).unwrap().0.internet);
        assert!(!set_internet(&places, &m.id, false).unwrap().internet);
        assert!(!load(&places, &m.id).unwrap().0.internet);
        // an app installed before the switch existed: off
        let json = places.dir(&m.id).join("app.json");
        let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
        v.as_object_mut().unwrap().remove("internet");
        std::fs::write(&json, serde_json::to_vec(&v).unwrap()).unwrap();
        assert!(!load(&places, &m.id).unwrap().0.internet);
        assert!(set_internet(&places, "no-such-app", true).is_err());
    }

    #[test]
    fn update_replaces_the_copy_and_keeps_what_the_app_saved() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, false), &icons()).unwrap();
        let saved = places.web_dir(&m.id).join("Local Storage/leveldb/000003.log");
        std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
        std::fs::write(&saved, b"todo: buy milk").unwrap();
        assert_eq!(data_size(&places, &m.id), 14);

        assert!(m.updates_to(3, "v3"));
        assert!(!m.updates_to(2, "v3"), "not a later version");
        assert!(!m.updates_to(3, "export default function App() { return <p>25:00</p>; }"), "the same contents");

        let u = update(&places, &m.id, "html", "Pomodoro Timer (page)", "<!DOCTYPE html><p>50:00</p>", 3).unwrap();
        assert_eq!((u.kind.as_str(), u.version, u.title.as_str()), ("html", 3, "Pomodoro Timer (page)"));
        assert_eq!(u.hash, hash("<!DOCTYPE html><p>50:00</p>"));
        assert_eq!((u.id.as_str(), u.name.as_str(), &u.launchers), (m.id.as_str(), m.name.as_str(), &m.launchers));
        assert_eq!(u.previous, Some(Snapshot { kind: "react".into(), title: "Pomodoro Timer".into(), version: 2, hash: m.hash.clone() }));
        assert_eq!(load(&places, &m.id).unwrap().1, "<!DOCTYPE html><p>50:00</p>");
        let dir = places.dir(&m.id);
        assert!(!dir.join("artifact.jsx").exists() && dir.join("previous.jsx").exists());
        assert_eq!(std::fs::read(&saved).unwrap(), b"todo: buy milk");

        let back = undo_update(&places, &m.id).unwrap();
        assert_eq!((back.kind.as_str(), back.version, back.hash.as_str(), back.previous.as_ref()), ("react", 2, m.hash.as_str(), None));
        assert_eq!(load(&places, &m.id).unwrap().1, "export default function App() { return <p>25:00</p>; }");
        assert!(!dir.join("artifact.html").exists() && !dir.join("previous.jsx").exists());
        assert_eq!(undo_update(&places, &m.id).unwrap_err(), "There's no earlier version to go back to.");
        assert_eq!(std::fs::read(&saved).unwrap(), b"todo: buy milk");
    }

    #[test]
    fn remove_takes_everything_it_made_and_nothing_else() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let keep = install(&places, &new_app(&program, true), &icons()).unwrap();
        let m = install(&places, &new_app(&program, true), &icons()).unwrap();
        assert_ne!(keep.id, m.id);
        std::fs::create_dir_all(places.web_dir(&m.id)).unwrap();
        std::fs::write(places.web_dir(&m.id).join("IndexedDB"), b"x").unwrap();
        // someone else's files beside the launchers stay
        std::fs::write(places.menu.join("firefox.desktop"), b"[Desktop Entry]\nName=Firefox\n").unwrap();
        std::fs::write(places.desktop.as_ref().unwrap().join("notes.txt"), b"mine").unwrap();
        let before = files(&s.0);

        assert!(remove(&places, &m.id).unwrap());
        let after = files(&s.0);
        let gone: Vec<&String> = before.iter().filter(|f| !after.contains(f)).collect();
        assert!(gone.iter().all(|f| f.contains(&m.id)), "{gone:#?}");
        assert!(after.iter().all(|f| !f.contains(&m.id)), "{after:#?}");
        assert_eq!(gone.len(), HICOLOR_SIZES.len() + 2 + ICON_SIZES.len() + 3, "{gone:#?}");
        assert_eq!(list(&places), vec![keep.clone()]);
        assert!(std::fs::read_dir(&places.apps).unwrap().flatten().all(|e| e.file_name() == *keep.id));
        assert_eq!(remove(&places, &m.id).unwrap_err(), "This app isn't installed.");
        assert!(remove(&places, "../keep").is_err());
    }

    #[test]
    fn a_launcher_that_isnt_ours_any_more_is_left_alone() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, true), &icons()).unwrap();
        let menu = places.menu.join(format!("{}.desktop", m.desktop_id()));
        // the user (or another program) wrote their own entry over it
        std::fs::write(&menu, b"[Desktop Entry]\nName=Mine now\nExec=true\n").unwrap();
        // and the manifest names a file outside the launchers' places
        let elsewhere = s.0.join("precious.txt");
        std::fs::write(&elsewhere, b"keep").unwrap();
        let mut tampered = read_manifest(&places.dir(&m.id)).unwrap();
        tampered.launchers.push(elsewhere.to_string_lossy().into_owned());
        tampered.launchers.push(places.menu.join("firefox.desktop").to_string_lossy().into_owned());
        std::fs::write(places.menu.join("firefox.desktop"), b"[Desktop Entry]\nX-LLM-Panel-App=").unwrap();
        write_manifest(&places.dir(&m.id), &tampered).unwrap();

        assert!(remove(&places, &m.id).unwrap());
        assert!(menu.exists() && elsewhere.exists() && places.menu.join("firefox.desktop").exists());
        assert!(!places.desktop.as_ref().unwrap().join(format!("{}.desktop", m.desktop_id())).exists());
    }

    #[test]
    fn a_folder_that_cant_go_yet_is_out_of_the_list_and_swept_later() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, false), &icons()).unwrap();
        // a folder whose files can't be removed yet (as Windows has it while the app is open)
        let stuck = places.web_dir(&m.id).join("held");
        std::fs::create_dir_all(&stuck).unwrap();
        std::fs::write(stuck.join("data"), b"x").unwrap();
        platform::fs::set_mode(&stuck, 0o500).unwrap();
        let removed = remove(&places, &m.id).unwrap();
        let left: Vec<PathBuf> = std::fs::read_dir(&places.apps).unwrap().flatten().map(|e| e.path()).collect();
        if removed {
            // running as root: nothing is ever held
            assert!(left.is_empty());
            return;
        }
        assert_eq!(left.len(), 1);
        assert!(left[0].file_name().unwrap().to_string_lossy().starts_with(&format!(".gone-{}-", m.id)));
        assert!(list(&places).is_empty());
        assert!(load(&places, &m.id).is_err());
        assert!(!places.menu.join(format!("{}.desktop", m.desktop_id())).exists(), "the launchers go at once");
        let held = left[0].join("web/held");
        sweep(&places);
        assert!(left[0].exists(), "still held");
        platform::fs::set_mode(&held, 0o700).unwrap();
        sweep(&places);
        assert!(std::fs::read_dir(&places.apps).unwrap().next().is_none());
    }

    #[test]
    fn sweep_finishes_removals_and_leaves_running_installs() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, false), &icons()).unwrap();
        std::fs::create_dir_all(places.apps.join(".gone-old-ab12-0001/web")).unwrap();
        std::fs::create_dir_all(places.apps.join(".new-fresh-ab12/icon")).unwrap();
        let marked = places.apps.join("marked-ab12");
        std::fs::create_dir_all(&marked).unwrap();
        std::fs::write(marked.join(REMOVED_MARK), b"").unwrap();
        sweep(&places);
        let mut left: Vec<String> = std::fs::read_dir(&places.apps).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, vec![".new-fresh-ab12".to_string(), m.id.clone()]);
    }

    #[test]
    fn repair_points_launchers_at_the_program_when_the_old_one_is_gone() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let old = s.program();
        let m = install(&places, &new_app(&old, true), &icons()).unwrap();
        let moved = s.0.join("new place/llm-panel-qt");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::write(&moved, b"").unwrap();
        assert!(repair(&places, &moved).is_empty(), "the old program is still there");
        std::fs::remove_file(&old).unwrap();
        assert_eq!(repair(&places, &moved), vec![m.id.clone()]);
        let fixed = load(&places, &m.id).unwrap().0;
        assert_eq!(fixed.program, moved.to_str().unwrap());
        assert_eq!(fixed.launchers.len(), m.launchers.len());
        for f in [places.menu.join(format!("{}.desktop", m.desktop_id())), places.desktop.as_ref().unwrap().join(format!("{}.desktop", m.desktop_id()))] {
            let t = std::fs::read_to_string(&f).unwrap();
            assert!(t.contains(&format!("Exec={} --app {}", exec_arg(moved.to_str().unwrap()), m.id)), "{t}");
        }
        assert!(repair(&places, &moved).is_empty(), "nothing left to do");
        // LocalLM's uninstaller takes the launchers, not the app; they're back at the next start
        rest(&places);
        let (m, _) = load(&places, &m.id).unwrap();
        assert!(m.launchers.is_empty() && places.dir(&m.id).is_dir());
        assert_eq!(repair(&places, &moved), vec![m.id.clone()]);
        let (m, _) = load(&places, &m.id).unwrap();
        assert!(!m.launchers.is_empty() && m.launchers.iter().all(|l| Path::new(l).is_file()), "{:?}", m.launchers);
    }

    #[test]
    fn one_window_per_app() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, false), &icons()).unwrap();
        let first = hold(&places, &m.id).unwrap();
        assert!(first.is_some());
        assert!(hold(&places, &m.id).unwrap().is_none(), "a second window waits for the first");
        drop(first);
        assert!(hold(&places, &m.id).unwrap().is_some());
        assert!(hold(&places, "../x").is_err());
    }

    #[test]
    fn damaged_folders_are_left_out_of_the_list() {
        let s = Scratch::new();
        let places = s.places(System::Linux);
        let program = s.program();
        let m = install(&places, &new_app(&program, false), &icons()).unwrap();
        std::fs::create_dir_all(places.apps.join("no-details-ab12")).unwrap();
        std::fs::create_dir_all(places.apps.join("bad-json-ab12")).unwrap();
        std::fs::write(places.apps.join("bad-json-ab12/app.json"), b"{").unwrap();
        let other = places.apps.join("not-its-own-ab12");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::copy(places.dir(&m.id).join("app.json"), other.join("app.json")).unwrap();
        std::fs::create_dir_all(places.apps.join("UPPER")).unwrap();
        assert_eq!(list(&places), vec![m.clone()]);
        assert!(load(&places, "not-its-own-ab12").is_err());
        // removing a damaged one still removes its folder, and any launcher under its name
        let did = desktop_id("bad-json-ab12");
        std::fs::write(places.menu.join(format!("{did}.desktop")), "X-LLM-Panel-App=bad-json-ab12\n").unwrap();
        assert!(remove(&places, "bad-json-ab12").unwrap());
        assert!(!places.apps.join("bad-json-ab12").exists() && !places.menu.join(format!("{did}.desktop")).exists());
    }

    #[test]
    fn an_ico_holds_bitmaps_and_the_big_png() {
        let pngs: Vec<(u32, Vec<u8>)> = ICO_SIZES.iter().map(|s| (*s, png(*s, [200, 100, 50, 255]))).collect();
        let refs: Vec<(u32, &[u8])> = pngs.iter().map(|(s, p)| (*s, p.as_slice())).collect();
        let ico = ico(&refs).unwrap();
        let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes([ico[i], ico[i + 1], ico[i + 2], ico[i + 3]]);
        assert_eq!((u16_at(0), u16_at(2), u16_at(4) as usize), (0, 1, ICO_SIZES.len()));
        let mut end = 6 + 16 * ICO_SIZES.len();
        for (i, size) in ICO_SIZES.iter().enumerate() {
            let e = 6 + 16 * i;
            let dim = if *size == 256 { 0 } else { *size as u8 };
            assert_eq!((ico[e], ico[e + 1], u16_at(e + 4), u16_at(e + 6)), (dim, dim, 1, 32), "entry {size}");
            let (len, at) = (u32_at(e + 8) as usize, u32_at(e + 12) as usize);
            assert_eq!(at, end, "images follow each other");
            end += len;
            let img = &ico[at..at + len];
            if *size == 256 {
                assert_eq!(img, pngs[i].1.as_slice(), "the big one is the PNG itself");
                continue;
            }
            let n = *size as usize;
            let mask_row = n.div_ceil(32) * 4;
            assert_eq!(len, 40 + n * n * 4 + mask_row * n);
            let hdr = |k: usize| u32::from_le_bytes([img[k], img[k + 1], img[k + 2], img[k + 3]]);
            assert_eq!((hdr(0), hdr(4), hdr(8)), (40, *size, size * 2));
            // rows are bottom up: the first row stored is the picture's last
            let px = |x: usize, y_from_bottom: usize| &img[40 + (y_from_bottom * n + x) * 4..40 + (y_from_bottom * n + x) * 4 + 4];
            assert_eq!(px(1, 0), [30, 20, 10, 255], "BGRA, the bottom row first ({size})");
            assert_eq!(px(0, n - 1), [0, 0, 0, 0], "the clear corner is the top row's ({size})");
            assert_eq!(px(5, n / 2), [50, 100, 200, 255]);
            // the mask: only the clear corner (top-left: the mask's last row, first bit)
            let mask = &img[40 + n * n * 4..];
            assert_eq!(mask[(n - 1) * mask_row], 0x80, "{size}");
            assert_eq!(mask.iter().map(|b| b.count_ones()).sum::<u32>(), 1, "{size}");
        }
        assert_eq!(end, ico.len());
        assert!(super::ico(&[(512, &pngs[0].1)]).is_err());
        assert!(super::ico(&[(16, &pngs[1].1)]).is_err(), "a 20 px picture called 16");
    }

    #[test]
    fn a_shortcut_is_ours_only_while_it_starts_the_app() {
        let s = Scratch::new();
        let places = s.places(System::Windows);
        std::fs::create_dir_all(&places.menu).unwrap();
        // the start of a shell link, then its arguments as Windows stores them (a count, the
        // units), or as Wine does (the count of the units and a closing NUL, then both), then more
        let lnk = |dir: &Path, name: &str, args: &str, wine: bool| {
            let mut units: Vec<u16> = args.encode_utf16().collect();
            if wine {
                units.push(0);
            }
            let mut b = vec![0x4c, 0, 0, 0, 1, 0x14, 2, 0];
            b.extend((units.len() as u16).to_le_bytes());
            b.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            b.extend([0x10, 0, b'C', 0]);
            let p = dir.join(name);
            std::fs::write(&p, b).unwrap();
            p
        };
        for wine in [false, true] {
            let id = "timer-ab12";
            assert!(is_ours(&places, id, &lnk(&places.menu, "Timer.lnk", "--app timer-ab12", wine)), "wine: {wine}");
            assert!(!is_ours(&places, id, &lnk(&places.menu, "Timer (2).lnk", "--app timer-ab12x", wine)), "another app's ({wine})");
            assert!(!is_ours(&places, id, &lnk(&places.menu, "Timer (3).lnk", "--app timer-ab1", wine)), "another app's ({wine})");
            assert!(!is_ours(&places, id, &lnk(&places.menu, "Notes.lnk", "--profile work", wine)), "the user's own ({wine})");
            assert!(!is_ours(&places, id, &lnk(&s.0, "Timer.lnk", "--app timer-ab12", wine)), "not where shortcuts go ({wine})");
        }
    }

    #[test]
    fn windows_says_where_the_start_menu_and_the_desktop_are() {
        let (programs, desktop) = platform::launcher::known_folders();
        if !platform::WINDOWS {
            assert_eq!((programs, desktop), (None, None));
            assert!(platform::launcher::set_app_id("LLMPanel.App.test-ab12").is_ok(), "nothing to do on Linux");
            return;
        }
        let programs = programs.expect("the Start menu's folder");
        assert!(programs.is_absolute() && programs.ends_with("Programs"), "{}", programs.display());
        assert!(desktop.is_some_and(|d| d.is_absolute()));
        platform::launcher::set_app_id(&windows_app_id("test-ab12")).unwrap();
    }

    #[test]
    fn on_windows_an_install_carries_the_ico_and_shortcuts() {
        let s = Scratch::new();
        let places = s.places(System::Windows);
        let program = s.program();
        if !platform::WINDOWS {
            // shortcuts are made by Windows' shell: here the install is refused, and leaves nothing
            let e = install(&places, &new_app(&program, true), &icons()).unwrap_err();
            assert!(e.starts_with("Couldn't make the shortcut"), "{e}");
            assert_eq!(files(&s.0), vec!["bin dir/llm-panel-qt".to_string()]);
            return;
        }
        let m = install(&places, &new_app(&program, true), &icons()).unwrap();
        let start = places.menu.join("Pomodoro Timer.lnk");
        let desk = places.desktop.as_ref().unwrap().join("Pomodoro Timer.lnk");
        assert_eq!(m.launchers, vec![start.to_string_lossy().into_owned(), desk.to_string_lossy().into_owned()]);
        let utf16 = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let holds = |b: &[u8], what: &str| b.windows(utf16(what).len()).any(|w| w == utf16(what).as_slice());
        for lnk in [&start, &desk] {
            let b = std::fs::read(lnk).unwrap();
            // a shell link: its header's size, then the ShellLink class id
            assert_eq!(&b[..20], &[0x4c, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46], "{}", lnk.display());
            // its strings are UTF-16: the arguments, the icon, the comment
            for what in [format!("--app {}", m.id), places.ico(&m.id).to_string_lossy().into_owned(), COMMENT.to_string()] {
                assert!(holds(&b, &what), "{what} in {}", lnk.display());
            }
            // and the app id, in its property store (Wine's shell links take one and don't keep it)
            if !platform::sys::under_wine() {
                assert!(holds(&b, &windows_app_id(&m.id)), "the app id in {}", lnk.display());
            }
        }
        let ico = std::fs::read(places.ico(&m.id)).unwrap();
        assert_eq!(&ico[..6], &[0, 0, 1, 0, ICO_SIZES.len() as u8, 0]);
        // a second app of the same name gets shortcuts of its own
        let m2 = install(&places, &new_app(&program, false), &icons()).unwrap();
        assert_eq!(m2.launchers, vec![places.menu.join("Pomodoro Timer (2).lnk").to_string_lossy().into_owned()]);
        assert!(remove(&places, &m.id).unwrap());
        assert!(!start.exists() && !desk.exists() && places.menu.join("Pomodoro Timer (2).lnk").exists());
    }
}
