import QtQuick
import QtQuick.Effects
import LlmPanel

// A short message over the chat, gone by itself after a few seconds.
Item {
    id: toast

    property string text
    // what went wrong: drawn in the error colours
    property bool error: false

    function show(words: string, bad = false) {
        text = words;
        error = bad;
        visible = true;
        timer.restart();
    }

    visible: false
    implicitWidth: Math.min(Math.round(520 * Theme.zoom), label.implicitWidth + 2 * (Theme.space12 + 1))
    implicitHeight: Math.max(Math.round(36 * Theme.zoom), label.height + 2 * Theme.space6)

    RectangularShadow {
        anchors.fill: parent
        radius: Theme.radiusLg
        offset.y: Theme.shadowPopupY * Theme.zoom
        blur: Theme.shadowPopupBlur * Theme.zoom
        color: Theme.shadowPopupColor
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusLg
        color: toast.error ? Qt.tint(Theme.bg3, Theme.badSoft) : Theme.bg3
        border.color: toast.error ? Theme.badLine : Theme.bg5
    }

    Text {
        id: label

        x: Theme.space12 + 1
        anchors.verticalCenter: parent.verticalCenter
        width: toast.width - 2 * (Theme.space12 + 1)
        wrapMode: Text.Wrap
        text: toast.text
        color: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
    }

    Timer {
        id: timer

        interval: 4000
        onTriggered: toast.visible = false
    }
}
