// (a guard, not #pragma once: the build includes this file from two places)
#ifndef LP_TERMINAL_H
#define LP_TERMINAL_H
// The Code screen's terminal, the item that draws it (CLAUDE.md, "Qt app"): the grid comes from the
// Rust side (src/terminal.rs), one frame at a time and only when something changed.
// It's a scene-graph item: glyphs stay on the graphics card between frames and only the rows that
// changed are built again. A painted item would draw and upload its whole picture each time.
#include <QBasicTimer>
#include <QColor>
#include <QElapsedTimer>
#include <QFont>
#include <QHash>
#include <QPointF>
#include <QQmlEngine>
#include <QQuickItem>
#include <QRawFont>

namespace lp {
// Something changed in the terminal: the item on show takes a frame. From any thread.
void term_wake();
} // namespace lp

class TermView : public QQuickItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QString fontFamily MEMBER m_family WRITE setFontFamily NOTIFY fontChanged)
    Q_PROPERTY(int fontPixelSize MEMBER m_pixelSize WRITE setFontPixelSize NOTIFY fontChanged)
    Q_PROPERTY(int lineHeight MEMBER m_lineHeight WRITE setLineHeight NOTIFY fontChanged)
    Q_PROPERTY(QColor thumbColor MEMBER m_thumbColor)

public:
    explicit TermView(QQuickItem *parent = nullptr);
    ~TermView() override;

    void setFontFamily(const QString &f);
    void setFontPixelSize(int px);
    void setLineHeight(int px);

    Q_INVOKABLE void copy();
    Q_INVOKABLE void paste();
    // for the tests' steps: as an input method would, what it composes and what it commits
    Q_INVOKABLE void compose(const QString &preedit, const QString &commit);
    // the grid or the shell may have changed (term_wake)
    void look();

    QVariant inputMethodQuery(Qt::InputMethodQuery query) const override;

Q_SIGNALS:
    void fontChanged();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void updatePolish() override;
    void geometryChange(const QRectF &now, const QRectF &before) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;
    bool event(QEvent *e) override;
    void keyPressEvent(QKeyEvent *e) override;
    void inputMethodEvent(QInputMethodEvent *e) override;
    void focusInEvent(QFocusEvent *e) override;
    void focusOutEvent(QFocusEvent *e) override;
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;
    void mouseReleaseEvent(QMouseEvent *e) override;
    void mouseDoubleClickEvent(QMouseEvent *e) override;
    void mouseUngrabEvent() override;
    void hoverMoveEvent(QHoverEvent *e) override;
    void wheelEvent(QWheelEvent *e) override;
    void timerEvent(QTimerEvent *e) override;

private:
    struct Face
    {
        QFont font; // each character one cell wide (letter spacing makes up the difference)
        QFont plain; // without it, for characters centred on their own
        QRawFont raw;
    };

    void measure();
    void pasteFrom(int clipboardMode);
    QPointF cell(QPointF p) const;
    void pointer(QPointF p, int mods);
    qreal dpr() const;
    // the offset that puts the grid on the screen's own pixels
    QPointF snapOffset() const;

    QString m_family;
    int m_pixelSize = 12;
    int m_lineHeight = 19;
    QColor m_thumbColor;
    Face m_faces[4]; // regular, bold, italic, both
    qreal m_cellW = 0, m_cellH = 0, m_base = 0, m_scale = 0;
    bool m_all = true;

    QString m_preedit;
    QRectF m_cursor; // the input method's place
    QPointF m_snap;

    QElapsedTimer m_clickClock;
    QPointF m_clickAt;
    int m_clicks = 0;
    bool m_drag = false;
    QPointF m_last;
    int m_lastMods = 0;
    QBasicTimer m_autoscroll;
    qreal m_wheel = 0;
};

#endif // LP_TERMINAL_H
