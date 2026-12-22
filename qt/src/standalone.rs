//! An artifact as one file that a browser can open by itself (the pane's Save as and Open in the
//! browser), with no more access than the pane gives it, as far as a browser's own rules go.
//!
//! The file is built like the pane: a page around the artifact, and the artifact in a sandboxed
//! frame inside it. The libraries, fonts and source the pane serves from memory are written into
//! the file as `data:` addresses. The page's CSP (`RULES`) holds for the frame too: a `srcdoc`
//! frame takes over the rules of the page around it, so nothing loads from the network or the
//! disk, no form is sent, and the frame can't be sent to another page (`frame-src 'none'`). The
//! sandbox leaves out same-origin (the page may not act as a local file), new windows, downloads
//! and leaving the page. A link asks first, in a bar, as in the pane.
//!
//! What the file can't bring along: LLM Panel's dead proxy and request filter. Here the browser
//! alone keeps the rules, and a page may still name a server to connect to ahead of time
//! (`<link rel="preconnect">`: no rule covers it). The window says so before it opens one.
#![cfg_attr(not(feature = "webengine"), allow(dead_code))]
use crate::assets;
use crate::pages::{self, Kind, Version};
use base64::Engine as _;
use serde_json::{Map, Value, json};

/// The rules of the page and, through `srcdoc`, of the artifact in it.
const RULES: &str = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' data: blob:; \
     style-src 'unsafe-inline' data: blob:; img-src data: blob:; font-src data: blob:; media-src data: blob:; \
     connect-src data: blob:; worker-src data: blob:; frame-src 'none'; form-action 'none'; base-uri 'none'; \
     object-src 'none'; webrtc 'block'";

/// First in the artifact: storage that lasts as long as the page (the sandbox has none, and a
/// page that uses it would stop with an error), and no peer connections.
const FIRST: &str = r#"<script>(function () {
  for (const name of ["localStorage", "sessionStorage"]) {
    try { void window[name]; } catch (e) {
      const m = new Map();
      Object.defineProperty(window, name, { value: {
        getItem: k => m.has(String(k)) ? m.get(String(k)) : null, setItem: (k, v) => void m.set(String(k), String(v)),
        removeItem: k => void m.delete(String(k)), clear: () => m.clear(), key: i => [...m.keys()][i] ?? null,
        get length() { return m.size; } } });
    }
  }
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection"]) if (name in window) window[name] = undefined;
})();</script>"#;

const AROUND: &str = include_str!("standalone.html");

