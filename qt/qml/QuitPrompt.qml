pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The quit prompt: the one the window opens when quitting would end something, for Chat and the
// Code screen alike. It replaces the foundation's prompt and the Running list's own
// (RunningQuitPrompt). Design: SPEC section 6 "Quit prompt", the words in section 8, what each
// choice does in section 9; pictures design/screens/quit-*.png.
//
// What it lists falls in two groups, and the prompt says which is which:
// - what stops whatever the user picks: the coding agent's task, the processes it started (its
//   commands, terminals and anything they left, "from last time" ones too), its MCP servers, and a
//   reply on its way. The agent (DeepSeek Harness) ends with LocalLM, and these with it;
// - what can keep running after LocalLM quits: the local model server and the tools LocalLM
//   launched (OpenCode, Aider, Hermes…), each its own program.
// "Leave them and quit" is there only while the second group has something: with nothing to
// leave it would do what "Stop them and quit" does.
//
// Cancel has the keyboard: Enter and Esc change nothing. Answers by `answered("cancel" | "leave" |
// "stop")`; the prompt has closed by then.
Popup {
    id: prompt

    // ---- what it lists: plain values, read when it opens and followed while it is open

    // The coding agent's processes that are alive (running or stopping), oldest first: objects
    // with the Running list's roles (key, kind, label, project, status, exitCode, startedMs,
    // endedMs, addresses; RunningWatch.qml says what each is). Rows from last time (kind
    // "leftover") are among them. MCP servers are not: they go in `servers`.
    property var processes: []
    // The MCP servers the coding agent runs, by name: "github", "filesystem".
    property var servers: []
    // A session of the Code screen's is working: its title ("" when it has none yet), and its
    // project's folder.
    property bool task: false
    property string taskTitle: ""
    property string taskProject: ""
    // A Chat reply is on its way, and the chat's title ("" when not known).
    property bool generating: false
    property string replyChat: ""
    // The user's other devices with a reply on its way from this computer's model: it goes through
    // LocalLM, so it ends with it, whatever happens to the model.
    property var devices: []
    // What can keep running after LocalLM quits: the local model server, the tools LocalLM
    // launched. A string each ("OpenCode — panel-rs"), or {label, detail}: {label: "Qwen4 35B
    // Unbound", detail: "local model · localhost:8080"}.
    property var keeps: []
    // The clock the processes' times are counted to (the window's RunningWatch). Without one the
    // prompt keeps its own, which ticks while it is open.
    property RunningWatch watch: null
    // how many processes are named before "and 3 more"; the same for `keeps`
    property int named: 4

    // ---- what it says back

    // "cancel": nothing happens. "leave": quit; `keeps` keep running, the rest stops. "stop": stop
    // everything, then quit.
    signal answered(string choice)
    // the same as answered("leave") and answered("stop"), for the window's present wiring
    signal leaveRequested
    signal stopRequested

    // ---- read from the inputs

    readonly property RunningWatch clock: watch ?? ownClock
    // a button answered: the prompt's closing isn't a Cancel
    property bool answering: false
    readonly property int processCount: processes ? processes.length : 0
    // of those, the subagents: they aren't processes
    readonly property int helperCount: processCount > 0 ? Array.from(processes).filter(p => p.kind === "helper").length : 0
    // what of the agent's runs, in words
    readonly property string runningWords: {
        const n = processCount - helperCount;
        const procs = n === 1 ? qsTr("1 process") : qsTr("%1 processes").arg(n);
        const subs = helperCount === 1 ? qsTr("1 subagent") : qsTr("%1 subagents").arg(helperCount);
        const what = helperCount === 0 ? procs : n === 0 ? subs : qsTr("%1 and %2").arg(subs).arg(procs);
        return (processCount === 1 ? qsTr("%1 is running") : qsTr("%1 are running")).arg(what);
    }
    readonly property int deviceCount: devices ? devices.length : 0
    readonly property int keepCount: keeps ? keeps.length : 0
    readonly property var shownProcesses: processCount > 0 ? Array.from(processes).slice(0, named) : []
    readonly property var shownKeeps: keepCount > 0 ? Array.from(keeps).slice(0, named) : []
    readonly property var serverNames: servers ? Array.from(servers) : []
    // rows of the group that stops either way
    readonly property int stopCount: processCount + (task ? 1 : 0) + (generating ? 1 : 0) + deviceCount + (serverNames.length > 0 ? 1 : 0)
    readonly property bool canLeave: keepCount > 0
    readonly property bool both: stopCount > 0 && canLeave
    // one thing in all: the buttons say "it"
    readonly property bool one: stopCount + keepCount === 1
    // the first line, when the prompt has only one group (with two, each well has its label)
    readonly property string lead: {
        if (both)
            return "";
        if (canLeave)
            return keepCount === 1 ? qsTr("%1 LocalLM started is running: stop it, or leave it running?").arg(strong(qsTr("1 program"))) : qsTr("%1 LocalLM started are running: stop them, or leave them running?").arg(strong(qsTr("%1 programs").arg(keepCount)));
        if (processCount > 0)
            return (processCount === 1 ? qsTr("%1; quitting stops it.") : qsTr("%1; quitting stops them.")).arg(strong(runningWords));
        if (task)
            return qsTr("%1; quitting stops it.").arg(strong(qsTr("The coding agent is in the middle of a task")));
        if (generating)
            return qsTr("%1: quitting stops it and keeps what has come so far.").arg(strong(qsTr("A reply is on its way")));
        if (deviceCount > 0)
            return qsTr("%1; quitting cuts it off.").arg(strong(qsTr("Another device of yours is getting a reply")));
        return qsTr("Nothing is running any more.");
    }

    // Asks. `r` is what the window gathered; any key may be missing. The foundation's
    // `Backend.running()` gives {items, generating}: `items` are `keeps`.
    function ask(r: var) {
        processes = r.processes ?? [];
        servers = r.servers ?? [];
        task = r.task ?? false;
        taskTitle = r.taskTitle ?? "";
        taskProject = r.taskProject ?? "";
        generating = r.generating ?? false;
        replyChat = r.replyChat ?? "";
        devices = r.devices ?? [];
        keeps = r.keeps ?? r.items ?? [];
        open();
    }

    function answer(choice: string) {
        answering = true;
        close();
        answered(choice);
        if (choice === "leave")
            leaveRequested();
        else if (choice === "stop")
            stopRequested();
    }

    // words in the text's own colour, in the dimmer sentence; only numbers and fixed words go in
    function strong(words: string): string {
        return "<font color=\"" + Theme.text + "\">" + words + "</font>";
    }

    // a folder by its name: "/home/you/code/tollbooth" is "tollbooth"
    function folder(path: string): string {
        const parts = path.split(/[\\/]+/).filter(p => p !== "");
        return parts.length > 0 ? parts[parts.length - 1] : path;
    }

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.round(460 * Theme.zoom)
    // the most the prompt may be high: a long list scrolls inside it, 32 px from the window's edges
    readonly property real room: parent ? parent.height - 2 * Theme.space32 : 100000
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    onOpened: {
        ownClock.now = Date.now();
        // (from elsewhere first: a Cancel that kept the keyboard from the last time keeps the
        // reason it got it by, and a click's reason draws no focus ring)
        foot.forceActiveFocus();
        cancel.forceActiveFocus(Qt.TabFocusReason);
    }
    // Esc, or anything else that closes it without an answer, is Cancel
    onClosed: {
        if (!answering)
            answered("cancel");
        answering = false;
    }

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
        inset: 0
    }

    // the prompt's own clock, when the window gives none
    RunningWatch {
        id: ownClock

        ticking: false
    }

    Timer {
        interval: 1000
        repeat: true
        running: prompt.visible && !prompt.watch && prompt.processCount > 0
        onTriggered: ownClock.now = Date.now()
    }

    // A small-caps label over a well.
    component Caps: Text {
        width: parent ? parent.width : implicitWidth
        topPadding: Theme.space2
        color: Theme.textMuted
        textFormat: Text.PlainText
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    // The inset box the rows stand in.
    component Well: Rectangle {
        default property alias rows: inner.data

        width: parent ? parent.width : 0
        height: inner.height + 2
        radius: Theme.radius
        color: Theme.inset
        border.color: Theme.lineStrong

        Column {
            id: inner

            x: 1
            y: 1
            width: parent.width - 2
        }
    }

    // A row that isn't a process: the task, a reply, the MCP servers, the model, a tool. Its first
    // line in the interface's type, its second (if any) in the metadata voice.
    component Line: Item {
        id: line

        property string title
        property string detail: ""
        // "dot": runs; "spin": at work
        property string sign: "dot"
        property bool last: false

        width: parent ? parent.width : 0
        height: Math.round((detail !== "" ? 42 : 32) * Theme.zoom)

        Item {
            id: mark

            x: Theme.space10
            y: words.y
            width: Math.round(14 * Theme.zoom)
            height: title.height

            StatusDot {
                anchors.centerIn: parent
                visible: line.sign === "dot"
                tone: "ok"
            }

            Spinner {
                anchors.centerIn: parent
                visible: line.sign === "spin"
                size: Math.round(11 * Theme.zoom)
            }
        }

        Column {
            id: words

            x: mark.x + mark.width + Math.round(9 * Theme.zoom)
            y: Math.round((line.height - (line.last ? 0 : 1) - height) / 2)
            width: line.width - x - Theme.space10
            spacing: Math.round(1 * Theme.zoom)

            Text {
                id: title

                width: parent.width
                height: Math.round(17 * Theme.zoom)
                verticalAlignment: Text.AlignVCenter
                text: line.title
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            Text {
                width: parent.width
                height: Math.round(15 * Theme.zoom)
                visible: line.detail !== ""
                verticalAlignment: Text.AlignVCenter
                text: line.detail
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            visible: !line.last
            color: Theme.line
        }
    }

    // "and 3 more", under the rows a well names
    component More: Item {
        property int count: 0

        width: parent ? parent.width : 0
        height: Math.round(26 * Theme.zoom)
        visible: count > 0

        Text {
            x: Math.round(33 * Theme.zoom)
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("and %1 more").arg(parent.count)
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }
    }

    contentItem: Column {
        Item {
            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Text {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Quit LocalLM?")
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
                Keys.onReturnPressed: click()
                Keys.onEnterPressed: click()
                onClicked: prompt.answer("cancel")
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Flickable {
            id: scroll

            width: parent.width
            height: Math.max(0, Math.min(contentHeight, prompt.room - Math.round(40 * Theme.zoom) - foot.height))
            contentWidth: width
            contentHeight: body.height + Math.round(14 * Theme.zoom) + Theme.space4
            clip: contentHeight > height
            interactive: contentHeight > height
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: Scroller {}

            Column {
                id: body

                x: Theme.space16
                y: Math.round(14 * Theme.zoom)
                width: scroll.width - 2 * Theme.space16
                spacing: Theme.space10

                Text {
                    objectName: "lead"
                    width: body.width
                    visible: prompt.lead !== ""
                    text: prompt.lead
                    textFormat: Text.StyledText
                    wrapMode: Text.WordWrap
                    lineHeight: Math.round(19 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                // ---- what stops either way

                Column {
                    width: body.width
                    visible: prompt.stopCount > 0
                    spacing: Theme.space6

                    Caps {
                        objectName: "stopsLabel"
                        visible: prompt.both
                        text: qsTr("Stops when LocalLM quits")
                    }

                    Well {
                        objectName: "stopsWell"

                        Line {
                            visible: prompt.generating
                            sign: "spin"
                            title: prompt.replyChat !== "" ? qsTr("Reply in “%1”").arg(prompt.replyChat) : qsTr("A reply")
                            detail: qsTr("being written · what has come so far is kept")
                            last: prompt.deviceCount === 0 && !prompt.task && prompt.processCount === 0 && prompt.serverNames.length === 0
                        }

                        Repeater {
                            model: prompt.devices

                            Line {
                                required property string modelData
                                required property int index

                                sign: "spin"
                                title: qsTr("Reply to %1").arg(modelData)
                                detail: qsTr("being written · is cut off when LocalLM quits")
                                last: index === prompt.deviceCount - 1 && !prompt.task && prompt.processCount === 0 && prompt.serverNames.length === 0
                            }
                        }

                        Line {
                            visible: prompt.task
                            sign: "spin"
                            title: prompt.taskTitle !== "" ? prompt.taskTitle : qsTr("The coding agent's task")
                            detail: prompt.taskProject !== "" ? qsTr("task in progress · %1").arg(prompt.folder(prompt.taskProject)) : qsTr("task in progress")
                            last: prompt.processCount === 0 && prompt.serverNames.length === 0
                        }

                        Repeater {
                            model: prompt.shownProcesses

                            delegate: RunningRow {
                                required property var modelData
                                required property int index

                                width: parent ? parent.width : 0
                                watch: prompt.clock
                                plain: true
                                last: index === prompt.shownProcesses.length - 1 && prompt.processCount <= prompt.shownProcesses.length && prompt.serverNames.length === 0
                                key: modelData.key ?? ""
                                kind: modelData.kind ?? "process"
                                label: modelData.label ?? ""
                                project: modelData.project ?? ""
                                status: modelData.status ?? "running"
                                exitCode: modelData.exitCode ?? -1
                                startedMs: modelData.startedMs ?? 0
                                endedMs: modelData.endedMs ?? 0
                                addresses: modelData.addresses ?? ""
                            }
                        }

                        More {
                            count: prompt.processCount - prompt.shownProcesses.length

                            Rectangle {
                                anchors.bottom: parent.bottom
                                width: parent.width
                                height: 1
                                visible: prompt.serverNames.length > 0
                                color: Theme.line
                            }
                        }

                        Line {
                            visible: prompt.serverNames.length > 0
                            title: prompt.serverNames.length === 1 ? qsTr("1 MCP server") : qsTr("%1 MCP servers").arg(prompt.serverNames.length)
                            detail: prompt.serverNames.join(" · ")
                            last: true
                        }
                    }
                }

                // ---- what can keep running

                Column {
                    width: body.width
                    visible: prompt.canLeave
                    spacing: Theme.space6

                    Caps {
                        objectName: "keepsLabel"
                        visible: prompt.both
                        text: qsTr("Can keep running")
                    }

                    Well {
                        objectName: "keepsWell"

                        Repeater {
                            model: prompt.shownKeeps

                            delegate: Line {
                                required property var modelData
                                required property int index

                                title: typeof modelData === "string" ? modelData : (modelData.label ?? "")
                                detail: typeof modelData === "string" ? "" : (modelData.detail ?? "")
                                last: index === prompt.shownKeeps.length - 1 && prompt.keepCount <= prompt.shownKeeps.length
                            }
                        }

                        More {
                            count: prompt.keepCount - prompt.shownKeeps.length
                        }
                    }
                }

                // the last well stands 12 px over the buttons' row
                Item {
                    width: 1
                    height: Theme.space2
                    visible: prompt.stopCount > 0 || prompt.canLeave
                }
            }
        }

        Item {
            id: foot

            width: parent.width
            height: Theme.controlLg + Theme.space10 + Theme.space12

            Rectangle {
                width: parent.width
                height: 1
                visible: scroll.interactive
                color: Theme.line
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                y: Theme.space10
                spacing: Theme.space6

                PushButton {
                    id: cancel

                    objectName: "cancel"
                    size: "lg"
                    text: qsTr("Cancel")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: prompt.answer("cancel")
                }

                PushButton {
                    objectName: "leave"
                    size: "lg"
                    visible: prompt.canLeave
                    text: prompt.keepCount === 1 ? qsTr("Leave it and quit") : qsTr("Leave them and quit")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: prompt.answer("leave")
                }

                PushButton {
                    objectName: "stop"
                    size: "lg"
                    kind: prompt.stopCount + prompt.keepCount > 0 ? "danger" : "primary"
                    text: prompt.stopCount + prompt.keepCount === 0 ? qsTr("Quit") : prompt.one ? qsTr("Stop it and quit") : qsTr("Stop them and quit")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: prompt.answer("stop")
                }
            }
        }
    }

    enter: Transition {
        NumberAnimation {
            property: "opacity"
            from: 0
            to: 1
            duration: Theme.dur
        }
    }
}
