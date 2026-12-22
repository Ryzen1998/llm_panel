// Artifacts inside the window: see artifacts.h.
#include "artifacts.h"

#include "llm-panel-qt/src/artifacts.cxx.h"
#include <QBuffer>
#include <QGuiApplication>
#include <QKeyEvent>
#include <functional>
#include <memory>
#include <QDir>
#include <QVariantMap>
#include <QMultiMap>
#include <QQmlComponent>
#include <QQuickWebEngineDownloadRequest>
#include <QWebEngineUrlRequestJob>
#include <QWebEngineUrlScheme>

namespace {
// set once, before the QML engine starts, in an installed app's process only
QString g_appStorageName;
QString g_appStoragePath;
} // namespace

namespace lp {

void setAppProfile(const QString &storageName, const QString &path)
{
    g_appStorageName = storageName;
    g_appStoragePath = QDir::cleanPath(path);
}

void registerArtifactSchemes()
{
    for (const char *name : {"llmpanel", "lpart"}) {
        QWebEngineUrlScheme s(name);
        s.setSyntax(QWebEngineUrlScheme::Syntax::Host);
        s.setDefaultPort(QWebEngineUrlScheme::PortUnspecified);
        // secure (so pages may use what needs a secure context), fetch and CORS on its own origin;
        // never LocalScheme/LocalAccessAllowed (no file access) and never CSP ignored
        s.setFlags(QWebEngineUrlScheme::SecureScheme | QWebEngineUrlScheme::CorsEnabled | QWebEngineUrlScheme::FetchApiAllowed);
        QWebEngineUrlScheme::registerScheme(s);
    }
}

} // namespace lp

static rust::Str str(const QByteArray &b)
{
    return rust::Str(b.constData(), std::size_t(b.size()));
}

static QString str(const rust::String &s)
{
    return QString::fromUtf8(s.data(), qsizetype(s.size()));
}

// What the page around an artifact sends (and no other page): `POST llmpanel://localhost/save?SIZE`, a
// file the artifact made, which stays in memory (Rust) until the user says where to; `/keep/…?SIZE`,
// what it saved; `/started?0`. `take` gives the answer, empty for none.
static void takeBody(QWebEngineUrlRequestJob *job, const std::function<QByteArray(rust::Slice<const std::uint8_t>)> &take)
{
    bool ok = false;
    const qint64 size = job->requestUrl().query().toLongLong(&ok);
    QIODevice *body = job->requestBody();
    if (ok && size == 0 && !body) {
        auto *answer = new QBuffer(job);
        answer->setData(take({}));
        answer->open(QIODevice::ReadOnly);
        job->reply(QByteArrayLiteral("text/plain"), answer);
        return;
    }
    if (!ok || size < 0 || size > 64 * 1024 * 1024 || !body) {
        job->fail(QWebEngineUrlRequestJob::RequestDenied);
        return;
    }
    if (!body->isOpen())
        body->open(QIODevice::ReadOnly);
    auto data = std::make_shared<QByteArray>();
    auto over = std::make_shared<bool>(false);
    const auto read = [job, body, data, over, size, take] {
        if (*over)
            return;
        // (never readAll, nor more than is left: past the first 16 KB the device then gives bytes that
        // aren't there, without an end, and the window hangs)
        while (data->size() < size) {
            const QByteArray more = body->read(size - data->size());
            if (more.isEmpty())
                break;
            data->append(more);
        }
        if (data->size() < size)
            return;
        *over = true;
        QByteArray said;
        if (data->size() == size)
            said = take(rust::Slice<const std::uint8_t>(reinterpret_cast<const std::uint8_t *>(data->constData()), std::size_t(data->size())));
        if (said.isEmpty()) {
            job->fail(QWebEngineUrlRequestJob::RequestDenied);
            return;
        }
        auto *answer = new QBuffer(job);
        answer->setData(said);
        answer->open(QIODevice::ReadOnly);
        job->reply(QByteArrayLiteral("text/plain"), answer);
    };
    QObject::connect(body, &QIODevice::readyRead, job, read);
    read();
}

