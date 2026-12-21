pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// How full something is, in cells: RAM and video memory (12 cells), the context (10). Always beside
// its number. tone: "" (fine) | "warn" (getting tight) | "bad" (about to fail).
Item {
    id: m

    // 0 to 1
    property real value: 0
    property int cells: 12
    property string tone: ""
    readonly property int lit: value <= 0 ? 0 : Math.max(1, Math.round(Math.min(1, value) * cells))
    readonly property color ink: tone === "warn" ? Theme.warn : tone === "bad" ? Theme.bad : Theme.textDim

    implicitWidth: Math.round(cells * 7 * Theme.zoom)
    implicitHeight: Math.round(5 * Theme.zoom)

    Row {
        spacing: 2

        Repeater {
            model: m.cells

            delegate: Rectangle {
                required property int index

                width: (m.width - (m.cells - 1) * 2) / m.cells
                height: m.height
                radius: 1
                color: index < m.lit ? m.ink : Theme.bg4
            }
        }
    }
}
