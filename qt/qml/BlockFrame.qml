import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// What every row of a message has: the centred column, the speaker over a reply's first block,
// the reply's footer (speed, stopped, error) under its last, and the gap after it.
Item {
    id: frame

    required property int index
    required property bool first
    required property bool last
    required property bool streaming
    required property string footer
    property bool user: false
    default property alias content: slot.data
    readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, width - 2 * Theme.pagePadding))

    implicitHeight: col.implicitHeight + (last ? Theme.messageGap : Theme.blockGap)

    Column {
        id: col

        x: Math.round((frame.width - frame.columnWidth) / 2)
        width: frame.columnWidth
        spacing: 6

        Label {
            visible: frame.first && !frame.user
            text: qsTr("Assistant")
            color: Theme.textDim
            font.pixelSize: Theme.fontSizeSmall
            font.weight: Font.DemiBold
        }

        Item {
            id: slot

            width: parent.width
            implicitHeight: childrenRect.height
        }

        Label {
            visible: frame.last && frame.footer !== ""
            text: frame.footer
            color: Theme.textDim
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
