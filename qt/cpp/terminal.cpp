#include "terminal.h"

#include "llm-panel-qt/src/terminal.cxx.h"

#include <QClipboard>
#include <QCoreApplication>
#include <QFontMetricsF>
#include <QGuiApplication>
#include <QInputMethod>
#include <QInputMethodEvent>
#include <QPointer>
#include <QQuickWindow>
#include <QSGGeometryNode>
#include <QSGRectangleNode>
#include <QSGTextNode>
#include <QSGTransformNode>
#include <QSGVertexColorMaterial>
#include <QStyleHints>
#include <QTextLayout>
#include <cmath>
#include <vector>

namespace {

// The window has one terminal; only the GUI thread looks at this.
QPointer<TermView> s_view;

QString qs(const rust::String &s)
{
    return QString::fromUtf8(s.data(), qsizetype(s.size()));
}

rust::String rs(const QString &s)
{
    // (from UTF-8: a lone surrogate can't throw)
    const QByteArray b = s.toUtf8();
    return rust::String(b.constData(), std::size_t(b.size()));
}

int modsOf(Qt::KeyboardModifiers m)
{
    return (m & Qt::ShiftModifier ? 1 : 0) | (m & Qt::AltModifier ? 2 : 0) | (m & Qt::ControlModifier ? 4 : 0);
}

QColor color(std::uint32_t rgb)
{
    return QColor::fromRgb(QRgb(0xff000000u | rgb));
}

// One row: its rectangles in one piece of geometry, its text in one text node.
struct RowNode : QSGTransformNode
{
    quint64 hash = 0;
};

// All of it, under one transform that puts the grid on whole pixels.
struct Root : QSGTransformNode
{
    std::vector<RowNode *> rows;
    QSGNode *grid = nullptr; // the rows
    QSGNode *top = nullptr; // the cursor, what an input method composes, the scroll bar: made anew
};

QSGGeometryNode *quadsNode(const rust::Vec<lp::TermQuad> &quads)
{
    auto *g = new QSGGeometry(QSGGeometry::defaultAttributes_ColoredPoint2D(), int(quads.size()) * 6);
    g->setDrawingMode(QSGGeometry::DrawTriangles);
    auto *v = g->vertexDataAsColoredPoint2D();
    for (const lp::TermQuad &q : quads) {
        const uint a = q.rgba & 0xff;
        const auto pre = [a](uint c) { return uchar((c & 0xff) * a / 255); };
        const uchar r = pre(q.rgba >> 24), gr = pre(q.rgba >> 16), b = pre(q.rgba >> 8);
        const float x0 = q.x, y0 = q.y, x1 = q.x + q.w, y1 = q.y + q.h;
        for (const auto &[x, y] : {std::pair{x0, y0}, {x1, y0}, {x0, y1}, {x1, y0}, {x1, y1}, {x0, y1}})
            (v++)->set(x, y, r, gr, b, uchar(a));
    }
    auto *n = new QSGGeometryNode;
    n->setGeometry(g);
    n->setMaterial(new QSGVertexColorMaterial);
    n->setFlags(QSGNode::OwnsGeometry | QSGNode::OwnsMaterial);
    return n;
}

void clear(QSGNode *n)
{
    while (QSGNode *c = n->firstChild()) {
        n->removeChildNode(c);
        delete c;
    }
}

} // namespace

namespace lp {

void term_wake()
{
    QCoreApplication *app = QCoreApplication::instance();
    if (!app)
        return;
    QMetaObject::invokeMethod(
        app,
        [] {
            if (s_view)
                s_view->look();
        },
        Qt::QueuedConnection);
}

} // namespace lp

TermView::TermView(QQuickItem *parent)
    : QQuickItem(parent)
{
    setFlag(ItemHasContents);
    setFlag(ItemAcceptsInputMethod);
    setAcceptedMouseButtons(Qt::AllButtons);
    setAcceptHoverEvents(true);
    setActiveFocusOnTab(true);
    setCursor(Qt::IBeamCursor);
    s_view = this;
}

TermView::~TermView() = default;

