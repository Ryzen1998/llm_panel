//! Files built into the Qt app for artifacts: the libraries artifacts may use (see `../vendor/README.md`)
//! and the app's fonts. Nothing is fetched: an artifact gets these from the app (`artifacts.rs`), offline.

pub struct Asset {
    pub mime: &'static str,
    pub bytes: &'static [u8],
}

const JS: &str = "text/javascript; charset=utf-8";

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
    // LocalLM's own
    ("lp/helper.js", include_bytes!("helper.js")),
    ("lp/tailwind3.js", include_bytes!("tailwind3.js")),
    ("esm/react.js", include_bytes!("../vendor/esm/react.js")),
    ("esm/react-dom.js", include_bytes!("../vendor/esm/react-dom.js")),
    ("esm/react-jsx-runtime.js", include_bytes!("../vendor/esm/react-jsx-runtime.js")),
    ("esm/three.js", include_bytes!("../vendor/esm/three.js")),
    ("esm/d3.js", include_bytes!("../vendor/esm/d3.js")),
    ("esm/chart.js", include_bytes!("../vendor/esm/chart.js")),
    ("esm/mermaid.js", include_bytes!("../vendor/esm/mermaid.js")),
];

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
    LIBS.iter().find(|(n, _)| *n == name).map(|(_, bytes)| Asset { mime: JS, bytes })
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
        assert!(font("Inter-Regular.ttf").is_some_and(|f| f.bytes.len() > 100_000));
    }
}
