import QtQuick
import LlmPanel

// A thin bar, `frac` of it full.
Rectangle {
    id: line

    property real frac: 0
    property bool bad: false

    implicitHeight: Math.round(3 * Theme.zoom)
    radius: height / 2
    color: Theme.bg4
    Accessible.role: Accessible.ProgressBar
    Accessible.name: Math.round(frac * 100) + " %"

    Rectangle {
        width: Math.max(0, Math.min(1, line.frac)) * parent.width
        height: parent.height
        radius: height / 2
        color: line.bad ? Theme.bad : Theme.accent
    }
}