void TermView::setFontFamily(const QString &f)
{
    if (m_family == f)
        return;
    m_family = f;
    m_scale = 0;
    Q_EMIT fontChanged();
    look();
}

void TermView::setFontPixelSize(int px)
{
    if (m_pixelSize == px || px < 1)
        return;
    m_pixelSize = px;
    m_scale = 0;
    Q_EMIT fontChanged();
    look();
}

void TermView::setLineHeight(int px)
{
    if (m_lineHeight == px || px < 1)
        return;
    m_lineHeight = px;
    m_scale = 0;
    Q_EMIT fontChanged();
    look();
}

qreal TermView::dpr() const
{
    return window() ? window()->effectiveDevicePixelRatio() : 1.0;
}

// A cell is a whole number of the screen's pixels, so every character is drawn alike and lines and
// backgrounds meet without a seam.
void TermView::measure()
{
    const qreal s = dpr();
    if (m_scale == s)
        return;
    m_scale = s;
    m_all = true;
    const QString sample(64, QLatin1Char('M'));
    for (int i = 0; i < 4; ++i) {
        QFont f(QGuiApplication::font());
        f.setFamilies({m_family});
        f.setPixelSize(m_pixelSize);
        f.setKerning(false);
        f.setFeature("liga", 0);
        f.setFeature("calt", 0);
        f.setBold(i & 1);
        f.setItalic(i & 2);
        const QFontMetricsF m(f);
        const qreal advance = m.horizontalAdvance(sample) / sample.size();
        if (i == 0) {
            m_cellW = qMax(1.0, std::round(advance * s)) / s;
            m_cellH = qMax(1.0, std::round(m_lineHeight * s)) / s;
            m_base = std::round(((m_cellH - m.ascent() - m.descent()) / 2 + m.ascent()) * s) / s;
        }
        m_faces[i].plain = f;
        m_faces[i].raw = QRawFont::fromFont(f);
        f.setLetterSpacing(QFont::AbsoluteSpacing, m_cellW - advance);
        m_faces[i].font = f;
    }
}

QPointF TermView::snapOffset() const
{
    const qreal s = dpr();
    const QPointF p = mapToScene(QPointF(0, 0)) * s;
    return QPointF(std::round(p.x()) - p.x(), std::round(p.y()) - p.y()) / s;
}

void TermView::look()
{
    // hidden: nothing is drawn, and the PTY thread stays quiet until a frame is taken
    if (!isVisible() || !window())
        return;
    polish();
    update();
}

// Before a frame, on the GUI thread: the shell starts, or gets its new size.
void TermView::updatePolish()
{
    if (!isVisible() || !window())
        return;
    measure();
    const int cols = int(std::floor(width() / m_cellW + 1e-6)), lines = int(std::floor(height() / m_cellH + 1e-6));
    // (a pane still opening is no size to start a shell at)
    if (cols >= 10 && lines >= 2)
        lp::term_ensure(cols, lines, float(m_cellW), float(m_cellH), float(m_scale));
}

void TermView::geometryChange(const QRectF &now, const QRectF &before)
{
    QQuickItem::geometryChange(now, before);
    look();
}

void TermView::itemChange(ItemChange change, const ItemChangeData &value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemSceneChange && value.window) {
        // the item may have moved by part of a pixel (a scaled screen): draw it on whole ones again
        connect(value.window, &QQuickWindow::afterAnimating, this, [this] {
            if (isVisible() && (snapOffset() - m_snap).manhattanLength() > 0.01)
                update();
        });
    }
    if (change == ItemVisibleHasChanged || change == ItemSceneChange || change == ItemDevicePixelRatioHasChanged)
        look();
}

// ------------------------------------------------------------------ drawing (Qt's render thread;
// the GUI thread waits meanwhile)

