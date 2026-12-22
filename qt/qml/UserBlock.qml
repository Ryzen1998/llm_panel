import QtQuick
import LlmPanel

// A message the user wrote, as written (a code block in it is a CodeBlock). No bubble: it reads
// like the reply under it.
BlockFrame {
    id: b

    required property string html

    user: true
    contentHeight: html === "" ? 0 : body.implicitHeight

    ProseText {
        id: body

        visible: b.html !== ""
        width: parent.width
        plain: true
        html: b.html
    }
}
