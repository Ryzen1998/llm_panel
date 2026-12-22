import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// "Thinking 4 s" with a spinner while the model thinks, then a quiet "Thought 6 s" that opens its
// reasoning. `bare`: no fill until the pointer is on it (a step's, on the Code screen).
AbstractButton {
    id: pill

    property bool thinking: false
    property bool open: false
    // -1: no time was kept
    property int secs: -1
    property bool bare: false

    implicitHeight: Math.round(18 * Theme.zoom)
    implicitWidth: pillRow.implicitWidth + 2 * Theme.space6
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    Accessible.name: open ? qsTr("Hide the reasoning") : qsTr("Show the reasoning")

    background: Rectangle {
        radius: Theme.radiusSm
        color: pill.thinking ? Theme.accentSoft : pill.down ? Theme.bg5 : pill.hovered ? Theme.bg4 : pill.bare && !pill.open ? "transparent" : Theme.bg3

        FocusRing {
            visible: pill.visualFocus
        }
    }

    contentItem: Item {
        Row {
            id: pillRow

            anchors.centerIn: parent
            spacing: Theme.space4

            Spinner {
                visible: pill.thinking
                anchors.verticalCenter: parent.verticalCenter
                size: Math.round(10 * Theme.zoom)
                color: Theme.accent
                track: Theme.accentLine
            }

            Icon {
                visible: !pill.thinking
                anchors.verticalCenter: parent.verticalCenter
                name: pill.open ? "chevron-down" : "chevron-right"
                size: Math.round(10 * Theme.zoom)
                color: Theme.textMuted
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: pill.thinking ? qsTr("Thinking %1 s").arg(pill.secs) : pill.secs >= 0 ? qsTr("Thought %1 s").arg(pill.secs) : qsTr("Thought")
                color: pill.thinking ? Theme.accent : pill.hovered ? Theme.textDim : Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }
    }
}
