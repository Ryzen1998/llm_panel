import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A checkbox, with its label when `text` is set. `mixed`: only some of what it stands for is on.
AbstractButton {
    id: c

    property bool mixed: false
    readonly property bool on: checked || mixed

    checkable: true
    implicitHeight: Math.max(box.height, label.implicitHeight)
    implicitWidth: box.width + (text !== "" ? Theme.space8 + label.implicitWidth : 0)
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    opacity: enabled ? 1 : 0.45

    indicator: Rectangle {
        id: box

        anchors.verticalCenter: parent.verticalCenter
        width: Math.round(14 * Theme.zoom)
        height: width
        radius: Theme.radiusXs
        color: c.on ? (c.hovered ? Theme.accentHover : Theme.accent) : c.hovered ? Theme.hoverTint : "transparent"
        border.width: c.on ? 0 : 1
        border.color: c.visualFocus ? Theme.accent : c.hovered ? Theme.textMuted : Theme.textFaint

        FocusRing {
            visible: c.visualFocus
            gap: c.on ? 1 : 0
            corner: Theme.radiusXs
        }

        Icon {
            anchors.centerIn: parent
            visible: c.checked && !c.mixed
            name: "check"
            size: Math.round(10 * Theme.zoom)
            stroke: 3
            color: Theme.textOnAccent
        }

        Rectangle {
            anchors.centerIn: parent
            visible: c.mixed
            width: Math.round(8 * Theme.zoom)
            height: Math.round(2 * Theme.zoom)
            radius: 1
            color: Theme.textOnAccent
        }
    }

    contentItem: Text {
        id: label

        leftPadding: box.width + Theme.space8
        verticalAlignment: Text.AlignVCenter
        text: c.text
        color: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
    }
}
