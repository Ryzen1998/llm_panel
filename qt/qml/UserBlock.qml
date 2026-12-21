import QtQuick
import LlmPanel

// A message the user wrote, as written, in a bubble on the right.
BlockFrame {
    id: b

    required property string html

    user: true

    Rectangle {
        readonly property real maxText: b.columnWidth * 0.8 - 28

        anchors.right: parent.right
        width: Math.min(maxText, t.implicitWidth) + 28
        height: t.height + 20
        radius: 14
        color: Theme.userBubble

        TextEdit {
            id: t

            x: 14
            y: 10
            width: Math.min(parent.maxText, implicitWidth)
            readOnly: true
            selectByMouse: true
            textFormat: TextEdit.RichText
            wrapMode: TextEdit.Wrap
            color: Theme.text
            selectionColor: Theme.selection
            selectedTextColor: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            text: b.html
        }
    }
}
