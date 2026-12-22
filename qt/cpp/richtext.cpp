#include "richtext.h"

#include <QGuiApplication>
#include <QStringList>
#include <QTextBlock>
#include <QTextCursor>
#include <QTextDocument>
#include <algorithm>

namespace {

// What a document shows, kept with it.
class Shown : public QObject
{
public:
    using QObject::QObject;
    QString html;
    int grown = 0;
    int recoloured = 0;
};

Shown *shownOf(QTextDocument *doc)
{
    for (QObject *o : doc->children())
        if (auto *s = dynamic_cast<Shown *>(o))
            return s;
    return new Shown(doc);
}

// Where the code starts in "<style>…</style><pre …>…</pre>"; -1 for any other text.
qsizetype codeStart(const QString &html)
{
    const qsizetype pre = html.indexOf(QLatin1String("<pre"));
    if (pre < 0 || !html.endsWith(QLatin1String("</pre>")) || !(pre == 0 || html.startsWith(QLatin1String("<style>"))))
        return -1;
    const qsizetype end = html.indexOf(u'>', pre);
    return end < 0 ? -1 : end + 1;
}

// The document's lines from the first that differs on, made again. False: nothing was done.
bool grow(QTextDocument *doc, const QString &was, const QString &html)
{
    const qsizetype start = codeStart(html);
    if (start < 0 || start != codeStart(was))
        return false;
    const qsizetype n = std::min(was.size(), html.size());
    const qsizetype same = std::mismatch(was.constData(), was.constData() + n, html.constData()).first - was.constData();
    // the start of the last line both have, outside of any tag: a line's end is in its last span
    const auto lines = [](const QString &s, qsizetype from, qsizetype to) { return int(std::count(s.constData() + from, s.constData() + to, u'\n')); };
    const int blocks = doc->blockCount();
    qsizetype cut = same;
    int kept = 0;
    do {
        const qsizetype nl = cut > start ? html.lastIndexOf(u'\n', cut - 1) : -1;
        if (nl < start)
            return false;
        cut = nl + 1;
        if (QStringView(html).sliced(cut).startsWith(QLatin1String("</span>")))
            cut += 7;
        kept = lines(html, start, cut);
        // (a line end right after <pre> isn't read as one, and the empty lines at a text's end
        // have formats of their own until words follow)
        if (cut <= same && html[cut] != u'\n' && kept < blocks && doc->findBlockByNumber(kept).length() > 1)
            break;
        cut = nl;
    } while (true);
    if (kept < 1 || blocks != kept + lines(was, cut, was.size()) + 1)
        return false;

    QTextDocument tail;
    tail.setUndoRedoEnabled(false);
    tail.setDefaultFont(doc->defaultFont());
    tail.setHtml(html.left(start) + QStringView(html).sliced(cut));
    if (tail.blockCount() != lines(html, cut, html.size()) + 1)
        return false;

    // the first line made again is a block already, begun by the line end before it: its formats stay
    const QTextBlock first = doc->findBlockByNumber(kept);
    const QTextBlockFormat firstFormat = first.blockFormat();
    const QTextCharFormat firstChar = first.charFormat();
    QTextCursor c(first);
    c.beginEditBlock();
    c.movePosition(QTextCursor::End, QTextCursor::KeepAnchor);
    c.removeSelectedText();
    for (QTextBlock b = tail.begin(); b.isValid(); b = b.next()) {
        if (b == tail.begin()) {
            c.setBlockFormat(firstFormat);
            c.setBlockCharFormat(firstChar);
        } else {
            c.insertBlock(b.blockFormat(), b.charFormat());
        }
        for (auto it = b.begin(); !it.atEnd(); ++it)
            c.insertText(it.fragment().text(), it.fragment().charFormat());
    }
    c.endEditBlock();
    return true;
}

// Whether two rich texts differ in nothing but colours ("#rrggbb" in a tag or a style sheet).
bool onlyColours(const QString &a, const QString &b)
{
    if (a.size() != b.size())
        return false;
    const QChar *p = a.constData(), *q = b.constData();
    const qsizetype n = a.size();
    bool tag = false;
    for (qsizetype i = 0; i < n; ++i) {
        const QChar c = p[i];
        if (c != q[i])
            return false;
        // (a "<" or ">" of the words is written "&lt;", "&gt;"; a style sheet is between two tags)
        if (c == u'<')
            tag = true;
        else if (c == u'>')
            tag = QStringView(a).first(i).endsWith(QLatin1String("<style"));
        else if (c == u'#' && tag && i + 6 < n)
            i += 6;
    }
    return true;
}

// The same words in other colours: each piece takes its new format where it stands, so a selection
// stays, and what is on the screen keeps its place. False: nothing was done.
bool recolour(QTextDocument *doc, const QString &html)
{
    QTextDocument to;
    to.setUndoRedoEnabled(false);
    to.setDefaultFont(doc->defaultFont());
    to.setHtml(html);
    if (to.blockCount() != doc->blockCount() || to.characterCount() != doc->characterCount())
        return false;
    QTextCursor c(doc);
    c.beginEditBlock();
    for (QTextBlock b = to.begin(), mine = doc->begin(); b.isValid() && mine.isValid(); b = b.next(), mine = mine.next()) {
        c.setPosition(mine.position());
        if (mine.charFormat() != b.charFormat())
            c.setBlockCharFormat(b.charFormat());
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            c.setPosition(f.position());
            c.setPosition(f.position() + f.length(), QTextCursor::KeepAnchor);
            c.setCharFormat(f.charFormat());
        }
    }
    c.endEditBlock();
    return true;
}

