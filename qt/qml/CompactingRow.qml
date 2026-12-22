import QtQuick
import LlmPanel

// At the foot of a transcript (Chat's and Code's) while its older messages are being summed up:
// a spinner and the words, under the messages' own column. No height while nothing runs.
Item {
    id: root

    property bool on: false
    property string words: ""

    height: on ? Theme.blockGap + Theme.lineHeightCode : 0
    visible: on

    Row {
        readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, parent.width - 2 * Theme.pagePadding))

        x: Math.round((parent.width - columnWidth) / 2) + Theme.avatar + Theme.space12
        y: Theme.blockGap
        height: Theme.lineHeightCode
        spacing: Theme.space8

        Spinner {
            anchors.verticalCenter: parent.verticalCenter
            running: root.on && root.visible
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, parent.columnWidth - Theme.avatar - Theme.space12 - Theme.iconSm - Theme.space8)
            elide: Text.ElideRight
            text: root.words
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
