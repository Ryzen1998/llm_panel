#pragma once
// Tools: small things QML needs from C++ (the window grab for screenshots, the clipboard, frame
// timing for the smoothness numbers, quitting with a code).
#include <QDBusMessage>
#include <QElapsedTimer>
#include <QMutex>
#include <QObject>
#include <QPointer>
#include <QQmlEngine>
#include <QQuickTextDocument>
#include <QQuickWindow>
#include <QString>
#include <vector>

class Tools : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    // some of the watched window is on the screen: a compositor that hides a minimised or covered
    // window says so this way, not by the window's state
    Q_PROPERTY(bool exposed READ exposed NOTIFY exposedChanged)
    // whether the desktop is set to dark, live. The desktop portal says it on Linux: "no preference"
    // is GNOME's ordinary light mode, where Qt's own colorScheme says dark. Without a portal (and on
    // Windows) Qt's answer counts. Nothing is asked before the first read.
    Q_PROPERTY(bool desktopDark READ desktopDark NOTIFY desktopDarkChanged)

public:
    explicit Tools(QObject *parent = nullptr);

    // Saves what the window shows to an image file (PNG by the name).
    Q_INVOKABLE bool grab(QQuickWindow *window, const QString &path);
    Q_INVOKABLE void copy(const QString &text);
    // Shows rich text in a TextEdit (richtext.h): use it in place of `text`, never both. Setting
    // `text` has Qt write the old words out as HTML to compare, then lay all the new ones out.
    Q_INVOKABLE void show(QQuickItem *edit, QQuickTextDocument *doc, const QString &html);
    // An area as tall as what it holds (it scrolls or clips sideways only): what's in view below it
    // is then told from the list around it, so `show` draws the lines on the screen, not all.
    Q_INVOKABLE void sideways(QQuickItem *area);
    // The pointer over a TextEdit means the line nearest to it (aim.h). For every text that can be
    // selected.
    Q_INVOKABLE void aim(QQuickItem *edit);
    // Draws all of a TextEdit again. A table needs it when its selection changes: Qt then draws only
    // some of its words again and leaves the old ones under them, so they look bold.
    Q_INVOKABLE void redraw(QQuickItem *edit);
    // Milliseconds on a steady clock since the app started.
    Q_INVOKABLE double now() const;
    // Records the time of every frame the window shows (from Qt's render thread).
    Q_INVOKABLE void watchFrames(QQuickWindow *window);
    Q_INVOKABLE void resetFrames();
    // The frames since the last reset: count, intervals (median, 95th and 99th percentile, worst)
    // and how many took longer than 25 ms and 50 ms.
    Q_INVOKABLE QString frameStats();
    Q_INVOKABLE void quit(int code);
    bool exposed() const { return m_exposed; }
    Q_INVOKABLE void watchExposed(QQuickWindow *window);
    bool desktopDark();
    bool eventFilter(QObject *of, QEvent *event) override;

signals:
    void exposedChanged();
    void desktopDarkChanged();

private slots:
    void portalSaid(const QDBusMessage &signal);

private:
    void setScheme(int scheme);

    bool m_exposed = true;
    bool m_asked = false;
    int m_scheme = -1; // the portal's: 0 no preference, 1 dark, 2 light; -1 no answer
    QElapsedTimer m_clock;
    QMutex m_lock;
    std::vector<double> m_frames;
    QPointer<QQuickWindow> m_watched;
};