fn data(mime: &str, bytes: &[u8]) -> String {
    format!("data:{};base64,{}", mime.replace(' ', ""), base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// The library at `path` (under `/lib/`) as an address, with the modules it imports by path in it.
fn lib(path: &str, source: &str) -> Option<String> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let name = assets::canonical_lib(path).unwrap_or(path);
    let a = assets::lib(name)?;
    if name.starts_with("fa/css/") {
        return Some(data(a.mime, pack_fonts(&String::from_utf8_lossy(&a.bytes), source).as_bytes()));
    }
    if name == "katex/katex.css" {
        let css = String::from_utf8_lossy(&a.bytes);
        let mut parts = css.split("url(fonts/");
        let mut out = parts.next()?.to_string();
        for p in parts {
            let (font, rest) = p.split_once(')')?;
            let font = assets::lib(&format!("katex/fonts/{font}"))?;
            out.push_str(&format!("url({}){rest}", data(font.mime, &font.bytes)));
        }
        return Some(data(a.mime, out.as_bytes()));
    }
    if !is_module(name) {
        return Some(data(a.mime, &a.bytes));
    }
    // `await import("../three.js")`, `import React from "./react.js"`: at the top of the generated modules
    let mut js = String::from_utf8_lossy(&a.bytes).into_owned();
    for (at, path) in imported(&js).into_iter().rev() {
        // the library itself is a script of the page's (`scripts`), once for all the modules that want it
        let url = if is_module(&path) { lib(&path, source)? } else { "data:text/javascript,".into() };
        js.replace_range(at, &url);
    }
    Some(data(a.mime, js.as_bytes()))
}

/// A module of ours that imports others by their paths.
fn is_module(name: &str) -> bool {
    name.starts_with("esm/") || (name.starts_with("three/addons/") && name.ends_with(".js"))
}

/// What one of our modules imports: where its address stands, and its path under `/lib/`.
fn imported(js: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut out = Vec::new();
    for (from, dir) in [("\"/lib/", ""), ("\"../", ""), ("\"./", "esm/")] {
        for (i, _) in js.match_indices(from).filter(|&(i, _)| ["import", "import(", "from", "__lpScript("].iter().any(|w| js[..i].trim_end().ends_with(w))) {
            let start = i + from.len();
            if let Some(len) = js[start..].find('"') {
                out.push((i + 1..start + len, format!("{dir}{}", &js[start..start + len])));
            }
        }
    }
    out.sort_by_key(|(at, _)| at.start);
    out
}

/// The scripts under the modules a page names, each once and after what it needs. Its modules find them there.
fn scripts(doc: &str, source: &str) -> String {
    fn walk(path: &str, seen: &mut Vec<String>, out: &mut Vec<String>) {
        if seen.iter().any(|s| s == path) {
            return;
        }
        seen.push(path.to_string());
        if !is_module(path) {
            out.push(path.to_string());
        } else if let Some(a) = assets::lib(path) {
            for (_, p) in imported(&String::from_utf8_lossy(&a.bytes)) {
                walk(&p, seen, out);
            }
        }
    }
    let (mut seen, mut out) = (Vec::new(), Vec::new());
    for quote in ['"', '\''] {
        for (i, open) in doc.match_indices(&format!("{quote}/lib/")) {
            let rest = &doc[i + open.len()..];
            let path = &rest[..rest.find(quote).unwrap_or(0)];
            let named = |k: &str| ['"', '\'', '`'].iter().any(|q| source.contains(&format!("{q}{k}{q}")));
            // in the page's code, or in its import map under a name the page uses
            let key = doc[..i].trim_end().strip_suffix(':').and_then(|d| d.trim_end().strip_suffix('"')).and_then(|d| d.rsplit('"').next());
            if path == "three/addons/" {
                for a in assets::addons().filter(|a| source.contains(&format!("three/addons/{a}")) || source.contains(&format!("three/examples/jsm/{a}"))) {
                    walk(&format!("three/addons/{a}.js"), &mut seen, &mut out);
                }
            } else if is_module(path) && key.is_none_or(named) {
                walk(path, &mut seen, &mut out);
            }
        }
    }
    out.iter().filter(|p| !doc.contains(&format!("src=\"/lib/{p}\""))).map(|p| format!("<script src=\"/lib/{p}\"></script>\n")).collect()
}

/// Font Awesome's stylesheet with its fonts in it: once, under its own names. The names of versions
/// 4 and 5 for the same fonts stay only where the page's own CSS uses them.
fn pack_fonts(css: &str, source: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("@font-face{") {
        let end = rest[i..].find('}').map_or(rest.len(), |j| i + j + 1);
        out.push_str(&rest[..i]);
        let face = &rest[i..end];
        rest = &rest[end..];
        let old = ["Font Awesome 5", "\"FontAwesome\""].iter().any(|n| face.contains(n) && !source.contains(n.trim_matches('"')));
        let Some(name) = face.split("url(../webfonts/").nth(1).and_then(|r| r.split(')').next()).filter(|_| !old) else { continue };
        let Some(font) = assets::lib(&format!("fa/webfonts/{name}")) else { continue };
        let head = &face[..face.find("src:").unwrap_or(0)];
        let range = face.find("unicode-range:").map_or("", |i| face[i..].trim_end_matches('}'));
        out.push_str(&format!("{head}src:url({}) format(\"woff2\");{range}}}", data(font.mime, &font.bytes)));
    }
    out + rest
}

/// The page's import map with only the modules `source` names, each as an address.
fn pack_import_map(doc: &str, source: &str) -> String {
    let Some(open) = doc.find("importmap").and_then(|i| doc[i..].find('>').map(|j| i + j + 1)) else { return doc.to_string() };
    let Some(close) = doc[open..].find("</script").map(|i| open + i) else { return doc.to_string() };
    let Ok(mut map) = serde_json::from_str::<Value>(doc[open..close].trim()) else { return doc.to_string() };
    let names = |k: &str| ['"', '\'', '`'].iter().any(|q| source.contains(&format!("{q}{k}{q}")));
    let addons = source.contains("three/addons/") || source.contains("three/examples/jsm/");
    let mut out = Map::new();
    for (k, v) in map.get("imports").and_then(Value::as_object).into_iter().flatten() {
        match v.as_str().and_then(|p| p.strip_prefix("/lib/")) {
            // a folder: the add-ons in it that are named
            Some(dir) if k.ends_with('/') => {
                for a in assets::addons().filter(|a| source.contains(&format!("{k}{a}"))) {
                    if let Some(url) = lib(&format!("{dir}{a}.js"), source) {
                        out.insert(format!("{k}{a}.js"), json!(url));
                        out.insert(format!("{k}{a}"), json!(url));
                    }
                }
            }
            Some(p) if names(k) || (k == "three" && addons) => {
                if let Some(url) = lib(p, source) {
                    out.insert(k.clone(), json!(url));
                }
            }
            Some(_) => {}
            None => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    map["imports"] = Value::Object(out);
    format!("{}{map}{}", &doc[..open], &doc[close..])
}

/// `"/lib/x.js"` and `/fonts/X.ttf` in the page as addresses of their own.
fn pack_paths(doc: &str, source: &str) -> String {
    let mut out = String::with_capacity(doc.len());
    let mut last = 0;
    for (i, _) in doc.match_indices(['/']) {
        if i < last {
            continue;
        }
        let rest = &doc[i..];
        let quoted = i > 0 && matches!(doc.as_bytes()[i - 1], b'"' | b'\'' | b'`');
        let end = || rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ')' | '<' | '>')).unwrap_or(rest.len());
        let url = if quoted && rest.starts_with("/lib/") {
            lib(&rest[5..end()], source)
        } else if rest.starts_with("/fonts/") {
            assets::font(&rest[7..end()]).map(|f| data(f.mime, &f.bytes))
        } else {
            None
        };
        if let Some(url) = url {
            out.push_str(&doc[last..i]);
            out.push_str(&url);
            last = i + end();
        }
    }
    out.push_str(&doc[last..]);
    out
}

/// The artifact's own page, with everything it loads in it.
fn inner(v: &Version) -> String {
    let mut doc = pages::page(v);
    // what the pane serves beside the page
    let file = v.kind.source_file();
    let text = v.file_source();
    // (a component's own addresses of what is here: three's letters)
    let text = if v.kind == Kind::React { pack_paths(&text, &text) } else { text };
    let source = data(v.kind.source_mime(), text.as_bytes());
    match v.kind {
        // (its page has no words: no fonts to bring)
        Kind::Svg => {
            doc = doc.lines().filter(|l| !l.starts_with("@font-face")).collect::<Vec<_>>().join("\n");
            doc = doc.replacen(&format!("src=\"{file}\""), &format!("src=\"{source}\""), 1);
            doc = doc.replacen(&format!("fetch(\"{file}\")"), &format!("fetch(\"{source}\")"), 1);
        }
        Kind::React | Kind::Mermaid => doc = doc.replacen(&format!("fetch(\"{file}\")"), &format!("fetch(\"{source}\")"), 1),
        Kind::Html | Kind::Markdown => {}
    }
    if v.kind == Kind::React {
        // the add-ons its boot script loads by name
        let used: Map<String, Value> =
            assets::addons().filter(|a| v.source.contains(*a)).filter_map(|a| Some((a.to_string(), json!(lib(&format!("three/addons/{a}.js"), &v.source)?)))).collect();
        if !used.is_empty() {
            doc = doc.replacen("<script src=\"/lib/three.js\"></script>\n", "<script src=\"/lib/three.js\"></script>\n<script src=\"/lib/three-addons.js\"></script>\n", 1);
        }
        doc = doc.replacen("import(\"/lib/three/addons/\" + addon[1] + \".js\")", &format!("import(({})[addon[1]])", Value::Object(used)), 1);
    }
    if matches!(v.kind, Kind::Html | Kind::React) {
        let first = scripts(&doc, &v.source);
        doc = pages::inject_head(&pack_import_map(&doc, &v.source), &first);
    }
    pages::inject_head(&pack_paths(&doc, &v.source), FIRST)
}

fn attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;")
}

