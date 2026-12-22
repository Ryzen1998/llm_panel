//! The theme on show, for what the Rust side colours itself: the terminal's cells, the pages made
//! round an artifact, code (by the theme's name in `markdown::Look::syntax`). The values are the
//! design's (`design/system`), written into `themes.rs` and `Theme.qml` by `design/src/tokens.py`;
//! the window says which theme is on show (`Backend.showTheme`) before it changes its own colours.
use crate::themes::THEMES;
pub use crate::themes::Theme;
use std::sync::atomic::{AtomicUsize, Ordering};

static NOW: AtomicUsize = AtomicUsize::new(0);

pub fn now() -> &'static Theme {
    &THEMES[NOW.load(Ordering::Relaxed)]
}

/// Shows `key` from now on; a name nobody knows is Graphite. True when it's another than before.
pub fn show(key: &str) -> bool {
    let at = THEMES.iter().position(|t| t.key == key).unwrap_or(0);
    NOW.swap(at, Ordering::Relaxed) != at
}

/// The settings about themes, as `Theme.asked` takes them, straight from the file: for an installed
/// app's window, which has no settings of its own and never writes any.
pub fn settings() -> serde_json::Value {
    let file = std::fs::read(llm_panel_engine::store::root().join("panel-state.json")).unwrap_or_default();
    let all: serde_json::Value = serde_json::from_slice(&file).unwrap_or_default();
    serde_json::json!({"theme": all["theme"], "theme_light": all["theme_light"], "theme_dark": all["theme_dark"]})
}

/// Shows `key` in all the Rust side has on the screen but the pages: those are told
/// ([`crate::pages::theme_message`]), so that they keep their place.
pub fn show_everywhere(key: &str) {
    if show(key) {
        crate::terminal::show_theme();
        #[cfg(feature = "webengine")]
        crate::artifacts::show_theme();
    }
}

impl Theme {
    /// A token as CSS: "#rrggbb", or `rgba(…)` where it lets through what is under it.
    pub fn css(&self, token: &str) -> &'static str {
        let at = self.colours.binary_search_by_key(&token, |c| c.0).unwrap_or_else(|_| panic!("no colour {token}"));
        self.colours[at].1
    }

    /// A token as numbers, and how much of it covers what is under it.
    pub fn rgba(&self, token: &str) -> ([u8; 3], f32) {
        let css = self.css(token);
        if let Some(hex) = css.strip_prefix('#') {
            let v = u32::from_str_radix(hex, 16).expect("a colour");
            return ([(v >> 16) as u8, (v >> 8) as u8, v as u8], 1.0);
        }
        let mut n = css.trim_start_matches("rgba(").trim_end_matches(')').split(',').map(|n| n.parse::<f32>().expect("a colour"));
        let mut next = || n.next().expect("four numbers");
        ([next() as u8, next() as u8, next() as u8], next())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A theme that lacks a token, or a file written from the design that isn't what it says now.
    /// (`tokens.py` does the looking: it knows what a theme must have.) Without Python there's
    /// nothing to run, and nothing to say.
    #[test]
    fn every_theme_is_whole_and_written_out() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        for (script, why) in [("tokens.py", "--check"), ("contrast.py", "--quiet")] {
            let run = std::process::Command::new("python3").args(["-B", &format!("{root}/design/src/{script}"), why]).output();
            let Ok(o) = run else {
                println!("left out: no python3");
                return;
            };
            assert!(o.status.success(), "{script}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        }
    }

    /// The same without Python: every theme has the same colours by name, sorted as `css` needs
    /// them, and is in the window's list too.
    #[test]
    fn every_theme_has_every_colour() {
        let qml = include_str!("../qml/Theme.qml");
        for t in &THEMES {
            let names = |t: &Theme| t.colours.iter().map(|c| c.0).collect::<Vec<_>>();
            assert_eq!(names(t), names(&THEMES[0]), "{}", t.key);
            assert!(t.colours.is_sorted(), "{}", t.key);
            for (n, _) in t.colours {
                t.rgba(n);
            }
            assert!(qml.contains(&format!("{{\"key\": \"{}\", ", t.key)) && qml.contains(&format!("\"{}\": {{\n", t.key)), "{}", t.key);
            let look = crate::markdown::Look { syntax: t.key.into(), ..Default::default() };
            let html = crate::markdown::highlight("fn main() {}\n", "rust", &look);
            assert!(html.contains(t.css("synKeyword")), "{}: {html}", t.key);
        }
    }

    /// A colour written into a QML file is right in one theme and wrong in the others: the files
    /// name `Theme`'s colours only. (`Theme.tint` gives one see-through.)
    #[test]
    fn no_qml_file_has_a_colour_of_its_own() {
        let mut own = vec![];
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/qml")).unwrap() {
            let f = f.unwrap().path();
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            if !name.ends_with(".qml") || name == "Theme.qml" {
                continue;
            }
            for (n, line) in std::fs::read_to_string(&f).unwrap().lines().enumerate() {
                let code = line.split("//").next().unwrap();
                let hex = code.split('"').skip(1).step_by(2).any(|w| {
                    w.strip_prefix('#').is_some_and(|h| [3, 4, 6, 8].contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit()))
                });
                if hex || ["\"white\"", "\"black\"", "Qt.rgba(", "Qt.hsla(", "Qt.hsva("].iter().any(|w| code.contains(w)) {
                    own.push(format!("{name}:{}: {}", n + 1, line.trim()));
                }
            }
        }
        assert!(own.is_empty(), "use Theme's colours: {own:#?}");
    }
}
