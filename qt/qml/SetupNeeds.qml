pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// What's missing on this computer and only its user can install: a line each, one command for all that
// has a package, and what to do for the rest. LocalLM runs none of it.
Rectangle {
    id: box

    // [{name, detail, fix, link, page}], and the command for those with a `fix`
    required property var needs
    property string command
    // something else can be installed meanwhile
    property bool waits: false

    signal lookAsked

    implicitHeight: list.height + 2 * Theme.space12
    radius: Theme.radius
    color: Theme.bg2
    border.color: Theme.lineStrong

    Column {
        id: list

        x: Theme.space12
        y: Theme.space12
        width: parent.width - 2 * Theme.space12
        spacing: Theme.space8

        Text {
            width: parent.width
            wrapMode: Text.Wrap
            text: qsTr("Missing on this computer")
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }

        Repeater {
            model: box.needs

            Item {
                id: need

                required property var modelData
                readonly property bool byHand: modelData.fix === ""

                width: list.width
                height: Math.max(words.height, page.visible ? page.height - Theme.space4 : 0)

                Text {
                    id: called

                    width: Math.round(110 * Theme.zoom)
                    text: need.modelData.name
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                Text {
                    id: words

                    anchors.left: called.right
                    anchors.right: page.visible ? page.left : parent.right
                    anchors.rightMargin: page.visible ? Theme.space8 : 0
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: need.modelData.detail + (need.byHand && need.modelData.link === "" && Qt.platform.os !== "windows" ? " " + qsTr("Install it with your system's package manager.") : "")
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                PushButton {
                    id: page

                    anchors.right: parent.right
                    y: -Math.round(4 * Theme.zoom)
                    visible: need.byHand && need.modelData.link !== ""
                    size: "sm"
                    iconName: "external-link"
                    text: need.modelData.page
                    Accessible.role: Accessible.Link
                    onClicked: Backend.openLink(need.modelData.link)
                }
            }
        }

        Row {
            visible: box.command !== ""
            width: parent.width
            spacing: Theme.space8

            Rectangle {
                width: parent.width - copy.width - parent.spacing
                height: Math.max(copy.height, cmd.implicitHeight + Theme.space8)
                radius: Theme.radiusSm
                color: Theme.inset
                border.color: Theme.lineStrong

                Text {
                    id: cmd

                    objectName: "setup-command"
                    x: Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 2 * x
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: box.command
                    color: Theme.text
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }

            PushButton {
                id: copy

                objectName: "setup-copy"
                iconName: "copy"
                text: qsTr("Copy")
                Accessible.name: qsTr("Copy the command")
                onClicked: Tools.copy(box.command)
            }
        }

        Item {
            width: parent.width
            height: Math.max(after.implicitHeight, again.height)

            Text {
                id: after

                anchors.left: parent.left
                anchors.right: again.left
                anchors.rightMargin: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                wrapMode: Text.Wrap
                text: (box.command !== "" ? qsTr("Run it in a terminal, then come back: this page looks again by itself.") : qsTr("Come back when it's installed: this page looks again by itself.")) + (box.waits ? " " + qsTr("Qwen4 can start downloading now.") : "")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            PushButton {
                id: again

                objectName: "setup-look"
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                kind: "ghost"
                iconName: "refresh-cw"
                text: qsTr("Look again")
                onClicked: box.lookAsked()
            }
        }
    }
}
