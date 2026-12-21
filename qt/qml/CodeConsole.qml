pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The pane's Terminal: your shell in the project folder, a full terminal (TermView draws it).
// Run types the project's Run command at its prompt (asked the first time, with a guess from the
// project's files); Stop is Ctrl+C. It keeps running while the pane is hidden, and ends when the
// project changes or LLM Panel quits. No approvals: it's yours.
Item {
    id: con

    property var st: ({})
    readonly property var term: st.term || {"shell": "", "place": "", "busy": false, "ended": null, "failed": null}
    // why there's no shell to type in, else ""
    readonly property string over: term.failed ? term.failed : term.ended ? qsTr("The shell ended (%1)").arg(term.ended) : ""

    signal act(string name, var args)

    // (opening the tab or the pane is going to the terminal)
    onVisibleChanged: if (visible)
        view.forceActiveFocus()

    function run(cmd: string) {
        const c = cmd.trim();
        if (c === "")
            return;
        act("termRun", {"command": c});
        view.forceActiveFocus();
    }

    // the tool row: the shell and where it is, Run or Stop, the Run command, Restart, the system's terminal
    Item {
        id: tool

        width: parent.width
        height: Theme.barHeight

        Text {
            x: Theme.space10
            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(0, right.x - x - Theme.space12)
            elide: Text.ElideMiddle
            textFormat: Text.PlainText
            text: con.term.place ? con.term.shell + " · " + con.term.place : con.term.shell
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }

        Row {
            id: right

            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space2

            // Run, with the command it types
            AbstractButton {
                id: runButton

                objectName: "code-term-run"
                visible: !con.term.busy
                enabled: !!con.st.project
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                implicitHeight: Theme.controlSm
                implicitWidth: runRow.implicitWidth + 2 * Theme.space8
                leftPadding: Theme.space8
                rightPadding: Theme.space8
                Accessible.name: con.st.runCommand ? qsTr("Run %1").arg(con.st.runCommand) : qsTr("Run")
                onClicked: {
                    if (con.st.runCommand)
                        con.run(con.st.runCommand);
                    else
                        runAsk.ask();
                }

                background: Rectangle {
                    radius: Theme.radiusSm
                    color: runButton.down ? Theme.bg5 : runButton.hovered ? Theme.bg4 : Theme.bg3
                    border.width: 1
                    border.color: runButton.visualFocus ? Theme.accent : runButton.hovered ? Theme.lineHover : Theme.lineStrong
                }

                contentItem: Row {
                    id: runRow

                    spacing: Theme.space6

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "play"
                        size: Theme.iconSm
                        color: runButton.enabled ? Theme.text : Theme.textFaint
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Run")
                        color: runButton.enabled ? Theme.text : Theme.textFaint
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }

                    Text {
                        visible: !!con.st.runCommand
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, Math.max(0, con.width - Math.round(300 * Theme.zoom)))
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: con.st.runCommand || ""
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }

            PushButton {
                objectName: "code-term-stop"
                visible: con.term.busy
                size: "sm"
                iconName: "octagon-pause"
                text: qsTr("Stop")
                focusPolicy: Qt.TabFocus
                onClicked: {
                    con.act("termStop", {});
                    view.forceActiveFocus();
                }
            }

            IconButton {
                objectName: "code-term-edit"
                iconName: "pencil"
                text: qsTr("Change the Run command")
                enabled: !!con.st.project
                onClicked: runAsk.ask()
            }

            IconButton {
                objectName: "code-term-restart"
                iconName: "rotate-ccw"
                text: qsTr("Restart the shell")
                enabled: !!con.st.project
                onClicked: con.restart()
            }

            IconButton {
                iconName: "external-link"
                text: qsTr("Open in system terminal")
                enabled: !!con.st.project
                onClicked: con.act("systemTerminal", {})
            }
        }

        Rectangle {
            y: parent.height - 1
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    function restart() {
        act("termRestart", {});
        view.forceActiveFocus();
    }

    // the grid
    Rectangle {
        y: tool.height
        width: parent.width
        height: ended.y - y
        color: Theme.inset
        clip: true

        TermView {
            id: view

            objectName: "code-term"
            anchors.fill: parent
            anchors.leftMargin: Theme.space12
            anchors.rightMargin: Theme.space4
            anchors.topMargin: Theme.space8
            anchors.bottomMargin: Theme.space4
            fontFamily: Theme.monoFamily
            fontPixelSize: Theme.monoSize
            lineHeight: Theme.lineHeightCode
            thumbColor: Theme.textFaint
            Accessible.role: Accessible.Terminal
            Accessible.name: qsTr("Terminal")
        }
    }

    // the shell ended, or couldn't start
    Rectangle {
        id: ended

        y: parent.height - height
        width: parent.width
        height: con.over === "" ? 0 : Math.round(36 * Theme.zoom)
        visible: height > 0
        color: Theme.bg1

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.line
        }

        Text {
            x: Theme.space12
            anchors.verticalCenter: parent.verticalCenter
            width: again.x - x - Theme.space12
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: con.over
            color: con.term.failed ? Theme.bad : Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }

        PushButton {
            id: again

            objectName: "code-term-again"
            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            size: "sm"
            iconName: "rotate-ccw"
            text: qsTr("Restart")
            onClicked: con.restart()
        }
    }

    AskDialog {
        id: runAsk

        title: qsTr("Run command")
        iconName: "play"
        text: qsTr("The command that runs this project, in its folder.")
        asks: true
        okText: qsTr("Save and run")
        placeholder: "cargo run"
        onOpened: value = con.st.runCommand || con.st.runGuess || ""
        onAccepted: v => {
            con.act("runCommand", {"command": v});
            con.run(v);
        }
    }
}
