//! Files built into the Qt app for artifacts: the libraries artifacts may use (see `../vendor/README.md`)
//! and the app's fonts. Nothing is fetched: an artifact gets these from the app (`artifacts.rs`), offline.

pub struct Asset {
    pub mime: &'static str,
    pub bytes: &'static [u8],
}

const JS: &str = "text/javascript; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";

fn mime(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("css") => CSS,
        Some("woff2") => "font/woff2",
        _ => JS,
    }
}

/// The libraries, by their path under `/lib/`.
const LIBS: &[(&str, &[u8])] = &[
    ("react.js", include_bytes!("../vendor/react.js")),
    ("react-dom.js", include_bytes!("../vendor/react-dom.js")),
    ("babel.js", include_bytes!("../vendor/babel.js")),
    ("chart.js", include_bytes!("../vendor/chart.js")),
    ("d3.js", include_bytes!("../vendor/d3.js")),
    ("mermaid.js", include_bytes!("../vendor/mermaid.js")),
    ("tailwind.js", include_bytes!("../vendor/tailwind.js")),
    ("three.js", include_bytes!("../vendor/three.js")),
    ("three/addons/controls/OrbitControls.js", include_bytes!("../vendor/three/addons/controls/OrbitControls.js")),
    ("three/addons/controls/PointerLockControls.js", include_bytes!("../vendor/three/addons/controls/PointerLockControls.js")),
    ("recharts.js", include_bytes!("../vendor/recharts.js")),
    ("prop-types.js", include_bytes!("../vendor/prop-types.js")),
    ("lucide.js", include_bytes!("../vendor/lucide.js")),
    ("lucide-react.js", include_bytes!("../vendor/lucide-react.js")),
    ("jquery.js", include_bytes!("../vendor/jquery.js")),
    ("bootstrap.js", include_bytes!("../vendor/bootstrap.js")),
    ("bootstrap.css", include_bytes!("../vendor/bootstrap.css")),
    ("fa/css/all.css", include_bytes!("../vendor/fa/css/all.css")),
    ("fa/css/v4-shims.css", include_bytes!("../vendor/fa/css/v4-shims.css")),
    ("fa/webfonts/fa-solid-900.woff2", include_bytes!("../vendor/fa/webfonts/fa-solid-900.woff2")),
    ("fa/webfonts/fa-regular-400.woff2", include_bytes!("../vendor/fa/webfonts/fa-regular-400.woff2")),
    ("fa/webfonts/fa-brands-400.woff2", include_bytes!("../vendor/fa/webfonts/fa-brands-400.woff2")),
    ("fa/webfonts/fa-v4compatibility.woff2", include_bytes!("../vendor/fa/webfonts/fa-v4compatibility.woff2")),
    // LocalLM's own
    ("lp/bootstrap4.js", include_bytes!("bootstrap4.js")),
    ("lp/bootstrap4.css", include_bytes!("bootstrap4.css")),
    ("lp/helper.js", include_bytes!("helper.js")),
    ("lp/tailwind3.js", include_bytes!("tailwind3.js")),
    ("esm/react.js", include_bytes!("../vendor/esm/react.js")),
    ("esm/react-dom.js", include_bytes!("../vendor/esm/react-dom.js")),
    ("esm/react-jsx-runtime.js", include_bytes!("../vendor/esm/react-jsx-runtime.js")),
    ("esm/three.js", include_bytes!("../vendor/esm/three.js")),
    ("esm/d3.js", include_bytes!("../vendor/esm/d3.js")),
    ("esm/chart.js", include_bytes!("../vendor/esm/chart.js")),
    ("esm/mermaid.js", include_bytes!("../vendor/esm/mermaid.js")),
    ("esm/recharts.js", include_bytes!("../vendor/esm/recharts.js")),
    ("esm/lucide.js", include_bytes!("../vendor/esm/lucide.js")),
    ("esm/lucide-react.js", include_bytes!("../vendor/esm/lucide-react.js")),
    ("esm/jquery.js", include_bytes!("../vendor/esm/jquery.js")),
    ("esm/bootstrap.js", include_bytes!("../vendor/esm/bootstrap.js")),
];

