import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Stop, beside something that runs. Quiet until the pointer is on it, then its square turns red, as
// the model card's does. `text` is "Stop" unless set ("Stop all").
AbstractButton {
    id: b

    readonly property color fill: !enabled ? Theme.bg2 : down ? Theme.bg5 : hovered ? Theme.bg4 : Theme.bg3
    readonly property color edge: !enabled ? Theme.line : visualFocus ? Theme.accent : down || hovered ? Theme.lineHover : Theme.lineStrong
    readonly property color square: !enabled ? Theme.textFaint : down || hovered ? Theme.bad : Theme.textDim

    text: qsTr("Stop")
    implicitHeight: Theme.controlSm
    implicitWidth: row.implicitWidth + 2 * (Theme.space8 + 1) // the padding, inside a 1 px edge
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    Keys.onReturnPressed: click()
    Keys.onEnterPressed: click()

    background: Rectangle {
        radius: Theme.radiusSm
        color: b.fill
        border.color: b.edge

        FocusRing {
            visible: b.visualFocus
        }

        Behavior on color {
            ColorAnimation {
                duration: Theme.durFast
            }
        }
    }

    contentItem: Item {
        Row {
            id: row

            anchors.centerIn: parent
            spacing: Theme.space6

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.round(7 * Theme.zoom)
                height: width
                radius: 1.5 * Theme.zoom
                color: b.square
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: b.text
                color: b.enabled ? Theme.text : Theme.textFaint
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }
        }
    }
}
