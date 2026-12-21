import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Where a message is written: Enter sends, Shift+Enter starts a new line; Send becomes Stop while a
// reply streams. Under the text, one row of controls: attach, the Think level, Memory, Artifacts.
// Disabled (the model is stopped), it sinks to the canvas colour and says why in `placeholder`.
// It doesn't empty itself: whoever takes the words of `send` calls clear().
Rectangle {
    id: c

    property bool streaming: false
    // the foundation's line under the box; Graphite says this in the status bar, so it isn't drawn here
    property string status: ""
    property string placeholder: qsTr("Message Qwen4")
    property string thinkLevel: qsTr("High")
    property bool memory: true
    property bool artifacts: true
    property alias text: input.text

    // the words to send; whoever takes them calls clear()
    signal send(string text)
    signal stop
    signal attachRequested
    signal thinkMenuRequested
    signal memoryClicked
    signal artifactsClicked

    function submit() {
        const t = input.text.trim();
        if (t === "" || streaming || !enabled)
            return;
        send(t);
    }

    function clear() {
        input.text = "";
    }

    function focusInput() {
        input.forceActiveFocus();
        input.cursorPosition = input.length;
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
                // the design's line is 22 px; a plain text field keeps the font's own 17, so the room goes around it
                topPadding: Math.round(13 * Theme.zoom)
                bottomPadding: Math.round(12 * Theme.zoom)
                placeholderText: c.placeholder
                placeholderTextColor: Theme.textMuted
                wrapMode: TextArea.Wrap
                color: Theme.text
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeProse
                background: null

                // the caret: 1.5 px of the accent, 16 high; it holds still in a test, for the pictures
                cursorDelegate: Item {
                    id: caret

                    property bool lit: true

                    width: 2

                    Rectangle {
                        y: Math.round((caret.height - height) / 2)
                        width: 1.5 * Theme.zoom
                        height: Math.round(16 * Theme.zoom)
                        color: Theme.accent
                        visible: input.cursorVisible && caret.lit
                    }

                    Timer {
                        running: input.cursorVisible && !Backend.testing && Application.styleHints.cursorFlashTime > 0
                        interval: Math.max(200, Application.styleHints.cursorFlashTime / 2)
                        repeat: true
                        onTriggered: caret.lit = !caret.lit
                        onRunningChanged: caret.lit = true
                    }

                    Connections {
                        function onCursorPositionChanged() {
                            caret.lit = true;
                        }

                        target: input
                    }
                }

                Keys.onPressed: event => {
                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                        c.submit();
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Escape && c.streaming) {
                        c.stop();
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab) {
                        // Tab goes on to the next control, as in every other field, and types nothing
                        const back = event.key === Qt.Key_Backtab;
                        const to = input.nextItemInFocusChain(!back);
                        if (to)
                            to.forceActiveFocus(back ? Qt.BacktabFocusReason : Qt.TabFocusReason);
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
                id: chips

                // In a narrow conversation the two switches give way, Artifacts first: the status
                // bar says what they are set to. Think and Send always stay.
                readonly property real room: tools.width - (c.streaming ? stopButton.width : sendButton.width) - 3 * Theme.space6
                readonly property real least: clip.width + spacing + think.implicitWidth
                readonly property int switches: least + 2 * spacing + memoryChip.implicitWidth + artifactsChip.implicitWidth <= room ? 2 : least + spacing + memoryChip.implicitWidth <= room ? 1 : 0

                x: Theme.space6
                y: Theme.space6 + 1
                spacing: Theme.space6

                IconButton {
                    id: clip

                    iconName: "paperclip"
                    text: qsTr("Attach a file or picture")
                    onClicked: c.attachRequested()
                }

                Chip {
                    id: think

                    iconName: "lightbulb"
                    text: qsTr("Think")
                    value: c.thinkLevel
                    menu: true
                    onClicked: c.thinkMenuRequested()
                }

                Chip {
                    id: memoryChip

                    visible: chips.switches > 0
                    text: qsTr("Memory")
                    lamp: true
                    on: c.memory
                    onClicked: c.memoryClicked()
                }

                Chip {
                    id: artifactsChip

                    visible: chips.switches > 1
                    text: qsTr("Artifacts")
                    lamp: true
                    on: c.artifacts
                    onClicked: c.artifactsClicked()
                }
            }

            PushButton {
                id: sendButton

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
                focusPolicy: Qt.TabFocus
                text: qsTr("Stop")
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
                            text: stopButton.text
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