/// The stylesheets made from those in [`LIBS`] ([`made`]).
const MADE: &[&str] = &["bootstrap.layer.css", "fa/css/all.layer.css"];

/// Some files need a little around them to work as they do beside their CDN's others. Made when a
/// page first asks for one, and kept.
fn made(name: &str, bytes: &'static [u8]) -> Option<&'static [u8]> {
    static KEPT: std::sync::Mutex<Vec<(&'static str, &'static [u8])>> = std::sync::Mutex::new(Vec::new());
    let (key, before, after): (&'static str, Vec<u8>, &str) = match name {
        // it takes PropTypes from the page (most forget its script), and `this`, which a module hasn't
        "recharts.js" => ("recharts.js", [raw("prop-types.js")?, b"\n(function () {\n"].concat(), "\n}).call(globalThis);\n"),
        // it looks for React as `react`; pages call it by its older names too
        "lucide-react.js" => ("lucide-react.js", b"globalThis.react = globalThis.react || globalThis.React;\n".to_vec(), "\nglobalThis.lucideReact = globalThis[\"lucide-react\"] = globalThis.LucideReact;\n"),
        // beside Tailwind: under its utilities, as a stylesheet before Tailwind's is on the web, and
        // over its resets. (Version 4's own rules are in layers, which any plain stylesheet beats.)
        "bootstrap.layer.css" => ("bootstrap.layer.css", b"@layer lp {\n".to_vec(), "\n}\n"),
        "fa/css/all.layer.css" => ("fa/css/all.layer.css", b"@layer lp {\n".to_vec(), "\n}\n"),
        _ => return Some(bytes),
    };
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, b)) = kept.iter().find(|(k, _)| *k == key) {
        return Some(b);
    }
    // (`@charset` counts only as the first thing in a file)
    let own = bytes.strip_prefix(b"@charset \"UTF-8\";").unwrap_or(bytes);
    let whole: &'static [u8] = Box::leak([&before, own, after.as_bytes()].concat().into_boxed_slice());
    kept.push((key, whole));
    Some(whole)
}

fn raw(name: &str) -> Option<&'static [u8]> {
    LIBS.iter().find(|(n, _)| *n == name).map(|(_, b)| *b)
}

const FONTS: &[(&str, &[u8])] = &[
    ("Inter-Regular.ttf", include_bytes!("../../assets/Inter-Regular.ttf")),
    ("Inter-SemiBold.ttf", include_bytes!("../../assets/Inter-SemiBold.ttf")),
    ("AdwaitaMono-Regular.ttf", include_bytes!("../../assets/AdwaitaMono-Regular.ttf")),
    ("Phosphor.ttf", include_bytes!("../../assets/Phosphor.ttf")),
];

/// A library by its path under `/lib/`, also by the names CDNs and habits give it
/// (`react.production.min.js`, `chart.umd.min.js`, `d3.v7.min.js`, `three.module.js`, …).
pub fn lib(path: &str) -> Option<Asset> {
    let path = path.split(['?', '#']).next().unwrap_or("").trim_start_matches("./").trim_start_matches('/');
    if let Some(js) = path.strip_prefix("three/classic/").and_then(classic) {
        return Some(Asset { mime: JS, bytes: js });
    }
    let name = canonical_lib(path)?;
    Some(Asset { mime: mime(name), bytes: made(name, raw(&name.replace(".layer.css", ".css"))?)? })
}