void ArtifactSchemeHandler::requestStarted(QWebEngineUrlRequestJob *job)
{
    if (job->requestMethod() == QByteArrayLiteral("POST") && job->requestUrl().scheme() == QLatin1String("llmpanel")
        && job->initiator().scheme() == QLatin1String("llmpanel")) {
        const QString path = job->requestUrl().path();
        if (path == QLatin1String("/save")) {
            takeBody(job, [](rust::Slice<const std::uint8_t> data) { return lp::keep_file(data) ? QByteArrayLiteral("ok") : QByteArray(); });
            return;
        }
        if (path == QLatin1String("/started")) {
            takeBody(job, [](rust::Slice<const std::uint8_t>) {
                lp::app_started();
                return QByteArrayLiteral("ok");
            });
            return;
        }
        if (path.startsWith(QLatin1String("/keep/"))) {
            takeBody(job, [path = path.toUtf8()](rust::Slice<const std::uint8_t> data) {
                const rust::String said = lp::keep_items(str(path), data);
                return QByteArray(said.data(), qsizetype(said.size()));
            });
            return;
        }
    }
    if (job->requestMethod() != QByteArrayLiteral("GET")) {
        job->fail(QWebEngineUrlRequestJob::RequestDenied);
        return;
    }
    const QByteArray url = job->requestUrl().toEncoded();
    const QByteArray from = job->initiator().toEncoded();
    const lp::Reply r = lp::serve(str(url), str(from));
    if (r.status != 200) {
        job->fail(QWebEngineUrlRequestJob::UrlNotFound);
        return;
    }
    auto *body = new QBuffer(job);
    body->setData(QByteArray(reinterpret_cast<const char *>(r.body.data()), qsizetype(r.body.size())));
    body->open(QIODevice::ReadOnly);
    QMultiMap<QByteArray, QByteArray> headers;
    if (!r.csp.empty())
        headers.insert(QByteArrayLiteral("Content-Security-Policy"), QByteArray(r.csp.data(), qsizetype(r.csp.size())));
    headers.insert(QByteArrayLiteral("X-Content-Type-Options"), QByteArrayLiteral("nosniff"));
    job->setAdditionalResponseHeaders(headers);
    job->reply(QByteArray(r.mime.data(), qsizetype(r.mime.size())), body);
}

void ArtifactInterceptor::interceptRequest(QWebEngineUrlRequestInfo &info)
{
    const QByteArray url = info.requestUrl().toEncoded();
    // a page or a frame of its own (a navigation) never comes from the internet, whatever the app
    const auto type = info.resourceType();
    const bool frame = type == QWebEngineUrlRequestInfo::ResourceTypeMainFrame || type == QWebEngineUrlRequestInfo::ResourceTypeSubFrame
        || type == QWebEngineUrlRequestInfo::ResourceTypeNavigationPreloadMainFrame
        || type == QWebEngineUrlRequestInfo::ResourceTypeNavigationPreloadSubFrame;
    if (!lp::allowed_request(str(url), frame))
        info.block(true);
}

ArtifactWeb *ArtifactWeb::create(QQmlEngine *engine, QJSEngine *)
{
    return new ArtifactWeb(engine);
}

bool ArtifactWeb::appMode() const
{
    return !g_appStoragePath.isEmpty();
}

QString ArtifactWeb::storagePath() const
{
    return g_appStoragePath;
}

