import QtQuick
import QtQuick.Effects
import LlmPanel

// The state of something that runs: the model server, an MCP server. tone: "" (stopped) | "ok" | "busy" | "bad" | "accent".
Item {
    id: d

    property string tone: ""
    readonly property color ink: tone === "ok" ? Theme.ok : tone === "busy" ? Theme.warn : tone === "bad" ? Theme.bad : tone === "accent" ? Theme.accent : Theme.textFaint

    implicitWidth: Math.round(7 * Theme.zoom)
    implicitHeight: implicitWidth

    RectangularShadow {
        anchors.fill: dot
        visible: d.tone !== ""
        radius: dot.radius
        blur: 6 * Theme.zoom
        color: Theme.tint(d.ink, 0.7)
    }

    Rectangle {
        id: dot

        anchors.fill: parent
        radius: width / 2
        color: d.ink
    }
}