/// The whole file.
pub fn file(v: &Version) -> String {
    // in the theme of the moment, for good: the file has no window to follow
    let t = crate::theme::now();
    let back = if matches!(v.kind, Kind::Html | Kind::React) { "#ffffff" } else { t.css("bg1") };
    let title = v.title.replace('&', "&amp;").replace('<', "&lt;");
    // (the artifact last: nothing in it is taken for one of these marks)
    let around = [("__BAR__", "bg1"), ("__TEXT__", "text"), ("__LINE__", "lineStrong"), ("__LINK__", "link"), ("__BUTTON__", "bg3")]
        .iter()
        .fold(AROUND.to_string(), |a, (mark, token)| a.replace(mark, t.css(token)));
    around.replace("__RULES__", RULES).replace("__TITLE__", &title).replace("__BACK__", back).replacen("__PAGE__", &attr(&inner(v)), 1)
}

/// What Save as writes to `path`, and where: the source itself for the kinds a browser doesn't
/// run (`App.jsx`, `Flow.mmd`, `Notes.md`), else the file above, as `.html`.
pub fn save_as(v: &Version, path: &std::path::Path) -> (std::path::PathBuf, String) {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if source_ext(v.kind) == Some(ext.as_str()) {
        return (path.to_path_buf(), v.source.clone());
    }
    let mut to = path.as_os_str().to_owned();
    if ext != "html" && ext != "htm" {
        to.push(".html");
    }
    (to.into(), file(v))
}

