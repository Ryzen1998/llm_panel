//! The libraries of `../vendor/more/`: which package names and addresses mean which of them, and what a page
//! that names one needs. The table is `../vendor/more-src/libs.json`, which the script that makes them reads too.
//! (React, Chart.js, D3, Three.js and the others that came first are in `assets.rs` and `pages.rs`.)
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Deserialize)]
pub struct Lib {
    /// What its script sets on the page.
    pub global: String,
    /// Its packages; an entry with a path in it ("motion/react") goes before the package.
    npm: Vec<String>,
    /// What has to be there before it.
    #[serde(default)]
    pub needs: Vec<String>,
    /// Packages that are one member of it.
    #[serde(default)]
    members: BTreeMap<String, String>,
}

pub static LIBS: LazyLock<BTreeMap<String, Lib>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../vendor/more-src/libs.json")).expect("libs.json"));

/// What an `import` names.
#[derive(Debug, PartialEq, Clone)]
pub struct Spec {
    pub name: &'static str,
    /// The path in the package ("middleware"), or nothing.
    pub sub: String,
    /// The member it is, for a package that is one.
    pub member: Option<&'static str>,
    spec: String,
}

impl Spec {
    /// Its module, under `/lib/`.
    pub fn module(&self) -> String {
        match (self.member, self.sub.as_str()) {
            (Some(_), _) => format!("esm/{}.js", self.spec),
            (None, "") => format!("esm/{}.js", self.name),
            (None, sub) => format!("esm/{}/{}.js", self.name, sub.trim_end_matches(".js").trim_end_matches(".mjs")),
        }
    }
}

/// The library an `import` names ("zustand/middleware", "@/components/ui/button"); not its stylesheets.
pub fn spec(spec: &str) -> Option<Spec> {
    if spec.ends_with(".css") {
        return None;
    }
    let mut best: Option<(usize, Spec)> = None;
    for (name, lib) in LIBS.iter() {
        if let Some(m) = lib.members.get(spec) {
            return Some(Spec { name, sub: String::new(), member: Some(m), spec: spec.into() });
        }
        for n in &lib.npm {
            let Some(rest) = spec.strip_prefix(n.as_str()).filter(|r| r.is_empty() || r.starts_with('/')) else { continue };
            if best.as_ref().is_none_or(|(l, _)| n.len() > *l) {
                best = Some((n.len(), Spec { name, sub: rest.trim_start_matches('/').to_string(), member: None, spec: spec.into() }));
            }
        }
    }
    best.map(|(_, s)| s)
}

/// The languages highlight.js has here, by the names its files have.
const LANGUAGES: &str = " bash c cpp csharp css diff go graphql ini java javascript json kotlin less lua makefile markdown objectivec perl php \
php-template plaintext python python-repl r ruby rust scss shell sql swift typescript vbnet wasm xml yaml ";

const EMPTY: &str = "data:text/javascript,";

/// The stylesheet a path in a package names, under `/lib/`.
pub fn css(pkg: &str, path: &str) -> Option<String> {
    let file = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let base = file.trim_end_matches(".css").trim_end_matches(".min");
    Some(match pkg {
        "katex" => "katex/katex.css".into(),
        "easymde" | "simplemde" => "easymde.css".into(),
        "leaflet" => "leaflet.css".into(),
        "github-markdown-css" => match base {
            b if b.ends_with("-dark") => "github-markdown-dark.css".into(),
            b if b.ends_with("-light") => "github-markdown-light.css".into(),
            _ => "github-markdown.css".into(),
        },
        "highlight.js" | "@highlightjs/cdn-assets" | "highlightjs" | "gh:highlightjs/cdn-release" => {
            let own = format!("hljs/{base}.css");
            if crate::assets::canonical_lib(&own).is_some() {
                own
            } else if ["dark", "night", "dracula", "monokai", "obsidian", "black", "hybrid", "agate", "ocean"].iter().any(|d| base.contains(d)) {
                "hljs/github-dark.css".into()
            } else {
                "hljs/github.css".into()
            }
        }
        _ => return None,
    })
}

/// The built-in file for a path in a package that a page names by address. `module`: module code asks.
pub fn address(pkg: &str, path: &str, module: bool) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".css") {
        return css(pkg, path).map(|c| format!("/lib/{c}"));
    }
    if pkg == "leaflet" && lower.ends_with(".png") {
        let file = format!("leaflet/{}", lower.rsplit('/').next().unwrap_or(""));
        return crate::assets::canonical_lib(&file).map(|f| format!("/lib/{f}"));
    }
    if [".json", ".map", ".png", ".svg", ".wasm", ".ts", ".html", ".txt"].iter().any(|e| lower.ends_with(e)) {
        return None;
    }
    let file = lower.rsplit('/').next().unwrap_or("").trim_end_matches(".js").trim_end_matches(".min").to_string();
    // parts that are in the library's own script already, and those that aren't here
    let part = match pkg {
        "highlight.js" | "@highlightjs/cdn-assets" | "highlightjs" | "gh:highlightjs/cdn-release" if lower.contains("languages/") => Some(LANGUAGES.contains(&format!(" {file} "))),
        "katex" if lower.contains("contrib/") => Some(file == "auto-render"),
        "dayjs" if lower.contains("plugin/") => Some(true),
        "dayjs" | "moment" | "moment.js" | "echarts" if lower.contains("locale/") || lower.contains("/theme/") => Some(false),
        "date-fns" if lower.contains("locale/") => Some(true),
        "p5" | "p5.js" if file.contains("p5.") && file != "p5" => Some(false),
        "phaser" | "echarts" if lower.contains("plugins/") || lower.contains("extension/") => Some(false),
        "plotly.js" | "plotly.js-dist" | "plotly.js-dist-min" if file.contains("locale") => Some(false),
        _ => None,
    };
    let by_spec = |p: &str| spec(if p.is_empty() { pkg.into() } else { format!("{pkg}/{p}") }.as_str());
    let inside = matches!(lower.split('/').next(), Some("dist" | "build" | "lib" | "es" | "esm" | "umd" | "min" | "src" | "package" | "+esm")) || !lower.contains(|c: char| c.is_ascii_alphabetic());
    // a file of the package ("dist/zustand.min.js") is the library; a path without one is what `import` would name
    let file_name = lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs");
    let s = by_spec(if inside || (file_name && part.is_none()) { "" } else { path })?;
    match part {
        Some(false) => return None,
        Some(true) if !module => return Some(EMPTY.into()),
        _ => {}
    }
    if module {
        return Some(format!("/lib/{}", s.module()));
    }
    Some(if s.member.is_some() { EMPTY.into() } else { format!("/lib/{}.js", s.name) })
}