QSGNode *TermView::updatePaintNode(QSGNode *old, UpdatePaintNodeData *)
{
    auto *root = static_cast<Root *>(old);
    if (!root) {
        root = new Root;
        root->appendChildNode(root->grid = new QSGNode);
        root->appendChildNode(root->top = new QSGNode);
        m_all = true;
    }
    if (m_scale <= 0)
        return root;
    m_snap = snapOffset();
    QMatrix4x4 at;
    at.translate(float(m_snap.x()), float(m_snap.y()));
    root->setMatrix(at);

    if (m_all) {
        // another font or size: nothing drawn before fits
        clear(root->grid);
        root->rows.clear();
    }
    std::vector<std::uint64_t> known;
    known.reserve(root->rows.size());
    for (const RowNode *r : root->rows)
        known.push_back(r->hash);
    static thread_local lp::TermFrame frame{};
    const bool fresh = lp::term_frame(frame, rust::Slice<const std::uint64_t>(known.data(), known.size()), m_all);
    m_all = false;
    if (!fresh)
        return root;

    // Lays out one piece of text and adds it to a node, its baseline on the row's.
    const auto add = [this](QSGTextNode *node, const QString &text, const QFont &font, qreal x, const QColor &c, qreal avail) {
        QFont f = font;
        QTextLayout layout(text, f);
        QTextOption opt;
        opt.setWrapMode(QTextOption::NoWrap);
        opt.setTextDirection(Qt::LeftToRight);
        layout.setTextOption(opt);
        const auto make = [&layout] {
            layout.beginLayout();
            QTextLine l = layout.createLine();
            layout.endLayout();
            return l;
        };
        QTextLine l = make();
        if (!l.isValid())
            return;
        if (avail > 0) {
            // on its own: centred in its cells, smaller when its font draws it wider than them
            qreal w = l.naturalTextWidth();
            if (w > avail * 1.02) {
                f.setPixelSize(qMax(1, int(std::floor(f.pixelSize() * qMax(0.6, avail / w)))));
                layout.setFont(f);
                l = make();
                w = l.naturalTextWidth();
            }
            x += (avail - w) / 2;
        }
        node->setColor(c);
        node->addTextLayout(QPointF(x, m_base - l.ascent()), &layout);
    };
    const auto textNode = [this] {
        QSGTextNode *t = window()->createTextNode();
        t->setRenderType(QSGTextNode::NativeRendering);
        return t;
    };

    // the rows: those drawn before are moved to their new place, the others built
    QMultiHash<quint64, RowNode *> have;
    for (RowNode *r : root->rows)
        have.insert(r->hash, r);
    root->rows.clear();
    int y = 0;
    for (const lp::TermRow &row : frame.rows) {
        RowNode *n = row.known ? have.take(row.hash) : nullptr;
        if (!n) {
            n = new RowNode;
            n->hash = row.hash;
            if (!row.quads.empty())
                n->appendChildNode(quadsNode(row.quads));
            if (!row.spans.empty()) {
                QSGTextNode *t = textNode();
                for (const lp::TermSpan &s : row.spans) {
                    const Face &face = m_faces[(s.bold ? 1 : 0) | (s.italic ? 2 : 0)];
                    const QString text = qs(s.text);
                    const QColor c = color(s.rgb);
                    if (s.alone) {
                        add(t, text, face.plain, s.col * m_cellW, c, s.cols * m_cellW);
                        continue;
                    }
                    // characters the font lacks come from another, with its own widths: each on its own
                    qsizetype from = 0;
                    int col = int(s.col), start = col;
                    const auto flush = [&](qsizetype to) {
                        if (to > from)
                            add(t, text.mid(from, to - from), face.font, start * m_cellW, c, 0);
                    };
                    for (qsizetype i = 0; i < text.size(); ++col) {
                        const bool pair = text[i].isHighSurrogate() && i + 1 < text.size();
                        const char32_t u = pair ? QChar::surrogateToUcs4(text[i], text[i + 1]) : text[i].unicode();
                        const qsizetype next = i + (pair ? 2 : 1);
                        if (u >= 0x80 && !face.raw.supportsCharacter(u)) {
                            flush(i);
                            add(t, text.mid(i, next - i), face.plain, col * m_cellW, c, m_cellW);
                            from = next;
                            start = col + 1;
                        }
                        i = next;
                    }
                    flush(text.size());
                }
                n->appendChildNode(t);
            }
            root->grid->appendChildNode(n);
        }
        QMatrix4x4 m;
        m.translate(0, float(y * m_cellH));
        if (n->matrix() != m)
            n->setMatrix(m);
        root->rows.push_back(n);
        ++y;
    }
    for (RowNode *r : std::as_const(have)) {
        root->grid->removeChildNode(r);
        delete r;
    }

    // over them: the cursor, what an input method composes, the scroll bar
    clear(root->top);
    const auto rect = [this, root](qreal x, qreal y, qreal w, qreal h, const QColor &c) {
        QSGRectangleNode *r = window()->createRectangleNode();
        r->setRect(x, y, w, h);
        r->setColor(c);
        root->top->appendChildNode(r);
    };
    const auto over = [&](const QString &text, qreal x, qreal y, const QColor &c, qreal avail) {
        QSGTextNode *t = textNode();
        add(t, text, m_faces[0].plain, x, c, avail);
        auto *place = new QSGTransformNode;
        QMatrix4x4 m;
        m.translate(0, float(y));
        place->setMatrix(m);
        place->appendChildNode(t);
        root->top->appendChildNode(place);
    };
    const qreal line = qMax(1.0, std::round(m_cellW * m_scale / 7)) / m_scale;
    if (frame.cursor_row >= 0) {
        const qreal cx = frame.cursor_col * m_cellW, cy = frame.cursor_row * m_cellH, cw = frame.cursor_cols * m_cellW;
        const QColor c = color(frame.cursor_rgb);
        m_cursor = QRectF(cx, cy, cw, m_cellH);
        if (!m_preedit.isEmpty()) {
            const qreal w = QFontMetricsF(m_faces[0].plain).horizontalAdvance(m_preedit);
            const qreal x = qMax(0.0, qMin(cx, frame.rows.empty() ? cx : width() - w));
            rect(x, cy, w, m_cellH, color(frame.background));
            over(m_preedit, x, cy, c, w);
            rect(x, cy + m_cellH - 2 * line, w, line, c);
        } else if (frame.cursor_shape == 1) {
            rect(cx, cy, cw, m_cellH, c);
            if (!frame.cursor_text.empty())
                over(qs(frame.cursor_text), cx, cy, color(frame.background), cw);
        } else if (frame.cursor_shape == 2) {
            rect(cx, cy, 2 * line, m_cellH, c);
        } else if (frame.cursor_shape == 3) {
            rect(cx, cy + m_cellH - 2 * line, cw, 2 * line, c);
        } else if (frame.cursor_shape == 4) {
            rect(cx, cy, cw, line, c);
            rect(cx, cy + m_cellH - line, cw, line, c);
            rect(cx, cy, line, m_cellH, c);
            rect(cx + cw - line, cy, line, m_cellH, c);
        }
    }
    if (frame.thumb > 0) {
        const qreal h = qMax(24.0, frame.thumb * height());
        rect(width() - 4, frame.thumb_at * (height() - h), 4, h, m_thumbColor);
    }
    const QString copied = qs(frame.copy);
    frame.copy = rust::String();
    QMetaObject::invokeMethod(
        this,
        [this, copied] {
            // a program's own copy (OSC 52); none can read the clipboard
            if (!copied.isEmpty())
                QGuiApplication::clipboard()->setText(copied);
            if (hasActiveFocus())
                updateInputMethod(Qt::ImCursorRectangle);
        },
        Qt::QueuedConnection);
    return root;
}

