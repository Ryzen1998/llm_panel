import QtQuick
import LlmPanel

// A reply's text: one block of its Markdown (ProseText).
BlockFrame {
    id: b

    required property string html

    contentHeight: body.implicitHeight
    above: b.first ? 0 : body.above
    below: body.below
    lastBelow: body.lastBelow

    ProseText {
        id: body

        width: parent.width
        html: b.html
        // the caret shows where the next word will come
        writing: b.streaming && b.last
    }
}
