import QtQuick
import LlmPanel

// A count on a tab or in a title: "4". tone: "" | "accent" | "warn" | "ok" | "bad".
Rectangle {
    id: pill

    property string text
    property string tone: ""

    implicitHeight: Math.round(15 * Theme.zoom)
    implicitWidth: Math.max(implicitHeight, label.implicitWidth + 2 * Math.round(5 * Theme.zoom))
    radius: height / 2
    color: tone === "accent" ? Theme.accentSoft : tone === "warn" ? Theme.warnSoft : tone === "ok" ? Theme.okSoft : tone === "bad" ? Theme.badSoft : Theme.bg4

    Text {
        id: label

        anchors.centerIn: parent
        text: pill.text
        color: pill.tone === "accent" ? Theme.accent : pill.tone === "warn" ? Theme.warn : pill.tone === "ok" ? Theme.ok : pill.tone === "bad" ? Theme.bad : Theme.textDim
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
    }
}
