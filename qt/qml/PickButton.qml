import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A small button that opens a menu of versions, with the one picked on it: "v1 of 2 ⌄".
AbstractButton {
    id: b

    property string words
    // its menu is open
    property bool open: false

    implicitHeight: Theme.controlSm
    implicitWidth: row.implicitWidth + Theme.space8 + Theme.space6
    hoverEnabled: true
    focusPolicy: Qt.TabFocus

    background: Rectangle {
        radius: Theme.radiusSm
        color: b.down || b.open ? Theme.bg4 : b.hovered ? Theme.bg3 : Theme.bg2
        border.color: b.visualFocus ? Theme.accent : b.hovered ? Theme.lineHover : Theme.lineStrong
    }

    contentItem: Item {
        Row {
            id: row

            x: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space6

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: b.words
                color: Theme.textDim
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: "chevron-down"
                size: Math.round(11 * Theme.zoom)
                color: Theme.textFaint
            }
        }
    }
}