ArtifactWeb::ArtifactWeb(QQmlEngine *engine)
    : QObject(engine)
{
    qGuiApp->installEventFilter(this);
    // The pane: without a storage name, so off the record: cookies, cache and storage in memory
    // only (the pane checks `offTheRecord` before it shows anything). An app: its own storage
    // name and folder, the HTTP cache in memory, and no cookies kept (the values are
    // QQuickWebEngineProfile's MemoryHttpCache and NoPersistentCookies).
    QQmlComponent prototype(engine);
    prototype.setData(QByteArrayLiteral("import QtWebEngine\nWebEngineProfilePrototype {}\n"), QUrl());
    QVariantMap props;
    if (appMode()) {
        props.insert(QStringLiteral("storageName"), g_appStorageName);
        props.insert(QStringLiteral("persistentStoragePath"), g_appStoragePath);
        props.insert(QStringLiteral("cachePath"), g_appStoragePath + QStringLiteral("/cache"));
        props.insert(QStringLiteral("httpCacheType"), int(QQuickWebEngineProfile::MemoryHttpCache));
        props.insert(QStringLiteral("persistentCookiesPolicy"), int(QQuickWebEngineProfile::NoPersistentCookies));
    }
    QObject *made = prototype.createWithInitialProperties(props);
    if (made) {
        made->setParent(this);
        QMetaObject::invokeMethod(made, "instance", Qt::DirectConnection, qReturnArg(m_profile));
    }
    if (!m_profile) {
        qCritical("artifacts: no web profile: %s", qPrintable(prototype.errorString()));
        return;
    }
    if (appMode()) {
        m_appSafe = !m_profile->isOffTheRecord() && QDir::cleanPath(m_profile->persistentStoragePath()) == g_appStoragePath
            && m_profile->httpCacheType() == QQuickWebEngineProfile::MemoryHttpCache
            && m_profile->persistentCookiesPolicy() == QQuickWebEngineProfile::NoPersistentCookies;
        if (!m_appSafe)
            qCritical("artifacts: the app's web profile isn't as asked (storage %s)", qPrintable(m_profile->persistentStoragePath()));
    }
    m_profile->setSpellCheckEnabled(false);
    m_profile->setUrlRequestInterceptor(new ArtifactInterceptor(this));
    auto *handler = new ArtifactSchemeHandler(this);
    m_profile->installUrlSchemeHandler(QByteArrayLiteral("llmpanel"), handler);
    m_profile->installUrlSchemeHandler(QByteArrayLiteral("lpart"), handler);
    // nothing is ever saved from an artifact
    connect(m_profile, &QQuickWebEngineProfile::downloadRequested, this, [](QQuickWebEngineDownloadRequest *d) { d->cancel(); });
}

QString ArtifactWeb::fileName(const QString &name) const
{
    return str(lp::file_name(str(name.toUtf8())));
}

QString ArtifactWeb::localPath(const QString &path) const
{
    return str(lp::plain_path(str(path.toUtf8())));
}

QString ArtifactWeb::shortPath(const QString &path) const
{
    return str(lp::short_path(str(path.toUtf8())));
}

QString ArtifactWeb::saveFile(const QString &path) const
{
    return str(lp::save_file(str(path.toUtf8())));
}

void ArtifactWeb::dropFile() const
{
    lp::drop_file();
}

QString ArtifactWeb::patterns(const QStringList &types) const
{
    return str(lp::patterns(str(types.join(QLatin1Char(',')).toUtf8())));
}

bool ArtifactWeb::endPage(qint64 pid) const
{
    return lp::end_page(pid);
}

bool ArtifactWeb::eventFilter(QObject *watched, QEvent *event)
{
    if (m_takesEsc && (event->type() == QEvent::KeyPress || event->type() == QEvent::ShortcutOverride)
        && static_cast<QKeyEvent *>(event)->key() == Qt::Key_Escape) {
        if (event->type() == QEvent::KeyPress)
            Q_EMIT esc();
        event->accept();
        return true;
    }
    switch (event->type()) {
    case QEvent::MouseMove:
    case QEvent::MouseButtonPress:
    case QEvent::Wheel:
    case QEvent::KeyPress:
        if (watched->isWindowType() && (!m_used.isValid() || m_used.elapsed() > 3000)) {
            m_used.start();
            Q_EMIT used();
        }
        break;
    default:
        break;
    }
    return QObject::eventFilter(watched, event);
}
