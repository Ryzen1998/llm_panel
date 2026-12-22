#pragma once
// Which line of a text the pointer means.
//
// A line of a fixed height (the design's 22 px, Prose.lines) is taller than its letters. Qt's hit test
// knows only the letters' own rectangle: a point in the few pixels between two lines counts as the
// upper line's end, wherever along it the pointer is, so a double click there took the lower line's
// first word, and a link there didn't open.
#include <QPointF>
#include <QString>
#include "rust/cxx.h"

class QEvent;
class QObject;
class QTextDocument;

namespace lp {
// `p` (in the document), moved up or down into the nearest line if it's between two of them, or just
// over the first or under the last. Anywhere else it stays as it is.
QPointF aimed(QTextDocument *doc, QPointF p);

// For an event filter on a TextEdit: gives it a pointer event where `aimed` says. False: nothing was
// done, the event goes its way.
bool aimEvent(QObject *edit, QEvent *event);

// Tests: double-clicks a word of each line of each text at every row of pixels nearest to that line,
// and moves the pointer there over links. `items`, apart by U+0000: name, U+0001, a type of the QML
// module, U+0001, its properties as JSON. `with` off takes the filter away. A line each: the name, the
// lines' height, how many rows were tried, how many took another word, and the first of those.
rust::String rows_picked(rust::Str items, double zoom, bool with);
}
