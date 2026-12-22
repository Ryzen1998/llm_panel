#include "aim.h"
#include "app.h"

#include <QAbstractTextDocumentLayout>
#include <QGuiApplication>
#include <QImage>
#include <QHoverEvent>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMouseEvent>
#include <QPointingDevice>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickTextDocument>
#include <QQuickWindow>
#include <QTextBlock>
#include <QTextCursor>
#include <QTextDocument>
#include <QTextLayout>
#include <QTextTable>
#include <algorithm>
#include <cmath>

namespace {

QTextDocument *documentOf(QObject *edit)
{
    const auto *d = edit->property("textDocument").value<QQuickTextDocument *>();
    return d ? d->textDocument() : nullptr;
}

} // namespace

namespace lp {

QPointF aimed(QTextDocument *doc, QPointF p)
{
    const QAbstractTextDocumentLayout *layout = doc->documentLayout();
    // The line at a height, by its letters' rectangle: empty between two lines. (Qt finds the table's
    // cell and the block; its answer is wrong only where there is no line.)
    const auto lineAt = [&](qreal y) {
        const QTextBlock b = doc->findBlock(layout->hitTest(QPointF(p.x(), y), Qt::FuzzyHit));
        const QTextLayout *l = b.isValid() ? b.layout() : nullptr;
        if (!l || l->lineCount() == 0)
            return QRectF();
        const qreal top = layout->blockBoundingRect(b).top();
        for (int i = 0; i < l->lineCount(); ++i) {
            const QRectF r = l->lineAt(i).naturalTextRect().translated(0, top);
            if (y >= r.top() && y < r.bottom())
                return QRectF(r.left(), r.top(), std::max(r.width(), 1.0), r.height());
        }
        return QRectF();
    };
    for (qreal off = 0; off < 24; off += 0.5)
        for (const qreal y : {p.y() - off, p.y() + off})
            if (const QRectF r = lineAt(y); !r.isEmpty())
                // two thirds of a line reach over the room in a table's cell; farther it's the room around
                // the text, where Qt's answer (the text's start or end) is right
                return off == 0 || off > r.height() * 2 / 3 ? p : QPointF(p.x(), r.center().y());
    return p;
}

bool aimEvent(QObject *edit, QEvent *event)
{
    const QEvent::Type t = event->type();
    const bool hover = t == QEvent::HoverEnter || t == QEvent::HoverMove;
    if (!hover && t != QEvent::MouseButtonPress && t != QEvent::MouseButtonRelease && t != QEvent::MouseMove && t != QEvent::MouseButtonDblClick)
        return false;
    QTextDocument *doc = documentOf(edit);
    if (!doc)
        return false;
    auto *e = static_cast<QSinglePointEvent *>(event);
    const QPointF at = e->position();
    const QPointF room(edit->property("leftPadding").toReal(), edit->property("topPadding").toReal());
    const QPointF to = aimed(doc, at - room) + room;
    if (std::abs(to.y() - at.y()) < 0.01)
        return false;
    // An event can't be moved with Qt's public API, and one made for the real mouse would change what
    // Qt keeps about it (where it was pressed): so the copy is of a mouse of its own.
    static const QPointingDevice mouse(QStringLiteral("aim"), 1, QInputDevice::DeviceType::Mouse, QPointingDevice::PointerType::Generic,
                                       QInputDevice::Capability::Position | QInputDevice::Capability::Hover, 1, 8);
    const auto give = [&](auto &&copy) {
        copy.setTimestamp(e->timestamp());
        copy.setAccepted(e->isAccepted());
        // straight to the item: sent, it would come through this filter again
        edit->event(&copy);
        e->setAccepted(copy.isAccepted());
    };
    if (hover)
        give(QHoverEvent(t, to, e->globalPosition(), static_cast<QHoverEvent *>(e)->oldPosF(), e->modifiers(), &mouse));
    else
        give(QMouseEvent(t, to, e->scenePosition(), e->globalPosition(), e->button(), e->buttons(), e->modifiers(), &mouse));
    return true;
}

// ------------------------------------------------------------------ tests

namespace {

struct Line {
    QRectF rect; // the letters' own, in the item
    int cell = -1, column = -1; // of a table
    int word = -1; // where the word to click starts, and its middle
    qreal x = 0;
    QString text, link;
};

void edits(QQuickItem *of, QList<QQuickItem *> &out)
{
    if (of->inherits("QQuickTextEdit") && of->isVisible())
        out << of;
    for (QQuickItem *c : of->childItems())
        edits(c, out);
}

QRectF at(QObject *edit, int pos)
{
    QRectF r;
    QMetaObject::invokeMethod(edit, "positionToRectangle", Q_RETURN_ARG(QRectF, r), Q_ARG(int, pos));
    return r;
}

// Each line as the item says it is, with the word nearest to a third of its way (a link if it has one).
QList<Line> linesOf(QObject *edit, QTextDocument *doc)
{
    QList<Line> out;
    for (QTextBlock b = doc->begin(); b.isValid(); b = b.next())
        for (int i = 0; b.layout() && i < b.layout()->lineCount(); ++i) {
            const QTextLine l = b.layout()->lineAt(i);
            Line n;
            const int from = b.position() + l.textStart(), to = from + l.textLength();
            n.rect = at(edit, from);
            QTextCursor c(b);
            if (const QTextTable *t = c.currentTable()) {
                n.cell = t->cellAt(c).firstPosition();
                n.column = t->cellAt(c).column();
            }
            for (c.setPosition(from); c.position() < to;) {
                const int was = c.position();
                c.select(QTextCursor::WordUnderCursor);
                const int a = c.selectionStart(), z = c.selectionEnd();
                const QString w = c.selectedText();
                QTextCursor first(doc);
                first.setPosition(std::min(a + 1, z));
                const QString link = first.charFormat().anchorHref();
                const qreal left = at(edit, a).x(), right = at(edit, z).x();
                if (a >= from && z < to + (i + 1 == b.layout()->lineCount()) && w.size() > 1 && w[0].isLetterOrNumber() && right > left
                    && (n.word < 0 || (n.link.isEmpty() && (!link.isEmpty() || left < l.naturalTextWidth() / 3)))) {
                    n.word = a;
                    n.text = w;
                    n.link = link;
                    n.x = (left + right) / 2;
                }
                c.clearSelection();
                c.setPosition(std::max(z, was));
                if (!c.movePosition(QTextCursor::NextCharacter))
                    break;
            }
            out << n;
        }
    return out;
}

void mouse(QQuickWindow *w, QEvent::Type t, QPointF p, quint64 time)
{
    const bool up = t == QEvent::MouseButtonRelease, move = t == QEvent::MouseMove;
    QMouseEvent e(t, p, p, w->mapToGlobal(p), move ? Qt::NoButton : Qt::LeftButton, up || move ? Qt::NoButton : Qt::LeftButton, Qt::NoModifier);
    e.setTimestamp(time);
    QCoreApplication::sendEvent(w, &e);
}

void startQt()
{
    static int argc = 1;
    static char name[] = "test";
    static char *argv[] = {name, nullptr};
    if (!qApp) {
        new QGuiApplication(argc, argv);
        setLook();
    }
}

} // namespace

rust::String rows_picked(rust::Str items, double zoom, bool with)
{
    startQt();
    QQmlEngine engine;
    if (auto *theme = engine.singletonInstance<QObject *>("LlmPanel", "Theme"))
        theme->setProperty("zoom", zoom);
    static quint64 time = 0;
    QString out;
    for (const QString &item : QString::fromUtf8(items.data(), qsizetype(items.size())).split(QChar(u'\0'))) {
        const QStringList part = item.split(QChar(1));
        QQmlComponent type(&engine);
        type.loadFromModule("LlmPanel", part.value(1));
        QObject *made = type.createWithInitialProperties(QJsonDocument::fromJson(part.value(2).toUtf8()).object().toVariantMap());
        auto *root = qobject_cast<QQuickItem *>(made);
        if (!root) {
            out += part[0] + QStringLiteral("\t0\t0\t1\tnot made: ") + type.errorString().simplified() + u'\n';
            delete made;
            continue;
        }
        QQuickWindow w;
        root->setParentItem(w.contentItem());
        root->setPosition(QPointF(20, 20));
        w.resize(int(root->width()) + 40, 900);
        w.show();
        QCoreApplication::processEvents();
        w.grabWindow();
        QList<QQuickItem *> all;
        edits(root, all);
        int tried = 0, wrong = 0;
        qreal height = 0;
        QString first;
        const auto miss = [&](const Line &l, qreal y, const QString &got) {
            ++wrong;
            if (first.isEmpty())
                first = QStringLiteral("%1 px under the top of \"%2\"'s letters (%3 px): %4").arg(y - l.rect.top(), 0, 'f', 1).arg(l.text).arg(l.rect.height(), 0, 'f', 1).arg(got);
        };
        for (QQuickItem *edit : all) {
            QTextDocument *doc = documentOf(edit);
            if (!with)
                edit->removeEventFilter(engine.singletonInstance<QObject *>("LlmPanel", "Tools"));
            const QList<Line> lines = linesOf(edit, doc);
            for (qsizetype i = 0; i < lines.size(); ++i) {
                const Line &l = lines[i];
                if (i > 0 && lines[i - 1].cell == l.cell && height == 0)
                    height = l.rect.top() - lines[i - 1].rect.top();
                if (l.word < 0)
                    continue;
                for (qreal y = std::floor(l.rect.top() - l.rect.height() / 2) + 0.5; y < l.rect.bottom() + l.rect.height() / 2; ++y) {
                    if (y < 0 || y >= edit->height())
                        continue;
                    const auto off = [y](const QRectF &r) { return y < r.top() ? r.top() - y : y >= r.bottom() ? y - r.bottom() : 0; };
                    // as near to another line of the same column: either is right
                    if (std::any_of(lines.begin(), lines.end(), [&](const Line &o) { return &o != &l && o.column == l.column && off(o.rect) < off(l.rect) + 0.6; }))
                        continue;
                    ++tried;
                    // each double click by itself: none is the third of a triple one
                    time += 5000;
                    const QPointF p = edit->mapToScene(QPointF(l.x, y));
                    for (const auto t : {QEvent::MouseButtonPress, QEvent::MouseButtonRelease, QEvent::MouseButtonPress, QEvent::MouseButtonDblClick, QEvent::MouseButtonRelease})
                        // (a click on a link would open it)
                        if (l.link.isEmpty())
                            mouse(&w, t, p, time += 10);
                    const QString got = edit->property("selectedText").toString();
                    if (l.link.isEmpty() && (got != l.text || edit->property("selectionStart").toInt() != l.word)) {
                        miss(l, y, u'"' + got + u'"');
                    } else if (!l.link.isEmpty()) {
                        mouse(&w, QEvent::MouseMove, QPointF(1, 1), time += 10);
                        mouse(&w, QEvent::MouseMove, p, time += 10);
                        QCoreApplication::processEvents();
                        if (edit->property("hoveredLink").toString() != l.link)
                            miss(l, y, QStringLiteral("no link"));
                    }
                }
            }
        }
        out += QStringLiteral("%1\t%2\t%3\t%4\t%5\n").arg(part[0]).arg(height, 0, 'f', 0).arg(tried).arg(wrong).arg(first);
        root->setParentItem(nullptr);
        delete root;
    }
    const QByteArray u = out.toUtf8();
    return rust::String(u.constData(), std::size_t(u.size()));
}

rust::String marks_left(rust::Str items)
{
    startQt();
    QString out;
    for (const QString &item : QString::fromUtf8(items.data(), qsizetype(items.size())).split(QChar(u'\0'))) {
        const QStringList part = item.split(QChar(1));
        QQmlEngine engine;
        const auto props = [&](int i) { return QJsonDocument::fromJson(part.value(i).toUtf8()).object().toVariantMap(); };
        QQuickWindow w;
        w.setColor(Qt::gray);
        w.resize(520, 700);
        w.show();
        const auto make = [&](const QVariantMap &with) {
            QQmlComponent type(&engine);
            type.loadFromModule("LlmPanel", part.value(1));
            auto *i = qobject_cast<QQuickItem *>(type.createWithInitialProperties(with));
            if (i)
                i->setParentItem(w.contentItem());
            return i;
        };
        const auto drawn = [&] {
            QCoreApplication::processEvents();
            return w.grabWindow();
        };
        QQuickItem *shown = make(props(2));
        if (!shown) {
            out += part[0] + QStringLiteral(": not made\n");
            continue;
        }
        drawn();
        QList<QQuickItem *> all;
        edits(shown, all);
        // some words, others beside them, then most of it
        const auto select = [&](int n) {
            for (QQuickItem *edit : all) {
                const int len = edit->property("length").toInt();
                QMetaObject::invokeMethod(edit, "select", Q_ARG(int, len * n / 7), Q_ARG(int, std::min(len, len * n / 7 + (n == 6 ? len : 9))));
            }
        };
        const auto clear = [&] {
            for (QQuickItem *edit : all)
                QMetaObject::invokeMethod(edit, "deselect");
        };
        const QImage plain = drawn();
        bool marked = false;
        int bad = 0;
        for (int n = 0; n < 7; ++n) {
            select(n);
            marked = marked || drawn() != plain;
            // (from one selection straight to the next, as a drag does)
            select((n + 3) % 7);
            drawn();
            clear();
            bad += drawn() != plain;
        }
        if (bad > 0 || !marked)
            out += QStringLiteral("%1: %2 of 7 selections left a mark%3\n").arg(part[0]).arg(bad).arg(marked ? QString() : QStringLiteral("; none was drawn"));
        if (part.size() > 3) {
            select(2);
            drawn();
            if (part.size() > 4)
                QMetaObject::invokeMethod(engine.singletonInstance<QObject *>("LlmPanel", "Theme"), "apply", Q_ARG(QString, part[4]));
            const QVariantMap later = props(3);
            for (auto it = later.begin(); it != later.end(); ++it)
                shown->setProperty(it.key().toUtf8().constData(), it.value());
            drawn();
            select(4);
            drawn();
            clear();
            const QImage after = drawn();
            delete shown;
            shown = make(later);
            if (after != drawn())
                out += part[0] + QStringLiteral(": a mark is left after it changed\n");
        }
        delete shown;
    }
    const QByteArray u = out.toUtf8();
    return rust::String(u.constData(), std::size_t(u.size()));
}

} // namespace lp
