#include "tools.h"
#include "aim.h"
#include "richtext.h"

#include <QClipboard>
#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QDBusVariant>
#include <QGuiApplication>
#include <QImage>
#include <QMutexLocker>
#include <QStyleHints>
#include <algorithm>

Tools::Tools(QObject *parent)
    : QObject(parent)
{
    m_clock.start();
}

bool Tools::grab(QQuickWindow *window, const QString &path)
{
    if (!window)
        return false;
    const QImage img = window->grabWindow();
    return !img.isNull() && img.save(path);
}

void Tools::copy(const QString &text)
{
    QGuiApplication::clipboard()->setText(text);
}

void Tools::show(QQuickItem *edit, QQuickTextDocument *doc, const QString &html)
{
    if (!edit || !doc || !doc->textDocument())
        return;
    // as TextEdit does for a long `text`: only the lines in view are drawn
    edit->setFlag(QQuickItem::ItemObservesViewport, html.size() > 10000);
    doc->textDocument()->setUndoRedoEnabled(false);
    lp::showRich(doc->textDocument(), html);
}

void Tools::sideways(QQuickItem *area)
{
    if (area)
        area->setFlag(QQuickItem::ItemIsViewport, false);
}

void Tools::aim(QQuickItem *edit)
{
    if (edit)
        edit->installEventFilter(this);
}

void Tools::redraw(QQuickItem *edit)
{
    if (!edit)
        return;
    // Qt has no call for it, but a new selection colour has it draw everything again; it's put back
    // before anything is drawn. (Written from here, the property keeps its binding.)
    const QColor c = edit->property("selectionColor").value<QColor>();
    edit->setProperty("selectionColor", QColor(c.red() ^ 1, c.green(), c.blue(), c.alpha()));
    edit->setProperty("selectionColor", c);
}

double Tools::now() const
{
    return double(m_clock.nsecsElapsed()) / 1e6;
}

void Tools::watchExposed(QQuickWindow *window)
{
    if (window)
        window->installEventFilter(this);
}

bool Tools::eventFilter(QObject *of, QEvent *event)
{
    if (event->type() == QEvent::Expose) {
        const bool now = static_cast<QWindow *>(of)->isExposed();
        if (now != m_exposed) {
            m_exposed = now;
            emit exposedChanged();
        }
        return false;
    }
    return !of->isWindowType() && lp::aimEvent(of, event);
}

void Tools::watchFrames(QQuickWindow *window)
{
    if (!window || m_watched == window)
        return;
    m_watched = window;
    connect(
        window, &QQuickWindow::frameSwapped, this,
        [this] {
            const double t = now();
            QMutexLocker lock(&m_lock);
            m_frames.push_back(t);
        },
        Qt::DirectConnection);
}

void Tools::resetFrames()
{
    QMutexLocker lock(&m_lock);
    m_frames.clear();
}

QString Tools::frameStats()
{
    std::vector<double> f;
    {
        QMutexLocker lock(&m_lock);
        f = m_frames;
    }
    if (f.size() < 2)
        return QStringLiteral("frames=%1").arg(f.size());
    std::vector<double> d;
    d.reserve(f.size() - 1);
    for (size_t i = 1; i < f.size(); ++i)
        d.push_back(f[i] - f[i - 1]);
    std::vector<double> s = d;
    std::sort(s.begin(), s.end());
    auto q = [&](double p) { return s[size_t(double(s.size() - 1) * p + 0.5)]; };
    const auto over = [&](double ms) { return std::count_if(d.begin(), d.end(), [ms](double x) { return x > ms; }); };
    const double secs = (f.back() - f.front()) / 1000.0;
    return QStringLiteral("frames=%1 secs=%2 fps=%3 p50=%4ms p95=%5ms p99=%6ms max=%7ms over25=%8 over50=%9")
        .arg(f.size())
        .arg(secs, 0, 'f', 2)
        .arg(secs > 0 ? double(f.size() - 1) / secs : 0.0, 0, 'f', 1)
        .arg(q(0.5), 0, 'f', 1)
        .arg(q(0.95), 0, 'f', 1)
        .arg(q(0.99), 0, 'f', 1)
        .arg(s.back(), 0, 'f', 1)
        .arg(over(25.0))
        .arg(over(50.0));
}

void Tools::quit(int code)
{
    QCoreApplication::exit(code);
}

namespace {
const QString kPortal = QStringLiteral("org.freedesktop.portal.Desktop");
const QString kPortalPath = QStringLiteral("/org/freedesktop/portal/desktop");
const QString kPortalSettings = QStringLiteral("org.freedesktop.portal.Settings");
const QString kAppearance = QStringLiteral("org.freedesktop.appearance");
const QString kScheme = QStringLiteral("color-scheme");

// The number in the portal's answer (`Read` wraps it twice), or -1.
int schemeOf(const QDBusMessage &answer)
{
    if (answer.type() != QDBusMessage::ReplyMessage || answer.arguments().isEmpty())
        return -1;
    QVariant v = answer.arguments().constFirst();
    while (v.canConvert<QDBusVariant>())
        v = v.value<QDBusVariant>().variant();
    bool ok = false;
    const int n = v.toInt(&ok);
    return ok ? n : -1;
}
}

bool Tools::desktopDark()
{
    if (!m_asked) {
        m_asked = true;
        connect(QGuiApplication::styleHints(), &QStyleHints::colorSchemeChanged, this, &Tools::desktopDarkChanged);
#ifndef Q_OS_WIN // (no portal there: Qt's answer is Windows' own setting)
        QDBusConnection bus = QDBusConnection::sessionBus();
        if (bus.isConnected()) {
            bus.connect(kPortal, kPortalPath, kPortalSettings, QStringLiteral("SettingChanged"), this, SLOT(portalSaid(QDBusMessage)));
            // `Read` is in every version of the portal. The first frame waits for it a moment, so the
            // window doesn't open in the other theme; a portal that is still starting answers later.
            QDBusMessage ask = QDBusMessage::createMethodCall(kPortal, kPortalPath, kPortalSettings, QStringLiteral("Read"));
            ask << kAppearance << kScheme;
            const QDBusMessage answer = bus.call(ask, QDBus::Block, 300);
            m_scheme = schemeOf(answer);
            if (answer.type() == QDBusMessage::ErrorMessage && answer.errorName().endsWith(QLatin1String("NoReply"))) {
                auto *later = new QDBusPendingCallWatcher(bus.asyncCall(ask), this);
                connect(later, &QDBusPendingCallWatcher::finished, this, [this, later] {
                    setScheme(schemeOf(later->reply()));
                    later->deleteLater();
                });
            }
        }
#endif
    }
    if (m_scheme < 0)
        return QGuiApplication::styleHints()->colorScheme() == Qt::ColorScheme::Dark;
    return m_scheme == 1;
}

void Tools::setScheme(int scheme)
{
    if (scheme < 0 || scheme == m_scheme)
        return;
    m_scheme = scheme;
    emit desktopDarkChanged();
}

void Tools::portalSaid(const QDBusMessage &signal)
{
    const QVariantList a = signal.arguments();
    if (a.size() == 3 && a[0].toString() == kAppearance && a[1].toString() == kScheme)
        setScheme(a[2].value<QDBusVariant>().variant().toInt());
}
