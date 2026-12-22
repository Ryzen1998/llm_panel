#pragma once
// Artifacts inside the window (feature `webengine`; CLAUDE.md, "Artifacts (Chat)"): LLM Panel's
// two schemes served from memory by the Rust side (`src/artifacts.rs`), every other request
// blocked, and a profile that keeps nothing on disk and downloads nothing.
#include <QElapsedTimer>
#include <QObject>
#include <QQmlEngine>
#include <QQuickWebEngineProfile>
#include <QWebEngineUrlRequestInterceptor>
#include <QWebEngineUrlSchemeHandler>

namespace lp {
// The two schemes (`llmpanel:` for the page around an artifact, `lpart:` for the artifact's own
// sandboxed frame). Before QGuiApplication exists.
void registerArtifactSchemes();
// This process is an installed app's window: its profile keeps what the app saves in `path` (the
// app's `web` folder), under the name `storageName`. Before the QML engine makes ArtifactWeb.
void setAppProfile(const QString &storageName, const QString &path);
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

// The artifact view's profile, for QML (`ArtifactWeb.profile`): in the chat's pane off the record
// (cookies, cache and storage in memory only, gone when the app quits; the pane checks
// `profile.offTheRecord`); in an installed app's window (`appMode`) a profile of the app's own,
// whose pages' storage is kept in the app's folder (`storagePath`; the window checks the profile
// keeps it there and nowhere else), with the HTTP cache and cookies in memory only. Either way our
// schemes, the interceptor, and every download cancelled. Made once, the way Qt 6.9 and later want
// profiles made (a WebEngineProfilePrototype).
class ArtifactWeb : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QQuickWebEngineProfile *profile READ profile CONSTANT)
    Q_PROPERTY(bool appMode READ appMode CONSTANT)
    Q_PROPERTY(QString storagePath READ storagePath CONSTANT)
    // the app's profile is as asked: storage in its folder, cache and cookies in memory
    Q_PROPERTY(bool appProfileSafe READ appProfileSafe CONSTANT)
    // while a page has the whole screen: Esc comes here (`esc`) before any window or page sees it
    Q_PROPERTY(bool takesEsc MEMBER m_takesEsc)

public:
    static ArtifactWeb *create(QQmlEngine *engine, QJSEngine *);
    QQuickWebEngineProfile *profile() const { return m_profile; }
    bool appMode() const;
    QString storagePath() const;
    bool appProfileSafe() const { return m_appSafe; }
    // what a page asked for (qml/PageAsks.qml; Rust: src/artifacts.rs)
    Q_INVOKABLE QString fileName(const QString &name) const;
    Q_INVOKABLE QString localPath(const QString &path) const;
    Q_INVOKABLE QString shortPath(const QString &path) const;
    Q_INVOKABLE QString saveFile(const QString &path) const;
    Q_INVOKABLE void dropFile() const;
    Q_INVOKABLE QString patterns(const QStringList &types) const;
    Q_INVOKABLE bool endPage(qint64 pid) const;
    bool eventFilter(QObject *watched, QEvent *event) override;

Q_SIGNALS:
    void esc();
    // the user moved the pointer, clicked, scrolled or typed (once in three seconds at most)
    void used();

private:
    explicit ArtifactWeb(QQmlEngine *engine);
    QQuickWebEngineProfile *m_profile = nullptr;
    bool m_appSafe = false;
    bool m_takesEsc = false;
    QElapsedTimer m_used;
};
