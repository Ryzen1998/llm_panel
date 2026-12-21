import QtQuick
import LlmPanel

// The 2 px ring around whatever has keyboard focus. A child of the thing it rings; `gap` leaves a
// line of the background between the two (filled buttons, the switch).
Rectangle {
    property real gap: 0
    property real corner: Theme.radiusSm
    property color tone: Theme.focusRing

    anchors.fill: parent
    anchors.margins: -(gap + Theme.focusWidth)
    radius: corner + gap + Theme.focusWidth
    color: "transparent"
    border.width: Theme.focusWidth
    border.color: tone
}