/// Saves `v` as `path` says and gives the file. `Err(None)`: `.html` was added to the name, so the
/// dialog never asked about the file that is there already (nothing is written unless `replace`).
pub fn save(v: &Version, path: &std::path::Path, replace: bool) -> Result<std::path::PathBuf, (std::path::PathBuf, Option<String>)> {
    let (to, text) = save_as(v, path);
    let new = to != path && !replace;
    let r = std::fs::OpenOptions::new().write(true).create(true).truncate(true).create_new(new).open(&to).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
    match r {
        Ok(()) => Ok(to),
        Err(e) if new && e.kind() == std::io::ErrorKind::AlreadyExists => Err((to, None)),
        Err(e) => Err((to, Some(e.to_string()))),
    }
}

/// The ending of the source as a file, for the kinds that can be saved as it: a web page's or a
/// picture's source would run in a browser without the rules.
pub fn source_ext(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::React => Some("jsx"),
        Kind::Mermaid => Some("mmd"),
        Kind::Markdown => Some("md"),
        Kind::Html | Kind::Svg => None,
    }
}

/// A file name for a title: "Sales by month" → "Sales by month".
pub fn name_for(title: &str) -> String {
    let s: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).take(80).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches('.').trim().to_string();
    if s.is_empty() { "Artifact".into() } else { s }
}

/// How many opened pages stay on disk.
const KEPT: usize = 20;

