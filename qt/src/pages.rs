//! The page that shows each kind of artifact, served at `<frame origin>/a/<hash>/`.
//!
//! - html: the model's page, with library URLs from CDNs pointed at the built-in copies, an import
//!   map for bare imports (`import * as THREE from "three"`), and the helper script.
//! - react: a page that loads React, Tailwind and the libraries the component imports, compiles
//!   the component with Babel and renders its default export.
//! - svg, mermaid, markdown: pages styled like LocalLM's window around the image, diagram or document.
//!
//! The helper script (`helper.js`) reports errors, blocked requests and link clicks to the window
//! around the frame, which shows them; the frame can't open anything itself.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
use crate::theme::{self, Theme};
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Html,
    React,
    Svg,
    Mermaid,
    Markdown,
}

impl Kind {
    pub fn parse(s: &str) -> Kind {
        match s {
            "react" => Kind::React,
            "svg" => Kind::Svg,
            "mermaid" => Kind::Mermaid,
            "markdown" => Kind::Markdown,
            _ => Kind::Html,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::React => "react",
            Kind::Svg => "svg",
            Kind::Mermaid => "mermaid",
            Kind::Markdown => "markdown",
        }
    }

    /// The source file beside the page, for the kinds whose page loads it.
    pub fn source_file(self) -> &'static str {
        match self {
            Kind::Html => "source.html",
            Kind::React => "source.jsx",
            Kind::Svg => "source.svg",
            Kind::Mermaid => "source.mmd",
            Kind::Markdown => "source.md",
        }
    }

    pub fn source_mime(self) -> &'static str {
        match self {
            Kind::Svg => "image/svg+xml; charset=utf-8",
            _ => "text/plain; charset=utf-8",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Version {
    pub title: String,
    pub kind: Kind,
    pub source: String,
}

impl Version {
    /// The source as the file beside the page has it.
    pub fn file_source(&self) -> String {
        match self.kind {
            Kind::Svg => svg_source(&self.source),
            Kind::React => own_addresses(&self.source),
            _ => self.source.clone(),
        }
    }

    /// Names the version's page and source (stable across runs, for the same text).
    pub fn hash(&self) -> String {
        // FNV-1a: a stable 64-bit name, no dependency needed
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.kind.key().bytes().chain([0]).chain(self.source.bytes()) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    }
}

/// The helper (`helper.js`), as a file of its own: nothing of ours moves the lines of the
/// artifact's source, so the line an error names is the source's.
const HELPER: &str = "<script src=\"/lib/lp/helper.js\"></script>";
/// Tailwind with version 3's config and defaults (`tailwind3.js`).
const TAILWIND3: &str = "<script src=\"/lib/lp/tailwind3.js\"></script>";
const REACT_BOOT: &str = include_str!("react-boot.js");
/// How large a drawing stands and what it's saved as (`zoom.js`), and its page's layout: in the
/// middle while it fits, and the page scrolls when it doesn't.
const ZOOM: &str = concat!("<script>", include_str!("zoom.js"), "</script>");
const ZOOM_CSS: &str = "body { box-sizing: border-box; width: max-content; min-width: 100%; min-height: 100vh; padding: 24px; display: grid; place-items: center; user-select: none; }
.lp-more { cursor: grab; }
.lp-drag, .lp-drag * { cursor: grabbing !important; }";

/// Where bare module names point (merged into a page's own import map, if it has one).
const IMPORTS: &[(&str, &str)] = &[
    ("three", "/lib/esm/three.js"),
    ("three/addons/", "/lib/three/addons/"),
    ("three/examples/jsm/", "/lib/three/addons/"),
    ("d3", "/lib/esm/d3.js"),
    ("chart.js", "/lib/esm/chart.js"),
    ("chart.js/auto", "/lib/esm/chart.js"),
    ("react", "/lib/esm/react.js"),
    ("react-dom", "/lib/esm/react-dom.js"),
    ("react-dom/client", "/lib/esm/react-dom.js"),
    ("react/jsx-runtime", "/lib/esm/react-jsx-runtime.js"),
    ("mermaid", "/lib/esm/mermaid.js"),
    ("recharts", "/lib/esm/recharts.js"),
    ("lucide-react", "/lib/esm/lucide-react.js"),
    ("lucide", "/lib/esm/lucide.js"),
    ("jquery", "/lib/esm/jquery.js"),
    ("bootstrap", "/lib/esm/bootstrap.js"),
];

/// The order of the layers when Bootstrap or Font Awesome stand beside Tailwind (`assets::made`).
const LAYERS: &str = "<style>@layer theme, base, lp, components, utilities;</style>";
const FONT_AWESOME: &str = "<link rel=\"stylesheet\" href=\"/lib/fa/css/all.css\">";
const FONT_AWESOME_4: &str = "<link rel=\"stylesheet\" href=\"/lib/fa/css/v4-shims.css\">";
/// Version 3's and 4's ways for the built-in Bootstrap 5.
const BOOTSTRAP4: &str = "<link rel=\"stylesheet\" href=\"/lib/lp/bootstrap4.css\"><script src=\"/lib/lp/bootstrap4.js\"></script>";

/// The built-in modules a page can import by name: the first ones always, the others where `source` names them.
fn import_names(source: &str) -> Map<String, Value> {
    let mut all: Map<String, Value> = IMPORTS.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
    for name in imports(source) {
        if let Some(s) = crate::libs::spec(&name) {
            all.insert(name, json!(format!("/lib/{}", s.module())));
        }
    }
    all
}

/// Tells of the packages the page's modules import that aren't here: the browser's own words for it ("Failed to resolve
/// module specifier") say neither that nor what to use.
fn missing_imports(doc: &str) -> String {
    if !doc.contains("type=\"module\"") && !doc.contains("type='module'") {
        return String::new();
    }
    let known = import_names(doc);
    let addon = |n: &str| n.strip_prefix("three/addons/").or_else(|| n.strip_prefix("three/examples/jsm/")).map(|a| crate::assets::addons().any(|x| x == a.trim_end_matches(".js")));
    let missing: Vec<String> = imports(doc)
        .into_iter()
        .filter(|n| n.starts_with(|c: char| c.is_ascii_lowercase() || c == '@') && !n.contains(':') && !n.contains(' '))
        .filter(|n| addon(n).map_or(!known.contains_key(n), |here| !here))
        // (its own import map may name it)
        .filter(|n| !doc.contains(&format!("\"{n}\":")))
        .collect();
    if missing.is_empty() { String::new() } else { format!("<script>window.__lpMissing({})</script>", json!(missing).to_string().replace('<', "\\u003c")) }
}

fn import_map(source: &str) -> String {
    let imports = import_names(source);
    format!("<script type=\"importmap\">{}</script>", json!({ "imports": imports }))
}

/// The page for a version.
pub fn page(v: &Version) -> String {
    match v.kind {
        Kind::Html => html_page(&v.source),
        Kind::React => react_page(&v.title, &v.source),
        Kind::Svg => svg_page(&v.title),
        Kind::Mermaid => mermaid_page(&v.title),
        Kind::Markdown => markdown_page(&v.title, &v.source),
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A thin neutral scroll bar, for light pages and dark ones (Chromium's own is light on a page that
/// names no colour scheme): 10 px, no track. A page's own scroll bar rules come later and win.
macro_rules! scrollbar_css {
    () => {
        "::-webkit-scrollbar { width: 10px; height: 10px; background: transparent; }
::-webkit-scrollbar-thumb { background: rgba(128, 134, 148, 0.45) padding-box; border: 2px solid transparent; border-radius: 5px; }
::-webkit-scrollbar-thumb:hover { background-color: rgba(128, 134, 148, 0.65); }
::-webkit-scrollbar-track, ::-webkit-scrollbar-corner { background: transparent; }
"
    };
}
const SCROLLBAR_CSS: &str = scrollbar_css!();

/// Fonts, and the look shared by the pages made here: the window's own (`design/system/SPEC.md`), in
/// the theme's colours ([`vars`]).
const BASE_CSS: &str = concat!(
    r#"
@font-face { font-family: Inter; src: url(/fonts/Inter-Regular.ttf); font-weight: 400; }
@font-face { font-family: Inter; src: url(/fonts/Inter-SemiBold.ttf); font-weight: 600; }
@font-face { font-family: "Adwaita Mono"; src: url(/fonts/AdwaitaMono-Regular.ttf); }
html, body { margin: 0; background: var(--bg); color: var(--text); font: 15px/1.6 Inter, system-ui, sans-serif; }
"#,
    scrollbar_css!()
);

/// The CSS variables of the pages made here, and the tokens they are.
const VARS: [(&str, &str); 20] = [
    ("--bg", "bg1"),
    ("--surface", "bg2"),
    ("--raised", "bg3"),
    ("--border", "line"),
    ("--border-strong", "lineStrong"),
    ("--text", "textProse"),
    ("--strong", "text"),
    ("--muted", "textDim"),
    ("--faint", "pageFaint"),
    ("--accent", "link"),
    ("--code", "inset"),
    ("--err", "bad"),
    ("--err-line", "badLine"),
    ("--err-soft", "badSoft"),
    ("--keyword", "synKeyword"),
    ("--function", "synFunction"),
    ("--type", "synType"),
    ("--number", "synNumber"),
    ("--string", "synString"),
    ("--comment", "synComment"),
];

fn scheme(t: &Theme) -> &'static str {
    if t.dark { "dark" } else { "light" }
}

/// `:root`'s rule for a theme.
fn vars(t: &Theme) -> String {
    let all: String = VARS.iter().map(|(v, token)| format!(" {v}: {};", t.css(token))).collect();
    format!(":root {{ color-scheme: {};{all} }}", scheme(t))
}

/// What a page made here gets when the theme changes under it ([`FOLLOW`]), as JSON. The pages a
/// model wrote get it too and do nothing with it: their colours are their own.
pub fn theme_message(t: &Theme) -> String {
    let vars: Map<String, Value> = VARS.iter().map(|(v, token)| (v.to_string(), t.css(token).into())).collect();
    json!({"lp": 1, "t": "theme", "scheme": scheme(t), "vars": vars, "mermaid": mermaid_vars(t)}).to_string()
}

/// The page's side of it. A diagram is drawn again (`lpDraw`).
const FOLLOW: &str = r#"<script>
addEventListener("message", (e) => {
  const d = e.data;
  if (e.source !== parent || !d || d.lp !== 1 || d.t !== "theme") return;
  const root = document.documentElement.style;
  root.colorScheme = d.scheme;
  for (const k in d.vars) root.setProperty(k, d.vars[k]);
  if (window.lpDraw) window.lpDraw(d.mermaid);
});
</script>"#;

// ------------------------------------------------------------------ html

/// The model's page, made to work offline: CDN library URLs point at the built-in copies, bare
/// imports resolve through an import map, and the helper script comes first.
pub fn html_page(source: &str) -> String {
    let mut doc = drop_integrity(&rewrite_urls(source));
    let lower = doc.to_ascii_lowercase();
    // a fragment (no document around it) gets one, so it doesn't render in quirks mode
    if !lower.contains("<html") && !lower.contains("<body") && !lower.contains("<!doctype") {
        doc = format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"></head><body>{doc}\n</body>\n</html>\n"
        );
    }
    let mut head = format!("<style>{}</style>{HELPER}", SCROLLBAR_CSS.replace('\n', " "));
    match merge_import_map(&doc) {
        Some(merged) => doc = merged,
        None => head.push_str(&import_map(&doc)),
    }
    head.push_str(&missing_imports(&doc));
    let css = wants_tailwind_css(source) && !doc.contains("/lib/tailwind.js");
    // a page that names version 4 is written for it
    if (css || doc.contains("/lib/tailwind.js")) && !source.contains("@tailwindcss/browser") && !source.contains("@import \"tailwindcss\"") {
        head.push_str(TAILWIND3);
        // version 3's directives: the library brings its layers itself
        for part in ["base", "components", "utilities"] {
            doc = doc.replace(&format!("@tailwind {part};"), "");
        }
    }
    if css {
        head.push_str("<script src=\"/lib/tailwind.js\"></script>");
    }
    if names_script(source, is_font_awesome_script) {
        head.push_str(FONT_AWESOME);
    }
    if names_script(source, |u| package_of(u).is_some_and(|(p, _)| p == "font-awesome") && u.contains("/4.") || u.contains("npm/font-awesome@4") || u.contains("unpkg.com/font-awesome@4")) {
        head.push_str(FONT_AWESOME_4);
    }
    if doc.contains("/lib/bootstrap.") && wants_bootstrap_4(source) {
        head.push_str(BOOTSTRAP4);
    }
    let mut doc = inject_head(&doc, &head);
    if doc.contains("/lib/tailwind.js") && (doc.contains("/lib/bootstrap.css") || doc.contains("/lib/fa/css/all.css")) {
        doc = inject_head(&under_tailwind(&doc), LAYERS);
    }
    // the editor's buttons are Font Awesome's; it would fetch them itself
    if doc.contains("/lib/easymde.js") && !doc.contains("/lib/fa/css/all") {
        doc = inject_head(&doc, &format!("{FONT_AWESOME}{FONT_AWESOME_4}"));
    }
    crate::libs::older(doc, source)
}

/// Bootstrap's and Font Awesome's stylesheets in the layer they have beside Tailwind.
fn under_tailwind(html: &str) -> String {
    html.replace("/lib/bootstrap.css", "/lib/bootstrap.layer.css").replace("/lib/fa/css/all.css", "/lib/fa/css/all.layer.css")
}

/// Whether one of the addresses in the page is what `is` looks for.
fn names_script(source: &str, is: impl Fn(&str) -> bool) -> bool {
    source.match_indices("https://").chain(source.match_indices("http://")).any(|(i, _)| {
        let rest = &source[i..];
        is(&rest[..rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | ')')).unwrap_or(rest.len())])
    })
}

