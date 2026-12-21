#pragma once
// Artifacts inside the window (feature `webengine`; CLAUDE.md, "Artifacts (Chat)"): LLM Panel's
// two schemes served from memory by the Rust side (`src/artifacts.rs`), every other request
// blocked, and a profile that keeps nothing on disk and downloads nothing.
//
// NOT YET COMPILED: written before qt6-webengine was installed on the build machine. Build with
// `--features webengine` and fix what the compiler finds before relying on it.
#include <QObject>
#include <QQmlEngine>
#include <QQuickWebEngineProfile>
#include <QWebEngineUrlRequestInterceptor>
#include <QWebEngineUrlSchemeHandler>

namespace lp {
// The two schemes (`llmpanel:` for the page around an artifact, `lpart:` for the artifact's own
// sandboxed frame). Before QGuiApplication exists.
void registerArtifactSchemes();
} // namespace lp

// Answers `llmpanel://localhost/…` and `lpart://localhost/…` from memory (Rust: `lp::serve`),
// with each page's Content-Security-Policy. GET only.
class ArtifactSchemeHandler : public QWebEngineUrlSchemeHandler
{
    Q_OBJECT

public:
    using QWebEngineUrlSchemeHandler::QWebEngineUrlSchemeHandler;
    void requestStarted(QWebEngineUrlRequestJob *job) override;
};

// Blocks every request but our two schemes and what pages make themselves (Rust: `lp::allowed`).
class ArtifactInterceptor : public QWebEngineUrlRequestInterceptor
{
    Q_OBJECT

public:
    using QWebEngineUrlRequestInterceptor::QWebEngineUrlRequestInterceptor;
    void interceptRequest(QWebEngineUrlRequestInfo &info) override;
};

// The artifact view's profile, for QML (`ArtifactWeb.profile`): off the record (cookies, cache
// and storage in memory only, gone when the app quits), our schemes, the interceptor, and every
// download cancelled.
class ArtifactWeb : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QQuickWebEngineProfile *profile READ profile CONSTANT)

public:
    explicit ArtifactWeb(QObject *parent = nullptr);
    QQuickWebEngineProfile *profile() const { return m_profile; }

private:
    QQuickWebEngineProfile *m_profile;
};
