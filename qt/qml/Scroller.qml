import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A scroll bar: a 6 px thumb over the content, there only while the view scrolls or the pointer is
// on it.
ScrollBar {
    id: bar

    // the bar runs down the window's edge, where the strip that resizes the window lies over most
    // of the thumb: it then takes the pointer over a wider strip than the thumb, on the content's side
    property bool atEdge: false

    padding: 2
    leftPadding: vertical && atEdge ? Math.round(8 * Theme.zoom) : 2
    minimumSize: 0.08
    hoverEnabled: true
    visible: size < 1.0
    background: null

    contentItem: Rectangle {
        id: thumb

        implicitWidth: Math.round(6 * Theme.zoom)
        implicitHeight: Math.round(6 * Theme.zoom)
        radius: Math.min(width, height) / 2
        color: bar.pressed ? Theme.textMuted : bar.hovered ? Theme.textFaint : Theme.bg5
        opacity: 0

        states: State {
            name: "shown"
            when: bar.active

            PropertyChanges {
                thumb.opacity: 1
            }
        }

        transitions: Transition {
            from: "shown"

            SequentialAnimation {
                PauseAnimation {
                    duration: 600
                }

                NumberAnimation {
                    property: "opacity"
                    duration: Theme.dur
                }
            }
        }
    }
}
