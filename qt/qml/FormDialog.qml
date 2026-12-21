pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A dialog with a form (the profile and preset editors): its title over a line, the fields, and the
// buttons: Delete at the left when there is something to delete, Cancel and the main action at the
// right. Esc and Cancel close it. The design has no picture of these: they are the kit's dialog
// (the server log's header and footer) around FormRows.
Popup {
    id: d

    property string title
    property string iconName: ""
    property string actionText: qsTr("Save")
    property bool actionEnabled: true
    property bool canDelete: false
    property string deleteText: qsTr("Delete")
    // what went wrong with the last try, over the buttons
    property string error: ""
    default property alias fields: form.data
    readonly property int labelWidth: Math.round(112 * Theme.zoom)
    readonly property alias actionButton: action

    signal act
    signal deleteAsked

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(Math.round(540 * Theme.zoom), parent.width - 2 * Theme.space32)
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
    }

    contentItem: Column {
        Item {
            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Row {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: d.iconName !== ""
                    name: d.iconName
                    size: Theme.iconSm
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: d.title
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
                onClicked: d.close()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Item {
            width: parent.width
            height: Theme.space16
        }

        Column {
            id: form

            x: Theme.space16
            width: parent.width - 2 * Theme.space16
            spacing: Theme.space8
        }

        Item {
            width: parent.width
            height: Theme.space8
        }

        Text {
            x: Theme.space16
            width: parent.width - 2 * Theme.space16
            visible: d.error !== ""
            text: d.error
            wrapMode: Text.Wrap
            color: Theme.bad
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }

        Item {
            width: parent.width
            height: Theme.controlLg + 2 * Theme.space16

            PushButton {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                visible: d.canDelete
                kind: "ghost"
                iconName: "trash-2"
                text: d.deleteText
                onClicked: d.deleteAsked()
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                PushButton {
                    text: qsTr("Cancel")
                    onClicked: d.close()
                }

                PushButton {
                    id: action

                    kind: "primary"
                    text: d.actionText
                    enabled: d.actionEnabled
                    onClicked: d.act()
                }
            }
        }
    }
}