/// Scripts for `names`, each after what it needs, none twice. (`chart` and `three` are the first libraries'.)
pub fn in_order(names: &[&str], have: &[&str]) -> Vec<String> {
    fn add(n: &str, have: &[&str], out: &mut Vec<String>) {
        if have.contains(&n) || out.iter().any(|o| o == n) {
            return;
        }
        for need in LIBS.get(n).map(|l| l.needs.as_slice()).unwrap_or_default() {
            add(need, have, out);
        }
        out.push(n.to_string());
    }
    let mut out = Vec::new();
    for n in names {
        add(n, have, &mut out);
    }
    out
}

/// PixiJS 7 and anime.js 3 for pages written their way: version 8 and 4 start and animate by other calls.
pub fn older(doc: String, source: &str) -> String {
    let mut doc = doc;
    let named = |p: &str, majors: &[char]| {
        source.match_indices(p).any(|(i, _)| {
            let rest = source[i + p.len()..].trim_start_matches(['@', '/', '^', '~', 'v']);
            rest.len() < source[i + p.len()..].len() && rest.starts_with(majors)
        })
    };
    let app = source.contains("new PIXI.Application(") || source.contains("new Application(");
    if doc.contains("/lib/pixi.js") || doc.contains("/lib/esm/pixi.js") {
        if !source.contains(".init(") && (app || named("pixi.js", &['4', '5', '6', '7'])) {
            doc = doc.replace("/lib/pixi.js", "/lib/pixi7.js").replace("/lib/esm/pixi.js", "/lib/esm/pixi7.js");
        }
    }
    if (doc.contains("/lib/anime.js") || doc.contains("/lib/esm/anime.js"))
        && (source.contains("anime({") || source.contains("anime.timeline(") || source.contains("import anime from"))
    {
        doc = doc.replace("/lib/anime.js", "/lib/anime3.js").replace("/lib/esm/anime.js", "/lib/esm/anime3.js");
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_import_names() {
        for (s, name, module) in [
            ("zustand", "zustand", "esm/zustand.js"),
            ("zustand/middleware", "zustand", "esm/zustand/middleware.js"),
            ("motion", "motion", "esm/motion.js"),
            ("motion/react", "framer-motion", "esm/framer-motion.js"),
            ("@/components/ui/button", "ui", "esm/ui/button.js"),
            ("@/lib/utils", "ui", "esm/ui.js"),
            ("lodash/debounce", "lodash", "esm/lodash/debounce.js"),
            ("remark-gfm", "react-markdown", "esm/remark-gfm.js"),
            ("@react-three/drei", "drei", "esm/drei.js"),
        ] {
            let got = spec(s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!((got.name, got.module().as_str()), (name, module), "{s}");
            assert!(crate::assets::lib(&got.module()).is_some(), "{s}: {module} is there");
        }
        for no in ["gsap", "zustandx", "katex/dist/katex.min.css", "axios"] {
            assert_eq!(spec(no), None, "{no}");
        }
    }

    #[test]
    fn every_library_is_there_as_a_script_and_a_module() {
        for (name, l) in LIBS.iter() {
            assert!(crate::assets::lib(&format!("{name}.js")).is_some(), "{name}");
            assert!(name == "alpine-module" || crate::assets::lib(&format!("esm/{name}.js")).is_some(), "esm/{name}");
            for n in &l.needs {
                assert!(crate::assets::lib(&format!("esm/{n}.js")).is_some(), "{name} needs {n}");
            }
        }
        assert_eq!(in_order(&["drei"], &["react", "react-dom"]), ["three", "fiber", "drei"]);
    }

    #[test]
    fn older_pages_get_the_version_they_are_written_for() {
        let doc = || "\"/lib/pixi.js\" \"/lib/anime.js\"".to_string();
        assert_eq!(older(doc(), "new PIXI.Application({ width: 1 }); anime({ targets: 'a' })"), "\"/lib/pixi7.js\" \"/lib/anime3.js\"");
        assert_eq!(older(doc(), "const app = new PIXI.Application(); await app.init({}); anime.animate('a', {})"), doc());
        assert_eq!(older(doc(), "https://pixijs.download/pixi.js@7.2.4/x"), "\"/lib/pixi7.js\" \"/lib/anime.js\"");
    }
}
