import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A window button drawn here (no icon font): minimise, maximise, restore or close. 46 px wide and as
// tall as the title bar, flush with the window's corner; the glyph is 10 px with 1 px lines.
AbstractButton {
    id: b

    property string kind: "close"
    readonly property bool closing: kind === "close" && (hovered || down)
    readonly property color ink: closing ? Theme.closeInk : hovered || down ? Theme.text : Window.active ? Theme.textDim : Theme.textFaint

    implicitWidth: Theme.windowButtonWidth
    hoverEnabled: true
    focusPolicy: Qt.NoFocus
    Accessible.name: kind === "min" ? qsTr("Minimise") : kind === "max" ? qsTr("Maximise") : kind === "restore" ? qsTr("Restore") : qsTr("Close")

    background: Rectangle {
        color: b.kind === "close" ? (b.down ? Theme.closePressed : b.hovered ? Theme.closeHover : "transparent") : b.down ? Theme.pressTint : b.hovered ? Theme.hoverTint : "transparent"
    }

    contentItem: Item {
        Rectangle {
            visible: b.kind === "min"
            anchors.centerIn: parent
            width: 10
            height: 1
            color: b.ink
        }

        Rectangle {
            visible: b.kind === "max"
            anchors.centerIn: parent
            width: 10
            height: 10
            color: "transparent"
            border.color: b.ink
        }

        Item {
            visible: b.kind === "restore"
            anchors.centerIn: parent
            width: 10
            height: 10

            // the window behind: only its top and right edges show
            Rectangle {
                x: 2
                width: 8
                height: 1
                color: b.ink
            }

            Rectangle {
                x: 9
                width: 1
                height: 8
                color: b.ink
            }

            Rectangle {
                y: 2
                width: 8
                height: 8
                color: "transparent"
                border.color: b.ink
            }
        }

        Item {
            visible: b.kind === "close"
            anchors.centerIn: parent
            width: 10
            height: 10

            Rectangle {
                anchors.centerIn: parent
                width: 13
                height: 1
                rotation: 45
                antialiasing: true
                color: b.ink
            }

            Rectangle {
                anchors.centerIn: parent
                width: 13
                height: 1
                rotation: -45
                antialiasing: true
                color: b.ink
            }
        }
    }
}
