//! `Backend`: the app-wide things QML asks Rust for (version, links, test hooks, artifacts).
use cxx_qt::Threading;
use cxx_qt_lib::QString;
use std::pin::Pin;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, version, READ, CONSTANT)]
        #[qproperty(bool, webengine, READ, CONSTANT)]
        #[qproperty(bool, testing, READ, CONSTANT)]
        type Backend = super::BackendRust;
    }

    impl cxx_qt::Threading for Backend {}

    #[auto_cxx_name]
    extern "RustQt" {
        /// A test setting (`LLM_PANEL_QT_…` only), empty if unset.
        #[qinvokable]
        fn env(self: &Backend, name: &QString) -> QString;
        /// A line on stdout, for the test driver.
        #[qinvokable]
        fn log(self: &Backend, line: &QString);
        /// Opens an http(s) or mailto link in the browser (only ever from a user's click); false if
        /// it isn't one. Under test it is only logged.
        #[qinvokable]
        fn open_link(self: &Backend, url: &QString) -> bool;
        /// Registers an artifact with the in-memory web server; the address of its page, or "" when
        /// this build has no web engine.
        #[qinvokable]
        fn show_artifact(self: &Backend, kind: &QString, title: &QString, source: &QString) -> QString;
        /// Whether the artifact view may go to this address (its own pages and what they make).
        #[qinvokable]
        fn artifact_url_allowed(self: &Backend, url: &QString) -> bool;
        /// An artifact's source as highlighted rich text, for its Code view.
        #[qinvokable]
        fn highlight(self: &Backend, code: &QString, lang: &QString) -> QString;
        /// Under test: reads steps from stdin, one per line, and hands each to QML (`step`).
        #[qinvokable]
        fn listen(self: Pin<&mut Backend>);
        /// A test step from stdin.
        #[qsignal]
        fn step(self: Pin<&mut Backend>, line: QString);
        /// Connections that reached the artifact view's dead proxy (the network check).
        #[qinvokable]
        fn proxy_hits(self: &Backend) -> i32;
    }
}

pub struct BackendRust {
    version: QString,
    webengine: bool,
    testing: bool,
}

impl Default for BackendRust {
    fn default() -> Self {
        Self {
            version: QString::from(env!("CARGO_PKG_VERSION")),
            webengine: cfg!(feature = "webengine"),
            testing: std::env::var_os("LLM_PANEL_QT_STEPS").is_some(),
        }
    }
}

impl qobject::Backend {
    fn env(&self, name: &QString) -> QString {
        let name = name.to_string();
        if !name.starts_with("LLM_PANEL_QT_") {
            return QString::default();
        }
        QString::from(std::env::var(name).unwrap_or_default().as_str())
    }

    fn log(&self, line: &QString) {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }

    fn open_link(&self, url: &QString) -> bool {
        let url = url.to_string();
        let Some(url) = llm_panel_engine::links::openable(&url) else { return false };
        if self.testing {
            println!("link: would open {url}");
            return true;
        }
        llm_panel_engine::links::open_link(&url)
    }

    fn show_artifact(&self, kind: &QString, title: &QString, source: &QString) -> QString {
        #[cfg(feature = "webengine")]
        {
            QString::from(crate::artifacts::register(&kind.to_string(), &title.to_string(), &source.to_string()).as_str())
        }
        #[cfg(not(feature = "webengine"))]
        {
            let _ = (kind, title, source);
            QString::default()
        }
    }

    fn artifact_url_allowed(&self, url: &QString) -> bool {
        #[cfg(feature = "webengine")]
        {
            crate::artifacts::allowed(&url.to_string())
        }
        #[cfg(not(feature = "webengine"))]
        {
            let _ = url;
            false
        }
    }

    fn listen(self: Pin<&mut Self>) {
        if !self.testing {
            return;
        }
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if qt.queue(move |b| b.step(QString::from(line.as_str()))).is_err() {
                    break;
                }
            }
        });
    }

    fn proxy_hits(&self) -> i32 {
        #[cfg(feature = "webengine")]
        {
            crate::artifacts::proxy_hits() as i32
        }
        #[cfg(not(feature = "webengine"))]
        {
            0
        }
    }

    fn highlight(&self, code: &QString, lang: &QString) -> QString {
        let look = crate::markdown::Look::default();
        QString::from(crate::markdown::highlight(&code.to_string(), &lang.to_string(), &look).as_str())
    }
}
