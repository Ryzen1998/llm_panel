#pragma once
// Rich text that grows: a code block that streams gets its new lines, not its whole text again.
#include <QString>
#include <cstdint>
#include "rust/cxx.h"

class QTextDocument;

namespace lp {
// Puts `html` into `doc`, as QTextDocument::setHtml does. When the document shows the same code
// (`<pre>`, a block a line) with fewer lines, only the lines from the first that differs on are
// made and laid out. What comes out is the same either way.
void showRich(QTextDocument *doc, const QString &html);

// The same words in other colours take them in place: a selection and the reader's place stay.
// Tests: one document is shown each text in turn (`texts`, apart by U+0000) and compared with one
// that was given it whole. How they differ ("" if they don't), and how many texts were added to
// the document or recoloured rather than set.
rust::String compare_grown(rust::Str texts, std::int32_t &grown, std::int32_t &recoloured);
}
