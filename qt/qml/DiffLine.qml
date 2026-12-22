import QtQuick
import LlmPanel

// A line of a diff: its old and new numbers and its words, on green when added, on red when removed,
// or a hunk's line. CodeDiff stacks them, CodeCompare lists them.
Rectangle {
    id: line

    // {k, o, n, t}: k is "h" (a hunk), "c", "a" or "d"
    required property var modelData
    readonly property string k: modelData.k
    readonly property real numWidth: Math.round(34 * Theme.zoom)
    // how far the list is scrolled sideways: the numbers stay in view, on `ground`
    property real shift: 0
    property bool pinned: false
    property color ground: Theme.inset

    height: Math.round(19 * Theme.zoom)
    color: k === "a" ? Theme.okSoft : k === "d" ? Theme.badSoft : k === "h" ? Theme.bg2 : "transparent"

    Text {
        x: line.k === "h" ? Theme.space8 + line.shift : 2 * line.numWidth + Theme.space6
        width: parent.width - x - Theme.space8
        anchors.verticalCenter: parent.verticalCenter
        elide: Text.ElideRight
        textFormat: Text.PlainText
        text: (line.k === "a" ? "+ " : line.k === "d" ? "− " : line.k === "h" ? "" : "  ") + line.modelData.t
        color: line.k === "h" ? Theme.textMuted : line.k === "a" ? Theme.ok : line.k === "d" ? Theme.bad : Theme.textCode
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
    }

    Item {
        visible: line.k !== "h"
        x: line.shift
        width: 2 * line.numWidth + Theme.space4
        height: parent.height

        Rectangle {
            visible: line.pinned && line.shift > 0
            anchors.fill: parent
            color: Qt.tint(line.ground, line.color)
        }

        Text {
            width: line.numWidth
            anchors.verticalCenter: parent.verticalCenter
            horizontalAlignment: Text.AlignRight
            text: line.modelData.o >= 0 ? line.modelData.o : ""
            color: Theme.textFaint
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }

        Text {
            x: line.numWidth
            width: line.numWidth
            anchors.verticalCenter: parent.verticalCenter
            horizontalAlignment: Text.AlignRight
            text: line.modelData.n >= 0 ? line.modelData.n : ""
            color: Theme.textFaint
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }

        Rectangle {
            visible: line.k === "a" || line.k === "d"
            width: 2
            height: parent.height
            color: line.k === "a" ? Theme.ok : Theme.bad
        }
    }
}
