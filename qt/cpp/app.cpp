// The start: Qt's application object, the bundled fonts, the Basic style (the same look on Linux
// and Windows: no platform style), then the QML module LlmPanel. With LP_WEBENGINE the artifact
// schemes are registered and Qt WebEngine set up first, as Qt requires.
#include "app.h"
#include "llm-panel-qt/src/start.cxx.h"

#include <QDir>
#include <QFont>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QIcon>
#include <QPixmap>
#include <QQmlApplicationEngine>
#include <QQuickImageProvider>
#include <QQuickStyle>
#include <QQuickWindow>

#ifdef LP_WEBENGINE
#include "artifacts.h"
#include <QtWebEngineQuick/qtwebenginequickglobal.h>
#endif

namespace {

// The app's own pictures (`image://lp/icon`), decoded here as PNG only. An Image that reads a
// file itself makes Qt load every image format plugin installed (on this machine 30 of them,
// EPS, PSD, RAW and XCF readers among them, and with them Widgets and PrintSupport): start-up
// time and memory for nothing, and decoders that never need to see a file. Pictures from chats
// should come through a provider like this one too, limited to the formats a chat can hold.
class Images : public QQuickImageProvider {
public:
    Images() : QQuickImageProvider(QQuickImageProvider::Image) {}

    QImage requestImage(const QString &id, QSize *size, const QSize &requested) override
    {
        QImage img;
        if (id == QLatin1String("icon"))
            img.load(QStringLiteral(":/lp/icon.png"), "PNG");
        if (!img.isNull() && (requested.width() > 0 || requested.height() > 0)) {
            const QSize to(requested.width() > 0 ? requested.width() : img.width() * requested.height() / img.height(),
                           requested.height() > 0 ? requested.height() : img.height() * requested.width() / img.width());
            img = img.scaled(to, Qt::KeepAspectRatio, Qt::SmoothTransformation);
        }
        if (size)
            *size = img.size();
        return img;
    }
};

} // namespace

namespace lp {

namespace {

[[maybe_unused]] QString qs(const rust::String &s)
{
    return QString::fromUtf8(s.data(), qsizetype(s.size()));
}

} // namespace

// What both windows share: the style, the bundled fonts, the text as the system draws it.
void setLook()
{
    QQuickStyle::setStyle(QStringLiteral("Basic"));
    for (const char *f : {":/lp/fonts/Inter-Regular.ttf", ":/lp/fonts/Inter-SemiBold.ttf", ":/lp/fonts/AdwaitaMono-Regular.ttf",
                          ":/lp/fonts/JetBrainsMono.ttf"})
        QFontDatabase::addApplicationFont(QString::fromLatin1(f));
    // the design's base size (Theme.fontSize); a message's text is 14 (Theme.fontSizeProse)
    QFont font(QStringLiteral("Inter"));
    font.setPixelSize(13);
    // Text as the system draws it (FreeType on Linux, DirectWrite on Windows), in greyscale: what the
    // design's pictures show, and the same on both systems. Qt Quick's own text rendering is softer
    // at these sizes and colours the edges of the glyphs.
    font.setStyleStrategy(QFont::StyleStrategy(QFont::PreferAntialias | QFont::NoSubpixelAntialias));
    QGuiApplication::setFont(font);
    QQuickWindow::setTextRenderType(QQuickWindow::NativeTextRendering);
}

std::int32_t run()
{
    static int argc = 1;
    // (X11 takes the window's class from it: StartupWMClass=locallm)
    static char name[] = "locallm";
    static char *argv[] = {name, nullptr};

    QGuiApplication::setApplicationName(QStringLiteral("LocalLM"));
    // the Wayland app id: the desktop file and the icon GNOME shows
    QGuiApplication::setDesktopFileName(QStringLiteral("locallm"));
#ifdef LP_WEBENGINE
    registerArtifactSchemes();
    QtWebEngineQuick::initialize();
#endif
    QGuiApplication app(argc, argv);
    setLook();
    QGuiApplication::setWindowIcon(QIcon(QStringLiteral(":/lp/icon.png")));

    QQmlApplicationEngine engine;
    engine.addImageProvider(QStringLiteral("lp"), new Images);
    QObject::connect(
        &engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); },
        Qt::QueuedConnection);
    engine.loadFromModule("LlmPanel", "Main");
    const int code = app.exec();
    // (before the window and its graphics device go)
    loop_ended(code);
    return code;
}

std::int32_t run_app(const AppStart &start)
{
#ifdef LP_WEBENGINE
    const QString desktopId = qs(start.desktop_id);
    // argv[0] is the desktop id: X11 takes the window's class from it (WM_CLASS = the id twice), so
    // the launcher's StartupWMClass matches; on Wayland the app id is the desktop file's name
    static QByteArray program = desktopId.toUtf8();
    static int argc = 1;
    static char *argv[] = {program.data(), nullptr};

    // Qt would keep its QML and pipeline caches in ~/.cache/<desktop id>, which removing the app
    // would leave behind; the QML is compiled into the program, so they save next to nothing
    qputenv("QML_DISABLE_DISK_CACHE", "1");
    qputenv("QSG_RHI_DISABLE_DISK_CACHE", "1");
    qputenv("QT_DISABLE_SHADER_DISK_CACHE", "1");
    QGuiApplication::setApplicationName(desktopId);
    QGuiApplication::setApplicationDisplayName(qs(start.name));
    QGuiApplication::setDesktopFileName(desktopId);
    registerArtifactSchemes();
    setAppProfile(desktopId, qs(start.storage));
    QtWebEngineQuick::initialize();
    QGuiApplication app(argc, argv);
    setLook();
    // the app's own icon, the PNGs its launchers have, read as PNG only (no image plugins)
    QIcon icon;
    const QDir icons(qs(start.icon_dir));
    for (int n : {16, 20, 24, 32, 40, 48, 64, 128, 256, 512}) {
        QImage img;
        if (img.load(icons.filePath(QStringLiteral("%1.png").arg(n)), "PNG"))
            icon.addPixmap(QPixmap::fromImage(img));
    }
    QGuiApplication::setWindowIcon(icon.isNull() ? QIcon(QStringLiteral(":/lp/icon.png")) : icon);

    QQmlApplicationEngine engine;
    engine.addImageProvider(QStringLiteral("lp"), new Images);
    QObject::connect(
        &engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); },
        Qt::QueuedConnection);
    engine.loadFromModule("LlmPanel", "AppMain");
    const int code = app.exec();
    // (before the window and its graphics device go)
    loop_ended(code);
    return code;
#else
    (void)start;
    return 1;
#endif
}

} // namespace lp
