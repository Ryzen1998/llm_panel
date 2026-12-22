import QtQuick
import LlmPanel

// A banner under a pane's tool row, full width, until its cause is gone: amber asks for care (the
// page wants to open a link), "info" informs, "bad" reports what failed. At most one button
// (`buttons`, with a ghost Dismiss beside it if need be); `closable` puts a cross at the end. In a
// narrow pane the button goes under the words.
// `text` is rich text: build it with AppText.js (esc, mono), never from outside strings as they are.
Rectangle {
    id: n

    property string tone: ""
    property string iconName: tone === "bad" ? "circle-alert" : "info"
    property string text
    property bool closable: false
    property alias buttons: buttonRow.data
    // the button under the words, which would have less than 220 px beside it
    readonly property bool stacked: buttonRow.width > 0 && width - buttonRow.width - (closable ? close.width : 0) < Math.round(290 * Theme.zoom)
    readonly property color ink: tone === "bad" ? Theme.bad : tone === "info" ? Theme.textDim : Theme.warn

    signal closed

    implicitHeight: (stacked ? label.implicitHeight + Theme.space6 + buttonRow.height : Math.max(label.implicitHeight, buttonRow.implicitHeight - Theme.space6)) + 2 * Math.round(7 * Theme.zoom) + 1
    color: tone === "bad" ? Theme.badWash : tone === "info" ? Theme.bg2 : Theme.warnWash

    Icon {
        x: Theme.space12
        y: Math.round(7 * Theme.zoom) + Theme.space2
        name: n.iconName
        size: Math.round(13 * Theme.zoom)
        color: n.tone === "info" ? Theme.accent : n.ink
    }

    Text {
        id: label

        x: Theme.space12 + Math.round(13 * Theme.zoom) + Theme.space8
        y: Math.round(7 * Theme.zoom)
        width: (!n.stacked && buttonRow.width > 0 ? buttonRow.x : n.closable ? close.x : n.width) - x - Theme.space10
        text: n.text
        textFormat: Text.RichText
        wrapMode: Text.Wrap
        color: n.ink
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
        lineHeight: Math.round(17 * Theme.zoom)
        lineHeightMode: Text.FixedHeight
    }

    Row {
        id: buttonRow

        x: n.stacked ? label.x : (n.closable ? close.x - Theme.space4 : n.width - Theme.space10) - width
        y: n.stacked ? label.y + label.implicitHeight + Theme.space6 : Theme.space4
        spacing: Theme.space6
    }

    IconButton {
        id: close

        visible: n.closable
        anchors.right: parent.right
        anchors.rightMargin: Theme.space8
        y: Theme.space4
        size: "sm"
        iconName: "x"
        text: qsTr("Dismiss")
        onClicked: n.closed()
    }

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }
}
