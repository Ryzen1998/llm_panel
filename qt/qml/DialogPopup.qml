pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A dialog over the window: the scrim, then a 460 px card with its shadow, a 40 px header (icon,
// title, the cross), the body (what its children are), and the buttons at the right, the main one
// last (`buttons`; `leftButtons` sit at the left, for a quieter way out). Esc and the cross close it.
// `centered: false` leaves x and y to the caller (the gallery shows states side by side).
Popup {
    id: p

    property string iconName
    property string title
    property bool centered: true
    default property alias body: bodyColumn.data
    property alias buttons: footRow.data
    property alias leftButtons: leftRow.data
    readonly property real bodyWidth: width - 2 * Theme.space16

    anchors.centerIn: centered ? Overlay.overlay : undefined
    width: Math.round(460 * Theme.zoom)
    padding: 0
    modal: true
    dim: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    background: null

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    enter: Transition {
        NumberAnimation {
            property: "opacity"
            from: 0
            to: 1
            duration: Theme.dur
            easing.type: Theme.easeOut
        }
    }

    exit: Transition {
        NumberAnimation {
            property: "opacity"
            from: 1
            to: 0
            duration: Theme.durFast
            easing.type: Theme.easeIn
        }
    }

    contentItem: Floating {
        level: "dialog"
        inset: 0

        Item {
            width: p.width
            height: Math.round(40 * Theme.zoom)

            Row {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Math.round(9 * Theme.zoom)

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: p.iconName !== ""
                    name: p.iconName
                    color: Theme.textMuted
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, p.width - Math.round(90 * Theme.zoom))
                    text: p.title
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }
            }

            IconButton {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                iconName: "x"
                text: qsTr("Close")
                focusPolicy: Qt.NoFocus
                onClicked: p.close()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Item {
            width: p.width
            implicitHeight: bodyColumn.implicitHeight + Math.round(14 * Theme.zoom) + Theme.space4

            Column {
                id: bodyColumn

                x: Theme.space16
                y: Math.round(14 * Theme.zoom)
                width: p.bodyWidth
                spacing: Theme.space10
            }
        }

        Item {
            width: p.width
            implicitHeight: Math.max(footRow.implicitHeight, leftRow.implicitHeight) + Theme.space10 + Theme.space12

            Row {
                id: leftRow

                x: Theme.space16
                y: Theme.space10
                spacing: Theme.space6
            }

            Row {
                id: footRow

                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                y: Theme.space10
                spacing: Theme.space6
            }
        }
    }
}
