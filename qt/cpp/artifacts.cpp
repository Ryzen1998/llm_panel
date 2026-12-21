// NOT YET COMPILED: see artifacts.h.
#include "artifacts.h"

#include "llm-panel-qt/src/artifacts.cxx.h"
#include <QBuffer>
#include <QMultiMap>
#include <QQuickWebEngineDownloadRequest>
#include <QWebEngineUrlRequestJob>
#include <QWebEngineUrlScheme>

namespace lp {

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

void ArtifactSchemeHandler::requestStarted(QWebEngineUrlRequestJob *job)
{
    if (job->requestMethod() != QByteArrayLiteral("GET")) {
        job->fail(QWebEngineUrlRequestJob::RequestDenied);
        return;
    }
    const QByteArray url = job->requestUrl().toEncoded();
    const lp::Reply r = lp::serve(str(url));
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
    if (!lp::allowed(str(url)))
        info.block(true);
}

ArtifactWeb::ArtifactWeb(QObject *parent)
    : QObject(parent)
    , m_profile(new QQuickWebEngineProfile(this))
{
    m_profile->setOffTheRecord(true);
    m_profile->setHttpCacheType(QQuickWebEngineProfile::MemoryHttpCache);
    m_profile->setPersistentCookiesPolicy(QQuickWebEngineProfile::NoPersistentCookies);
    m_profile->setSpellCheckEnabled(false);
    m_profile->setUrlRequestInterceptor(new ArtifactInterceptor(this));
    auto *handler = new ArtifactSchemeHandler(this);
    m_profile->installUrlSchemeHandler(QByteArrayLiteral("llmpanel"), handler);
    m_profile->installUrlSchemeHandler(QByteArrayLiteral("lpart"), handler);
    // nothing is ever saved from an artifact
    connect(m_profile, &QQuickWebEngineProfile::downloadRequested, this, [](QQuickWebEngineDownloadRequest *d) { d->cancel(); });
}
