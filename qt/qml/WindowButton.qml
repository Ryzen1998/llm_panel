import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A window button drawn here (no icon font): minimise, maximise, restore or close.
AbstractButton {
    id: b

    property string kind: "close"

    implicitWidth: Theme.windowButtonWidth
    hoverEnabled: true
    Accessible.name: kind === "min" ? qsTr("Minimise") : kind === "max" ? qsTr("Maximise") : kind === "restore" ? qsTr("Restore") : qsTr("Close")

    background: Rectangle {
        color: b.kind === "close" && b.hovered ? Theme.danger : b.pressed ? Theme.selected : b.hovered ? Theme.hover : "transparent"
    }

    contentItem: Item {
        readonly property color ink: b.kind === "close" && b.hovered ? "#ffffff" : Theme.text

        Rectangle {
            visible: b.kind === "min"
            anchors.centerIn: parent
            width: 10
            height: 1
            color: parent.ink
        }

        Rectangle {
            visible: b.kind === "max"
            anchors.centerIn: parent
            width: 10
            height: 10
            color: "transparent"
            border.color: parent.ink
            border.width: 1
        }

        Item {
            visible: b.kind === "restore"
            anchors.centerIn: parent
            width: 11
            height: 11

            Rectangle {
                x: 2
                y: 0
                width: 9
                height: 9
                color: "transparent"
                border.color: parent.parent.ink
                border.width: 1
            }

            Rectangle {
                x: 0
                y: 2
                width: 9
                height: 9
                color: b.background.color.a > 0 ? b.background.color : Theme.titleBar
                border.color: parent.parent.ink
                border.width: 1
            }
        }

        Item {
            visible: b.kind === "close"
            anchors.centerIn: parent
            width: 12
            height: 12

            Rectangle {
                anchors.centerIn: parent
                width: 14
                height: 1
                rotation: 45
                antialiasing: true
                color: parent.parent.ink
            }

            Rectangle {
                anchors.centerIn: parent
                width: 14
                height: 1
                rotation: -45
                antialiasing: true
                color: parent.parent.ink
            }
        }
    }
}
