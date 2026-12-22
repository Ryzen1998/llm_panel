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
use pulldown_cmark::{Options, Parser, html};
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

const HELPER: &str = include_str!("helper.js");
const REACT_BOOT: &str = include_str!("react-boot.js");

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
];

fn import_map() -> String {
    let imports: Map<String, Value> = IMPORTS.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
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
const VARS: [(&str, &str); 14] = [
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
    let mut doc = rewrite_urls(source);
    let lower = doc.to_ascii_lowercase();
    // a fragment (no document around it) gets one, so it doesn't render in quirks mode
    if !lower.contains("<html") && !lower.contains("<body") && !lower.contains("<!doctype") {
        doc = format!(
            "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n</head>\n<body>\n{doc}\n</body>\n</html>\n"
        );
    }
    let mut head = format!("<style>{SCROLLBAR_CSS}</style><script>{HELPER}</script>");
    match merge_import_map(&doc) {
        Some(merged) => doc = merged,
        None => head.push_str(&import_map()),
    }
    if wants_tailwind_css(source) && !doc.contains("/lib/tailwind.js") {
        head.push_str("<script src=\"/lib/tailwind.js\"></script>");
    }
    inject_head(&doc, &head)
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
            for (k, v) in IMPORTS {
                imports.entry(k.to_string()).or_insert_with(|| json!(v));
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
            Some(format!("/{}", url.trim_start_matches("./")))
        } else {
            local_for(url, in_module(src, i))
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
        "cdn.jsdelivr.net" | "fastly.jsdelivr.net" => npm(path.strip_prefix("npm/")?),
        "ga.jspm.io" | "jspm.dev" => npm(path.strip_prefix("npm:").unwrap_or(path)),
        "cdnjs.cloudflare.com" => {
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

/// The built-in copy for a library URL, if there is one.
fn local_for(url: &str, module: bool) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("fonts.googleapis.com/") {
        return Some("data:text/css,".into());
    }
    if lower.contains("fonts.gstatic.com/") {
        return Some("data:,".into());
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
            for marker in ["examples/jsm/", "addons/"] {
                if let Some(i) = sub.find(marker) {
                    return Some(format!("/lib/three/addons/{}", &sub[i + marker.len()..]));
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
        _ => return None,
    };
    // a module build by its name, even outside module code
    let module = module || sub_lower.contains(".module.") || sub_lower.ends_with(".mjs") || sub_lower.contains("+esm") || sub_lower.contains("/esm");
    let module = module || url.contains("esm.sh/") || url.contains("skypack.dev/") || url.contains("esm.run/") || url.contains("jspm");
    Some(if module { format!("/lib/esm/{lib}.js") } else { format!("/lib/{lib}.js") })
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
    let uses = |names: &[&str]| wanted.iter().any(|w| names.iter().any(|n| w == n || w.starts_with(&format!("{n}/"))));
    let mut libs = String::new();
    for (names, file) in [(&["chart.js"][..], "chart"), (&["d3"][..], "d3"), (&["three"][..], "three"), (&["mermaid"][..], "mermaid")] {
        if uses(names) {
            libs.push_str(&format!("<script src=\"/lib/{file}.js\"></script>\n"));
        }
    }
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<script>{HELPER}</script>
{import_map}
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
        import_map = import_map(),
    )
}

// ------------------------------------------------------------------ svg

pub fn svg_page(title: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html data-lp-bg="light">
<head>
<meta charset="utf-8">
<title>{title}</title>
<script>{HELPER}</script>
{FOLLOW}
<style>
{vars}{BASE_CSS}
html, body {{ height: 100%; margin: 0; overflow: hidden; }}
/* a body of fixed height, so the image can fill it (a grid row would take the image's height) */
body {{ box-sizing: border-box; padding: 24px; }}
html[data-lp-bg="light"] body {{ background: #ffffff; }}
html[data-lp-bg="dark"] body {{ background: var(--bg); }}
html[data-lp-bg="checker"] body {{ background: repeating-conic-gradient(#d9dce3 0% 25%, #ffffff 0% 50%) 0 0 / 20px 20px; }}
img {{ width: 100%; height: 100%; object-fit: contain; display: block; }}
</style>
</head>
<body><img src="source.svg" alt="{title}"></body>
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
    ];
    let mut v = json!({"darkMode": t.dark, "fontFamily": "Inter, system-ui, sans-serif", "fontSize": "15px"});
    for (name, token) in OF {
        v[*name] = t.css(token).into();
    }
    v
}

fn mermaid_init(t: &Theme) -> String {
    format!(
        r#"const lpMermaid = (vars) => mermaid.initialize({{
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

pub fn mermaid_page(title: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<title>{title}</title>
<script>{HELPER}</script>
{FOLLOW}
<style>
{vars}{BASE_CSS}
body {{ box-sizing: border-box; min-height: 100vh; padding: 32px; display: flex; align-items: flex-start; justify-content: center; }}
#out {{ width: 100%; display: flex; justify-content: center; }}
#out svg {{ max-width: 100%; height: auto; }}
.lp-wait {{ color: var(--muted); margin-top: 20vh; }}
.lp-fail {{ max-width: 720px; width: 100%; margin-top: 8vh; padding: 16px 18px; border-radius: 12px;
  border: 1px solid var(--err-line); background: var(--err-soft); color: var(--text); }}
.lp-fail b {{ color: var(--err); font-weight: 600; }}
.lp-fail pre {{ margin: 10px 0 0; font: 13px/1.5 "Adwaita Mono", ui-monospace, monospace; white-space: pre-wrap; color: var(--muted); }}
</style>
<script src="/lib/mermaid.js"></script>
</head>
<body>
<div id="out"><div class="lp-wait">Drawing…</div></div>
<script>
{init}
const source = fetch("source.mmd").then((r) => r.text());
const draw = async () => {{
  const out = document.getElementById("out");
  const src = await source;
  try {{
    const r = await mermaid.render("lp-diagram", src);
    out.innerHTML = typeof r === "string" ? r : r.svg;
    if (r && r.bindFunctions) r.bindFunctions(out);
  }} catch (e) {{
    const box = document.createElement("div");
    box.className = "lp-fail";
    box.innerHTML = "<b>This diagram has an error.</b><pre></pre>";
    box.querySelector("pre").textContent = String((e && e.message) || e);
    out.replaceChildren(box);
    window.__lpReport && window.__lpReport("Mermaid: " + String((e && e.message) || e).split("\n")[0]);
  }}
}};
draw();
window.lpDraw = (vars) => {{ lpMermaid(vars); draw(); }};
</script>
</body>
</html>
"#,
        title = esc(title),
        vars = vars(theme::now()),
        init = mermaid_init(theme::now()),
    )
}

// ------------------------------------------------------------------ markdown

pub fn markdown_html(source: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_FOOTNOTES);
    let mut body = String::new();
    html::push_html(&mut body, Parser::new_ext(source, opts));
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

pub fn markdown_page(title: &str, source: &str) -> String {
    let body = markdown_html(source);
    let mermaid = if body.contains("<pre class=\"mermaid\">") {
        format!("<script src=\"/lib/mermaid.js\"></script>\n<script>\n{}\n{DRAW_ALL}</script>\n", mermaid_init(theme::now()))
    } else {
        String::new()
    };
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<script>{HELPER}</script>
{FOLLOW}
<style>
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
</style>
</head>
<body>
<main>
{body}</main>
{mermaid}</body>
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
        let helper = out.find("__lpReport").unwrap();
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
        assert!(out.contains("<body>\n<div id=app>"));
        assert!(out.find("__lpReport").unwrap() < out.find("<body>").unwrap());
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
        assert!(page.contains("<title>Demo &lt;1&gt;</title>"));
        assert!(page.find("/lib/react.js").unwrap() < page.find("/lib/babel.js").unwrap());
    }

    #[test]
    fn markdown_documents_and_their_diagrams() {
        let page = markdown_page("Notes", "# Plan\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```mermaid\ngraph TD; A-->B\n```\n\n```rust\nfn main() {}\n```\n");
        assert!(page.contains("<h1>Plan</h1>"));
        assert!(page.contains("<table>"));
        assert!(page.contains("<pre class=\"mermaid\">graph TD; A--&gt;B\n</pre>"), "{page}");
        assert!(page.contains("<code class=\"language-rust\">"));
        assert!(page.contains("/lib/mermaid.js"));
        assert!(!markdown_page("x", "just text").contains("/lib/mermaid.js"));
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
}
