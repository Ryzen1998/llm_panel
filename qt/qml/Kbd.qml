import QtQuick
import LlmPanel

// A key hint: "Ctrl K", "Y". Never the only way to learn a shortcut: tooltips and Settings > Shortcuts say it too.
Rectangle {
    id: k

    property string text
    // an icon in place of the words: "corner-down-left" for Enter
    property string iconName: ""
    property color fill: Theme.bg4
    property color ink: Theme.textMuted

    implicitWidth: Math.max(Math.round(16 * Theme.zoom), label.implicitWidth + 2 * Theme.space4)
    implicitHeight: Math.round(16 * Theme.zoom)
    radius: Theme.radiusXs
    color: fill

    Icon {
        anchors.centerIn: parent
        visible: k.iconName !== ""
        name: k.iconName
        size: Math.round(10 * Theme.zoom)
        stroke: 2
        color: k.ink
    }

    Text {
        id: label

        anchors.centerIn: parent
        visible: k.iconName === ""
        text: k.text
        color: k.ink
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.wordSpacing: -2 * Theme.zoom
    }
}