/// Three's add-ons as the plain scripts older pages load (`examples/js/`, gone from three since
/// r148): the module, put on `THREE`.
fn classic(name: &str) -> Option<&'static [u8]> {
    static MADE: std::sync::LazyLock<Vec<(String, Vec<u8>)>> = std::sync::LazyLock::new(|| {
        ["OrbitControls", "PointerLockControls"]
            .iter()
            .filter_map(|n| {
                let js = std::str::from_utf8(lib(&format!("three/addons/controls/{n}.js"))?.bytes).ok()?;
                let (names, body) = js.split_once("import {")?.1.split_once("} from 'three';")?;
                let body = body.replace(&format!("export {{ {n} }};"), "");
                Some((format!("{n}.js"), format!("(function () {{\nconst {{{names}}} = THREE;{body}\nTHREE.{n} = {n};\n}})();\n").into_bytes()))
            })
            .collect()
    });
    MADE.iter().find(|(n, _)| n == name).map(|(_, js)| js.as_slice())
}

/// The file a library path means, if any.
pub fn canonical_lib(path: &str) -> Option<&'static str> {
    if let Some((n, _)) = LIBS.iter().find(|(n, _)| *n == path) {
        return Some(n);
    }
    if let Some(n) = MADE.iter().find(|n| **n == path) {
        return Some(n);
    }
    // three's add-ons by their other folder name, with or without ".js"
    for prefix in ["three/addons/", "three/examples/jsm/", "addons/", "examples/jsm/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let want = format!("three/addons/{}", if rest.ends_with(".js") { rest.to_string() } else { format!("{rest}.js") });
            return LIBS.iter().find(|(n, _)| *n == want).map(|(n, _)| *n);
        }
    }
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let esm_dir = dir == "esm" || dir.ends_with("/esm");
    let lower = file.to_ascii_lowercase();
    if let Some(css) = lower.strip_suffix(".css") {
        return match css.trim_end_matches(".min") {
            "bootstrap" => Some("bootstrap.css"),
            "fontawesome" | "font-awesome" | "fa" | "all" | "solid" | "regular" | "brands" => Some("fa/css/all.css"),
            "v4-shims" => Some("fa/css/v4-shims.css"),
            _ => None,
        };
    }
    if let Some(font) = lower.strip_suffix(".woff2") {
        return LIBS.iter().map(|(n, _)| *n).find(|n| n.strip_prefix("fa/webfonts/").and_then(|n| n.strip_suffix(".woff2")) == Some(font));
    }
    let mut base = lower.trim_end_matches(".js").trim_end_matches(".mjs").trim_end_matches(".cjs").to_string();
    let mut module = esm_dir;
    for suffix in [".min", ".umd", ".production", ".development", ".global", ".esm", ".module", ".v7", ".v6", "-standalone", ".browser"] {
        if let Some(b) = base.strip_suffix(suffix) {
            module |= suffix == ".esm" || suffix == ".module";
            base = b.to_string();
        }
    }
    // the same suffixes once more, for names like `chart.umd.min`
    for suffix in [".min", ".umd", ".production", ".development", ".global", ".esm", ".module"] {
        if let Some(b) = base.strip_suffix(suffix) {
            module |= suffix == ".esm" || suffix == ".module";
            base = b.to_string();
        }
    }
    let lib = match base.as_str() {
        "react" => "react",
        "react-dom" | "react-dom-client" | "client" if base != "client" || dir.contains("react-dom") => "react-dom",
        "chart" | "chartjs" | "chart.js" | "auto" if base != "auto" || dir.contains("chart") => "chart",
        "d3" => "d3",
        "three" => "three",
        "mermaid" => "mermaid",
        "tailwind" | "tailwindcss" | "index.global" | "browser" if base != "browser" || dir.contains("tailwind") => "tailwind",
        "babel" => "babel",
        "recharts" => "recharts",
        "prop-types" => return Some("prop-types.js"),
        "lucide" => "lucide",
        "lucide-react" => "lucide-react",
        "bootstrap" | "bootstrap.bundle" => "bootstrap",
        "jquery" | "jquery.slim" => "jquery",
        // "jquery-3.7.1", not "jquery-ui"
        b if b.strip_prefix("jquery-").is_some_and(|v| v == "latest" || v.trim_end_matches(".slim").bytes().all(|c| c.is_ascii_digit() || c == b'.')) => "jquery",
        "jsx-runtime" | "react-jsx-runtime" => return Some("esm/react-jsx-runtime.js"),
        _ => return None,
    };
    let want = if module && lib != "tailwind" && lib != "babel" { format!("esm/{lib}.js") } else { format!("{lib}.js") };
    LIBS.iter().find(|(n, _)| *n == want).map(|(n, _)| *n)
}

