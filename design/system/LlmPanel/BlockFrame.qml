import QtQuick
import LlmPanel

// What every row of a message has: the centred column and, to its left, the avatar's column. A
// message's first block carries the hairline that parts it from the message before, the avatar and
// the head (who, and when); its last block carries the reply's footer (speed, stopped, error).
// Graphite has no bubbles: your messages and the model's are set the same way.
Item {
    id: frame

    required property int index
    required property bool first
    required property bool last
    required property bool streaming
    required property string footer
    property bool user: false
    // the model's name in the head, and the time ("14:02") once the list has a role for it
    property string who: "Qwen4"
    property string time: ""
    default property alias content: slot.data
    readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, width - 2 * Theme.pagePadding))
    readonly property real gutter: Theme.avatar + Theme.space12
    readonly property real columnX: Math.round((width - columnWidth) / 2)
    readonly property real headTop: (index > 0 ? 1 : 0) + Theme.messageGap

    implicitHeight: slot.y + slot.implicitHeight + (foot.visible ? foot.height + Theme.space6 : 0) + (last ? Theme.messageGap - 1 : Theme.blockGap)

    Rectangle {
        visible: frame.first && frame.index > 0
        x: frame.columnX
        width: frame.columnWidth
        height: 1
        color: Theme.line
    }

    Rectangle {
        visible: frame.first
        x: frame.columnX
        y: frame.headTop
        width: Theme.avatar
        height: Theme.avatar
        radius: Theme.radius
        color: frame.user ? Theme.bg4 : Theme.accentSoft

        Icon {
            anchors.centerIn: parent
            name: frame.user ? "user" : "sparkles"
            size: Math.round(13 * Theme.zoom)
            color: frame.user ? Theme.textDim : Theme.accent
        }
    }

    Row {
        visible: frame.first
        x: frame.columnX + frame.gutter
        y: frame.headTop
        height: Theme.avatar
        spacing: Math.round(9 * Theme.zoom)

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: frame.user ? qsTr("You") : frame.who
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            visible: frame.time !== ""
            text: frame.time
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }
    }

    Item {
        id: slot

        x: frame.columnX + frame.gutter
        y: frame.first ? frame.headTop + Theme.avatar + Math.round(3 * Theme.zoom) : 0
        width: frame.columnWidth - frame.gutter
        implicitHeight: childrenRect.height
    }

    Text {
        id: foot

        visible: frame.last && frame.footer !== ""
        x: slot.x
        y: slot.y + slot.implicitHeight + Theme.space6
        text: frame.footer
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
    }
}
