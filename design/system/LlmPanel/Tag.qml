import QtQuick
import LlmPanel

// A small caps label on a tint: "14 TOOLS", "TERMINAL". tone: "" | "ok" | "warn" | "bad" | "accent".
Rectangle {
    id: t

    property string text
    property string tone: ""
    readonly property color ink: tone === "ok" ? Theme.ok : tone === "warn" ? Theme.warn : tone === "bad" ? Theme.bad : tone === "accent" ? Theme.accent : Theme.textMuted

    implicitWidth: label.implicitWidth + 2 * Math.round(5 * Theme.zoom)
    implicitHeight: Math.round(15 * Theme.zoom)
    radius: Theme.radiusXs
    color: tone === "ok" ? Theme.okSoft : tone === "warn" ? Theme.warnSoft : tone === "bad" ? Theme.badSoft : tone === "accent" ? Theme.accentSoft : Theme.bg4

    Text {
        id: label

        anchors.centerIn: parent
        text: t.text
        color: t.ink
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: 0.6 * Theme.zoom
        font.wordSpacing: -2 * Theme.zoom
    }
}