pub fn font(name: &str) -> Option<Asset> {
    FONTS.iter().find(|(n, _)| *n == name).map(|(_, bytes)| Asset { mime: "font/ttf", bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_by_their_usual_names() {
        let cases = [
            ("react.js", Some("react.js")),
            ("react.production.min.js", Some("react.js")),
            ("umd/react-dom.production.min.js", Some("react-dom.js")),
            ("chart.umd.min.js", Some("chart.js")),
            ("Chart.min.js", Some("chart.js")),
            ("chart.js", Some("chart.js")),
            ("d3.v7.min.js", Some("d3.js")),
            ("three.min.js", Some("three.js")),
            ("three.module.js", Some("esm/three.js")),
            ("esm/three.js", Some("esm/three.js")),
            ("mermaid.esm.min.mjs", Some("esm/mermaid.js")),
            ("tailwind.js", Some("tailwind.js")),
            ("babel.min.js", Some("babel.js")),
            ("three/addons/controls/OrbitControls.js", Some("three/addons/controls/OrbitControls.js")),
            ("three/examples/jsm/controls/OrbitControls", Some("three/addons/controls/OrbitControls.js")),
            ("three/addons/loaders/GLTFLoader.js", None),
            ("lodash.min.js", None),
            ("client.js", None),
            ("umd/Recharts.min.js", Some("recharts.js")),
            ("prop-types.min.js", Some("prop-types.js")),
            ("lucide-react.min.js", Some("lucide-react.js")),
            ("jquery-3.6.0.slim.min.js", Some("jquery.js")),
            ("jquery-ui.min.js", None),
            ("dist/js/bootstrap.bundle.min.js", Some("bootstrap.js")),
            ("bootstrap.min.css", Some("bootstrap.css")),
            ("bootstrap-icons.css", None),
            ("fontawesome.css", Some("fa/css/all.css")),
            ("css/v4-shims.min.css", Some("fa/css/v4-shims.css")),
            ("webfonts/fa-solid-900.woff2", Some("fa/webfonts/fa-solid-900.woff2")),
        ];
        for (path, want) in cases {
            assert_eq!(canonical_lib(path), want, "{path}");
        }
        assert!(lib("/react.js?v=18").is_some());
        for n in ["OrbitControls", "PointerLockControls"] {
            let js = String::from_utf8(lib(&format!("three/classic/{n}.js")).unwrap().bytes.to_vec()).unwrap();
            assert!(js.contains("} = THREE;") && js.contains(&format!("THREE.{n} = {n};")) && !js.contains("\nexport") && !js.contains("\nimport"), "{n}");
        }
        assert!(lib("three/classic/GLTFLoader.js").is_none());
        // what stands beside Tailwind lies in a layer; a stylesheet, a font and a script are served as what they are
        for (path, mime, starts) in [
            ("bootstrap.css", CSS, "@charset"),
            ("bootstrap.layer.css", CSS, "@layer lp {\n/*!"),
            ("fa/css/all.layer.css", CSS, "@layer lp {\n/*!"),
            ("fa/webfonts/fa-solid-900.woff2", "font/woff2", "wOF2"),
            ("lucide-react.js", JS, "globalThis.react ="),
        ] {
            let a = lib(path).unwrap();
            assert!(a.mime == mime && a.bytes.starts_with(starts.as_bytes()), "{path}: {} {:?}", a.mime, String::from_utf8_lossy(&a.bytes[..24]));
        }
        let recharts = String::from_utf8_lossy(lib("recharts.js").unwrap().bytes).into_owned();
        assert!(recharts.find("PropTypes=").unwrap() < recharts.find("Recharts=e(t.React,t.PropTypes)").unwrap());
        assert!(font("Inter-Regular.ttf").is_some_and(|f| f.bytes.len() > 100_000));
    }
}
