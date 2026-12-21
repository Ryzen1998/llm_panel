import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A button that is only an icon. `text` is what it does: its tooltip and its name for screen readers.
//   size: "sm" 22 px (in headers and rows), "md" 24 px, "lg" 28 px (the rail)
//   checkable + checked: a toggled one keeps the selection tint (the terminal's button while it is open)
AbstractButton {
    id: b

    property string iconName
    property string size: "md"
    property string hint: ""
    property bool accent: false
    property real iconSize: size === "lg" ? Theme.iconLg : Theme.icon
    readonly property color ink: !enabled ? Theme.bg5 : accent ? Theme.accent : hovered || down || checked || visualFocus ? Theme.text : Theme.textMuted

    implicitHeight: size === "sm" ? Theme.controlSm : size === "lg" ? Theme.controlLg : Theme.control
    implicitWidth: implicitHeight
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    Accessible.name: text

    background: Rectangle {
        radius: Theme.radiusSm
        color: !b.enabled ? "transparent" : b.down ? Theme.pressTint : b.checked ? Theme.selectTint : b.hovered ? Theme.hoverTint : "transparent"

        FocusRing {
            visible: b.visualFocus
        }
    }

    contentItem: Item {
        Icon {
            anchors.centerIn: parent
            name: b.iconName
            size: b.iconSize
            color: b.ink
        }
    }

    // made when the pointer arrives: rows hold many of these buttons
    Loader {
        anchors.fill: parent
        active: b.hovered && b.text !== ""

        sourceComponent: Tip {
            text: b.text
            hint: b.hint
            visible: !b.down
        }
    }
}
