import QtQuick
import LlmPanel

// A message the user wrote, as written. No bubble: it reads like the reply under it.
BlockFrame {
    id: b

    required property string html

    user: true

    TextEdit {
        width: parent.width
        readOnly: true
        selectByMouse: true
        textFormat: TextEdit.RichText
        wrapMode: TextEdit.Wrap
        color: Theme.textProse
        selectionColor: Theme.selection
        selectedTextColor: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeProse
        text: b.html
    }
}
