pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The pane's Terminal: the project's Run command (asked the first time, with a guess from the
// project's files), what it prints, and a line to run another. Each runs in your shell in the
// project folder; Stop ends it. No approvals: it's yours. It isn't a full terminal: for an editor
// or a pager, "Open in system terminal".
Item {
    id: con

    property var st: ({})
    readonly property var term: st.term || {"running": false, "cmd": "", "text": "", "exit": null}

    signal act(string name, var args)

    function run(cmd: string) {
        const c = cmd.trim();
        if (c === "")
            return;
        act("termRun", {"command": c});
    }

    // the tool row: Run, the command, Stop, Open in system terminal
    Item {
        id: tool

        width: parent.width
        height: Theme.barHeight

        Row {
            x: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space6

            PushButton {
                objectName: "code-term-run"
                size: "sm"
                kind: "primary"
                iconName: "play"
                text: qsTr("Run")
                enabled: !con.term.running && !!con.st.project
                onClicked: {
                    if (con.st.runCommand)
                        con.run(con.st.runCommand);
                    else
                        runAsk.ask();
                }
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, tool.width - x - right.width - Theme.space24)
                elide: Text.ElideRight
                text: con.st.runCommand ? con.st.runCommand : qsTr("no Run command yet")
                color: con.st.runCommand ? Theme.textCode : Theme.textFaint
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
            }
        }

        Row {
            id: right

            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space2

            PushButton {
                visible: con.term.running
                size: "sm"
                iconName: "octagon-pause"
                text: qsTr("Stop")
                onClicked: con.act("termStop", {})
            }

            IconButton {
                iconName: "pencil"
                text: qsTr("Change the Run command")
                enabled: !!con.st.project
                onClicked: runAsk.ask()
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

    // what it printed
    Rectangle {
        y: tool.height
        width: parent.width
        height: line.y - y
        color: Theme.inset

        Flickable {
            id: flick

            anchors.fill: parent
            anchors.margins: Theme.space8
            clip: true
            contentHeight: out.implicitHeight
            boundsBehavior: Flickable.StopAtBounds
            onContentHeightChanged: if (!moving)
                contentY = Math.max(0, contentHeight - height)

            ScrollBar.vertical: Scroller {}

            TextEdit {
                id: out

                width: flick.width
                readOnly: true
                selectByMouse: true
                wrapMode: Text.WrapAnywhere
                textFormat: TextEdit.PlainText
                text: con.term.cmd === "" ? "" : "$ " + con.term.cmd + "\n" + (con.term.cut ? "…\n" : "") + con.term.text
                color: Theme.textCode
                selectionColor: Theme.selection
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSize
            }
        }

        Text {
            visible: con.term.cmd === ""
            anchors.centerIn: parent
            width: parent.width - 2 * Theme.space24
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: qsTr("Run the project, or type a command below. It runs in your shell, in the project folder, and asks nobody: it's yours.")
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }

        Text {
            visible: !!con.term.exit
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: Theme.space8
            text: con.term.exit || ""
            color: Theme.textFaint
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }
    }

    // a command of your own
    Rectangle {
        id: line

        y: parent.height - height
        width: parent.width
        height: Math.round(36 * Theme.zoom)
        color: Theme.bg1

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.line
        }

        Text {
            id: prompt

            x: Theme.space12
            anchors.verticalCenter: parent.verticalCenter
            text: "$"
            color: Theme.textFaint
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSize
        }

        TextField {
            id: cmdField

            objectName: "code-term-input"
            anchors.left: prompt.right
            anchors.leftMargin: Theme.space6
            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            enabled: !!con.st.project && !con.term.running
            placeholderText: con.term.running ? qsTr("a command is running") : qsTr("a command to run in the project")
            placeholderTextColor: Theme.textFaint
            color: Theme.text
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSize
            background: null
            onAccepted: {
                con.run(text);
                text = "";
            }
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