// ------------------------------------------------------------------ keys and text

bool TermView::event(QEvent *e)
{
    if (e->type() == QEvent::ShortcutOverride) {
        // every key is the shell's, but the app's own three: hide the terminal, Chat, Code
        auto *k = static_cast<QKeyEvent *>(e);
        const auto m = k->modifiers() & ~Qt::KeypadModifier;
        const int key = k->key();
        if (!(m == Qt::ControlModifier && (key == Qt::Key_QuoteLeft || key == Qt::Key_1 || key == Qt::Key_2))) {
            e->accept();
            return true;
        }
    }
    return QQuickItem::event(e);
}

void TermView::keyPressEvent(QKeyEvent *e)
{
    const int key = e->key();
    int mods = modsOf(e->modifiers());
    e->accept();
    if (mods == 5 && key == Qt::Key_C)
        return copy();
    if ((mods == 5 && key == Qt::Key_V) || (mods == 1 && key == Qt::Key_Insert))
        return paste();
    if (mods == 1 && (key == Qt::Key_PageUp || key == Qt::Key_PageDown))
        return lp::term_page(key == Qt::Key_PageUp ? 1 : -1);
    int k = 0;
    switch (key) {
    case Qt::Key_Up: k = 1; break;
    case Qt::Key_Down: k = 2; break;
    case Qt::Key_Right: k = 3; break;
    case Qt::Key_Left: k = 4; break;
    case Qt::Key_Home: k = 5; break;
    case Qt::Key_End: k = 6; break;
    case Qt::Key_Insert: k = 7; break;
    case Qt::Key_Delete: k = 8; break;
    case Qt::Key_PageUp: k = 9; break;
    case Qt::Key_PageDown: k = 10; break;
    case Qt::Key_Return:
    case Qt::Key_Enter: k = 11; break;
    case Qt::Key_Backtab: mods |= 1; [[fallthrough]];
    case Qt::Key_Tab: k = 12; break;
    case Qt::Key_Backspace: k = 13; break;
    case Qt::Key_Escape: k = 14; break;
    default:
        if (key >= Qt::Key_F1 && key <= Qt::Key_F12)
            k = 101 + key - Qt::Key_F1;
    }
    const std::uint32_t ch = key >= 0x20 && key < 0x7f ? std::uint32_t(key) : 0;
    lp::term_key(k, ch, rs(e->text()), mods);
}

