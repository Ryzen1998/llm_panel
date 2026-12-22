import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A switch: something is on or off, and it takes effect at once.
AbstractButton {
    id: s

    checkable: true
    implicitWidth: Math.round(26 * Theme.zoom)
    implicitHeight: Math.round(14 * Theme.zoom)
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    opacity: enabled ? 1 : 0.45

    background: Rectangle {
        radius: height / 2
        color: s.checked ? (s.hovered ? Theme.accentHover : Theme.accent) : s.hovered ? Theme.bg5 : Theme.bg4
        border.width: s.checked ? 0 : 1
        border.color: Theme.lineStrong

        FocusRing {
            visible: s.visualFocus
            gap: 1
            corner: parent.radius
        }

        Rectangle {
            readonly property real inset: Math.round(2 * Theme.zoom)

            x: s.checked ? parent.width - width - inset : inset
            y: inset
            width: parent.height - 2 * inset
            height: width
            radius: width / 2
            color: s.checked ? Theme.knobOn : s.hovered ? Theme.textDim : Theme.textMuted

            Behavior on x {
                NumberAnimation {
                    duration: Theme.dur
                    easing.type: Theme.easeMove
                }
            }
        }

        Behavior on color {
            ColorAnimation {
                duration: Theme.dur
            }
        }
    }
}
