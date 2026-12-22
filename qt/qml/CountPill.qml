import QtQuick
import LlmPanel

// A count on a tab or in a title: "4". tone: "" | "accent" | "warn" | "ok" | "bad".
Rectangle {
    id: pill

    property string text
    property string tone: ""
    property color ink: tone === "accent" ? Theme.accent : tone === "warn" ? Theme.warn : tone === "ok" ? Theme.ok : tone === "bad" ? Theme.bad : Theme.textDim

    implicitHeight: Math.round(15 * Theme.zoom)
    implicitWidth: Math.max(implicitHeight, label.implicitWidth + 2 * Math.round(5 * Theme.zoom))
    radius: height / 2
    color: tone === "accent" ? Theme.accentSoft : tone === "warn" ? Theme.warnSoft : tone === "ok" ? Theme.okSoft : tone === "bad" ? Theme.badSoft : Theme.bg4

    Text {
        id: label

        anchors.centerIn: parent
        text: pill.text
        color: pill.ink
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
    }
}