// Every block's text and formats, as one says them.
QStringList described(const QTextDocument &doc)
{
    const auto format = [](const QTextFormat &f) {
        QStringList l;
        const auto p = f.properties();
        for (auto it = p.begin(); it != p.end(); ++it) {
            QString v;
            QDebug(&v) << it.value();
            l << QString::number(it.key(), 16) + u'=' + v.trimmed();
        }
        return l.join(u' ');
    };
    QStringList out;
    for (QTextBlock b = doc.begin(); b.isValid(); b = b.next()) {
        out << QStringLiteral("block [%1] char [%2]").arg(format(b.blockFormat()), format(b.charFormat()));
        for (auto it = b.begin(); !it.atEnd(); ++it)
            out << QStringLiteral("  %1 [%2]").arg(it.fragment().text(), format(it.fragment().charFormat()));
    }
    return out;
}

} // namespace

namespace lp {

void showRich(QTextDocument *doc, const QString &html)
{
    Shown *shown = shownOf(doc);
    if (shown->html == html)
        return;
    if (!shown->html.isEmpty() && grow(doc, shown->html, html))
        ++shown->grown;
    else if (!shown->html.isEmpty() && onlyColours(shown->html, html) && recolour(doc, html))
        ++shown->recoloured;
    else
        doc->setHtml(html);
    shown->html = html;
}

rust::String compare_grown(rust::Str texts, std::int32_t &grown, std::int32_t &recoloured)
{
    static int argc = 1;
    static char name[] = "test";
    static char *argv[] = {name, nullptr};
    if (!qApp)
        new QGuiApplication(argc, argv);
    QTextDocument doc;
    QString why;
    for (const QString &t : QString::fromUtf8(texts.data(), qsizetype(texts.size())).split(QChar(u'\0'))) {
        showRich(&doc, t);
        doc.documentLayout();
        QTextDocument whole;
        whole.setHtml(t);
        const QStringList a = described(doc), b = described(whole);
        if (a != b) {
            const auto at = std::mismatch(a.begin(), a.end(), b.begin(), b.end());
            why = QStringLiteral("line %1: grown %2\nwhole %3\nof %4").arg(at.first - a.begin()).arg(at.first == a.end() ? QString() : *at.first, at.second == b.end() ? QString() : *at.second, t);
            break;
        }
        // (lines apart in height would lie elsewhere)
        if (doc.size() != whole.size()) {
            why = QStringLiteral("size %1 x %2, whole %3 x %4").arg(doc.size().width()).arg(doc.size().height()).arg(whole.size().width()).arg(whole.size().height());
            break;
        }
    }
    grown = shownOf(&doc)->grown;
    recoloured = shownOf(&doc)->recoloured;
    const QByteArray u = why.toUtf8();
    return rust::String(u.constData(), std::size_t(u.size()));
}

} // namespace lp
