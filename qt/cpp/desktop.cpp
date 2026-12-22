#include "desktop.h"

#include <QBuffer>
#include <QClipboard>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QImage>
#include <QMimeData>
#include <QUrl>
#include <QWindow>

namespace lp {

void leave()
{
    if (QCoreApplication *app = QCoreApplication::instance())
        QMetaObject::invokeMethod(app, [] { QCoreApplication::exit(0); }, Qt::QueuedConnection);
}

void raise_window()
{
    QCoreApplication *app = QCoreApplication::instance();
    if (!app)
        return;
    QMetaObject::invokeMethod(
        app,
        [] {
            for (QWindow *w : QGuiApplication::topLevelWindows()) {
                if (!w->isVisible() || w->transientParent())
                    continue;
                if (w->windowStates() & Qt::WindowMinimized)
                    w->setWindowStates(w->windowStates() & ~Qt::WindowMinimized);
                w->show();
                w->raise();
                w->requestActivate();
            }
        },
        Qt::QueuedConnection);
}

rust::Vec<std::uint8_t> clipboard_image_png()
{
    rust::Vec<std::uint8_t> out;
    const QMimeData *data = QGuiApplication::clipboard()->mimeData();
    if (!data)
        return out;
    QByteArray bytes;
    // the bytes as they were copied when they're PNG already (no decoding and encoding again)
    if (data->hasFormat(QStringLiteral("image/png"))) {
        bytes = data->data(QStringLiteral("image/png"));
    } else if (data->hasImage()) {
        const QImage img = qvariant_cast<QImage>(data->imageData());
        if (!img.isNull()) {
            QBuffer buf(&bytes);
            buf.open(QIODevice::WriteOnly);
            img.save(&buf, "PNG");
        }
    }
    out.reserve(bytes.size());
    for (char c : bytes)
        out.push_back(static_cast<std::uint8_t>(c));
    return out;
}

rust::String clipboard_files()
{
    const QMimeData *data = QGuiApplication::clipboard()->mimeData();
    QStringList paths;
    if (data && data->hasUrls()) {
        for (const QUrl &u : data->urls())
            if (u.isLocalFile())
                paths << u.toLocalFile();
    }
    const QByteArray s = paths.join(QLatin1Char('\n')).toUtf8();
    return rust::String(s.constData(), static_cast<std::size_t>(s.size()));
}

bool open_local(rust::Str path)
{
    return QDesktopServices::openUrl(QUrl::fromLocalFile(QString::fromUtf8(path.data(), static_cast<qsizetype>(path.size()))));
}

rust::String qt_version()
{
    return rust::String(qVersion());
}

} // namespace lp