/// Font Awesome as a script (a kit, `all.min.js`) draws the icons as images; here its stylesheet
/// does the same.
fn is_font_awesome_script(url: &str) -> bool {
    package_of(url).is_some_and(|(p, sub)| is_font_awesome(&p) && sub.to_ascii_lowercase().ends_with(".js"))
}

fn is_font_awesome(package: &str) -> bool {
    matches!(package, "font-awesome" | "fontawesome" | "@fortawesome/fontawesome-free")
}

/// The page is written for Bootstrap 3 or 4: by the version it names, or `data-toggle`.
fn wants_bootstrap_4(source: &str) -> bool {
    ["bootstrap@4", "bootstrap@3", "bootstrap/4.", "bootstrap/3."].iter().any(|v| source.contains(v)) || source.contains(" data-toggle=")
}

/// Without the `integrity="sha…"` of scripts and stylesheets: it is of the CDN's file, and the
/// built-in copy, of another version, would be refused for it.
fn drop_integrity(doc: &str) -> String {
    let mut out = String::with_capacity(doc.len());
    let mut rest = doc;
    while let Some(i) = rest.find("integrity=") {
        let value = &rest[i + "integrity=".len()..];
        let end = value.chars().next().filter(|q| matches!(q, '"' | '\'') && value[1..].starts_with("sha")).and_then(|q| value[1..].find(q));
        let in_tag = rest[..i].ends_with(char::is_whitespace);
        out.push_str(&rest[..i]);
        rest = match end {
            Some(end) if in_tag => &value[end + 2..],
            _ => {
                out.push_str("integrity=");
                value
            }
        };
    }
    out + rest
}

/// Puts `html` at the start of the page's head (or where it would be).
pub fn inject_head(doc: &str, html: &str) -> String {
    let lower = doc.to_ascii_lowercase();
    let after_tag = |tag: &str| -> Option<usize> {
        let mut from = 0;
        while let Some(i) = lower[from..].find(tag).map(|i| i + from) {
            let next = lower.as_bytes().get(i + tag.len()).copied().unwrap_or(b'>');
            // `<head>` / `<head …>`, not `<header>`
            if next == b'>' || next.is_ascii_whitespace() {
                return lower[i..].find('>').map(|j| i + j + 1);
            }
            from = i + tag.len();
        }
        None
    };
    let at = after_tag("<head").or_else(|| after_tag("<html")).or_else(|| after_tag("<!doctype")).unwrap_or(0);
    let mut out = String::with_capacity(doc.len() + html.len());
    out.push_str(&doc[..at]);
    out.push_str(html);
    out.push_str(&doc[at..]);
    out
}

/// A page's own import map with the built-in modules added (theirs win), or `None` without one.
fn merge_import_map(doc: &str) -> Option<String> {
    let lower = doc.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<script").map(|i| i + from) {
        let open_end = lower[i..].find('>')? + i + 1;
        let tag = &lower[i..open_end];
        if tag.contains("importmap") {
            let close = lower[open_end..].find("</script")? + open_end;
            let mut map: Value = serde_json::from_str(doc[open_end..close].trim()).ok()?;
            let imports = map.as_object_mut()?.entry("imports").or_insert_with(|| json!({}));
            let imports = imports.as_object_mut()?;
            for (k, v) in import_names(doc) {
                imports.entry(k).or_insert(v);
            }
            return Some(format!("{}{}{}", &doc[..open_end], map, &doc[close..]));
        }
        from = open_end;
    }
    None
}

/// The page links Tailwind's CSS from a CDN (the built-in Tailwind is the script that makes it).
fn wants_tailwind_css(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    lower.match_indices("tailwind").any(|(i, _)| {
        let end = lower[i..].find(['"', '\'', ' ', '>']).map_or(lower.len(), |j| i + j);
        lower[i..end].contains(".css")
    })
}

/// Points CDN URLs of the built-in libraries at their copies (`/lib/…`), and `lib/…` paths at
/// the absolute ones, so a library is one module whichever way it's named. Google Fonts links
/// become empty stylesheets, so they don't count as blocked.
pub fn rewrite_urls(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len() + 64);
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !src.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let rest = &src[i..];
        let is_url = rest.starts_with("https://") || rest.starts_with("http://");
        // `src="lib/x.js"`, `from './lib/x.js'`: a quote, then lib/
        let is_rel_lib = (rest.starts_with("lib/") || rest.starts_with("./lib/")) && i > 0 && matches!(bytes[i - 1], b'"' | b'\'' | b'`');
        if !is_url && !is_rel_lib {
            i += 1;
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | ')')).map_or(src.len(), |j| i + j);
        let url = &src[i..end];
        let local = if is_rel_lib {
            // (a stylesheet by its own path: its fonts lie beside it)
            let path = url.trim_start_matches("./");
            Some(match crate::assets::canonical_lib(&path["lib/".len()..]).filter(|n| n.ends_with(".css")) {
                Some(css) => format!("/lib/{css}"),
                None => format!("/{path}"),
            })
        } else if in_link(src, i) {
            None
        } else if is_popper(url) && src.contains("bootstrap") || is_unused_p5_sound(url, src) {
            // Bootstrap's built-in script brings it; p5's sound part is in most pages' heads and in few of their sketches
            Some("data:text/javascript,".into())
        } else {
            local_for(url, || in_module(src, i))
        };
        if let Some(local) = local {
            out.push_str(&src[last..i]);
            out.push_str(&local);
            last = end;
        }
        i = end.max(i + 1);
    }
    out.push_str(&src[last..]);
    out
}

/// Whether the address at `at` is where an `<a>` or an `<area>` leads: a credit ("Made with D3"),
/// not something the page loads.
fn in_link(src: &str, at: usize) -> bool {
    let Some(open) = src[..at].rfind('<') else { return false };
    let tag = &src[open + 1..at];
    let name = tag.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
    !tag.contains('>') && (name.eq_ignore_ascii_case("a") || name.eq_ignore_ascii_case("area"))
}

/// Whether the text at `at` is in module code (or a module script's `src`, or an import map),
/// where the ES module copies are wanted rather than the classic scripts.
fn in_module(src: &str, at: usize) -> bool {
    let before = &src[..at];
    let lower_before = before.to_ascii_lowercase();
    let before_trim = before.trim_end_matches(['"', '\'', '`']).trim_end();
    if before_trim.ends_with("from") || before_trim.ends_with("import") || before_trim.ends_with("import(") {
        return true;
    }
    let Some(open) = lower_before.rfind("<script") else { return false };
    // inside that script element, or in its opening tag?
    let closed = lower_before[open..].contains("</script");
    if closed {
        // maybe in the attributes of a `<link rel="modulepreload">`
        let tag_start = lower_before.rfind('<').unwrap_or(0);
        return lower_before[tag_start..].starts_with("<link") && lower_before[tag_start..].contains("modulepreload");
    }
    let tag_end = lower_before[open..].find('>').map(|j| open + j);
    let tag = &lower_before[open..tag_end.unwrap_or(lower_before.len())];
    let typed_module = tag.contains("module") || tag.contains("importmap");
    match tag_end {
        // in the tag itself (its src): the tag says
        None => typed_module,
        // in the script's text
        Some(_) => typed_module,
    }
}

