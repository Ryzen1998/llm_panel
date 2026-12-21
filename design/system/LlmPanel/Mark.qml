import QtQuick
import LlmPanel

// LLM Panel's mark: a prompt on an accent square. 18 px in the title bar, 36 px on an empty screen.
// `dim`: the window isn't the active one.
Rectangle {
    id: m

    property real size: Math.round(18 * Theme.zoom)
    property bool dim: false

    implicitWidth: size
    implicitHeight: size
    radius: size * 5 / 18
    color: dim ? Theme.bg5 : Theme.accent

    Icon {
        anchors.centerIn: parent
        name: "mark"
        size: Math.round(m.size * 11 / 18)
        stroke: 4
        color: m.dim ? Theme.textDim : Theme.textOnAccent
    }
}
