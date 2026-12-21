import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A code block: its language, Copy, and the code coloured by syntect (made when first shown).
BlockFrame {
    id: b

    required property string code
    required property string codeHtml
    required property string lang

    Rectangle {
        width: parent.width
        height: head.height + 1 + body.implicitHeight
        radius: Theme.radius
        color: Theme.codeBg
        border.color: Theme.border

        Item {
            id: head

            width: parent.width
            height: 32

            Label {
                x: 12
                anchors.verticalCenter: parent.verticalCenter
                text: b.lang !== "" ? b.lang : "text"
                color: Theme.textDim
                font.family: Theme.monoFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            AbstractButton {
                id: copy

                property bool done: false

                anchors.right: parent.right
                anchors.rightMargin: 6
                anchors.verticalCenter: parent.verticalCenter
                height: 24
                width: copyLabel.implicitWidth + 16
                hoverEnabled: true
                onClicked: {
                    Tools.copy(b.code);
                    done = true;
                    copyTimer.restart();
                }

                background: Rectangle {
                    radius: 5
                    color: copy.hovered ? Theme.hover : "transparent"
                }

                contentItem: Label {
                    id: copyLabel

                    text: copy.done ? qsTr("Copied") : qsTr("Copy")
                    color: Theme.textDim
                    font.pixelSize: Theme.fontSizeSmall
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }

                Timer {
                    id: copyTimer

                    interval: 1500
                    onTriggered: copy.done = false
                }
            }
        }

        Rectangle {
            y: head.height
            width: parent.width
            height: 1
            color: Theme.border
        }

        TextEdit {
            id: body

            y: head.height + 1
            width: parent.width
            padding: 12
            readOnly: true
            selectByMouse: true
            textFormat: TextEdit.RichText
            wrapMode: TextEdit.Wrap
            color: Theme.text
            selectionColor: Theme.selection
            selectedTextColor: Theme.text
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSize
            text: b.codeHtml
        }
    }
}
