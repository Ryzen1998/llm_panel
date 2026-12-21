pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// A diff as the Code screen shows it: the hunk lines, then each line with its old and new numbers,
// added lines on green, removed ones on red. `diff` is the Code thread's JSON: {lines: [{k, o, n,
// t}], added, removed, created, more}; k is "h" (a hunk), "c", "a" or "d".
Rectangle {
    id: d

    property var diff: null
    // the lines a row may show before "show all"
    property bool framed: true
    readonly property var lines: diff && diff.lines ? diff.lines : []
    readonly property real numWidth: Math.round(34 * Theme.zoom)

    signal showAll

    implicitHeight: col.implicitHeight
    color: framed ? Theme.inset : "transparent"
    radius: framed ? Theme.radiusSm : 0
    border.color: framed ? Theme.line : "transparent"
    clip: true

    Column {
        id: col

        width: parent.width

        Repeater {
            model: d.lines

            Rectangle {
                id: line

                required property var modelData
                readonly property string k: modelData.k

                width: col.width
                height: Math.round(19 * Theme.zoom)
                color: k === "a" ? Theme.okSoft : k === "d" ? Theme.badSoft : k === "h" ? Theme.bg2 : "transparent"

                Rectangle {
                    visible: line.k === "a" || line.k === "d"
                    width: 2
                    height: parent.height
                    color: line.k === "a" ? Theme.ok : Theme.bad
                }

                Text {
                    visible: line.k !== "h"
                    x: 0
                    width: d.numWidth
                    anchors.verticalCenter: parent.verticalCenter
                    horizontalAlignment: Text.AlignRight
                    text: line.modelData.o >= 0 ? line.modelData.o : ""
                    color: Theme.textFaint
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Text {
                    visible: line.k !== "h"
                    x: d.numWidth
                    width: d.numWidth
                    anchors.verticalCenter: parent.verticalCenter
                    horizontalAlignment: Text.AlignRight
                    text: line.modelData.n >= 0 ? line.modelData.n : ""
                    color: Theme.textFaint
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Text {
                    x: line.k === "h" ? Theme.space8 : 2 * d.numWidth + Theme.space6
                    width: parent.width - x - Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: (line.k === "a" ? "+ " : line.k === "d" ? "− " : line.k === "h" ? "" : "  ") + line.modelData.t
                    color: line.k === "h" ? Theme.textMuted : line.k === "a" ? Theme.ok : line.k === "d" ? Theme.bad : Theme.textCode
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }
        }

        Text {
            visible: d.diff !== null && d.diff.more > 0
            x: Theme.space8
            height: Math.round(22 * Theme.zoom)
            verticalAlignment: Text.AlignVCenter
            text: qsTr("%1 more lines · show all").arg(d.diff ? d.diff.more : 0)
            color: more.containsMouse ? Theme.accentHover : Theme.accent
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall

            MouseArea {
                id: more

                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: d.showAll()
            }
        }
    }
}
