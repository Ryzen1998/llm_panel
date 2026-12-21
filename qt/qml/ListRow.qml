import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A row of the sidebar: a chat, a session. The selected one has the selection tint and a 2 px accent
// bar at its left edge. `meta` is the small mono word at the right ("2d", "now").
AbstractButton {
    id: r

    property bool selected: false
    property string iconName: ""
    property string meta: ""
    // an icon in place of `meta` (a pinned chat's pin)
    property string tailIcon: ""
    // how far in it is set (a chat in a folder)
    property int indent: 0
    // "" | "waiting" (it needs you: amber) | "working" (accent)
    property string live: ""
    readonly property bool lit: enabled && (selected || hovered)

    implicitHeight: Theme.rowHeight
    implicitWidth: Theme.sidebarWidth
    hoverEnabled: true
    focusPolicy: Qt.TabFocus

    background: Rectangle {
        color: !r.enabled ? "transparent" : r.selected ? Theme.selectTint : r.hovered ? Theme.hoverTint : "transparent"

        Rectangle {
            visible: r.selected
            width: 2
            height: parent.height
            color: Theme.accent
        }

        Rectangle {
            // focus is drawn inside the row: rows touch each other
            anchors.fill: parent
            visible: r.visualFocus
            color: "transparent"
            border.width: Theme.focusWidth
            border.color: Theme.focusRing
        }
    }

    contentItem: Item {
        Icon {
            id: lead

            x: Theme.space12 + r.indent
            anchors.verticalCenter: parent.verticalCenter
            visible: r.iconName !== ""
            name: r.iconName
            size: Theme.iconSm
            color: Theme.textFaint
        }

        Text {
            anchors.left: parent.left
            anchors.leftMargin: Theme.space12 + r.indent + (lead.visible ? lead.width + Theme.space8 : 0)
            anchors.right: tail.left
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            text: r.text
            elide: Text.ElideRight
            color: !r.enabled ? Theme.textFaint : r.lit ? Theme.text : Theme.textDim
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

        Row {
            id: tail

            anchors.right: parent.right
            anchors.rightMargin: Theme.space10
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space6

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.live !== ""
                width: Math.round(6 * Theme.zoom)
                height: width
                radius: width / 2
                color: r.live === "working" ? Theme.accent : Theme.warn
            }

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.tailIcon !== ""
                name: r.tailIcon
                size: Theme.iconSm
                color: Theme.textFaint
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.meta !== "" && r.tailIcon === ""
                text: r.meta
                color: Theme.textFaint
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
            }
        }
    }
}