void TermView::inputMethodEvent(QInputMethodEvent *e)
{
    if (!e->commitString().isEmpty())
        lp::term_text(rs(e->commitString()));
    if (m_preedit != e->preeditString()) {
        m_preedit = e->preeditString();
        m_all = true;
        look();
    }
    e->accept();
}

void TermView::compose(const QString &preedit, const QString &commit)
{
    QInputMethodEvent e(preedit, {});
    e.setCommitString(commit);
    QCoreApplication::sendEvent(this, &e);
}

QVariant TermView::inputMethodQuery(Qt::InputMethodQuery query) const
{
    switch (query) {
    case Qt::ImEnabled:
        return true;
    case Qt::ImCursorRectangle:
        return m_cursor;
    case Qt::ImHints:
        return int(Qt::ImhNoPredictiveText | Qt::ImhNoAutoUppercase);
    case Qt::ImFont:
        return m_faces[0].plain;
    default:
        return QQuickItem::inputMethodQuery(query);
    }
}

void TermView::focusInEvent(QFocusEvent *e)
{
    QQuickItem::focusInEvent(e);
    lp::term_focus(true);
}

void TermView::focusOutEvent(QFocusEvent *e)
{
    QQuickItem::focusOutEvent(e);
    lp::term_focus(false);
}

void TermView::copy()
{
    const QString s = qs(lp::term_selection());
    if (!s.isEmpty())
        QGuiApplication::clipboard()->setText(s);
}

void TermView::paste()
{
    pasteFrom(QClipboard::Clipboard);
}

void TermView::pasteFrom(int mode)
{
    lp::term_paste(rs(QGuiApplication::clipboard()->text(QClipboard::Mode(mode))));
}

// ------------------------------------------------------------------ the mouse

QPointF TermView::cell(QPointF p) const
{
    if (m_cellW <= 0)
        return {};
    p -= m_snap;
    return QPointF(p.x() / m_cellW, p.y() / m_cellH);
}

// A hand over a link while Ctrl is held.
void TermView::pointer(QPointF p, int mods)
{
    const QPointF c = cell(p);
    const bool link = (mods & 4) && !lp::term_link(float(c.x()), float(c.y())).empty();
    const Qt::CursorShape want = link ? Qt::PointingHandCursor : Qt::IBeamCursor;
    if (cursor().shape() != want)
        setCursor(want);
}

static int buttonOf(Qt::MouseButton b)
{
    return b == Qt::LeftButton ? 0 : b == Qt::MiddleButton ? 1 : b == Qt::RightButton ? 2 : -1;
}

