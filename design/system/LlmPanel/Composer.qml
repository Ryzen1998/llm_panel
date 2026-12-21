import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Where a message is written: Enter sends, Shift+Enter starts a new line; Send becomes Stop while a
// reply streams. Under the text, one row of controls: attach, the Think level, Memory, Artifacts.
// Disabled (the model is stopped), it sinks to the canvas colour and says why in `placeholder`.
Rectangle {
    id: c

    property bool streaming: false
    // the foundation's line under the box; Graphite says this in the status bar, so it isn't drawn here
    property string status: ""
    property string placeholder: qsTr("Message Qwen4")
    property string thinkLevel: qsTr("High")
    property alias memory: memoryChip.checked
    property alias artifacts: artifactsChip.checked
    property alias text: input.text

    signal send(string text)
    signal stop
    signal attachRequested
    signal thinkMenuRequested

    function submit() {
        const t = input.text.trim();
        if (t === "" || streaming || !enabled)
            return;
        send(t);
        input.text = "";
    }

    implicitHeight: box.height + Math.round(22 * Theme.zoom)
    color: Theme.bg

    Rectangle {
        id: box

        x: Math.round((c.width - width) / 2)
        y: Math.round(10 * Theme.zoom)
        width: Math.max(200, Math.min(Theme.contentWidth, c.width - 2 * Theme.pagePadding))
        height: Math.min(Math.round(200 * Theme.zoom), Math.max(Math.round(42 * Theme.zoom), input.implicitHeight)) + tools.height + 2
        radius: Theme.radiusLg
        color: c.enabled ? Theme.bg2 : Theme.bg1
        border.color: input.activeFocus ? Theme.accentLine : Theme.lineStrong

        ScrollView {
            x: 1
            y: 1
            width: parent.width - 2
            height: parent.height - tools.height - 2

            TextArea {
                id: input

                leftPadding: Theme.space12
                rightPadding: Theme.space12
                topPadding: Math.round(10 * Theme.zoom)
                bottomPadding: Math.round(9 * Theme.zoom)
                placeholderText: c.placeholder
                placeholderTextColor: Theme.textMuted
                wrapMode: TextArea.Wrap
                color: Theme.text
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeProse
                background: null
                Keys.onPressed: event => {
                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                        c.submit();
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Escape && c.streaming) {
                        c.stop();
                        event.accepted = true;
                    }
                }
            }
        }

        Item {
            id: tools

            x: 1
            y: parent.height - height - 1
            width: parent.width - 2
            height: Theme.control + 2 * Theme.space6 + 1

            Rectangle {
                width: parent.width
                height: 1
                color: Theme.line
            }

            Row {
                x: Theme.space6
                y: Theme.space6 + 1
                spacing: Theme.space6

                IconButton {
                    iconName: "paperclip"
                    text: qsTr("Attach a file or picture")
                    onClicked: c.attachRequested()
                }

                Chip {
                    iconName: "lightbulb"
                    text: qsTr("Think")
                    value: c.thinkLevel
                    menu: true
                    onClicked: c.thinkMenuRequested()
                }

                Chip {
                    id: memoryChip

                    text: qsTr("Memory")
                    checkable: true
                    checked: true
                }

                Chip {
                    id: artifactsChip

                    text: qsTr("Artifacts")
                    checkable: true
                    checked: true
                }
            }

            PushButton {
                visible: !c.streaming
                anchors.right: parent.right
                anchors.rightMargin: Theme.space6
                y: Theme.space6 + 1
                kind: "primary"
                text: qsTr("Send")
                hintIcon: "corner-down-left"
                enabled: c.enabled && input.text.trim() !== ""
                onClicked: c.submit()
            }

            AbstractButton {
                id: stopButton

                visible: c.streaming
                anchors.right: parent.right
                anchors.rightMargin: Theme.space6
                y: Theme.space6 + 1
                implicitHeight: Theme.control
                implicitWidth: stopRow.implicitWidth + 2 * Theme.space8 - Theme.space4
                hoverEnabled: true
                onClicked: c.stop()

                background: Rectangle {
                    radius: Theme.radiusSm
                    color: stopButton.down ? Theme.bg5 : stopButton.hovered ? Theme.bg4 : Theme.bg3
                    border.color: Theme.lineStrong
                }

                contentItem: Item {
                    Row {
                        id: stopRow

                        x: Theme.space8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.space6 + 1

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.round(8 * Theme.zoom)
                            height: width
                            radius: 1.5
                            color: Theme.bad
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTr("Stop")
                            color: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeSmall
                            font.weight: Theme.weightStrong
                        }

                        Kbd {
                            anchors.verticalCenter: parent.verticalCenter
                            text: "Esc"
                            fill: Theme.tint("#ffffff", 0.08)
                            ink: Theme.textDim
                        }
                    }
                }
            }
        }
    }
}
