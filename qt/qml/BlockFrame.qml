import QtQuick
import LlmPanel

// What every row of a message has: the centred column and, to its left, the avatar's column. A
// message's first block carries the hairline that parts it from the message before, the avatar and
// the head (who wrote it, and a reply's actions while the pointer is on the message); its last block
// carries the reply's footer (speed, stopped, what went wrong). Graphite has no bubbles: your
// messages and the model's are set the same way.
Item {
    id: frame

    required property int index
    required property bool first
    required property bool last
    required property bool streaming
    required property string footer
    // which message this row belongs to
    required property int msg
    property bool user: false
    // the model's name in the head
    property string who: Placeholders.modelShort
    // the pointer is on one of this message's rows (the list says so)
    property bool hot: false
    // the block's own height, and the room over and under it; `lastBelow` is what stays under it
    // when it is the message's last block (a paragraph's own room goes, a code block's stays)
    property real contentHeight: 0
    property int above: 0
    property int below: Theme.blockGap - 1
    property int lastBelow: 0
    default property alias content: slot.data
    readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, width - 2 * Theme.pagePadding))
    readonly property real gutter: Theme.avatar + Theme.space12
    readonly property real columnX: Math.round((width - columnWidth) / 2)
    readonly property real headTop: (index > 0 ? 1 : 0) + Theme.messageGap
    readonly property var foot: Prose.footer(footer)

    // the pointer came onto this row, or left it
    signal hover(bool inside)

    implicitHeight: slot.y + contentHeight + (footColumn.visible ? Theme.space6 + footColumn.height : 0) + (last ? Theme.messageGap - 1 + (footColumn.visible ? 0 : lastBelow) : below)

    HoverHandler {
        onHoveredChanged: frame.hover(hovered)
    }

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

    Text {
        visible: frame.first
        x: frame.columnX + frame.gutter
        y: frame.headTop
        height: Theme.avatar
        verticalAlignment: Text.AlignVCenter
        text: frame.user ? qsTr("You") : frame.who
        color: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        font.weight: Theme.weightStrong
    }

    // a reply's actions, there while the pointer is on the message
    Loader {
        active: frame.first && !frame.user && frame.hot && !frame.streaming
        x: frame.columnX + frame.columnWidth - width
        y: frame.headTop

        sourceComponent: Row {
            spacing: Theme.space2

            IconButton {
                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: "copy"
                text: qsTr("Copy")
                onClicked: Placeholders.todo(qsTr("Copying a whole reply"))
            }

            IconButton {
                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: "bookmark-plus"
                text: qsTr("Remember this")
                onClicked: Placeholders.todo(qsTr("Remember this"))
            }

            IconButton {
                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: "refresh-cw"
                text: qsTr("Try again")
                onClicked: Placeholders.todo(qsTr("Try again"))
            }
        }
    }

    Item {
        id: slot

        x: frame.columnX + frame.gutter
        y: (frame.first ? frame.headTop + Theme.avatar + Math.round(3 * Theme.zoom) : 0) + frame.above
        width: frame.columnWidth - frame.gutter
        height: frame.contentHeight
    }

    Column {
        id: footColumn

        visible: frame.last && frame.footer !== ""
        x: slot.x
        y: slot.y + frame.contentHeight + Theme.space6
        width: slot.width
        spacing: Theme.space6

        Text {
            visible: text !== ""
            text: [frame.foot.speed, frame.foot.stopped ? qsTr("stopped") : ""].filter(part => part !== "").join(" · ")
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        // what went wrong, under what failed: the first sentence, then the rest smaller
        Rectangle {
            id: errorRow

            readonly property int cut: frame.foot.error.indexOf(". ")
            readonly property string what: cut < 0 ? frame.foot.error : frame.foot.error.slice(0, cut + 1)
            readonly property string more: cut < 0 ? "" : frame.foot.error.slice(cut + 2)

            visible: frame.foot.error !== ""
            width: parent.width
            height: words.height + Math.round(15 * Theme.zoom)
            radius: Theme.radius
            color: Theme.badSoft
            border.color: Theme.badLine

            Icon {
                x: Math.round(12 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                name: "info"
                color: Theme.bad
            }

            Column {
                id: words

                // 18 px lines; a fixed line starts at its top, so the words sit a pixel (two for
                // the small ones) lower than the slot
                x: Math.round(35 * Theme.zoom)
                y: Math.round(9 * Theme.zoom)
                width: retry.x - x - Theme.space10
                spacing: 2

                Text {
                    width: parent.width
                    wrapMode: Text.Wrap
                    lineHeight: Math.round(18 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                    text: errorRow.what
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Text {
                    visible: text !== ""
                    width: parent.width
                    wrapMode: Text.Wrap
                    lineHeight: Math.round(18 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                    text: errorRow.more
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }

            PushButton {
                id: retry

                anchors.right: parent.right
                anchors.rightMargin: Math.round(9 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                iconName: "refresh-cw"
                text: qsTr("Try again")
                onClicked: Placeholders.todo(qsTr("Try again"))
            }
        }
    }
}
