pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// What waits for you, docked above the composer (design/components/gates.png):
// - an approval: what will run, then Allow (Y), Always allow (A), Deny (N); what asks in every mode
//   says why in amber, with no Always allow;
// - a question of the agent's (Plan mode): a button per option (1–9), or an answer typed below;
// - its plan: Build in Ask / Review / Turbo (1–3), Keep planning (N), Build it (Y);
// - a project's own MCP servers: Allow it / Don't allow.
// `card` is the Code thread's JSON (code.rs, `card_json`), or `mcp` its `mcpAsk`.
Rectangle {
    id: c

    property var card: null
    // the height there is for it
    property int room: 100000
    property var mcp: null
    property string mode: "ask"
    // the composer's text, for Keep planning and a typed answer
    property string typed: ""
    readonly property string kind: mcp ? "mcp" : card ? card.kind : ""
    readonly property bool amber: kind === "approval" || kind === "mcp"
    readonly property color edge: amber ? Theme.warn : Theme.accent
    property string buildPick: card && card.build ? card.build : "ask"

    // who builds the plan (code_models.rs, `build_json`), and whether the plan waits for it
    readonly property var maker: kind === "plan" && card.with ? card.with : null
    readonly property bool waits: !!maker && maker.waits
    property int waited: 0

    // the question, or the plan (its own property: the card is read again at each update, and its
    // words are laid out only when they change)
    readonly property string words: kind === "plan" || kind === "question" ? card.text : ""

    signal act(string name, var args)

    onWaitsChanged: waited = 0

    Timer {
        interval: 1000
        repeat: true
        running: c.waits
        onTriggered: c.waited++
    }

    visible: kind !== ""
    implicitHeight: col.implicitHeight
    radius: Theme.radius
    color: Theme.bg2
    border.color: amber ? Theme.warnLine : Theme.accentLine

    // keys: the card's own, while it shows and the terminal doesn't have them
    function key(k: int): bool {
        if (kind === "approval") {
            if (k === Qt.Key_Y) {
                act("allow", {"i": card.i});
                return true;
            }
            if (k === Qt.Key_A && card.always) {
                act("always", {"i": card.i});
                return true;
            }
            if (k === Qt.Key_N) {
                act("deny", {"i": card.i});
                return true;
            }
        } else if (kind === "question") {
            const n = k - Qt.Key_1;
            if (n >= 0 && n < Math.min(9, card.options.length)) {
                act("choose", {"i": card.i, "n": n});
                return true;
            }
        } else if (kind === "plan") {
            const n = k - Qt.Key_1;
            if (n >= 0 && n < 3) {
                c.buildPick = ["ask", "review", "turbo"][n];
                act("buildIn", {"mode": c.buildPick});
                return true;
            }
            if (k === Qt.Key_Y) {
                act("build", {"i": card.i});
                return true;
            }
            if (k === Qt.Key_N) {
                act("keepPlanning", {"i": card.i, "text": c.typed});
                return true;
            }
        }
        return false;
    }

    component Caps: Text {
        color: c.edge
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    // the 3 px bar on the left
    Rectangle {
        x: 0
        width: 3
        height: parent.height
        radius: 1
        color: c.edge
    }

    Column {
        id: col

        x: 3
        width: parent.width - 3

        // the header
        Item {
            width: parent.width
            height: Math.round(28 * Theme.zoom)

            Row {
                id: what

                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    name: c.kind === "plan" ? "list-checks" : c.kind === "question" ? "message-circle" : c.kind === "mcp" ? "plug" : "shield-question-mark"
                    size: Theme.iconSm
                    color: c.edge
                }

                Caps {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, col.width - x - 2 * Theme.space12)
                    elide: Text.ElideRight
                    text: c.kind === "plan" ? qsTr("The agent's plan") : c.kind === "question" ? qsTr("The agent asks") : c.kind === "mcp" ? qsTr("This project's own MCP servers") : qsTr("Approval needed · %1").arg(c.card ? c.card.what : "")
                }
            }

            // (only where there is room for all of it)
            Text {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                visible: x >= what.x + what.width + Theme.space12
                text: c.kind === "plan" ? qsTr("Plan mode · nothing changes until you say so") : c.kind === "question" ? qsTr("pick one, or type your own answer") : c.kind === "mcp" ? qsTr("nothing starts before you answer") : c.card && c.card.reason && c.mode === "plan" ? qsTr("Plan mode · asks for this one") : c.card && c.card.reason ? qsTr("asks in every mode") : c.mode === "ask" ? qsTr("Ask mode · asks before every change") : ""
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
            }

            Rectangle {
                y: parent.height - 1
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        // the body
        Column {
            id: body

            x: Theme.space12
            width: parent.width - 2 * Theme.space12
            topPadding: Theme.space10
            bottomPadding: Theme.space10
            spacing: Theme.space8

            Text {
                visible: c.kind === "approval" && c.card.reason
                width: parent.width
                wrapMode: Text.Wrap
                text: c.card && c.card.reason ? c.card.reason : ""
                color: Theme.warn
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            Text {
                visible: c.kind === "approval" && text !== ""
                width: parent.width
                wrapMode: Text.Wrap
                text: c.kind === "approval" ? (c.card.description !== "" ? c.card.description : c.card.label + (c.card.target !== "" ? " " + c.card.target : "")) : ""
                color: Theme.textProse
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            // the command, as it will run
            Rectangle {
                visible: c.kind === "approval" && c.card.command !== ""
                width: parent.width
                height: cmd.implicitHeight + 2 * Theme.space8
                radius: Theme.radiusSm
                color: Theme.inset
                border.color: Theme.line

                Text {
                    id: cmd

                    x: Theme.space10
                    y: Theme.space8
                    width: parent.width - 2 * Theme.space10 - Theme.space20
                    wrapMode: Text.WrapAnywhere
                    textFormat: Text.PlainText
                    text: c.kind === "approval" ? "$ " + c.card.command : ""
                    color: Theme.textCode
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSize
                }

                IconButton {
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space4
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "copy"
                    text: qsTr("Copy the command")
                    onClicked: Tools.copy(c.card.command)
                }
            }

            CodeDiff {
                visible: c.kind === "approval" && c.card.diff !== null && c.card.diff !== undefined
                width: parent.width
                diff: c.kind === "approval" ? c.card.diff : null
            }

            Text {
                visible: c.kind === "approval" && c.card.input !== ""
                width: parent.width
                wrapMode: Text.WrapAnywhere
                maximumLineCount: 12
                elide: Text.ElideRight
                text: c.kind === "approval" ? c.card.input : ""
                color: Theme.textCode
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
            }

            // the question, or the plan (a long plan scrolls)
            Flickable {
                id: said

                // the card's height without these words
                readonly property real rest: {
                    let h = Math.round(28 * Theme.zoom) + body.topPadding + body.bottomPadding;
                    for (const k of body.children)
                        if (k !== said && k.visible && k.height > 0)
                            h += k.height + body.spacing;
                    return h;
                }

                visible: c.kind === "question" || c.kind === "plan"
                width: parent.width
                // (in a low window, what the rest of the card leaves of its room)
                height: Math.min(planText.implicitHeight, Math.round(320 * Theme.zoom), Math.max(Math.round(66 * Theme.zoom), c.room - rest))
                contentHeight: planText.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                ScrollBar.vertical: Scroller {}

                // set as a reply is: headings, lists and code with their room
                MessageBody {
                    id: planText

                    width: parent.width - Theme.space12
                    blocks: c.words !== "" ? Backend.blocks(c.words, Prose.look) : ""
                }
            }

            // the project's servers
            Repeater {
                model: c.kind === "mcp" ? c.mcp.servers : []

                // the name, what it runs (cut in the middle when long), the file that names it
                Item {
                    id: srv

                    required property var modelData

                    width: parent.width
                    height: srvName.implicitHeight

                    Text {
                        id: srvName

                        text: srv.modelData.name
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                        font.weight: Theme.weightStrong
                    }

                    Text {
                        x: srvName.width + Theme.space8
                        width: parent.width - x - srvFile.width - Theme.space8
                        anchors.baseline: srvName.baseline
                        text: srv.modelData.target
                        elide: Text.ElideMiddle
                        color: Theme.textCode
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }

                    Text {
                        id: srvFile

                        anchors.right: parent.right
                        anchors.baseline: srvName.baseline
                        text: srv.modelData.file
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }

            Text {
                visible: c.kind === "mcp"
                width: parent.width
                wrapMode: Text.Wrap
                text: c.mcp && c.mcp.changed ? qsTr("Some of them changed since you allowed them. They run commands on this computer with your rights.") : qsTr("They run commands on this computer with your rights. Allow them only if you trust this project.")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            // who builds it, when it isn't the one that planned, or isn't ready
            Row {
                visible: !!c.maker && (c.maker.other === true || c.maker.need !== "")
                spacing: Theme.space6

                Spinner {
                    visible: c.waits
                    anchors.verticalCenter: parent.verticalCenter
                }

                Icon {
                    visible: !c.waits
                    anchors.verticalCenter: parent.verticalCenter
                    name: c.maker && c.maker.need === "pick" ? "circle-alert" : c.maker && c.maker.goesTo ? "globe" : "cpu"
                    size: Theme.iconSm
                    color: c.maker && c.maker.need === "pick" ? Theme.warn : Theme.textMuted
                }

                Text {
                    objectName: "plan-maker"
                    anchors.verticalCenter: parent.verticalCenter
                    text: {
                        const m = c.maker;
                        if (!m)
                            return "";
                        if (c.waits)
                            return qsTr("%1 is loading · %2 s · it builds the plan as soon as it's ready").arg(m.name).arg(c.waited);
                        if (m.need === "pick")
                            return qsTr("The model for Build can't be used now: pick another one below.");
                        if (m.need === "start")
                            return qsTr("%1 builds it, and isn't running yet").arg(m.name);
                        if (m.need === "loading")
                            return qsTr("%1 builds it, and is still loading").arg(m.name);
                        return m.goesTo ? qsTr("%1 builds it · not on this computer: what it reads goes to %2").arg(m.name).arg(m.goesTo) : qsTr("%1 builds it, on this computer").arg(m.name);
                    }
                    color: c.maker && c.maker.need === "pick" ? Theme.warn : Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }

            // the buttons
            Flow {
                visible: c.kind === "question"
                width: parent.width
                spacing: Theme.space6

                Repeater {
                    model: c.kind === "question" ? c.card.options : []

                    PushButton {
                        required property string modelData
                        required property int index

                        text: modelData
                        hint: index < 9 ? String(index + 1) : ""
                        kind: index === 0 ? "primary" : "default"
                        onClicked: c.act("choose", {
                            "i": c.card.i,
                            "n": index
                        })
                    }
                }
            }

            Item {
                visible: c.kind === "approval" || c.kind === "plan" || c.kind === "mcp"
                width: parent.width
                height: Theme.controlLg + (covers.under ? covers.height + Theme.space4 : 0)

                Row {
                    id: answers

                    visible: c.kind === "approval"
                    y: Math.round((Theme.controlLg - height) / 2)
                    spacing: Theme.space8

                    PushButton {
                        kind: "primary"
                        text: qsTr("Allow")
                        hint: "Y"
                        onClicked: c.act("allow", {"i": c.card.i})
                    }

                    PushButton {
                        visible: c.kind === "approval" && c.card.always !== null && c.card.always !== undefined
                        text: qsTr("Always allow")
                        hint: "A"
                        onClicked: c.act("always", {"i": c.card.i})
                    }

                    PushButton {
                        kind: "ghost"
                        text: qsTr("Deny")
                        hint: "N"
                        onClicked: c.act("deny", {"i": c.card.i})
                    }
                }

                // what Always allow covers: beside the buttons, or under them where there's no room
                Text {
                    id: covers

                    readonly property bool under: visible && answers.width + Theme.space16 + implicitWidth > parent.width

                    visible: c.kind === "approval" && text !== ""
                    x: under ? 0 : parent.width - width
                    y: under ? Theme.controlLg + Theme.space4 : Math.round((Theme.controlLg - height) / 2)
                    width: under ? parent.width : implicitWidth
                    wrapMode: under ? Text.Wrap : Text.NoWrap
                    text: c.kind === "approval" && c.card.always ? c.card.always : ""
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                Row {
                    visible: c.kind === "plan"
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space8

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Build in")
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }

                    Segmented {
                        anchors.verticalCenter: parent.verticalCenter
                        options: [qsTr("Ask  1"), qsTr("Review  2"), qsTr("Turbo  3")]
                        current: ["ask", "review", "turbo"].indexOf(c.buildPick)
                        onPicked: i => {
                            c.buildPick = ["ask", "review", "turbo"][i];
                            c.act("buildIn", {"mode": c.buildPick});
                        }
                    }
                }

                Row {
                    visible: c.kind === "plan"
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space8

                    PushButton {
                        kind: "ghost"
                        text: qsTr("Keep planning")
                        hint: "N"
                        onClicked: c.act("keepPlanning", {"i": c.card.i, "text": c.typed})
                    }

                    PushButton {
                        kind: c.waits ? "default" : "primary"
                        enabled: !c.maker || c.maker.need !== "pick"
                        text: c.waits ? qsTr("Don't wait") : c.maker && c.maker.need === "start" ? qsTr("Start it and build") : qsTr("Build it")
                        hint: "Y"
                        onClicked: c.act("build", {"i": c.card.i})
                    }
                }

                Row {
                    visible: c.kind === "mcp"
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space8

                    PushButton {
                        kind: "primary"
                        text: qsTr("Allow it")
                        onClicked: c.act("mcpAllow", {})
                    }

                    PushButton {
                        kind: "ghost"
                        text: qsTr("Don't allow")
                        onClicked: c.act("mcpDeny", {})
                    }
                }
            }
        }
    }
}
