pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The Code screen's composer: Enter sends (a message while the agent works steers it), Shift+Enter
// a new line, Esc stops, Shift+Tab turns Plan mode on and off, Ctrl+V takes a picture or files.
// Over the text, the pictures that go with the next message; under it, the paperclip, Think, the
// mode, then what the agent is doing and Stop or Send.
Rectangle {
    id: c

    property var st: ({})
    property alias text: input.text
    readonly property alias thinkChip: think
    readonly property alias modeChip: modeChip
    readonly property alias modelChip: modelChip
    // the models (code_models.rs, `json`); null while there is no choice
    readonly property var models: st.models || null
    readonly property var worker: models ? models.now : null
    readonly property alias field: input
    readonly property bool running: st.running === true
    // a compaction the user asked for: Stop ends it, and what's sent waits for it
    readonly property bool compacting: st.compacting === true && !running
    // subagents work on after the turn: Stop ends them, and a message goes to the agent as ever
    readonly property int helpers: running || compacting ? 0 : st.helpers || 0
    // Stop beside Send
    readonly property bool both: compacting || helpers > 0
    // how long the older messages have been summed up, in seconds
    readonly property int summed: st.summingAt ? Math.max(0, Math.floor((Date.now() - st.summingAt) / 1000)) + clock * 0 : 0
    readonly property var card: st.card || null
    property int clock: 0
    readonly property var pics: st.pics || []

    signal act(string name, var args)
    signal thinkMenuRequested
    signal modeMenuRequested
    signal modelMenuRequested
    signal attachRequested
    // a key the docked card takes (Y, N, A, 1–9) while the composer is empty
    signal cardKey(int key, var event)

    function focusInput() {
        input.forceActiveFocus();
        input.cursorPosition = input.length;
    }

    // Enter. The words stay until the engine has taken them (`change` takes them out); what it can't
    // take stays here, and a toast says why.
    function submit() {
        if (c.card && c.card.kind === "question")
            act("answer", {"i": c.card.i});
        else if (c.card && c.card.kind === "plan")
            act("keepPlanning", {"i": c.card.i});
        else
            act("send", {});
    }

    // The engine changed the words from `was` to `now` (sent, given back, a file's path put in):
    // what was typed since `was` stays, after them.
    function change(was: string, now: string) {
        const t = input.text;
        if (t === now)
            return;
        if (t === was || t === "")
            input.text = now;
        else if (now === "")
            input.text = t.startsWith(was) ? t.slice(was.length).replace(/^\s+/, "") : t;
        else if (now.endsWith(was))
            input.text = now.slice(0, now.length - was.length) + t;
        else
            input.text = now + "\n" + t;
        input.cursorPosition = input.length;
    }

    // the message here waits for something that passes by itself
    readonly property string waits: st.waits || ""
    readonly property string waitText: waits === "" ? "" : waits === "model" ? qsTr("goes when the model is ready") : waits === "compact" ? qsTr("goes after the compaction") : waits === "pictures" ? qsTr("goes when the pictures are in") : qsTr("goes when the agent is ready")

    implicitHeight: col.implicitHeight
    radius: Theme.radius
    color: enabled ? Theme.bg2 : Theme.bg1
    border.color: input.activeFocus ? Theme.lineHover : Theme.lineStrong

    function modeName(m: string): string {
        return m === "review" ? qsTr("Review") : m === "turbo" ? qsTr("Turbo") : m === "plan" ? qsTr("Plan") : qsTr("Ask");
    }

    function modeColor(m: string): color {
        return m === "review" ? Theme.modeReview : m === "turbo" ? Theme.modeTurbo : m === "plan" ? Theme.modePlan : Theme.modeAsk;
    }

    function since(s: int): string {
        const m = Math.floor(s / 60);
        const r = s % 60;
        return m + ":" + (r < 10 ? "0" : "") + r;
    }

    Timer {
        interval: 1000
        repeat: true
        running: c.running || c.helpers > 0 || (c.st.summingAt || 0) > 0
        onTriggered: c.clock++
    }

    Column {
        id: col

        width: parent.width

        // the pictures for the next message
        Flow {
            visible: c.pics.length > 0 || (c.st.picsOnWay || 0) > 0
            x: Theme.space12
            width: parent.width - 2 * Theme.space12
            topPadding: Theme.space10
            spacing: Theme.space6

            Repeater {
                model: c.pics

                Rectangle {
                    id: chip

                    required property string modelData
                    required property int index

                    width: Math.round(48 * Theme.zoom)
                    height: width
                    radius: Theme.radiusSm
                    color: Theme.bg3
                    border.color: Theme.lineStrong
                    clip: true

                    Image {
                        anchors.fill: parent
                        anchors.margins: 1
                        fillMode: Image.PreserveAspectCrop
                        source: chip.modelData
                        asynchronous: true
                    }

                    IconButton {
                        anchors.right: parent.right
                        anchors.top: parent.top
                        width: Math.round(18 * Theme.zoom)
                        height: width
                        iconSize: Theme.iconSm
                        iconName: "x"
                        text: qsTr("Take the picture out")
                        onClicked: c.act("unpic", {"i": chip.index})
                    }
                }
            }

            Rectangle {
                visible: (c.st.picsOnWay || 0) > 0
                width: Math.round(48 * Theme.zoom)
                height: width
                radius: Theme.radiusSm
                color: Theme.bg3
                border.color: Theme.lineStrong

                Spinner {
                    anchors.centerIn: parent
                }
            }
        }

        ScrollView {
            id: scroll

            width: parent.width
            height: Math.min(Math.max(input.implicitHeight, Math.round(44 * Theme.zoom)), Math.round(200 * Theme.zoom))

            TextArea {
                id: input

                objectName: "code-input"
                leftPadding: Theme.space12
                rightPadding: Theme.space12
                topPadding: Theme.space12
                bottomPadding: Theme.space6
                wrapMode: TextArea.Wrap
                color: Theme.text
                placeholderTextColor: Theme.textMuted
                selectionColor: Theme.selection
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeProse
                placeholderText: {
                    if (!c.st.project)
                        return qsTr("Open a project folder to give the agent a task");
                    if (c.st.down)
                        return qsTr("The agent isn't running");
                    if (c.card && c.card.kind === "question")
                        return qsTr("Or type your own answer");
                    if (c.card && c.card.kind === "plan")
                        return qsTr("Type what to change, then choose Keep planning");
                    if (c.running)
                        return qsTr("Steer the agent: it reads this at its next step");
                    if (c.st.mode === "plan")
                        return qsTr("Describe the task: the agent plans first, nothing changes until you say so");
                    return qsTr("Give the agent a task");
                }
                background: null
                onTextChanged: Code.setInput(text)

                Keys.onPressed: event => {
                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                        event.accepted = true;
                        c.submit();
                    } else if (event.key === Qt.Key_Escape) {
                        if (c.running || c.both || c.waits !== "") {
                            event.accepted = true;
                            c.act(c.running || c.waits === "" ? "stop" : "unsend", {});
                        }
                    } else if (event.key === Qt.Key_Backtab) {
                        event.accepted = true;
                        c.act("planKey", {});
                    } else if (event.key === Qt.Key_V && (event.modifiers & Qt.ControlModifier)) {
                        if (Code.paste())
                            event.accepted = true;
                    } else if (input.text === "" && c.card && event.modifiers === Qt.NoModifier) {
                        c.cardKey(event.key, event);
                    }
                }
            }
        }

        // the controls. With little room the chips give up their words one after the other (their
        // menus say them), and what the agent is doing shows only where it fits.
        Item {
            id: bar

            readonly property real units: width / Theme.zoom
            // (Stop beside Send takes more of it)
            readonly property bool narrow: units < (c.both ? 470 : 400)
            readonly property bool tiny: units < (c.models ? 330 : 270) + (c.both ? 140 : 0)

            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Row {
                id: chips

                x: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "paperclip"
                    text: qsTr("Attach pictures")
                    enabled: c.st.takesPictures === true
                    onClicked: c.attachRequested()
                }

                Chip {
                    id: think

                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "lightbulb"
                    text: bar.narrow ? "" : qsTr("Think")
                    Accessible.name: qsTr("Think: %1").arg(level)
                    value: bar.tiny ? "" : level

                    readonly property string level: {
                        // (the level the model at work has, nearest to the one picked)
                        const t = (c.models ? c.models.think : c.st.think) || "high";
                        // (Glimmer has no Off: the menu says it's the same as Low)
                        if (t === "off" && c.worker && c.worker.glimmer)
                            return qsTr("Low");
                        return t === "off" ? qsTr("Off") : t === "low" ? qsTr("Low") : t === "max" ? qsTr("Max") : qsTr("High");
                    }
                    menu: true
                    onClicked: c.thinkMenuRequested()
                }

                Chip {
                    id: modeChip

                    objectName: "code-mode"
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: c.st.mode === "plan" ? "list-checks" : c.st.mode === "turbo" ? "zap" : c.st.mode === "review" ? "git-compare" : "shield"
                    iconColor: c.modeColor(c.st.mode || "ask")
                    text: bar.tiny ? "" : c.modeName(c.st.mode || "ask")
                    Accessible.name: qsTr("Approval mode: %1").arg(c.modeName(c.st.mode || "ask"))
                    menu: true
                    enabled: !!c.st.project
                    onClicked: c.modeMenuRequested()
                }

                // the model at work, and whether it is on this computer
                Chip {
                    id: modelChip

                    readonly property string goesTo: c.worker ? c.worker.goesTo : ""
                    readonly property string name: c.worker ? c.worker.name : qsTr("Pick a model")

                    objectName: "code-model"
                    visible: c.models !== null
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: !c.worker ? "circle-alert" : goesTo !== "" ? "globe" : "cpu"
                    iconColor: !c.worker ? Theme.warn : goesTo !== "" ? Theme.accent : Theme.textMuted
                    // (a narrow composer keeps the icon)
                    text: c.width < Math.round(600 * Theme.zoom) ? "" : name.length > 22 ? name.slice(0, 21) + "…" : name
                    menu: true
                    Accessible.name: qsTr("Model: %1").arg(name)
                    onClicked: c.modelMenuRequested()

                    Loader {
                        anchors.fill: parent
                        active: modelChip.hovered

                        sourceComponent: Tip {
                            text: modelChip.goesTo !== "" ? qsTr("%1 · not on this computer: what the agent reads goes to %2").arg(modelChip.name).arg(modelChip.goesTo) : qsTr("%1 · on this computer").arg(modelChip.name)
                            visible: !modelChip.down
                        }
                    }
                }
            }

            Row {
                id: ends

                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space10

                Row {
                    id: doing

                    visible: (c.running || c.card !== null || (c.both && c.waits === "")) && bar.width - chips.x - chips.width - 3 * Theme.space10 - Theme.space8 - (c.running ? stopButton.width : c.both ? stopButton.width + Theme.space10 + sendButton.width : sendButton.width) >= implicitWidth
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space6

                    StatusDot {
                        anchors.verticalCenter: parent.verticalCenter
                        tone: c.card && c.card.kind === "approval" ? "busy" : "ok"
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: {
                            const from = c.helpers > 0 ? c.st.helpersAt : c.st.turnAt;
                            const t = c.since(from ? Math.max(0, Math.floor((Date.now() - from) / 1000)) + c.clock * 0 : 0);
                            if (c.card && c.card.kind === "approval")
                                return (c.helpers > 0 ? qsTr("subagent waiting for you · %1") : qsTr("waiting for you · %1")).arg(t);
                            if (c.card)
                                return qsTr("the agent asked · %1").arg(t);
                            if (c.waits !== "")
                                return c.waitText;
                            if (c.st.stopping || (c.helpers > 0 && c.st.helpersStopping))
                                return qsTr("stopping…");
                            if (c.helpers > 0)
                                return (c.helpers === 1 ? qsTr("1 subagent working · %1") : qsTr("%1 subagents working · %2").arg(c.helpers)).arg(t);
                            if (c.st.summingAt)
                                return qsTr("compacting") + " · " + c.since(c.summed);
                            return (c.st.phase && c.st.phase !== "" ? c.st.phase : qsTr("working")) + " · " + t;
                        }
                        color: c.card && c.card.kind === "approval" ? Theme.warn : c.card ? Theme.accent : Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }

                PushButton {
                    id: stopButton

                    objectName: "code-stop"
                    visible: c.running || c.both
                    enabled: c.compacting ? c.st.stopping !== true : c.helpers === 0 || c.st.helpersStopping !== true
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "octagon-pause"
                    text: qsTr("Stop")
                    hint: bar.units < (c.both ? 510 : 330) || (c.both && c.waits !== "") ? "" : "Esc"
                    onClicked: c.act("stop", {})
                }

                Text {
                    id: waitWords

                    visible: !c.running && c.waits !== "" && bar.width - chips.x - chips.width - 3 * Theme.space10 - Theme.space8 - unsendButton.width - (stopButton.visible ? stopButton.width + Theme.space10 : 0) >= implicitWidth
                    anchors.verticalCenter: parent.verticalCenter
                    text: c.waitText
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                // the message goes by itself: this takes it back (an edit does too)
                PushButton {
                    id: unsendButton

                    objectName: "code-unsend"
                    visible: !c.running && c.waits !== ""
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "x"
                    text: qsTr("Don't send yet")
                    hint: bar.units < 330 ? "" : "Esc"
                    onClicked: c.act("unsend", {})
                }

                PushButton {
                    id: sendButton

                    visible: !c.running && c.waits === ""
                    anchors.verticalCenter: parent.verticalCenter
                    kind: "primary"
                    iconName: bar.units < 330 ? "" : "arrow-up"
                    text: c.card && c.card.kind === "question" ? qsTr("Answer") : c.card && c.card.kind === "plan" ? qsTr("Keep planning") : qsTr("Send")
                    enabled: c.card !== null && c.card.kind === "plan" || (input.text.trim() !== "" || c.pics.length > 0)
                    onClicked: c.submit()
                }
            }
        }
    }
}
