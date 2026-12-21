import QtQuick
import LlmPanel

// A reply's text: Markdown made into rich text by the Rust side. Links open in the browser only
// on a click (and only http, https and mailto).
BlockFrame {
    id: b

    required property string html

    TextEdit {
        width: parent.width
        readOnly: true
        selectByMouse: true
        textFormat: TextEdit.RichText
        wrapMode: TextEdit.Wrap
        color: Theme.text
        selectionColor: Theme.selection
        selectedTextColor: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        text: b.html !== "" ? b.html : b.streaming ? "<span style=\"color:" + Theme.textDim + "\">…</span>" : ""
        onLinkActivated: link => Backend.openLink(link)

        HoverHandler {
            cursorShape: parent.hoveredLink !== "" ? Qt.PointingHandCursor : Qt.IBeamCursor
        }
    }
}
