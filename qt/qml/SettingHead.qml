import QtQuick
import LlmPanel

// A section's heading on a Settings page: its name, a few words after it in mono, and controls at
// the right (a segmented control, a button), over a strong line. The first of a page sits at its
// top; the others leave 15 px over them.
Item {
    id: head

    property string title
    property string caption
    property bool first: false
    default property alias controls: box.data
    readonly property int gap: first ? 0 : Math.round(15 * Theme.zoom)

    width: parent ? parent.width : 0
    implicitHeight: gap + Math.round(36 * Theme.zoom)

    Row {
        y: head.gap + Math.round((head.height - head.gap - 1 - height) / 2)
        spacing: Theme.space12

        Text {
            id: name

            anchors.verticalCenter: parent.verticalCenter
            text: head.title
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeTitle
            font.weight: Theme.weightStrong
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: 1
            visible: text !== ""
            text: head.caption
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }
    }

    Row {
        id: box

        anchors.right: parent.right
        y: head.gap + Math.round((head.height - head.gap - 1 - height) / 2)
        spacing: Theme.space8
    }

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.lineStrong
    }
}
