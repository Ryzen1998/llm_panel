#pragma once
// Tools: small things QML needs from C++ (the window grab for screenshots, the clipboard, frame
// timing for the smoothness numbers, quitting with a code).
#include <QElapsedTimer>
#include <QMutex>
#include <QObject>
#include <QPointer>
#include <QQmlEngine>
#include <QQuickWindow>
#include <QString>
#include <vector>

class Tools : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

public:
    explicit Tools(QObject *parent = nullptr);

    // Saves what the window shows to an image file (PNG by the name).
    Q_INVOKABLE bool grab(QQuickWindow *window, const QString &path);
    Q_INVOKABLE void copy(const QString &text);
    // Milliseconds on a steady clock since the app started.
    Q_INVOKABLE double now() const;
    // Records the time of every frame the window shows (from Qt's render thread).
    Q_INVOKABLE void watchFrames(QQuickWindow *window);
    Q_INVOKABLE void resetFrames();
    // The frames since the last reset: count, intervals (median, 95th and 99th percentile, worst)
    // and how many took longer than 25 ms and 50 ms.
    Q_INVOKABLE QString frameStats();
    Q_INVOKABLE void quit(int code);

private:
    QElapsedTimer m_clock;
    QMutex m_lock;
    std::vector<double> m_frames;
    QPointer<QQuickWindow> m_watched;
};
