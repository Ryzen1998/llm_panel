import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The quit prompt while something LLM Panel started runs, as the egui app's: the local model, the
// tools the Tools menu opened, the coding agents and the Hermes dashboard it launched; and a reply
// on its way. "Stop them and quit" stops them first, "Leave them and quit" doesn't (egui's "Keep
// running"), and Cancel doesn't quit: Cancel has the keyboard, so Enter and Esc change nothing.
// Drawn as the design's quit prompt (design/screens/quit-running.png): the Code screen's Running
// list brings that one (RunningQuitPrompt), and the two become one then.
Popup {
    id: prompt

    // what runs, by name ("Local model (Qwen4)", "OpenCode — panel-rs")
    property var items: []
    // a reply is on its way
    property bool generating: false
    // what the coding agent says of what it runs (its engine's `quit_note`): "" when nothing. Its
    // processes are dsh's and end with it, so they stop either way: they are listed apart, under
    // the note, never with what "Leave" leaves running.
    property string note: ""
    property var agent: []
    readonly property int count: items.length

    // quit, leaving what runs
    signal leaveRequested
    // stop what runs, then quit
    signal stopRequested

    // Asks, with what `Backend.running()` said: {items, generating}, and the Code screen's
    // `note` and its processes' names (`Code.quitInfo()`) as `note` and `agent`.
    function ask(r) {
        items = r.items;
        generating = r.generating;
        note = r.note || "";
        agent = r.agent || [];
        open();
    }

    // the processes a list names, in the inset well
    component Well: Rectangle {
        id: well

        property var names: []

        width: parent ? parent.width : 0
        height: named.height + 2
        visible: names.length > 0
        radius: Theme.radius
        color: Theme.inset
        border.color: Theme.lineStrong

        Column {
            id: named

            x: 1
            y: 1
            width: parent.width - 2

            Repeater {
                model: well.names

                delegate: Item {
                    id: row

                    required property string modelData
                    required property int index

                    width: named.width
                    height: Math.round(32 * Theme.zoom)

                    StatusDot {
                        x: Theme.space16
                        anchors.verticalCenter: parent.verticalCenter
                        tone: "ok"
                    }

                    Text {
                        x: Math.round(33 * Theme.zoom)
                        width: parent.width - x - Theme.space12
                        anchors.verticalCenter: parent.verticalCenter
                        text: row.modelData
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }

                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: 1
                        visible: row.index < well.names.length - 1
                        color: Theme.line
                    }
                }
            }
        }
    }

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.round(460 * Theme.zoom)
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    onOpened: cancel.forceActiveFocus(Qt.TabFocusReason)

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
        inset: 0
    }

    contentItem: Column {
        Item {
            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Text {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Quit LLM Panel?")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }

            IconButton {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                iconName: "x"
                text: qsTr("Cancel")
                onClicked: prompt.close()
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
            height: body.height + Math.round(14 * Theme.zoom) + Theme.space4

            Column {
                id: body

                x: Theme.space16
                y: Math.round(14 * Theme.zoom)
                width: parent.width - 2 * Theme.space16
                spacing: Theme.space10

                Text {
                    width: body.width
                    visible: prompt.generating
                    text: qsTr("A reply is on its way: quitting stops it and keeps what has come so far.")
                    wrapMode: Text.WordWrap
                    lineHeight: Math.round(19 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Text {
                    width: body.width
                    visible: prompt.note !== ""
                    text: prompt.note
                    wrapMode: Text.WordWrap
                    lineHeight: Math.round(19 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Well {
                    names: prompt.agent
                }

                Text {
                    width: body.width
                    visible: prompt.count > 0
                    // only a number and these words go into the marked-up line
                    text: "<font color=\"" + Theme.text + "\">" + (prompt.count === 1 ? qsTr("1 process LLM Panel started is running") : qsTr("%1 processes LLM Panel started are running").arg(prompt.count)) + "</font>" + (prompt.count === 1 ? qsTr(": stop it, or leave it running?") : qsTr(": stop them, or leave them running?"))
                    textFormat: Text.StyledText
                    wrapMode: Text.WordWrap
                    lineHeight: Math.round(19 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Well {
                    names: prompt.items
                }

                // the well stands 12 px over the buttons' row
                Item {
                    width: 1
                    height: Theme.space2
                    visible: prompt.count > 0 || prompt.agent.length > 0
                }
            }
        }

        Item {
            width: parent.width
            height: Theme.controlLg + Theme.space10 + Theme.space12

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                y: Theme.space10
                spacing: Theme.space6

                PushButton {
                    id: cancel

                    size: "lg"
                    text: qsTr("Cancel")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: prompt.close()
                }

                PushButton {
                    id: leave

                    size: "lg"
                    kind: prompt.count > 0 ? "default" : "primary"
                    text: prompt.count === 0 ? qsTr("Quit") : prompt.count === 1 ? qsTr("Leave it and quit") : qsTr("Leave them and quit")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: {
                        prompt.close();
                        prompt.leaveRequested();
                    }
                }

                PushButton {
                    id: stop

                    size: "lg"
                    kind: "danger"
                    visible: prompt.count > 0
                    text: prompt.count === 1 ? qsTr("Stop it and quit") : qsTr("Stop them and quit")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: {
                        prompt.close();
                        prompt.stopRequested();
                    }
                }
            }
        }
    }
}