void TermView::mousePressEvent(QMouseEvent *e)
{
    forceActiveFocus(Qt::MouseFocusReason);
    e->accept();
    const int b = buttonOf(e->button()), mods = modsOf(e->modifiers());
    const QPointF c = cell(e->position());
    if (b < 0)
        return;
    if (b == 0 && (mods & 4)) {
        const rust::String url = lp::term_link(float(c.x()), float(c.y()));
        if (!url.empty())
            return lp::term_open(url);
    }
    if (b == 0) {
        const bool again = m_clickClock.isValid() && m_clickClock.elapsed() < QGuiApplication::styleHints()->mouseDoubleClickInterval()
            && (e->position() - m_clickAt).manhattanLength() < 6;
        m_clicks = again ? m_clicks % 3 + 1 : 1;
        m_clickAt = e->position();
        m_clickClock.start();
    }
    const bool taken = lp::term_mouse(0, b, b == 0 ? m_clicks : 1, float(c.x()), float(c.y()), mods);
    if (b == 1 && !taken && QGuiApplication::clipboard()->supportsSelection())
        pasteFrom(QClipboard::Selection);
    m_drag = b == 0 && !taken;
    m_last = c;
    m_lastMods = mods;
}

void TermView::mouseDoubleClickEvent(QMouseEvent *e)
{
    // (the press before it did the work: mousePressEvent counts clicks)
    e->accept();
}

void TermView::mouseMoveEvent(QMouseEvent *e)
{
    m_last = cell(e->position());
    m_lastMods = modsOf(e->modifiers());
    lp::term_mouse(1, -1, 0, float(m_last.x()), float(m_last.y()), m_lastMods);
    // held past the top or bottom edge, the view goes on scrolling
    const bool past = m_drag && (m_last.y() < 0 || m_last.y() * m_cellH > height());
    if (past && !m_autoscroll.isActive())
        m_autoscroll.start(40, this);
    else if (!past)
        m_autoscroll.stop();
    e->accept();
}

void TermView::mouseReleaseEvent(QMouseEvent *e)
{
    m_autoscroll.stop();
    const int b = buttonOf(e->button());
    const QPointF c = cell(e->position());
    if (b >= 0 && !lp::term_mouse(2, b, 0, float(c.x()), float(c.y()), modsOf(e->modifiers())) && b == 0 && m_drag
        && QGuiApplication::clipboard()->supportsSelection()) {
        const QString s = qs(lp::term_selection());
        if (!s.isEmpty())
            QGuiApplication::clipboard()->setText(s, QClipboard::Selection);
    }
    if (b == 0)
        m_drag = false;
    e->accept();
}

void TermView::mouseUngrabEvent()
{
    m_autoscroll.stop();
    if (m_drag)
        lp::term_mouse(2, 0, 0, float(m_last.x()), float(m_last.y()), m_lastMods);
    m_drag = false;
}

void TermView::hoverMoveEvent(QHoverEvent *e)
{
    const int mods = modsOf(e->modifiers());
    const QPointF c = cell(e->position());
    pointer(e->position(), mods);
    lp::term_mouse(1, -1, 0, float(c.x()), float(c.y()), mods);
}

void TermView::timerEvent(QTimerEvent *e)
{
    if (e->timerId() == m_autoscroll.timerId())
        lp::term_mouse(1, -1, 0, float(m_last.x()), float(m_last.y()), m_lastMods);
    else
        QQuickItem::timerEvent(e);
}

void TermView::wheelEvent(QWheelEvent *e)
{
    e->accept();
    if (m_cellH <= 0)
        return;
    if (e->phase() == Qt::ScrollBegin)
        m_wheel = 0;
    // a touchpad gives pixels, a wheel eighths of a degree (with pixels of its own on Wayland, too few)
    m_wheel += e->phase() != Qt::NoScrollPhase && !e->pixelDelta().isNull() ? e->pixelDelta().y() / m_cellH : e->angleDelta().y() / 120.0 * QGuiApplication::styleHints()->wheelScrollLines();
    const int lines = int(m_wheel);
    m_wheel -= lines;
    const QPointF c = cell(e->position());
    if (lines != 0)
        lp::term_wheel(lines, float(c.x()), float(c.y()), modsOf(e->modifiers()));
}