/// The package and the path in it a CDN URL names: unpkg, jsDelivr, cdnjs, esm.sh, Skypack,
/// jspm and the libraries' own sites.
fn package_of(url: &str) -> Option<(String, String)> {
    let no_scheme = url.split_once("://").map_or(url, |(_, r)| r);
    let (host, path) = no_scheme.split_once('/').unwrap_or((no_scheme, ""));
    let host = host.to_ascii_lowercase();
    let path = path.split(['?', '#']).next().unwrap_or("");
    let strip_version = |seg: &str| -> String {
        // "react@18.2.0" -> "react"; "@scope/pkg@1" handled by the caller
        match seg.rfind('@') {
            Some(0) | None => seg.to_string(),
            Some(i) => seg[..i].to_string(),
        }
    };
    let npm = |path: &str| -> Option<(String, String)> {
        let path = path.trim_start_matches('/');
        let mut parts = path.splitn(3, '/');
        let first = parts.next()?;
        if first.starts_with('@') {
            let second = parts.next()?;
            let rest = parts.next().unwrap_or("");
            Some((format!("{first}/{}", strip_version(second)), rest.to_string()))
        } else {
            let rest = path.split_once('/').map_or("", |(_, r)| r);
            Some((strip_version(first), rest.to_string()))
        }
    };
    match host.as_str() {
        "unpkg.com" | "esm.sh" | "cdn.skypack.dev" | "esm.run" => npm(path),
        "cdn.jsdelivr.net" | "fastly.jsdelivr.net" => match path.strip_prefix("gh/") {
            // a repository: "gh/highlightjs/cdn-release@11/build/highlight.min.js"
            Some(repo) => {
                let mut parts = repo.splitn(3, '/');
                let name = format!("gh:{}/{}", parts.next()?, strip_version(parts.next()?)).to_lowercase();
                Some((name, parts.next().unwrap_or("").to_string()))
            }
            None => npm(path.strip_prefix("npm/")?),
        },
        "cdn.plot.ly" => Some(("plotly.js".into(), path.to_string())),
        "cdn.sheetjs.com" => path.starts_with("xlsx").then(|| ("xlsx".into(), path.split_once('/').map_or("", |(_, f)| f).to_string())),
        "pixijs.download" => Some(("pixi.js".into(), path.to_string())),
        "ga.jspm.io" | "jspm.dev" => npm(path.strip_prefix("npm:").unwrap_or(path)),
        "code.jquery.com" => (path.starts_with("jquery-") && crate::assets::canonical_lib(path).is_some()).then(|| ("jquery".into(), path.to_string())),
        "stackpath.bootstrapcdn.com" | "maxcdn.bootstrapcdn.com" | "netdna.bootstrapcdn.com" => {
            let (lib, rest) = path.split_once('/')?;
            Some((lib.to_ascii_lowercase(), rest.split_once('/').map_or("", |(_, f)| f).to_string()))
        }
        "kit.fontawesome.com" => Some(("font-awesome".into(), path.to_string())),
        "use.fontawesome.com" => Some(("font-awesome".into(), path.strip_prefix("releases/").and_then(|p| p.split_once('/')).map_or(path, |(_, f)| f).to_string())),
        "cdnjs.cloudflare.com" | "ajax.googleapis.com" | "cdn.bootcdn.net" => {
            let rest = path.strip_prefix("ajax/libs/")?;
            let (lib, rest) = rest.split_once('/')?;
            let file = rest.split_once('/').map_or("", |(_, f)| f);
            Some((lib.to_ascii_lowercase(), file.to_string()))
        }
        "d3js.org" => Some(("d3".into(), path.to_string())),
        "cdn.tailwindcss.com" => Some(("tailwindcss".into(), path.to_string())),
        "threejs.org" => Some(("three".into(), path.to_string())),
        _ => None,
    }
}

fn is_unused_p5_sound(url: &str, src: &str) -> bool {
    url.contains("p5.sound") && !["loadSound", "createAudio", "p5.Osc", "p5.Env", "p5.FFT", "p5.Amp", "p5.Sound", "p5.AudioIn", "p5.Noise", "p5.PolySynth", "p5.MonoSynth"].iter().any(|w| src.contains(w))
}

fn is_popper(url: &str) -> bool {
    package_of(url).is_some_and(|(p, _)| matches!(p.as_str(), "popper.js" | "popper" | "@popperjs/core"))
}

/// The built-in copy for a library URL, if there is one.
/// `in_module` tells whether module code asks (looked at only for a library: it reads the page so far).
fn local_for(url: &str, in_module: impl Fn() -> bool) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("fonts.googleapis.com/") {
        return Some("data:text/css,".into());
    }
    if lower.contains("fonts.gstatic.com/") {
        return Some("data:,".into());
    }
    if let Some(font) = crate::assets::three_font(url) {
        return Some(font);
    }
    let (pkg, sub) = package_of(url)?;
    let sub_lower = sub.to_ascii_lowercase();
    let lib = match pkg.as_str() {
        "react" | "react.js" if sub_lower.contains("jsx-runtime") || sub_lower.contains("jsx-dev-runtime") => {
            return Some("/lib/esm/react-jsx-runtime.js".into());
        }
        "react" | "react.js" => "react",
        "react-dom" => "react-dom",
        "chart.js" | "chartjs" => "chart",
        "d3" => "d3",
        p if p.starts_with("d3-") => "d3",
        "three" | "three.js" => {
            // the plain scripts older pages load beside three.js; one that isn't built in stays as it
            // is, to be reported
            if let Some(i) = sub.find("examples/js/") {
                let name = sub[i + "examples/js/".len()..].rsplit('/').next().unwrap_or("");
                let path = format!("three/classic/{name}");
                return crate::assets::lib(&path).map(|_| format!("/lib/{path}"));
            }
            for marker in ["examples/jsm/", "addons/"] {
                if let Some(i) = sub.find(marker) {
                    let addon = &sub[i + marker.len()..];
                    // (a folder is an import map's; one that isn't here stays as it is, to be told of)
                    let here = addon.is_empty() || crate::assets::canonical_lib(&format!("three/addons/{addon}")).is_some();
                    return here.then(|| format!("/lib/three/addons/{addon}"));
                }
            }
            "three"
        }
        "mermaid" => "mermaid",
        "tailwindcss" | "@tailwindcss/browser" => {
            if sub_lower.ends_with(".css") {
                // a stylesheet can't be the script; the page gets the script added instead
                return Some("data:text/css,".into());
            }
            return Some("/lib/tailwind.js".into());
        }
        "@babel/standalone" | "babel-standalone" => return Some("/lib/babel.js".into()),
        "recharts" => "recharts",
        "prop-types" => return Some("/lib/prop-types.js".into()),
        "lucide" => "lucide",
        "lucide-react" => "lucide-react",
        "jquery" => "jquery",
        "bootstrap" | "twitter-bootstrap" => {
            // (its grid alone, its right-to-left build and its themes aren't here)
            if sub_lower.ends_with(".css") {
                return crate::assets::canonical_lib(&sub).filter(|n| *n == "bootstrap.css").map(|n| format!("/lib/{n}"));
            }
            "bootstrap"
        }
        p if is_font_awesome(p) => {
            if sub_lower.ends_with(".js") {
                // the page gets the stylesheet instead (`html_page`)
                return Some("data:text/javascript,".into());
            }
            let file = if sub.is_empty() { "all.css" } else { sub.as_str() };
            return crate::assets::canonical_lib(file).filter(|n| n.starts_with("fa/")).map(|n| format!("/lib/{n}"));
        }
        _ => "",
    };
    // a module build by its name, even outside module code
    let module = sub_lower.contains(".module.") || sub_lower.ends_with(".mjs") || sub_lower.contains("+esm") || sub_lower.contains("/esm");
    let module = module || url.contains("esm.sh/") || url.contains("skypack.dev/") || url.contains("esm.run/") || url.contains("jspm");
    if lib.is_empty() {
        let module = module || sub_lower.contains(".esm.") || sub_lower.contains(".esm-browser");
        return crate::libs::address(&pkg, &sub, module || in_module());
    }
    // the libraries' own sites have pages too: only a script is one
    if (lower.contains("//d3js.org") || lower.contains("//threejs.org")) && !sub_lower.ends_with("js") {
        return None;
    }
    Some(if module || in_module() { format!("/lib/esm/{lib}.js") } else { format!("/lib/{lib}.js") })
}

// ------------------------------------------------------------------ react

/// What a component imports, by name (`import … from "x"`, `import "x"`, `require("x")`).
pub fn imports(source: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["from", "import", "require("] {
        let mut from = 0;
        while let Some(i) = source[from..].find(key).map(|i| i + from) {
            from = i + key.len();
            // a word of its own
            if i > 0 && source.as_bytes()[i - 1].is_ascii_alphanumeric() {
                continue;
            }
            let rest = source[from..].trim_start_matches(|c: char| c.is_whitespace() || c == '(');
            let Some(q) = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) else { continue };
            if let Some(end) = rest[1..].find(q) {
                let name = &rest[1..1 + end];
                if !name.is_empty() && !name.contains('\n') && !out.iter().any(|n| n == name) {
                    out.push(name.to_string());
                }
            }
        }
    }
    out
}

/// The page for a React component: React, ReactDOM and Tailwind, the libraries it imports,
/// Babel, and the boot script that compiles and renders it.
pub fn react_page(title: &str, source: &str) -> String {
    let wanted = imports(source);
    let uses = |n: &str| wanted.iter().any(|w| w == n || (w.starts_with(&format!("{n}/")) && !w.ends_with(".css")));
    let mut libs = String::new();
    for (name, file) in [
        ("chart.js", "chart"),
        ("d3", "d3"),
        ("three", "three"),
        ("mermaid", "mermaid"),
        ("recharts", "recharts"),
        ("lucide-react", "lucide-react"),
        ("lucide", "lucide"),
        ("jquery", "jquery"),
        ("bootstrap", "bootstrap"),
    ] {
        if uses(name) {
            libs.push_str(&format!("<script src=\"/lib/{file}.js\"></script>\n"));
        }
    }
    let more: Vec<(String, crate::libs::Spec)> = wanted.iter().filter_map(|w| Some((w.clone(), crate::libs::spec(w)?))).collect();
    let mut have = vec!["react", "react-dom"];
    have.extend(["three", "chart"].iter().filter(|n| libs.contains(&format!("/lib/{n}.js"))));
    for name in crate::libs::in_order(&more.iter().map(|(_, s)| s.name).collect::<Vec<_>>(), &have) {
        libs.push_str(&format!("<script src=\"/lib/{name}.js\"></script>\n"));
    }
    if wanted.iter().any(|w| w.starts_with("three/")) && !libs.contains("\"/lib/three.js\"") {
        libs.push_str("<script src=\"/lib/three.js\"></script>\n");
    }
    if !more.is_empty() {
        let table: Map<String, Value> = more.iter().map(|(w, s)| (w.clone(), json!([crate::libs::LIBS[s.name].global, s.sub, s.member, s.name]))).collect();
        libs.push_str(&format!("<script>window.__lpLibs = {};</script>\n", json!(table).to_string().replace('<', "\\u003c")));
    }
    // stylesheets it imports, or icons it takes for granted (a component has no head to name them in)
    let css = |name: &str| wanted.iter().any(|w| w.starts_with(name) && w.ends_with(".css"));
    let mut styles = String::new();
    for w in wanted.iter().filter(|w| w.ends_with(".css")) {
        let parts = if w.starts_with('@') { 2 } else { 1 };
        let pkg = w.split('/').take(parts).collect::<Vec<_>>().join("/");
        if let Some(c) = crate::libs::css(&pkg, w) {
            styles.push_str(&format!("<link rel=\"stylesheet\" href=\"/lib/{c}\">\n"));
        }
    }
    // (most forget it, and the formulas come twice without it)
    if more.iter().any(|(w, _)| w == "rehype-katex") && !styles.contains("katex") {
        styles.push_str("<link rel=\"stylesheet\" href=\"/lib/katex/katex.css\">\n");
    }
    if more.iter().any(|(w, _)| w == "rehype-highlight") && !styles.contains("/lib/hljs/") {
        styles.push_str("<link rel=\"stylesheet\" href=\"/lib/hljs/github.css\">\n");
    }
    if more.iter().any(|(_, s)| s.name == "ui") {
        styles.push_str(UI_COLOURS);
    }
    if css("bootstrap/") {
        styles.push_str("<link rel=\"stylesheet\" href=\"/lib/bootstrap.layer.css\">\n");
    }
    if css("@fortawesome/") || css("font-awesome/") || ["fa fa-", "fas fa-", "far fa-", "fab fa-", "fa-solid fa-", "fa-regular fa-", "fa-brands fa-"].iter().any(|c| source.contains(c)) {
        styles.push_str("<link rel=\"stylesheet\" href=\"/lib/fa/css/all.layer.css\">\n");
    }
    if !styles.is_empty() {
        styles = format!("{LAYERS}\n{styles}");
    }
    let page = format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
{HELPER}
{import_map}
{ROOT_CSS}
{styles}{TAILWIND3}
<script src="/lib/tailwind.js"></script>
<script src="/lib/react.js"></script>
<script src="/lib/react-dom.js"></script>
{libs}<script src="/lib/babel.js"></script>
<style>
@font-face {{ font-family: Inter; src: url(/fonts/Inter-Regular.ttf); font-weight: 400; }}
@font-face {{ font-family: Inter; src: url(/fonts/Inter-SemiBold.ttf); font-weight: 600; }}
@font-face {{ font-family: "Adwaita Mono"; src: url(/fonts/AdwaitaMono-Regular.ttf); }}
{SCROLLBAR_CSS}
html, body {{ margin: 0; }}
body {{ font-family: Inter, system-ui, sans-serif; }}
#lp-error {{ margin: 24px; padding: 14px 16px; border-radius: 10px; background: #fdecee; color: #9b1c2c;
  font: 13px/1.5 "Adwaita Mono", ui-monospace, monospace; white-space: pre-wrap; }}
