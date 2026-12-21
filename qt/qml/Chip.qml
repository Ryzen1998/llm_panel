import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A composer control: "Think · High" (opens a menu: `menu: true`) or "Memory" (a switch: `lamp: true`).
// `text` is the dim label, `value` the bright word after it; `open` holds while its menu is up.
AbstractButton {
    id: c

    property string iconName: ""
    property string value: ""
    property bool menu: false
    property bool open: false
    property color iconColor: Theme.textMuted
    // a switch chip has a light: `lamp` draws it, `on` lights it. The chip doesn't flip itself:
    // whoever owns the setting sets `on`.
    property bool lamp: false
    property bool on: false
    readonly property bool lit: enabled && (hovered || down || open || (lamp && on))

    implicitHeight: Theme.control
    implicitWidth: row.implicitWidth + 2 * Theme.space8
    hoverEnabled: true
    focusPolicy: Qt.TabFocus

    background: Rectangle {
        radius: Theme.radiusSm
        color: !c.enabled ? "transparent" : c.down || c.open ? Theme.selectTint : c.hovered ? Theme.hoverTint : "transparent"
        border.color: !c.enabled ? Theme.line : c.visualFocus ? Theme.accent : c.down || c.open ? Theme.bg5 : Theme.lineStrong

        FocusRing {
            visible: c.visualFocus
        }
    }

    contentItem: Item {
        Row {
            id: row

            anchors.centerIn: parent
            spacing: Theme.space6

            Rectangle {
                // a switch chip's light
                anchors.verticalCenter: parent.verticalCenter
                visible: c.lamp
                width: Math.round(5 * Theme.zoom)
                height: width
                radius: width / 2
                color: c.on && c.enabled ? Theme.accent : Theme.textFaint
            }

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                visible: c.iconName !== ""
                name: c.iconName
                size: Math.round(13 * Theme.zoom)
                color: c.enabled ? c.iconColor : Theme.textFaint
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: c.text !== ""
                text: c.text
                color: !c.enabled ? Theme.textFaint : c.lit ? Theme.text : Theme.textDim
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: c.value !== ""
                text: c.value
                color: c.enabled ? Theme.text : Theme.textFaint
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                visible: c.menu
                name: "chevron-down"
                size: Math.round(11 * Theme.zoom)
                color: c.enabled ? Theme.textMuted : Theme.textFaint
            }
        }
    }
}