/// Writes the file for the browser into `dir` (only the user can read it) and drops the oldest of
/// those written before. The name has the content's hash: the same page is written once.
pub fn write_page(dir: &std::path::Path, v: &Version) -> std::io::Result<std::path::PathBuf> {
    use llm_panel_engine::platform::fs;
    std::fs::create_dir_all(dir)?;
    fs::set_mode(dir, 0o700)?;
    let path = dir.join(format!("{}-{}.html", name_for(&v.title), v.hash()));
    let new = path.with_extension("new");
    std::fs::write(&new, file(v))?;
    fs::set_mode(&new, 0o600)?;
    std::fs::rename(&new, &path)?;
    // only names made here: "<title>-<16 hex digits>.html"
    let ours = |p: &std::path::Path| {
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        p.extension().is_some_and(|e| e == "html")
            && stem.rsplit_once('-').is_some_and(|(_, h)| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let mut old: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| *p != path && ours(p))
        .map(|p| (p.metadata().and_then(|m| m.modified()).ok(), p))
        .collect();
    old.sort();
    let extra = (old.len() + 1).saturating_sub(KEPT);
    for (_, p) in &old[..extra] {
        let _ = std::fs::remove_file(p);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(kind: Kind, source: &str) -> Version {
        Version { title: "A & <b>".into(), kind, source: source.into() }
    }

    #[test]
    fn a_file_keeps_the_panes_rules_and_loads_nothing_from_outside_it() {
        let all = [
            v(Kind::Html, "<script src=\"https://cdn.jsdelivr.net/npm/chart.js\"></script><canvas></canvas>"),
            v(Kind::Html, "<script type=\"module\">import * as THREE from 'three'; import { OrbitControls } from 'three/addons/controls/OrbitControls.js';</script>"),
            v(Kind::React, "import { useState } from 'react'; import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls'; export default () => null"),
            v(Kind::Html, "<link rel=\"stylesheet\" href=\"https://cdnjs.cloudflare.com/ajax/libs/font-awesome/6.4.0/css/all.min.css\"><link href=\"https://cdn.jsdelivr.net/npm/bootstrap@5.3.0/dist/css/bootstrap.min.css\" rel=\"stylesheet\"><i class=\"fas fa-star\"></i>"),
            v(Kind::Html, "<script type=\"module\">import { LineChart } from \"recharts\"; import $ from 'https://esm.sh/jquery@3.7.1'; import { Camera } from \"lucide-react\";</script>"),
            v(Kind::React, "import { LineChart } from 'recharts'; import { Camera } from 'lucide-react'; import 'bootstrap/dist/css/bootstrap.min.css'; export default () => <i className=\"fas fa-star\"/>"),
            v(Kind::Svg, "<svg xmlns='http://www.w3.org/2000/svg'/>"),
            v(Kind::Mermaid, "graph TD; A-->B"),
            v(Kind::Markdown, "# Hi\n\n```mermaid\ngraph TD; A-->B\n```"),
        ];
        for x in &all {
            let f = file(x);
            assert!(f.contains(&format!("http-equiv=\"Content-Security-Policy\" content=\"{RULES}\"")));
            assert!(f.contains("sandbox=\"allow-scripts allow-forms allow-modals allow-pointer-lock\""), "no same-origin, no windows, no leaving");
            assert!(f.contains("<title>A &amp; &lt;b></title>"));
            for mark in ["__RULES__", "__TITLE__", "__BACK__", "__PAGE__"] {
                assert!(!f.contains(mark), "{mark}");
            }
            let page = inner(x);
            for path in ["\"/lib/", "'/lib/", "url(/fonts/", "\"source.", "googleapis"] {
                assert!(!page.contains(path), "{:?} still has {path}", x.kind);
            }
        }
        for rule in ["default-src 'none'", "connect-src data: blob:;", "frame-src 'none'", "form-action 'none'"] {
            assert!(RULES.contains(rule), "{rule}");
        }
        assert!(!RULES.contains("http") && !RULES.contains("'self'") && !RULES.contains("file:"));
    }

    /// The save dialog asks about the name typed; one that gets `.html` here may be another file's.
    #[test]
    fn a_file_the_dialog_didnt_ask_about_isnt_replaced() {
        let d = std::env::temp_dir().join(format!("lp-save-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (x, there) = (v(Kind::Markdown, "# Hi"), d.join("Notes.html"));
        std::fs::write(&there, "mine").unwrap();
        assert_eq!(save(&x, &d.join("Notes"), false), Err((there.clone(), None)));
        assert_eq!(std::fs::read_to_string(&there).unwrap(), "mine");
        assert_eq!(save(&x, &d.join("Notes"), true), Ok(there.clone()));
        assert!(std::fs::read_to_string(&there).unwrap().contains("Content-Security-Policy"));
        // asked about by the dialog itself, and a new one
        std::fs::write(&there, "mine").unwrap();
        assert_eq!(save(&x, &there, false), Ok(there.clone()));
        assert_eq!(save(&x, &d.join("Other"), false), Ok(d.join("Other.html")));
        assert!(save(&x, &d.join("none/Notes"), false).is_err_and(|(_, e)| e.is_some()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_the_modules_a_page_names_are_in_its_import_map() {
        let map_of = |x: &Version| -> Map<String, Value> {
            let p = inner(x);
            let i = p.find("importmap").unwrap();
            let a = i + p[i..].find('>').unwrap() + 1;
            let b = a + p[a..].find("</script").unwrap();
            serde_json::from_str::<Value>(&p[a..b]).unwrap()["imports"].as_object().unwrap().clone()
        };
        assert!(map_of(&v(Kind::Html, "<p>hello</p>")).is_empty());
        let m = map_of(&v(Kind::Html, "<script type=module>import {OrbitControls} from \"three/addons/controls/OrbitControls.js\"</script>"));
        let keys: Vec<_> = m.keys().map(String::as_str).collect();
        assert!(keys.contains(&"three") && keys.contains(&"three/addons/controls/OrbitControls.js"), "{keys:?}");
        assert!(m.values().all(|u| u.as_str().unwrap().starts_with("data:text/javascript;charset=utf-8;base64,")));
        // a module that imports another by path has it inside
        let jsx = lib("esm/react-jsx-runtime.js", "").unwrap();
        let js = base64::engine::general_purpose::STANDARD.decode(jsx.split_once("base64,").unwrap().1).unwrap();
        assert!(String::from_utf8(js).unwrap().contains("import React from \"data:text/javascript"));
    }

    /// Icons in a saved page have their fonts, each once.
    #[test]
    fn font_awesomes_fonts_are_in_the_file_once() {
        let css = String::from_utf8_lossy(assets::lib("fa/css/all.css").unwrap().bytes.to_vec().as_slice()).into_owned();
        let packed = pack_fonts(&css, "<i class=\"fas fa-star\">");
        assert_eq!(packed.matches("data:font/woff2;base64,").count(), 3, "solid, regular, brands");
        assert!(!packed.contains("../webfonts") && packed.contains(".fa-star{"));
        assert_eq!(pack_fonts(&css, "i { font-family: 'FontAwesome'; }").matches("data:font/woff2;base64,").count(), 7);
    }

    #[test]
    fn save_as_writes_source_only_for_what_a_browser_does_not_run() {
        use std::path::Path;
        let (to, s) = save_as(&v(Kind::React, "export default 1"), Path::new("/x/App.jsx"));
        assert_eq!((to.to_str().unwrap(), s.as_str()), ("/x/App.jsx", "export default 1"));
        for (kind, path, want) in [(Kind::Html, "/x/page.html", "/x/page.html"), (Kind::Svg, "/x/dot.svg", "/x/dot.svg.html"), (Kind::Html, "/x/v1.2", "/x/v1.2.html")] {
            let (to, s) = save_as(&v(kind, "<svg/>"), Path::new(path));
            assert_eq!(to.to_str().unwrap(), want);
            assert!(s.contains("Content-Security-Policy"), "{path}: with the rules");
        }
        assert_eq!(name_for("a/b: \"c\"?"), "a b c");
        assert_eq!(name_for("../.."), "Artifact");
    }

    #[test]
    fn opened_pages_are_private_and_only_the_newest_stay() {
        let dir = std::env::temp_dir().join(format!("lp-pages-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mine.html"), "the user's own").unwrap();
        let mut last = None;
        for i in 0..KEPT + 3 {
            last = Some(write_page(&dir, &v(Kind::Markdown, &format!("page {i}"))).unwrap());
        }
        let last = last.unwrap();
        assert!(last.is_file() && dir.join("mine.html").is_file(), "the one just opened, and nobody else's file");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEPT + 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(last.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Writes the network canary (`qt/kit/canary.html`) as a saved page, for a browser to open:
    /// `STANDALONE_OUT=<file> STANDALONE_PORT=<port>`.
    #[test]
    #[ignore]
    fn write_the_canary() {
        let (Ok(out), Ok(port)) = (std::env::var("STANDALONE_OUT"), std::env::var("STANDALONE_PORT")) else { return };
        let page = include_str!("../kit/canary.html").replace("PORT", &port);
        std::fs::write(out, file(&v(Kind::Html, &page))).unwrap();
    }

    #[test]
    fn a_saved_page_carries_a_shared_library_once() {
        let v = Version { kind: Kind::Html, title: "t".into(), source: "<script type=\"module\">import * as THREE from 'three'; import { OBJLoader } from 'three/addons/loaders/OBJLoader.js'; import { STLLoader } from 'three/addons/loaders/STLLoader.js';</script>".into() };
        let page = inner(&v);
        let b64 = |n: &str| data("text/javascript; charset=utf-8", &assets::lib(n).unwrap().bytes);
        for n in ["three.js", "three-addons.js"] {
            assert_eq!(page.matches(&b64(n)).count(), 1, "{n}");
        }
        assert!(page.find(&b64("three.js")) < page.find(&b64("three-addons.js")));
        assert!(!page.contains("\"/lib/") && !file(&v).contains("zustand"));
        let math = inner(&Version { kind: Kind::Markdown, title: "t".into(), source: "$x$".into() });
        assert!(!math.contains("/lib/"), "nothing is left to fetch");
    }
}