</style>
</head>
<body>
<div id="root"></div>
<script>{REACT_BOOT}</script>
</body>
</html>
"#,
        title = esc(title),
        import_map = import_map(""),
    );
    crate::libs::older(page, source)
}

/// The room a component's page gives it: `#root` fills the window, so `height: 100%` on the component's outer
/// element is the window's height, and grows with a longer page, so nothing stops half way. `react-boot.js` sets
/// `data-lp-fixed` where growing can't work (a scene drawn to the size it finds). A drawing the component puts into
/// `body` itself comes right after the root, as without all this. In a layer under all others: whatever the
/// page says about these elements counts.
const ROOT_CSS: &str = "<style>@layer lp-root {
html { height: 100%; background-color: var(--lp-back, transparent); }
body:not(:has(> #root ~ :is(canvas, main, video, iframe))) { min-height: 100%; display: grid; grid-template: 1fr / minmax(0, 1fr);
  & > #root { min-width: 0; width: 100%; width: -moz-available; width: -webkit-fill-available; width: stretch; }
  html[data-lp-fixed] & { display: block; height: 100%; & > #root { height: 100%; } } }
}</style>";

/// shadcn/ui's colours, light and in a `dark` class, for `@/components/ui/…` and pages that name them.
const UI_COLOURS: &str = "<style type=\"text/tailwindcss\">@custom-variant dark (&:is(.dark *));
@theme inline { --color-background: var(--ui-bg); --color-foreground: var(--ui-fg); --color-card: var(--ui-bg); --color-card-foreground: var(--ui-fg); \
--color-popover: var(--ui-bg); --color-popover-foreground: var(--ui-fg); --color-primary: var(--ui-primary); --color-primary-foreground: var(--ui-on-primary); \
--color-secondary: var(--ui-soft); --color-secondary-foreground: var(--ui-fg); --color-muted: var(--ui-soft); --color-muted-foreground: var(--ui-muted); \
--color-accent: var(--ui-soft); --color-accent-foreground: var(--ui-fg); --color-destructive: var(--ui-bad); --color-destructive-foreground: #fff; \
--color-border: var(--ui-line); --color-input: var(--ui-line); --color-ring: var(--ui-ring); }
@layer base { :root { --ui-bg: #fff; --ui-fg: #09090b; --ui-primary: #18181b; --ui-on-primary: #fafafa; --ui-soft: #f4f4f5; --ui-muted: #71717a; --ui-bad: #dc2626; --ui-line: #e4e4e7; --ui-ring: #a1a1aa; }
.dark { --ui-bg: #09090b; --ui-fg: #fafafa; --ui-primary: #fafafa; --ui-on-primary: #18181b; --ui-soft: #27272a; --ui-muted: #a1a1aa; --ui-bad: #b91c1c; --ui-line: #27272a; --ui-ring: #71717a; }
*, ::before, ::after { border-color: var(--ui-line); } body { background: var(--ui-bg); color: var(--ui-fg); } }</style>\n";

/// A component's addresses of what is here (three's letters, a map's marker) at their copies; no line moves.
fn own_addresses(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(i) = rest.find("https://") {
        let end = rest[i..].find(['"', '\'', '`', ' ', '\n', ')', '<']).map_or(rest.len(), |j| i + j);
        let url = &rest[i..end];
        let local = crate::assets::three_font(url).or_else(|| package_of(url).filter(|(p, s)| p == "leaflet" && s.ends_with(".png")).and_then(|(p, s)| crate::libs::address(&p, &s, false)));
        out.push_str(&rest[..i]);
        out.push_str(local.as_deref().unwrap_or(url));
        rest = &rest[end..];
    }
    out + rest
}

// ------------------------------------------------------------------ svg

/// The image's source as it's shown: with the namespaces a model leaves out. In a page they aren't
/// needed; in a file of its own the image is nothing without them.
pub fn svg_source(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    let Some(at) = lower.find("<svg").map(|i| i + 4) else { return source.to_string() };
    let tag = &lower[at..lower[at..].find('>').map_or(lower.len(), |i| at + i)];
    let mut add = String::new();
    if !tag.contains("xmlns=") {
        add.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
    }
    if lower.contains("xlink:") && !tag.contains("xmlns:xlink") {
        add.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
    }
    format!("{}{add}{}", &source[..at], &source[at..])
}

/// An image with a slip in it (a bare `&`, a tag never closed) is read again as a web page would
/// read it, which forgives those; what can't be shown even so says why.
const SVG_SLIPS: &str = r#"<script>
document.querySelector("img").addEventListener("error", async (e) => {
  const img = e.target;
  const source = await (await fetch("source.svg")).text();
  const why = new DOMParser().parseFromString(source, "image/svg+xml").querySelector("parsererror");
  const svg = new DOMParser().parseFromString(source, "text/html").querySelector("svg");
  const words = "The image has an error" + (why ? ": " + ((why.querySelector("div") || why).textContent.trim().split("\n")[0]) : ".");
  const fail = () => {
    const box = document.createElement("div");
    box.className = "lp-fail";
    box.textContent = words;
    img.replaceWith(box);
    window.__lpReport && window.__lpReport(words);
  };
  if (!svg || !svg.childElementCount) return fail();
  img.addEventListener("error", fail, { once: true });
  img.src = URL.createObjectURL(new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml" }));
}, { once: true });
</script>"#;

/// The image's size, once it's in, and what it's saved as: itself, with nothing that runs or loads.
const SVG_ZOOM: &str = r#"<script>
document.querySelector("img").addEventListener("load", async (e) => {
  const img = e.target;
  const text = await (await fetch(img.src)).text(), svg = new DOMParser().parseFromString(text, "image/svg+xml").documentElement;
  const [w, h] = lpZoom.sizeOf(svg);
  lpZoom.show(img, w, h, { start: "fit", file: { svg: async () => lpZoom.clean(svg), image: async () => {
    // (from an address of its own, a picture with HTML words in it can't be made a file)
    const own = new Image();
    own.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(text);
    await own.decode();
    return own;
  } } });
});
</script>"#;

pub fn svg_page(title: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html data-lp-bg="light">
<head>
<meta charset="utf-8">
<title>{title}</title>
{HELPER}
{FOLLOW}
<style>
{vars}{BASE_CSS}
{ZOOM_CSS}
html[data-lp-bg="light"] body {{ background: #ffffff; }}
html[data-lp-bg="dark"] body {{ background: var(--bg); }}
html[data-lp-bg="checker"] body {{ background: repeating-conic-gradient(#d9dce3 0% 25%, #ffffff 0% 50%) 0 0 / 20px 20px; }}
img {{ display: block; }}
.lp-fail {{ box-sizing: border-box; width: calc(100vw - 48px); max-width: 720px; padding: 16px 18px; border-radius: 12px; border: 1px solid var(--err-line);
  background: linear-gradient(var(--err-soft), var(--err-soft)), var(--bg); color: var(--text); }}
</style>
</head>
<body><img src="source.svg" alt="{title}">{ZOOM}{SVG_ZOOM}{SVG_SLIPS}</body>
</html>
"#,
        title = esc(title),
        vars = vars(theme::now()),
    )
}

// ------------------------------------------------------------------ mermaid

/// Mermaid's `themeVariables`, from the tokens.
fn mermaid_vars(t: &Theme) -> Value {
    const OF: &[(&str, &str)] = &[
        ("background", "bg1"),
        ("primaryColor", "bg3"),
        ("primaryTextColor", "text"),
        ("primaryBorderColor", "lineStrong"),
        ("secondaryColor", "bg4"),
        ("secondaryTextColor", "text"),
        ("secondaryBorderColor", "lineStrong"),
        ("tertiaryColor", "bg2"),
        ("tertiaryTextColor", "textProse"),
        ("tertiaryBorderColor", "lineStrong"),
        ("lineColor", "pageFaint"),
        ("textColor", "textProse"),
        ("mainBkg", "bg3"),
        ("nodeBorder", "lineStrong"),
        ("clusterBkg", "bg2"),
        ("clusterBorder", "lineStrong"),
        ("titleColor", "text"),
        ("edgeLabelBackground", "bg2"),
        ("noteBkgColor", "bg4"),
        ("noteTextColor", "text"),
        ("noteBorderColor", "accent"),
        ("actorBkg", "bg3"),
        ("actorBorder", "lineStrong"),
        ("actorTextColor", "text"),
        ("signalColor", "textProse"),
        ("signalTextColor", "textProse"),
        ("labelBoxBkgColor", "bg3"),
        ("labelBoxBorderColor", "lineStrong"),
        ("labelTextColor", "text"),
        ("loopTextColor", "textProse"),
        ("activationBkgColor", "bg4"),
        ("activationBorderColor", "accent"),
        ("sequenceNumberColor", "bg1"),
        ("pie1", "accent"),
        ("pie2", "synFunction"),
        ("pie3", "ok"),
        ("pie4", "warn"),
        ("pie5", "synKeyword"),
        ("pie6", "bad"),
        ("pieTitleTextColor", "text"),
        ("pieSectionTextColor", "bg1"),
        ("pieLegendTextColor", "textProse"),
        ("pieStrokeColor", "bg1"),
        ("git0", "accent"),
        ("git1", "synFunction"),
        ("git2", "ok"),
        ("git3", "warn"),
        ("git4", "synKeyword"),
        ("git5", "bad"),
        ("gitBranchLabel0", "bg1"),
        ("gitBranchLabel1", "bg1"),
        ("gitBranchLabel2", "bg1"),
        ("gitBranchLabel3", "bg1"),
        ("gitBranchLabel4", "bg1"),
        ("gitBranchLabel5", "bg1"),
        ("commitLabelColor", "textProse"),
        ("commitLabelBackground", "bg2"),
        ("tagLabelColor", "text"),
        ("tagLabelBackground", "bg3"),
        ("tagLabelBorder", "lineStrong"),
        // tables (entities)
        ("rowOdd", "bg2"),
        ("rowEven", "bg3"),
        ("attributeBackgroundColorOdd", "bg2"),
        ("attributeBackgroundColorEven", "bg3"),
        // gantt
        ("sectionBkgColor", "bg2"),
        ("sectionBkgColor2", "bg2"),
        ("altSectionBkgColor", "bg1"),
        ("gridColor", "line"),
        ("taskBkgColor", "bg4"),
        ("taskBorderColor", "lineStrong"),
        ("taskTextColor", "text"),
        ("taskTextLightColor", "text"),
        ("taskTextDarkColor", "text"),
        ("taskTextOutsideColor", "textProse"),
        ("activeTaskBkgColor", "accentSoft"),
        ("activeTaskBorderColor", "accent"),
        ("doneTaskBkgColor", "bg3"),
        ("doneTaskBorderColor", "lineStrong"),
        ("critBkgColor", "badSoft"),
        ("critBorderColor", "bad"),
        ("todayLineColor", "accent"),
        // quadrants
        ("quadrant1Fill", "bg3"),
        ("quadrant2Fill", "bg2"),
        ("quadrant3Fill", "bg3"),
        ("quadrant4Fill", "bg2"),
        ("quadrant1TextFill", "textProse"),
        ("quadrant2TextFill", "textProse"),
        ("quadrant3TextFill", "textProse"),
        ("quadrant4TextFill", "textProse"),
        ("quadrantPointFill", "accent"),
        ("quadrantPointTextFill", "text"),
        ("quadrantXAxisTextFill", "textProse"),
        ("quadrantYAxisTextFill", "textProse"),
        ("quadrantTitleFill", "text"),
        ("quadrantInternalBorderStrokeFill", "line"),
        ("quadrantExternalBorderStrokeFill", "lineStrong"),
    ];
    /// The colours of what a diagram tells apart (branches, periods, plots, people), in turn; the
    /// words on them are the page's own background.
    const TURNS: [&str; 6] = ["accent", "synFunction", "ok", "warn", "synKeyword", "bad"];
    let mut v = json!({"darkMode": t.dark, "fontFamily": "Inter, system-ui, sans-serif", "fontSize": "15px"});
    for (name, token) in OF {
        v[*name] = t.css(token).into();
    }
    let turns = TURNS.map(|c| t.css(c));
    // (the eyes and mouth on a journey's faces are always a middle grey)
    v["faceColor"] = t.css(if t.dark { "warn" } else { "bg3" }).into();
    for i in 0..12 {
        v[format!("cScale{i}")] = turns[i % 6].into();
        v[format!("cScalePeer{i}")] = turns[i % 6].into();
        v[format!("cScaleInv{i}")] = t.css("lineStrong").into();
        v[format!("cScaleLabel{i}")] = t.css("bg1").into();
    }
    for i in 0..8 {
        v[format!("fillType{i}")] = t.css(if i % 2 == 0 { "bg3" } else { "bg4" }).into();
    }
    let (words, axis) = (t.css("textProse"), t.css("lineStrong"));
    v["xyChart"] = json!({
        "backgroundColor": t.css("bg1"), "titleColor": t.css("text"), "plotColorPalette": turns.join(","),
        "xAxisLabelColor": words, "xAxisTitleColor": words, "xAxisTickColor": axis, "xAxisLineColor": axis,
        "yAxisLabelColor": words, "yAxisTitleColor": words, "yAxisTickColor": axis, "yAxisLineColor": axis,
    });
    // (a setting of the journey's own, not a variable: `mermaid_init` takes it out)
    v["lpJourney"] = json!({
        "actorColours": turns, "sectionFills": [t.css("bg3"), t.css("bg4")], "sectionColours": [t.css("text")],
    });
    v
}

fn mermaid_init(t: &Theme) -> String {
    format!(
        r#"const lpMermaid = ({{ lpJourney, ...vars }}, more) => mermaid.initialize({{
  ...more,
  journey: lpJourney,
  startOnLoad: false,
  securityLevel: "strict",
  theme: "base",
  fontFamily: "Inter, system-ui, sans-serif",
  themeVariables: vars,
}});
lpMermaid({});"#,
        mermaid_vars(t)
    )
}

/// What a diagram is saved as. The picture is the one on the page, with the page's fonts put in (an
/// image sees none of them). The SVG is drawn again with its words as SVG text, which every
/// program that opens an SVG can show (Mermaid's are HTML), on the page's colour: its own are made for it.
const MERMAID_FILES: &str = r##"const lpOwnSize = (svg) => {
  // (the page's width is no size of its own)
  const own = svg.cloneNode(false);
  if (own.getAttribute("viewBox")) { own.removeAttribute("width"); own.removeAttribute("height"); }
  return own;
};
const lpFonts = async () => {
  let css = "";
  for (const rule of [...document.styleSheets].flatMap((s) => [...s.cssRules]).filter((r) => r instanceof CSSFontFaceRule && /Inter/.test(r.style.fontFamily))) {
    const from = /url\("?([^")]+)"?\)/.exec(rule.style.getPropertyValue("src"))[1];
    const data = await (await fetch(from)).blob();
    const url = await new Promise((ok) => { const r = new FileReader(); r.onload = () => ok(r.result); r.readAsDataURL(data); });
    css += `@font-face { font-family: Inter; font-weight: ${rule.style.fontWeight || 400}; src: url("${url}"); }`;
  }
  return css;
};
const lpSized = (svg, back) => {
  const [w, h] = lpZoom.sizeOf(lpOwnSize(svg)), out = svg.cloneNode(true);
  // (the rest of its style is Mermaid's: the colours by name)
  for (const p of ["width", "height", "max-width"]) out.style.removeProperty(p);
  out.setAttribute("width", w);
  out.setAttribute("height", h);
  if (back) {
    const [x, y, bw, bh] = (svg.getAttribute("viewBox") || `0 0 ${w} ${h}`).trim().split(/[\s,]+/);
    const rect = document.createElementNS("http://www.w3.org/2000/svg", "rect");
    for (const [k, v] of Object.entries({ x, y, width: bw, height: bh, style: `fill:${getComputedStyle(document.body).backgroundColor};stroke:none` })) rect.setAttribute(k, v);
    out.prepend(rect);
  }
  return out;
};
// Colours and sizes by name (`var(--x)`) are the browser's own: other programs draw them black. So each
// gets its value, in rgb. `svg` is in the page meanwhile, or it has no values.
const lpPlain = (svg) => {
  const g = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const plain = (v) => {
    if (!/^(color|color-mix|ok|lab|lch|hwb|light-dark)/.test(v)) return v;
    g.clearRect(0, 0, 1, 1);
    g.fillStyle = v;
    g.fillRect(0, 0, 1, 1);
    const [r, gr, b, a] = g.getImageData(0, 0, 1, 1).data;
    return a === 255 ? `rgb(${r}, ${gr}, ${b})` : `rgba(${r}, ${gr}, ${b}, ${(a / 255).toFixed(3)})`;
  };
  const byName = (text, css) => {
    for (let n = 0; n < 5 && /var\(/.test(text); n++) text = text.replace(/var\(\s*(--[\w-]+)\s*(?:,\s*([^()]*(?:\([^()]*\)[^()]*)*))?\)/g, (_, name, or) => plain(css.getPropertyValue(name).trim() || (or || "").trim()));
    return text;
  };
  const root = getComputedStyle(svg), set = [];
  for (const el of [svg, ...svg.querySelectorAll("*")]) {
    const css = getComputedStyle(el);
    if (el.localName === "style") set.push(() => { el.textContent = byName(el.textContent, root); });
    for (const a of [...el.attributes]) {
      if (!/var\(|color-mix\(|light-dark\(/.test(a.value)) continue;
      const own = a.name === "style" ? "" : css.getPropertyValue(a.name);
      const v = own ? plain(own) : byName(a.value, css);
      set.push(() => el.setAttribute(a.name, v));
    }
  }
  // (at the end: a value may be a parent's)
  set.forEach((f) => f());
  for (const el of [svg, ...svg.querySelectorAll("[style*='--']")]) for (const p of [...el.style]) if (p.startsWith("--")) el.style.removeProperty(p);
};
const lpFiles = (svg, src) => ({
  svg: async () => {
    lpMermaid(lpVars, { htmlLabels: false, flowchart: { htmlLabels: false }, class: { htmlLabels: false } });
    try {
      const box = document.createElement("div");
      box.style.cssText = "position:fixed;left:0;top:0;width:0;height:0;overflow:hidden;visibility:hidden";
      box.innerHTML = (await mermaid.render("lp-file", src)).svg;
      document.body.append(box);
      lpPlain(box.firstElementChild);
      const text = lpZoom.clean(lpSized(box.querySelector("svg"), true));
      box.remove();
      return text;
    } finally {
      lpMermaid(lpVars);
    }
  },
  image: async () => {
    const out = lpSized(svg, false);
    // (first: a style sheet's font rules may stand anywhere, but this keeps Mermaid's as they are)
    const style = document.createElementNS("http://www.w3.org/2000/svg", "style");
    style.textContent = await lpFonts();
    out.prepend(style);
    const img = new Image();
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(new XMLSerializer().serializeToString(out));
    await img.decode();
    return img;
  },
});"##;

pub fn mermaid_page(title: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<title>{title}</title>
{HELPER}
{FOLLOW}
<style>
{vars}{BASE_CSS}
{ZOOM_CSS}
#out svg {{ display: block; }}
.lp-wait {{ color: var(--muted); }}
.lp-fail {{ box-sizing: border-box; width: calc(100vw - 48px); max-width: 720px; padding: 16px 18px; border-radius: 12px;
  border: 1px solid var(--err-line); background: var(--err-soft); color: var(--text); }}
.lp-fail b {{ color: var(--err); font-weight: 600; }}
.lp-fail pre {{ margin: 10px 0 0; font: 13px/1.5 "Adwaita Mono", ui-monospace, monospace; white-space: pre-wrap; color: var(--muted); }}
</style>
<script src="/lib/mermaid.js"></script>
</head>
<body>
<div id="out"><div class="lp-wait">Drawing…</div></div>
{ZOOM}
<script>
{init}
let lpVars = {vars_now};
{MERMAID_FILES}
const source = fetch("source.mmd").then((r) => r.text());
const draw = async () => {{
  const out = document.getElementById("out");
  const src = await source;
  try {{
    const r = await mermaid.render("lp-diagram", src);
    out.innerHTML = typeof r === "string" ? r : r.svg;
    if (r && r.bindFunctions) r.bindFunctions(out);
    const svg = out.querySelector("svg");
    lpZoom.show(svg, ...lpZoom.sizeOf(lpOwnSize(svg)), {{ start: "width", file: lpFiles(svg, src) }});
  }} catch (e) {{
    const box = document.createElement("div");
    box.className = "lp-fail";
    box.innerHTML = "<b>This diagram has an error.</b><pre></pre>";
    box.querySelector("pre").textContent = String((e && e.message) || e);
    out.replaceChildren(box);
    lpZoom.none();
    window.__lpReport && window.__lpReport("Mermaid: " + String((e && e.message) || e).split("\n")[0]);
  }}
}};
draw();
window.lpDraw = (vars) => {{ lpVars = vars; lpMermaid(vars); draw(); }};
</script>
</body>
</html>
"#,
        title = esc(title),
        vars = vars(theme::now()),
        init = mermaid_init(theme::now()),
        vars_now = mermaid_vars(theme::now()),
    )
}

// ------------------------------------------------------------------ markdown

/// Gives each heading the name links in the document use for it, as on GitHub: "What's next?" is
/// `#whats-next`, a second one `#whats-next-1`.
fn name_headings(events: &mut [Event]) {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for i in 0..events.len() {
        if !matches!(&events[i], Event::Start(Tag::Heading { id: None, .. })) {
            continue;
        }
        let words: String = events[i + 1..]
            .iter()
            .take_while(|e| !matches!(e, Event::End(TagEnd::Heading(_))))
            .filter_map(|e| if let Event::Text(t) | Event::Code(t) = e { Some(t.as_ref()) } else { None })
            .collect();
        let name: String =
            words.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).map(|c| if c == ' ' { '-' } else { c }).collect();
        let n = seen.entry(name.clone()).or_insert(0);
        let name = if *n == 0 { name } else { format!("{name}-{n}") };
        *n += 1;
        if let Event::Start(Tag::Heading { id, .. }) = &mut events[i] {
            *id = Some(name.into());
        }
    }
}

pub fn markdown_html(source: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_MATH);
    let mut body = String::new();
    let mut events: Vec<Event> = Parser::new_ext(source, opts)
        .into_offset_iter()
        .map(|(e, at)| match e {
            // "$5-$10": prices, not a formula (GitHub's rule: no digit right after the closing sign)
            Event::InlineMath(_) if source[at.end..].starts_with(|c: char| c.is_ascii_digit()) => Event::Text(source[at].to_string().into()),
            e => e,
        })
        .collect();
    name_headings(&mut events);
    html::push_html(&mut body, events.into_iter());
    // ```mermaid blocks become diagrams
    body.replace("<pre><code class=\"language-mermaid\">", "<pre class=\"mermaid\">")
        .split("<pre class=\"mermaid\">")
        .enumerate()
        .map(|(i, part)| if i == 0 { part.to_string() } else { format!("<pre class=\"mermaid\">{}", part.replacen("</code></pre>", "</pre>", 1)) })
        .collect()
}

/// A document's diagrams, drawn, and drawn again from their words in another theme.
const DRAW_ALL: &str = r#"const diagrams = [...document.querySelectorAll("pre.mermaid")].map((el) => [el, el.textContent]);
const draw = () => mermaid.run({ querySelector: "pre.mermaid" }).catch(e => window.__lpReport && window.__lpReport("Mermaid: " + (e && e.message || e)));
draw();
window.lpDraw = (vars) => {
  lpMermaid(vars);
  for (const [el, words] of diagrams) { el.removeAttribute("data-processed"); el.textContent = words; }
  draw();
};
"#;

/// Colours a document's code where highlight.js knows the language; a class each, so the theme's change reaches them.
const COLOUR_CODE: &str = r#"<script src="/lib/hljs.js"></script>
<script>for (const el of document.querySelectorAll("pre code[class*=language-]")) {
  const name = el.className.replace("language-", "");
  if (hljs.getLanguage(name)) el.innerHTML = hljs.highlight(el.textContent, { language: name, ignoreIllegals: true }).value;
}</script>
"#;

/// Sets a document's formulas; one that can't be read stays as it was written.
const DRAW_MATH: &str = r#"<script src="/lib/katex.js"></script>
<script>for (const el of document.querySelectorAll(".math")) {
  const words = el.textContent, display = el.classList.contains("math-display");
  try { katex.render(words, el, { displayMode: display }); } catch (e) { el.textContent = display ? "$$" + words + "$$" : "$" + words + "$"; }
}</script>
"#;

pub fn markdown_page(title: &str, source: &str) -> String {
    let body = markdown_html(source);
    let mermaid = if body.contains("<pre class=\"mermaid\">") {
        format!("<script src=\"/lib/mermaid.js\"></script>\n<script>\n{}\n{DRAW_ALL}</script>\n", mermaid_init(theme::now()))
    } else {
        String::new()
    };
    // code colours and formulas, only where the document has them
    let colours = if body.contains("<code class=\"language-") { COLOUR_CODE } else { "" };
    let (math_css, math) = if body.contains("class=\"math math-") { ("<link rel=\"stylesheet\" href=\"/lib/katex/katex.css\">\n", DRAW_MATH) } else { ("", "") };
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
{HELPER}
{FOLLOW}
{math_css}<style>
{vars}{BASE_CSS}
main {{ max-width: 760px; margin: 0 auto; padding: 40px 32px 80px; }}
h1, h2, h3, h4, h5, h6 {{ color: var(--strong); font-weight: 600; line-height: 1.3; margin: 1.6em 0 0.6em; }}
h1 {{ font-size: 1.9em; margin-top: 0.2em; }}
h2 {{ font-size: 1.45em; padding-bottom: 0.3em; border-bottom: 1px solid var(--border); }}
h3 {{ font-size: 1.2em; }}
p, ul, ol, table, blockquote, pre {{ margin: 0 0 1em; }}
a {{ color: var(--accent); text-decoration: none; }}
a:hover {{ text-decoration: underline; }}
strong {{ color: var(--strong); font-weight: 600; }}
code {{ font: 0.88em "Adwaita Mono", ui-monospace, monospace; background: var(--raised); padding: 0.15em 0.4em; border-radius: 6px; }}
pre {{ background: var(--code); border: 1px solid var(--border); border-radius: 10px; padding: 14px 16px; overflow: auto; }}
pre code {{ background: none; padding: 0; font-size: 13px; line-height: 1.55; }}
pre.mermaid {{ background: none; border: none; text-align: center; font-family: Inter, sans-serif; }}
blockquote {{ margin-left: 0; padding: 2px 16px; border-left: 3px solid var(--border-strong); color: var(--muted); }}
table {{ border-collapse: collapse; width: 100%; font-size: 14px; }}
th, td {{ border: 1px solid var(--border-strong); padding: 7px 11px; text-align: left; }}
th {{ background: var(--surface); color: var(--strong); font-weight: 600; }}
hr {{ border: none; border-top: 1px solid var(--border); margin: 2em 0; }}
img {{ max-width: 100%; }}
li {{ margin: 0.2em 0; }}
input[type=checkbox] {{ accent-color: var(--accent); }}
.math-display {{ display: block; margin: 1em 0; overflow: auto hidden; text-align: center; }}
.hljs-keyword, .hljs-meta, .hljs-selector-tag, .hljs-name, .hljs-literal {{ color: var(--keyword); }}
.hljs-title, .hljs-section, .hljs-attr {{ color: var(--function); }}
.hljs-type, .hljs-built_in, .hljs-class .hljs-title, .hljs-variable.language_ {{ color: var(--type); }}
.hljs-number, .hljs-symbol {{ color: var(--number); }}
.hljs-string, .hljs-regexp, .hljs-addition {{ color: var(--string); }}
.hljs-comment, .hljs-quote {{ color: var(--comment); }}
.hljs-deletion {{ color: var(--err); }}
</style>
</head>
<body>
<main>
{body}</main>
{colours}{math}{mermaid}</body>
</html>
"#,
        title = esc(title),
        vars = vars(theme::now()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdn_urls_point_at_the_built_in_copies() {
        let page = r#"<!DOCTYPE html><html><head>
<script src="https://unpkg.com/react@18/umd/react.production.min.js"></script>
<script src="https://cdn.jsdelivr.net/npm/chart.js@4.4.0/dist/chart.umd.min.js"></script>
<script src="https://d3js.org/d3.v7.min.js"></script>
<script src="https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js"></script>
<script src="https://cdn.tailwindcss.com"></script>
<link href="https://fonts.googleapis.com/css2?family=Inter&display=swap" rel="stylesheet">
<script src="https://cdn.example.com/other.js"></script>
<script src="lib/mermaid.js"></script>
</head><body></body></html>"#;
        let out = rewrite_urls(page);
        assert!(out.contains(r#"src="/lib/react.js""#), "{out}");
        assert!(out.contains(r#"src="/lib/chart.js""#));
        assert!(out.contains(r#"src="/lib/d3.js""#));
        assert!(out.contains(r#"src="/lib/three.js""#));
        assert!(out.contains(r#"src="/lib/tailwind.js""#));
        assert!(out.contains(r#"href="data:text/css,""#));
        // unknown hosts stay, to be blocked (and reported) by the page's rules
        assert!(out.contains("https://cdn.example.com/other.js"));
        assert!(out.contains(r#"src="/lib/mermaid.js""#));
    }

    #[test]
    fn the_later_libraries_come_from_every_usual_address() {
        for (url, want) in [
            ("https://unpkg.com/recharts@2.12.7/umd/Recharts.js", "/lib/recharts.js"),
            ("https://unpkg.com/prop-types@15/prop-types.min.js", "/lib/prop-types.js"),
            ("https://unpkg.com/lucide@latest", "/lib/lucide.js"),
            ("https://unpkg.com/lucide@0.263.0/dist/umd/lucide.min.js", "/lib/lucide.js"),
            ("https://cdn.jsdelivr.net/npm/lucide-react@0.263.1/dist/umd/lucide-react.min.js", "/lib/lucide-react.js"),
            ("https://code.jquery.com/jquery-3.6.0.min.js", "/lib/jquery.js"),
            ("https://code.jquery.com/jquery-3.5.1.slim.min.js", "/lib/jquery.js"),
            ("https://ajax.googleapis.com/ajax/libs/jquery/3.7.1/jquery.min.js", "/lib/jquery.js"),
            ("https://cdnjs.cloudflare.com/ajax/libs/jquery/3.6.4/jquery.min.js", "/lib/jquery.js"),
            ("https://cdn.jsdelivr.net/npm/bootstrap@5.3.0/dist/js/bootstrap.bundle.min.js", "/lib/bootstrap.js"),
            ("https://cdn.jsdelivr.net/npm/bootstrap@5.3.0-alpha1/dist/css/bootstrap.min.css", "/lib/bootstrap.css"),
            ("https://stackpath.bootstrapcdn.com/bootstrap/4.5.2/css/bootstrap.min.css", "/lib/bootstrap.css"),
            ("https://maxcdn.bootstrapcdn.com/bootstrap/3.4.1/js/bootstrap.min.js", "/lib/bootstrap.js"),
            ("https://cdnjs.cloudflare.com/ajax/libs/twitter-bootstrap/5.3.1/css/bootstrap.min.css", "/lib/bootstrap.css"),
            ("https://cdnjs.cloudflare.com/ajax/libs/font-awesome/6.4.0/css/all.min.css", "/lib/fa/css/all.css"),
            ("https://use.fontawesome.com/releases/v5.15.4/css/all.css", "/lib/fa/css/all.css"),
            ("https://cdn.jsdelivr.net/npm/@fortawesome/fontawesome-free@6.5.1/css/all.min.css", "/lib/fa/css/all.css"),
            ("https://maxcdn.bootstrapcdn.com/font-awesome/4.7.0/css/font-awesome.min.css", "/lib/fa/css/all.css"),
            ("https://kit.fontawesome.com/a076d05399.js", "data:text/javascript,"),
        ] {
            assert_eq!(local_for(url, || false).as_deref(), Some(want), "{url}");
            if let Some(path) = want.strip_prefix("/lib/") {
                assert!(crate::assets::lib(path).is_some(), "{path}");
            }
        }
        for (url, want) in [
            ("https://esm.sh/recharts@2.12.7?deps=react@18.2.0", "/lib/esm/recharts.js"),
            ("https://esm.sh/lucide-react", "/lib/esm/lucide-react.js"),
            ("https://cdn.jsdelivr.net/npm/jquery@3.7.1/+esm", "/lib/esm/jquery.js"),
            ("https://cdn.jsdelivr.net/npm/bootstrap@5.3.3/dist/js/bootstrap.esm.min.js", "/lib/esm/bootstrap.js"),
        ] {
            assert_eq!(local_for(url, || true).as_deref(), Some(want), "{url}");
        }
        // not here: they stay, to be told of
        for no in [
            "https://code.jquery.com/ui/1.13.2/jquery-ui.min.js",
            "https://cdn.jsdelivr.net/npm/bootstrap-icons@1.11.0/font/bootstrap-icons.css",
            "https://cdn.jsdelivr.net/npm/bootstrap@5.3.0/dist/css/bootstrap-grid.min.css",
            "https://unpkg.com/lucide-static@0.263.0/font/lucide.css",
            "https://unpkg.com/react-icons@4",
        ] {
            assert_eq!(local_for(no, || false), None, "{no}");
        }
        for (name, path) in IMPORTS.iter().filter(|(n, _)| !n.ends_with('/')) {
            assert!(crate::assets::lib(&path["/lib/".len()..]).is_some(), "{name}");
        }
    }

    #[test]
    fn bootstrap_brings_popper_and_reads_version_4s_ways() {
        let page = |css: &str, js: &str| format!("<html><head><link rel=\"stylesheet\" href=\"{css}\"></head><body>{js}</body></html>");
        let four = html_page(&page(
            "https://stackpath.bootstrapcdn.com/bootstrap/4.5.2/css/bootstrap.min.css",
            "<script src=\"https://cdn.jsdelivr.net/npm/popper.js@1.16.1/dist/umd/popper.min.js\"></script><button data-toggle=\"modal\">x</button>",
        ));
        assert!(four.contains("/lib/lp/bootstrap4.js") && four.contains("/lib/lp/bootstrap4.css") && four.contains("src=\"data:text/javascript,\""), "{four}");
        let five = html_page(&page("https://cdn.jsdelivr.net/npm/bootstrap@5.3.0/dist/css/bootstrap.min.css", "<button data-bs-toggle=\"modal\">x</button>"));
        assert!(!five.contains("bootstrap4") && five.contains("href=\"/lib/bootstrap.css\""), "{five}");
        // popper alone is a library that isn't here
        assert!(rewrite_urls("<script src=\"https://unpkg.com/@popperjs/core@2\"></script>").contains("unpkg.com"));
    }

    #[test]
    fn beside_tailwind_bootstrap_and_icons_lie_under_its_utilities() {
        let boot = "<link rel=\"stylesheet\" href=\"https://cdn.jsdelivr.net/npm/bootstrap@5.3.0/dist/css/bootstrap.min.css\">";
        let both = html_page(&format!("<html><head><script src=\"https://cdn.tailwindcss.com\"></script>{boot}</head></html>"));
        assert!(both.contains("/lib/bootstrap.layer.css") && !both.contains("/lib/bootstrap.css"));
        assert!(both.find("@layer theme, base, lp, components, utilities;").unwrap() < both.find("tailwind3.js").unwrap(), "the order comes first: {both}");
        let alone = html_page(&format!("<html><head>{boot}</head></html>"));
        assert!(!alone.contains("@layer") && alone.contains("/lib/bootstrap.css"));
        let react = react_page("x", "import 'bootstrap/dist/css/bootstrap.min.css';\nexport default () => <i className=\"fas fa-star\"/>");
        assert!(react.contains("/lib/bootstrap.layer.css") && react.contains("/lib/fa/css/all.layer.css") && !react.contains("/lib/bootstrap.js"), "{react}");
        assert!(!react_page("x", "import {Star} from 'lucide-react'; export default Star").contains("@layer theme"));
    }

    #[test]
    fn font_awesome_comes_as_its_stylesheet_whichever_way_its_named() {
        let kit = html_page("<html><head><script src=\"https://kit.fontawesome.com/a076d05399.js\" crossorigin=\"anonymous\"></script></head></html>");
        assert!(kit.contains(FONT_AWESOME), "{kit}");
        let old = html_page("<link rel=\"stylesheet\" href=\"https://cdnjs.cloudflare.com/ajax/libs/font-awesome/4.7.0/css/font-awesome.min.css\">");
        assert!(old.contains(FONT_AWESOME_4) && old.contains("\"/lib/fa/css/all.css\""), "{old}");
        // by the name the prompt gives: at its own path, where its fonts are
        assert!(html_page("<link rel=\"stylesheet\" href=\"lib/fontawesome.css\">").contains("href=\"/lib/fa/css/all.css\""));
        assert!(!html_page("<p>x</p>").contains("/lib/fa/"));
    }

    #[test]
    fn module_code_gets_the_module_copies() {
        let page = r#"<script type="importmap">{"imports":{"three":"https://unpkg.com/three@0.160.0/build/three.module.js","three/addons/":"https://unpkg.com/three@0.160.0/examples/jsm/"}}</script>
<script type="module">
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import * as d3 from "https://cdn.jsdelivr.net/npm/d3@7/+esm";
import mermaid from 'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs';
</script>
<script>const x = "https://unpkg.com/react@18/umd/react.development.js";</script>"#;
        let out = rewrite_urls(page);
        assert!(out.contains(r#""three":"/lib/esm/three.js""#), "{out}");
        assert!(out.contains(r#""three/addons/":"/lib/three/addons/""#));
        assert!(out.contains(r#"from "/lib/esm/d3.js""#));
        assert!(out.contains(r#"from '/lib/esm/mermaid.js'"#));
        assert!(out.contains(r#""/lib/react.js""#));
        // the page's import map keeps its entries and gains the rest
        let page2 = html_page(&out);
        assert!(page2.contains(r#""three":"/lib/esm/three.js""#));
        assert!(page2.contains(r#""d3":"/lib/esm/d3.js""#));
        assert_eq!(page2.matches("importmap").count(), 1, "one import map");
    }

    #[test]
    fn the_helper_goes_first_in_the_head() {
        let out = html_page("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<title>x</title><header>h</header></head><body>b</body></html>");
        let helper = out.find("lp/helper.js").unwrap();
        assert!(out.find("<head>").unwrap() < helper && helper < out.find("<title>").unwrap(), "{out}");
        assert!(out.contains("type=\"importmap\""));
        // `<header>` isn't the head
        let out = inject_head("<header>x</header><p>y</p>", "<i>");
        assert!(out.starts_with("<i><header>"), "{out}");
    }

    #[test]
    fn text_in_any_script_survives() {
        let page = "<p>Größe — 日本語 ✓</p><script src=\"https://unpkg.com/d3@7\"></script>";
        assert_eq!(rewrite_urls(page), "<p>Größe — 日本語 ✓</p><script src=\"/lib/d3.js\"></script>");
    }

    #[test]
    fn a_fragment_gets_a_document() {
        let out = html_page("<div id=app></div><script>app.textContent = 'hi'</script>");
        assert!(out.starts_with("<!DOCTYPE html>"));
        assert!(out.contains("<body><div id=app>"));
        assert!(out.find("lp/helper.js").unwrap() < out.find("<body>").unwrap());
    }

    #[test]
    fn tailwind_css_links_get_the_script() {
        let out = html_page(r#"<html><head><link href="https://cdn.jsdelivr.net/npm/tailwindcss@2.2.19/dist/tailwind.min.css" rel="stylesheet"></head><body class="p-4"></body></html>"#);
        assert!(out.contains(r#"href="data:text/css,""#));
        assert!(out.contains(r#"<script src="/lib/tailwind.js"></script>"#));
    }

    #[test]
    fn react_pages_load_what_the_component_imports() {
        let src = "import React, { useState } from 'react';\nimport { Chart } from \"chart.js/auto\";\nimport * as THREE from 'three';\nexport default function App() { return <div/> }";
        assert_eq!(imports(src), vec!["react", "chart.js/auto", "three"]);
        let page = react_page("Demo <1>", src);
        assert!(page.contains("/lib/chart.js") && page.contains("/lib/three.js") && !page.contains("/lib/d3.js"));
        assert!(!page.contains("recharts.js\"></script>") && !page.contains("lucide-react.js\"></script>"), "only what it imports");
        let icons = react_page("x", "import { LineChart } from 'recharts';\nimport { Star } from 'lucide-react';");
        assert!(icons.find("\"/lib/react.js\"").unwrap() < icons.find("\"/lib/recharts.js\"").unwrap() && icons.contains("\"/lib/lucide-react.js\""));
        assert!(page.contains("<title>Demo &lt;1&gt;</title>"));
        assert!(page.find("/lib/react.js").unwrap() < page.find("/lib/babel.js").unwrap());
    }

    #[test]
    fn a_components_root_fills_the_window_and_the_pages_own_rules_come_first() {
        let page = react_page("T", "export default () => <div style={{height: '100%'}}/>");
        let rule = page.find("@layer lp-root").expect("the root's height");
        // (the first layer named is the weakest)
        for later in ["@layer theme", "/lib/tailwind.js", "tailwind3.js"] {
            assert!(page.find(later).is_none_or(|i| i > rule), "{later}");
        }
        let ui = react_page("T", "import { Button } from '@/components/ui/button'");
        assert!(ui.find("@layer lp-root") < ui.find("@layer theme"));
        assert!(!html_page("<div style='height:100%'>x</div>").contains("lp-root"), "a page's own fault stays its own");
    }

    #[test]
    fn markdown_documents_and_their_diagrams() {
        let page = markdown_page("Notes", "# Plan\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```mermaid\ngraph TD; A-->B\n```\n\n```rust\nfn main() {}\n```\n");
        assert!(page.contains("<h1 id=\"plan\">Plan</h1>"));
        assert!(page.contains("<table>"));
        assert!(page.contains("<pre class=\"mermaid\">graph TD; A--&gt;B\n</pre>"), "{page}");
        assert!(page.contains("<code class=\"language-rust\">"));
        assert!(page.contains("/lib/mermaid.js"));
        assert!(!markdown_page("x", "just text").contains("/lib/mermaid.js"));
    }

    #[test]
    fn nothing_put_in_moves_the_lines_an_error_names() {
        for source in ["<!DOCTYPE html>\n<html>\n<head>\n<script>\nMARK()\n</script></head></html>", "<p>x</p>\n<script>\nMARK()\n</script>", "<script src=\"https://cdn.tailwindcss.com\"></script>\n<script>\nMARK()\n</script>"] {
            let line = |s: &str| s[..s.find("MARK").unwrap()].matches('\n').count();
            assert_eq!(line(&html_page(source)), line(source), "{source}");
        }
    }

    #[test]
    fn a_credit_links_where_it_says_and_only_scripts_are_libraries() {
        for stays in [
            r#"<a class="x" href="https://d3js.org/">D3</a>"#,
            r#"<a href='https://unpkg.com/react@18/umd/react.production.min.js'>source</a>"#,
            r#"<p>See https://threejs.org/docs for more</p>"#,
        ] {
            assert_eq!(rewrite_urls(stays), stays);
        }
        let old = r#"<script src="https://cdn.jsdelivr.net/npm/three@0.128/examples/js/controls/OrbitControls.js"></script>"#;
        assert_eq!(rewrite_urls(old), r#"<script src="/lib/three/classic/OrbitControls.js"></script>"#);
        // one that isn't built in is left, to be told of, and never three a second time
        let other = old.replace("controls/OrbitControls", "loaders/NoSuchLoader");
        assert_eq!(rewrite_urls(&other), other);
    }

    #[test]
    fn the_built_in_copy_isnt_held_to_the_cdns_checksum() {
        let page = html_page("<script src=\"https://unpkg.com/react@18/umd/react.production.min.js\" integrity=\"sha512-abc==\" crossorigin></script><p>integrity=\"x\"</p>");
        assert!(page.contains("<script src=\"/lib/react.js\"  crossorigin></script><p>integrity=\"x\"</p>"), "{page}");
    }

    #[test]
    fn tailwind_pages_get_version_3s_ways_unless_they_name_version_4() {
        let has = |s: &str| html_page(s).contains("/lib/lp/tailwind3.js");
        let v3 = "<html><head><script src=\"https://cdn.tailwindcss.com\"></script><style type=\"text/tailwindcss\">@tailwind base; .x { @apply p-2; }</style></head></html>";
        let page = html_page(v3);
        assert!(has(v3) && !page.contains("@tailwind base"));
        assert!(page.find("tailwind3.js").unwrap() < page.find("/lib/tailwind.js").unwrap());
        assert!(!has("<script src=\"https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4\"></script>"));
        assert!(!has("<p>no tailwind</p>"));
        assert!(react_page("x", "export default 1").contains("/lib/lp/tailwind3.js"));
    }

    #[test]
    fn an_image_gets_the_namespaces_it_needs() {
        assert_eq!(svg_source("<svg viewBox=\"0 0 1 1\"/>"), "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"/>");
        let whole = "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"/>";
        assert_eq!(svg_source(whole), whole);
        assert!(svg_source("<svg xmlns='x'><use xlink:href=\"#a\"/></svg>").contains("xmlns:xlink="));
    }

    #[test]
    fn a_documents_headings_can_be_linked_to() {
        let h = markdown_html("# What's next?\n\n[go](#whats-next)\n\n## `cargo` run\n\n## `cargo` run\n\n## Über uns");
        for id in ["whats-next", "cargo-run", "cargo-run-1", "über-uns"] {
            assert!(h.contains(&format!(" id=\"{id}\"")), "{id}: {h}");
        }
    }

    #[test]
    fn every_colour_of_a_diagram_is_the_themes() {
        for t in crate::themes::THEMES.iter() {
            let v = mermaid_vars(t);
            for name in ["cScale0", "cScale11", "cScaleLabel3", "rowOdd", "rowEven", "critBkgColor", "taskTextColor", "quadrant1Fill"] {
                assert!(v[name].as_str().is_some_and(|c| c.starts_with('#') || c.starts_with("rgba")), "{name} in {}", t.key);
            }
            assert_eq!(v["xyChart"]["plotColorPalette"].as_str().unwrap().split(",#").count(), 6);
        }
    }

    #[test]
    fn versions_are_named_by_their_text() {
        let v = |s: &str| Version { title: "t".into(), kind: Kind::Html, source: s.into() };
        assert_eq!(v("a").hash(), v("a").hash());
        assert_ne!(v("a").hash(), v("b").hash());
        let mut svg = v("a");
        svg.kind = Kind::Svg;
        assert_ne!(svg.hash(), v("a").hash());
        assert_eq!(v("a").hash().len(), 16);
    }

    #[test]
    fn the_wider_libraries_from_where_pages_take_them() {
        for (url, module, to) in [
            ("https://cdn.jsdelivr.net/npm/three@0.128/examples/js/loaders/GLTFLoader.js", false, "/lib/three/classic/GLTFLoader.js"),
            ("https://unpkg.com/three@0.160.0/examples/jsm/loaders/FontLoader.js", true, "/lib/three/addons/loaders/FontLoader.js"),
            ("https://threejs.org/examples/fonts/optimer_bold.typeface.json", false, "/lib/three/fonts/helvetiker_bold.typeface.json"),
            ("https://cdnjs.cloudflare.com/ajax/libs/lodash.js/4.17.21/lodash.min.js", false, "/lib/lodash.js"),
            ("https://cdn.jsdelivr.net/gh/highlightjs/cdn-release@11.9.0/build/highlight.min.js", false, "/lib/hljs.js"),
            ("https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/styles/atom-one-dark.min.css", false, "/lib/hljs/atom-one-dark.css"),
            ("https://cdn.plot.ly/plotly-2.27.0.min.js", false, "/lib/plotly.js"),
            ("https://cdn.sheetjs.com/xlsx-0.20.1/package/dist/xlsx.full.min.js", false, "/lib/xlsx.js"),
            ("https://unpkg.com/vue@3/dist/vue.esm-browser.js", false, "/lib/esm/vue.js"),
            ("https://unpkg.com/leaflet@1.9.4/dist/images/marker-icon.png", false, "/lib/leaflet/marker-icon.png"),
            ("https://esm.sh/zustand@4/middleware", true, "/lib/esm/zustand/middleware.js"),
            ("https://cdn.jsdelivr.net/npm/dayjs@1/plugin/utc.js", false, "data:text/javascript,"),
        ] {
            let page = if module { format!("<script type=\"module\">import x from \"{url}\"</script>") } else { format!("<script src=\"{url}\"></script>") };
            let made = html_page(&page);
            assert!(made.contains(&format!("\"{to}\"")), "{url}: {made}");
        }
        // what isn't here stays an address that is blocked, and told of
        for url in ["https://cdnjs.cloudflare.com/ajax/libs/gsap/3.12.2/gsap.min.js", "https://cdn.jsdelivr.net/npm/axios/dist/axios.min.js", "https://cdn.jsdelivr.net/npm/dayjs@1/locale/de.js"] {
            assert!(html_page(&format!("<script src=\"{url}\"></script>")).contains(url), "{url}");
        }
    }

    #[test]
    fn a_page_gets_only_what_it_names() {
        let plain = html_page("<html><head></head><body>hi</body></html>");
        assert!(!["zustand", "pixi", "lodash", "__lpMissing"].iter().any(|n| plain.contains(n)));
        let named = html_page("<script type=\"module\">import { create } from 'zustand'; import gsap from 'gsap'; import { SVGLoader } from 'three/addons/loaders/SVGLoader.js'; import { X } from 'three/addons/x/X.js';</script>");
        assert!(named.contains("\"zustand\":\"/lib/esm/zustand.js\""), "{named}");
        assert!(named.contains("__lpMissing([\"gsap\",\"three/addons/x/X.js\"])"), "{named}");
        // an import map of the page's own names it itself
        assert!(!html_page("<script type=\"importmap\">{\"imports\":{\"thing\":\"data:text/javascript,\"}}</script><script type=\"module\">import 'thing'</script>").contains("__lpMissing("));
        let react = react_page("t", "import { Canvas } from '@react-three/fiber';\nimport { Text } from '@react-three/drei';\nexport default () => null;");
        let at = |n: &str| react.find(&format!("src=\"/lib/{n}.js\"")).unwrap_or_else(|| panic!("{n}: {react}"));
        assert!(at("react") < at("three") && at("three") < at("fiber") && at("fiber") < at("drei"));
        assert_eq!(react.matches("src=\"/lib/three.js\"").count(), 1);
        assert!(!react.contains("--ui-bg") && react_page("t", "import { Button } from '@/components/ui/button'").contains("--ui-bg"));
    }

    #[test]
    fn a_documents_formulas_and_code_load_only_with_them() {
        let plain = markdown_page("t", "# Hi\n\nCosts $5-$10, or $20 and $30.\n\n```\nplain\n```");
        assert!(plain.contains("Costs $5-$10, or $20 and $30.") && !plain.contains("katex") && !plain.contains("hljs.js"), "{plain}");
        let full = markdown_page("t", "$E = mc^2$\n\n$$x < y$$\n\n```rust\nfn main() {}\n```");
        assert!(full.contains("<span class=\"math math-inline\">E = mc^2</span>") && full.contains("x &lt; y</span>"), "{full}");
        assert!(full.contains("/lib/katex/katex.css") && full.contains("/lib/katex.js") && full.contains("/lib/hljs.js"));
    }
}
