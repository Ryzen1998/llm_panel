import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One choice of several, with its label. Put the choices in a ButtonGroup or give them autoExclusive.
AbstractButton {
    id: r

    checkable: true
    autoExclusive: true
    implicitHeight: Math.max(ring.height, label.implicitHeight)
    implicitWidth: ring.width + (text !== "" ? Theme.space8 + label.implicitWidth : 0)
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    opacity: enabled ? 1 : 0.45

    indicator: Rectangle {
        id: ring

        anchors.verticalCenter: parent.verticalCenter
        width: Math.round(14 * Theme.zoom)
        height: width
        radius: width / 2
        color: r.hovered && !r.checked ? Theme.hoverTint : "transparent"
        border.color: r.checked || r.visualFocus ? Theme.accent : r.hovered ? Theme.textMuted : Theme.textFaint

        FocusRing {
            visible: r.visualFocus
            corner: parent.radius
        }

        Rectangle {
            anchors.centerIn: parent
            visible: r.checked
            width: Math.round(6 * Theme.zoom)
            height: width
            radius: width / 2
            color: Theme.accent
        }
    }

    contentItem: Text {
        id: label

        leftPadding: ring.width + Theme.space8
        verticalAlignment: Text.AlignVCenter
        text: r.text
        color: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
    }
}
