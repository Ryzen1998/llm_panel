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

            DiffLine {
                width: col.width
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
