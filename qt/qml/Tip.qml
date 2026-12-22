import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Effects
import LlmPanel

// A tooltip: what an icon button does, and its key. Shown 500 ms after the pointer stops on the control.
ToolTip {
    id: tip

    property string hint: ""

    delay: 500
    padding: 0
    leftPadding: Theme.space8
    rightPadding: hint !== "" ? Theme.space4 + 1 : Theme.space8
    implicitHeight: Theme.control
    y: parent ? parent.height + Theme.space6 : 0

    contentItem: Row {
        spacing: Theme.space8

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: tip.text
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }

        Kbd {
            anchors.verticalCenter: parent.verticalCenter
            visible: tip.hint !== ""
            text: tip.hint
            fill: Theme.bg5
            ink: Theme.textDim
        }
    }

    background: Item {
        RectangularShadow {
            anchors.fill: parent
            radius: Theme.radiusSm
            offset.y: Theme.shadowPopupY * Theme.zoom
            blur: Theme.shadowPopupBlur * Theme.zoom
            color: Theme.shadowPopupColor
        }

        Rectangle {
            anchors.fill: parent
            radius: Theme.radiusSm
            color: Theme.tipFill
            border.color: Theme.bg5
        }
    }

    enter: Transition {
        NumberAnimation {
            property: "opacity"
            from: 0
            to: 1
            duration: Theme.dur
        }
    }
}
