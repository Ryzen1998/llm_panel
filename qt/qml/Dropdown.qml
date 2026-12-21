import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A dropdown (design/system/SPEC.md, "Inputs"): a default button with a chevron at its right edge.
// It opens a menu: the caller's, from `clicked`.
AbstractButton {
    id: b

    readonly property color edge: !enabled ? Theme.line : visualFocus ? Theme.accent : down || hovered ? Theme.lineHover : Theme.lineStrong

    implicitHeight: Theme.control
    implicitWidth: label.implicitWidth + chevron.width + Theme.space10 + Theme.space8 + Theme.space6
    hoverEnabled: true
    focusPolicy: Qt.TabFocus

    background: Rectangle {
        radius: Theme.radiusSm
        color: !b.enabled ? Theme.bg2 : b.down ? Theme.bg5 : b.hovered ? Theme.bg4 : Theme.bg3
        border.color: b.edge

        FocusRing {
            visible: b.visualFocus
        }
    }

    contentItem: Item {
        Text {
            id: label

            x: Theme.space10
            anchors.verticalCenter: parent.verticalCenter
            text: b.text
            color: b.enabled ? Theme.text : Theme.textFaint
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }

        Icon {
            id: chevron

            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            name: "chevron-down"
            size: Theme.iconSm
            color: b.enabled ? Theme.textMuted : Theme.textFaint
        }
    }
}
