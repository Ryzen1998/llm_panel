pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import LlmPanel

// The Code screen's middle: the header (the project and session, the context used, the session's
// Always-allow rules, its MCP servers, the pane and the "…" menu), then the transcript, the card
// that waits for you, and the composer. With no project: "Open a project" and the recent ones.
// When the coding agent can't run: why, and the way out.
Item {
    id: scr

    // what the Code thread says, parsed: Review's files and the composer's pictures can be long, so
    // they come apart from the rest and are read again only when they change
    readonly property var said: read(Code.state, {})
    readonly property var review: read(Code.review, null)
    readonly property var pics: read(Code.pics, [])
    readonly property var st: Object.assign({}, said, {"review": review, "pics": pics})
    readonly property alias composer: composer
    readonly property alias transcript: list
    readonly property alias modeMenu: modeMenu
    readonly property alias thinkMenu: thinkMenu
    readonly property alias modelMenu: modelMenu
    // what the model of this mode still needs: "" | start | loading | pick | restart
    readonly property string need: st.models ? st.models.need : ""
    readonly property alias moreMenu: moreMenu
    readonly property alias moreButton: moreButton
    readonly property alias rulesMenu: rulesMenu
    readonly property alias card: card
    readonly property bool hasProject: !!st.project
    // the agent stopped under an open session: its transcript stays, with the error at its foot
    // (design/screens/code-error.png); with nothing to show, the error takes the screen
    readonly property bool stoppedHere: !!st.down && st.down.reason !== "notInstalled" && hasProject && items.count > 0
    property bool paneOpen: false
    // the session is being compacted, by hand or by itself in a task
    readonly property bool summing: (st.summingAt || 0) > 0
    // Review's files that wait for a yes or no
    readonly property int toReview: st.review ? st.review.rows.length : 0
    property int reviewEnds: 0

    // A card's key (Y, A, N, 1 to 9) while the keyboard is somewhere else on the screen: as in the
    // composer, only while nothing is typed there.
    function cardKey(event) {
        if (scr.st.card && composer.text === "" && card.key(event.key))
            event.accepted = true;
    }

    signal paneToggled
    // a task in Review mode has ended with files to look at
    signal reviewReady
    signal mcpRequested
    signal memoryRequested
    signal modelsRequested
    signal toast(string text, bool bad)

    function act(name: string, args: var) {
        Code.act(name, JSON.stringify(args || {}));
    }

    function focusComposer() {
        composer.focusInput();
    }

    function read(json: string, none: var): var {
        try {
            return json !== "" ? JSON.parse(json) : none;
        } catch (e) {
            return none;
        }
    }

    function openFolder() {
        folderDialog.open();
    }

    function amount(n: real): string {
        return n < 1000 ? String(n) : n < 1000000 ? (n / 1000).toFixed(1) + "K" : (n / 1000000).toFixed(1) + "M";
    }

    onSaidChanged: {
        if ((said.reviewEnds || 0) > reviewEnds) {
            reviewEnds = said.reviewEnds;
            reviewReady();
        }
        if (said.focus)
            composer.focusInput();
        if (said.scrollEnd)
            Qt.callLater(() => list.positionViewAtEnd());
    }

    CodeItems {
        id: items

        Component.onCompleted: {
            setLook(Prose.look);
            show("transcript");
        }
    }

    Connections {
        function onLookChanged() {
            items.setLook(Prose.look);
        }

        target: Prose
    }

    Connections {
        function onToast(text, bad) {
            scr.toast(text, bad);
        }

        function onWords(was, now) {
            composer.change(was, now);
        }

        function onMemoryAsked() {
            scr.memoryRequested();
        }

        target: Code
    }

    // ------------------------------------------------------------ the header
    Rectangle {
        id: head

        // little room (the pane is open in a small window): the session's title, the amount used
        // and the buttons stay; the project (the sidebar names it),
        // the meter's cells and counts of nothing go
        readonly property bool tight: width < Math.round(420 * Theme.zoom)

        width: parent.width
        height: Theme.barHeight
        color: Theme.bg1

        Row {
            id: crumbs

            x: Theme.space16
            height: parent.height
            spacing: Theme.space6

            Text {
                id: crumbProject

                anchors.verticalCenter: parent.verticalCenter
                visible: scr.hasProject && !head.tight
                text: scr.st.projectName || ""
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            Text {
                id: crumbSlash

                anchors.verticalCenter: parent.verticalCenter
                visible: crumbProject.visible
                text: "/"
                color: Theme.textFaint
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                // the title fills the room up to the meters and buttons, as the design's does
                width: Math.max(0, Math.min(implicitWidth, tools.x - Theme.space16 - crumbs.x - (crumbProject.visible ? crumbProject.width + crumbSlash.width + 2 * crumbs.spacing : 0)))
                elide: Text.ElideRight
                text: !scr.hasProject ? qsTr("Code") : scr.st.title ? scr.st.title : scr.st.session ? qsTr("Session") : qsTr("New session")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }
        }

        Row {
            id: tools

            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            height: parent.height
            spacing: Theme.space8

            Row {
                visible: scr.hasProject && (scr.st.ctxUsed || 0) > 0
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6

                Meter {
                    visible: !head.tight
                    anchors.verticalCenter: parent.verticalCenter
                    value: scr.st.budget > 0 ? scr.st.ctxUsed / scr.st.budget : 0
                    tone: scr.st.budget > 0 && scr.st.ctxUsed / scr.st.budget > 0.85 ? "warn" : ""
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    // (after Compact it's an estimate until the next reply)
                    text: (scr.st.ctxAbout ? "~" : "") + scr.amount(scr.st.ctxUsed || 0) + (scr.st.budget > 0 && head.width > Math.round(560 * Theme.zoom) ? " / " + scr.amount(scr.st.budget) : "")
                    color: Theme.textDim
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }

            AbstractButton {
                id: rulesButton

                visible: scr.hasProject && (!head.tight || (scr.st.rules || []).length > 0)
                anchors.verticalCenter: parent.verticalCenter
                width: rulesRow.implicitWidth + Theme.space8
                height: Math.round(24 * Theme.zoom)
                hoverEnabled: true
                Accessible.name: qsTr("Always-allow rules")
                onClicked: rulesMenu.openUnder(rulesButton, true)

                background: Rectangle {
                    radius: Theme.radiusXs
                    color: rulesButton.hovered ? Theme.bg3 : "transparent"
                }

                leftPadding: Theme.space4
                rightPadding: Theme.space4

                contentItem: Row {
                    id: rulesRow

                    spacing: Theme.space4

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "shield-check"
                        size: Theme.iconSm
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: (scr.st.rules || []).length
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }

            AbstractButton {
                id: mcpButton

                objectName: "code-mcp"
                visible: scr.hasProject && (!head.tight || scr.st.mcpBroken === true || mcpCount.text !== "0")
                anchors.verticalCenter: parent.verticalCenter
                width: mcpRow.implicitWidth + Theme.space8
                height: Math.round(24 * Theme.zoom)
                hoverEnabled: true
                Accessible.name: qsTr("MCP servers")
                onClicked: scr.mcpRequested()

                background: Rectangle {
                    radius: Theme.radiusXs
                    color: mcpButton.hovered ? Theme.bg3 : "transparent"
                }

                leftPadding: Theme.space4
                rightPadding: Theme.space4

                contentItem: Row {
                    id: mcpRow

                    spacing: Theme.space4

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "plug"
                        size: Theme.iconSm
                        color: scr.st.mcpBroken ? Theme.warn : Theme.textMuted
                    }

                    Text {
                        id: mcpCount

                        anchors.verticalCenter: parent.verticalCenter
                        text: scr.st.mcpOn ? scr.st.mcpOn[0] + scr.st.mcpOn[1] : 0
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }

            IconButton {
                anchors.verticalCenter: parent.verticalCenter
                iconName: "square-terminal"
                text: scr.paneOpen ? qsTr("Hide the pane") : scr.toReview > 0 ? (scr.toReview === 1 ? qsTr("Show the pane: 1 file to review") : qsTr("Show the pane: %1 files to review").arg(scr.toReview)) : qsTr("Show the pane: changes, terminal, running")
                hint: "Ctrl `"
                checkable: true
                checked: scr.paneOpen
                enabled: scr.hasProject
                onClicked: scr.paneToggled()

                // a command runs in the hidden terminal
                StatusDot {
                    visible: !scr.paneOpen && !!scr.st.term && scr.st.term.busy
                    x: parent.width - width - 2
                    y: scr.toReview > 0 ? parent.height - height - 2 : 2
                    tone: "ok"
                }

                CountPill {
                    objectName: "code-to-review"
                    visible: !scr.paneOpen && scr.toReview > 0
                    x: parent.width - Math.round(width / 2) - Theme.space4
                    y: -Theme.space4
                    text: scr.toReview > 99 ? "99+" : scr.toReview
                    // (over the icon: a colour of its own under the words)
                    color: Theme.accent
                    ink: Theme.bg0
                }
            }

            IconButton {
                id: moreButton

                anchors.verticalCenter: parent.verticalCenter
                iconName: "ellipsis"
                text: qsTr("More")
                onClicked: moreMenu.openUnder(moreButton, true)
            }
        }

        Rectangle {
            y: parent.height - 1
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    // ------------------------------------------------------------ no project yet
    Column {
        visible: !scr.hasProject
        anchors.centerIn: parent
        width: Math.min(parent.width - 2 * Theme.space24, Math.round(560 * Theme.zoom))
        spacing: Theme.space12

        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.round(36 * Theme.zoom)
            height: width
            radius: Theme.radiusSm
            color: Theme.bg2
            border.color: Theme.lineStrong

            Icon {
                anchors.centerIn: parent
                name: "folder-open"
            }
        }

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: qsTr("Open a project")
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeTitle
            font.weight: Theme.weightStrong
        }

        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: qsTr("The agent works inside one folder: it reads, edits and runs commands there. Anything outside that folder asks you first, in every mode.")
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

        PushButton {
            objectName: "code-open-folder"
            anchors.horizontalCenter: parent.horizontalCenter
            kind: "primary"
            iconName: "folder-open"
            text: qsTr("Open a folder…")
            hint: "Ctrl O"
            onClicked: scr.openFolder()
        }

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: qsTr("or drop a folder on the window")
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }

        Column {
            visible: (scr.st.projects || []).length > 0
            width: parent.width
            topPadding: Theme.space12

            Rectangle {
                width: parent.width
                height: 1
                color: Theme.line
            }

            Text {
                height: Math.round(30 * Theme.zoom)
                leftPadding: Theme.space4
                verticalAlignment: Text.AlignVCenter
                text: qsTr("Recent projects")
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeCaps
                font.capitalization: Font.AllUppercase
                font.letterSpacing: Theme.capsTracking
            }

            Repeater {
                model: scr.st.projects || []

                AbstractButton {
                    id: proj

                    required property var modelData

                    width: parent.width
                    height: Math.round(32 * Theme.zoom)
                    hoverEnabled: true
                    onClicked: scr.act("openProject", {"dir": modelData.dir})

                    background: Rectangle {
                        color: proj.hovered ? Theme.bg2 : "transparent"

                        Rectangle {
                            y: parent.height - 1
                            width: parent.width
                            height: 1
                            color: Theme.line
                        }
                    }

                    leftPadding: Theme.space4

                    contentItem: Row {
                        spacing: Theme.space8

                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            name: "folder"
                            size: Theme.iconSm
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: proj.modelData.name
                            color: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.max(0, proj.width - x - detail.implicitWidth - Theme.space16)
                            elide: Text.ElideMiddle
                            text: proj.modelData.short
                            color: Theme.textMuted
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                        }
                    }

                    // "4 sessions · 2 h ago"
                    Text {
                        id: detail

                        parent: proj
                        anchors.right: parent.right
                        anchors.rightMargin: Theme.space4
                        anchors.verticalCenter: parent.verticalCenter
                        text: proj.modelData.detail || ""
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ the coding agent can't run
    Column {
        visible: !!scr.st.down && scr.hasProject && !scr.stoppedHere
        anchors.centerIn: parent
        width: Math.min(parent.width - 2 * Theme.space24, Math.round(560 * Theme.zoom))
        spacing: Theme.space12

        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.round(36 * Theme.zoom)
            height: width
            radius: Theme.radiusSm
            color: scr.st.down && scr.st.down.reason === "notInstalled" ? Theme.bg2 : Theme.badSoft
            border.color: scr.st.down && scr.st.down.reason === "notInstalled" ? Theme.lineStrong : Theme.badLine

            Icon {
                anchors.centerIn: parent
                name: scr.st.down && scr.st.down.reason === "notInstalled" ? "download" : "circle-alert"
                color: scr.st.down && scr.st.down.reason === "notInstalled" ? Theme.textMuted : Theme.bad
            }
        }

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: !scr.st.down ? "" : scr.st.down.reason === "notInstalled" ? qsTr("Install the coding agent") : scr.st.down.reason === "exited" ? qsTr("The coding agent stopped") : qsTr("The coding agent isn't available")
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeTitle
            font.weight: Theme.weightStrong
        }

        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: !scr.st.down ? "" : scr.st.down.reason === "notInstalled" ? qsTr("The Code screen's agent is DeepSeek Harness, which isn't installed in LocalLM's folder yet (%1). It runs on your model, on this computer.").arg("~/local-llm/dsh") : scr.st.down.text
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

        PushButton {
            anchors.horizontalCenter: parent.horizontalCenter
            kind: "primary"
            iconName: "refresh-cw"
            text: qsTr("Try again")
            onClicked: scr.act("retry", {})
        }
    }

    // ------------------------------------------------------------ the transcript
    ListView {
        id: list

        objectName: "code-transcript"
        visible: scr.hasProject && (!scr.st.down || scr.stoppedHere)
        y: head.height
        width: parent.width
        height: dock.y - y - Theme.space8
        clip: true
        model: items
        spacing: 0
        boundsBehavior: Flickable.StopAtBounds
        bottomMargin: Theme.space16
        property bool follow: true

        function stick() {
            Prose.toEnd(list);
        }

        onMovementEnded: follow = atYEnd
        onCountChanged: if (follow)
            Qt.callLater(stick)
        onContentHeightChanged: if (follow && !moving)
            Qt.callLater(stick)
        // (the composer grew, a card came, or the window got shorter)
        onHeightChanged: if (follow && !moving)
            Qt.callLater(stick)

        ScrollBar.vertical: Scroller {}

        delegate: CodeRow {
            writing: scr.st.running === true && index === list.count - 1
            onAct: (name, args) => scr.act(name, args)
        }

        // the older messages are being summed up, by hand or by itself in a task
        footer: Item {
            width: list.width
            height: scr.summing ? Theme.blockGap + Theme.lineHeightCode : 0
            visible: scr.summing

            Row {
                readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, parent.width - 2 * Theme.pagePadding))

                objectName: "code-summing"
                x: Math.round((parent.width - columnWidth) / 2) + Theme.avatar + Theme.space12
                y: Theme.blockGap
                height: Theme.lineHeightCode
                spacing: Theme.space8

                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                    running: scr.summing && scr.visible
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, parent.columnWidth - Theme.avatar - Theme.space12 - Theme.iconSm - Theme.space8)
                    elide: Text.ElideRight
                    text: scr.st.stopping ? qsTr("Stopping…") : qsTr("Compacting: the older messages become a short summary · %1").arg(composer.since(composer.summed))
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }
        }

        Text {
            visible: list.count === 0 && scr.hasProject
            anchors.centerIn: parent
            width: Math.min(parent.width - 2 * Theme.space24, Math.round(520 * Theme.zoom))
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: !scr.st.server ? qsTr("Starting the coding agent…") : scr.st.loading ? qsTr("Loading the session…") : scr.st.mode === "plan" ? qsTr("Plan mode: the agent looks around, asks what it needs, and proposes a plan. Nothing changes until you approve it.") : qsTr("Give the agent a task in %1. It reads, edits and runs commands in this folder.").arg(scr.st.projectName || "")
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }
    }

    // ------------------------------------------------------------ the card and the composer
    Column {
        id: dock

        visible: scr.hasProject && (!scr.st.down || scr.stoppedHere)
        width: Math.max(200, Math.min(Theme.contentWidth, parent.width - 2 * Theme.pagePadding))
        x: Math.round((parent.width - width) / 2)
        y: parent.height - height - Theme.space12
        spacing: Theme.space8

        Rectangle {
            visible: !scr.st.modelOk && scr.hasProject
            width: parent.width
            height: Math.round(34 * Theme.zoom)
            radius: Theme.radiusSm
            color: Theme.warnSoft
            border.color: Theme.warnLine

            Text {
                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                text: {
                    const m = scr.st.models;
                    const name = scr.st.modelName || qsTr("The model");
                    const part = scr.st.mode === "plan" ? qsTr("Plan") : qsTr("Build");
                    if (scr.st.waits === "model")
                        return qsTr("%1 is starting. Your message goes once it's ready.").arg(name);
                    if (scr.need === "loading")
                        return qsTr("%1 is loading. What you send goes once it's ready.").arg(name);
                    if (scr.need === "pick")
                        return m && m.now ? qsTr("%1 can't be used for %2: %3.").arg(name).arg(part).arg(m.now.off) : qsTr("The model picked for %1 isn't there any more.").arg(part);
                    if (scr.need === "restart")
                        return qsTr("The agent starts again to have %1, once nothing it started runs.").arg(name);
                    return m && m.split ? qsTr("%1 isn't running: start it to give the agent a task.").arg(name) : qsTr("The model isn't running: start it to give the agent a task.");
                }
                color: Theme.warn
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            PushButton {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space4
                anchors.verticalCenter: parent.verticalCenter
                visible: scr.need !== "loading" && scr.need !== "restart" && scr.st.waits !== "model"
                size: "sm"
                text: scr.need === "pick" ? qsTr("Pick a model") : qsTr("Start the model")
                onClicked: scr.need === "pick" ? modelMenu.openOver(composer.modelChip) : scr.act("startModel", {})
            }
        }

        Row {
            visible: scr.st.canUndo === true && !scr.st.running
            spacing: Theme.space8

            PushButton {
                size: "sm"
                kind: "ghost"
                iconName: "undo-2"
                text: qsTr("Undo rewind")
                onClicked: scr.act("undoRewind", {})
            }
        }

        // the coding agent stopped: why, and Try again (which reopens this session)
        Rectangle {
            objectName: "code-stopped"
            visible: scr.stoppedHere
            width: parent.width
            height: Math.max(stoppedWords.implicitHeight, retry.height) + 2 * Theme.space10
            radius: Theme.radiusSm
            color: Theme.badSoft
            border.color: Theme.badLine

            Icon {
                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                name: "circle-alert"
                size: Theme.iconSm
                color: Theme.bad
            }

            Column {
                id: stoppedWords

                x: Theme.space12 + Theme.iconSm + Theme.space10
                width: retry.x - x - Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space2

                Text {
                    width: parent.width
                    text: qsTr("The coding agent stopped.")
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }

                Text {
                    width: parent.width
                    // its first lines: dsh's own log can follow its words
                    text: (scr.st.down ? scr.st.down.text : "") + "\n" + qsTr("Try again starts it again and reopens this session.")
                    wrapMode: Text.Wrap
                    maximumLineCount: 4
                    elide: Text.ElideRight
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                    lineHeight: Math.round(18 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                }
            }

            PushButton {
                id: retry

                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                kind: "primary"
                iconName: "refresh-cw"
                text: qsTr("Try again")
                onClicked: scr.act("retry", {})
            }
        }

        CodeCard {
            id: card

            objectName: "code-card"
            width: parent.width
            card: scr.st.card || null
            mcp: scr.st.mcpAsk || null
            mode: scr.st.mode || "ask"
            typed: composer.text
            room: scr.height - head.height - composer.height - Theme.space32
            onAct: (name, args) => scr.act(name, args)
        }

        CodeComposer {
            id: composer

            objectName: "code-composer"
            width: parent.width
            st: scr.st
            enabled: scr.hasProject && !scr.st.mcpAsk && !scr.st.down
            onAct: (name, args) => {
                if (name === "send" || name === "answer" || name === "keepPlanning")
                    list.follow = true;
                scr.act(name, args);
            }
            onThinkMenuRequested: thinkMenu.openUnder(composer.thinkChip)
            onModeMenuRequested: modeMenu.openUnder(composer.modeChip)
            onModelMenuRequested: modelMenu.openOver(composer.modelChip)
            onAttachRequested: picDialog.open()
            onCardKey: (key, event) => {
                if (card.key(key))
                    event.accepted = true;
            }
        }
    }

    // ------------------------------------------------------------ menus and dialogs
    CodeModelMenu {
        id: modelMenu

        models: scr.st.models || null
        onPicked: (part, id) => scr.act("model", {"part": part, "id": id})
        onModelsRequested: scr.modelsRequested()
    }

    PopupMenu {
        id: thinkMenu

        minWidth: Math.round(220 * Theme.zoom)

        Repeater {
            model: [
                {"level": "off", "name": qsTr("Off"), "note": qsTr("acts at once")},
                {"level": "low", "name": qsTr("Low"), "note": ""},
                {"level": "high", "name": qsTr("High"), "note": qsTr("default")},
                {"level": "max", "name": qsTr("Max"), "note": qsTr("slowest")}
            ]

            MenuRow {
                required property var modelData

                text: modelData.name
                // only the levels the model at work has
                readonly property var worker: scr.st.models ? scr.st.models.now : null

                visible: !worker || worker.levels.length === 0 || worker.levels.indexOf(modelData.level) >= 0
                enabled: !worker || worker.levels.length > 0
                note: !enabled ? qsTr("this model doesn't") : worker && worker.glimmer && modelData.level === "off" ? qsTr("the same as Low") : modelData.note
                ticked: ((scr.st.models ? scr.st.models.think : scr.st.think) || "high") === modelData.level
                tickSpace: true
                onClicked: {
                    thinkMenu.close();
                    scr.act("think", {"level": modelData.level});
                }
            }
        }
    }

    PopupMenu {
        id: modeMenu

        objectName: "code-mode-menu"
        minWidth: Math.round(280 * Theme.zoom)

        Text {
            leftPadding: Theme.space8
            topPadding: Theme.space4
            bottomPadding: Theme.space4
            text: qsTr("Approval mode · this project")
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.capitalization: Font.AllUppercase
            font.letterSpacing: Theme.capsTracking
        }

        Repeater {
            model: [
                {"mode": "ask", "icon": "shield", "name": qsTr("Ask"), "line": qsTr("Each command, edit and tool call asks first."), "hint": ""},
                {"mode": "review", "icon": "eye", "name": qsTr("Review"), "line": qsTr("Nothing asks. You accept or reject the changes when the task ends."), "hint": ""},
                {"mode": "turbo", "icon": "zap", "name": qsTr("Turbo"), "line": qsTr("Nothing asks. sudo, git push and deletes outside the project still do."), "hint": ""},
                {"mode": "plan", "icon": "list-checks", "name": qsTr("Plan"), "line": qsTr("Read-only. The agent asks questions and proposes a plan."), "hint": "Shift Tab"}
            ]

            AbstractButton {
                id: m

                required property var modelData

                width: modeMenu.minWidth
                height: mcol.implicitHeight + 2 * Theme.space6
                hoverEnabled: true
                onClicked: {
                    modeMenu.close();
                    scr.act("mode", {"mode": modelData.mode});
                }

                background: Rectangle {
                    radius: Theme.radiusSm
                    color: m.hovered || (scr.st.mode === m.modelData.mode) ? Theme.bg4 : "transparent"
                }

                contentItem: Item {
                    Icon {
                        visible: scr.st.mode === m.modelData.mode
                        x: Theme.space4
                        y: Theme.space8
                        name: "check"
                        size: Theme.iconSm
                        color: Theme.text
                    }

                    Icon {
                        x: Theme.space20
                        y: Theme.space8
                        name: m.modelData.icon
                        size: Theme.iconSm
                        color: scr.composer.modeColor(m.modelData.mode)
                    }

                    Column {
                        id: mcol

                        x: Theme.space20 + Theme.iconSm + Theme.space8
                        y: Theme.space6
                        width: parent.width - x - Theme.space8

                        Row {
                            spacing: Theme.space8

                            Text {
                                text: m.modelData.name
                                color: Theme.text
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSize
                            }

                            Kbd {
                                visible: m.modelData.hint !== ""
                                text: m.modelData.hint
                            }
                        }

                        Text {
                            width: parent.width
                            wrapMode: Text.Wrap
                            text: m.modelData.line
                            color: Theme.textMuted
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeSmall
                        }
                    }
                }
            }
        }
    }

    PopupMenu {
        id: rulesMenu

        minWidth: Math.round(300 * Theme.zoom)

        Text {
            leftPadding: Theme.space8
            topPadding: Theme.space4
            bottomPadding: Theme.space4
            text: (scr.st.rules || []).length > 0 ? qsTr("Always allowed in this session") : qsTr("Nothing is always allowed in this session")
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.capitalization: Font.AllUppercase
            font.letterSpacing: Theme.capsTracking
        }

        Repeater {
            model: scr.st.rules || []

            MenuRow {
                required property var modelData

                iconName: "x"
                text: modelData.text
                note: qsTr("ask again")
                onClicked: {
                    rulesMenu.close();
                    scr.act("revoke", {"rule": modelData.rule});
                }
            }
        }
    }

    PopupMenu {
        id: moreMenu

        minWidth: Math.round(240 * Theme.zoom)

        MenuRow {
            iconName: "plus"
            text: qsTr("New session")
            hint: "Ctrl N"
            enabled: scr.hasProject
            onClicked: {
                moreMenu.close();
                scr.act("newSession", {});
            }
        }

        MenuRow {
            iconName: "layers"
            text: qsTr("Compact the session")
            enabled: scr.st.canCompact === true
            onClicked: {
                moreMenu.close();
                scr.act("compact", {});
            }
        }

        MenuRow {
            iconName: "rotate-ccw"
            text: qsTr("Rewind the last turn")
            enabled: scr.st.canRewind === true
            onClicked: {
                moreMenu.close();
                scr.act("rewind", {});
            }
        }

        MenuRow {
            iconName: "undo-2"
            text: qsTr("Undo rewind")
            enabled: scr.st.canUndo === true
            onClicked: {
                moreMenu.close();
                scr.act("undoRewind", {});
            }
        }

        MenuRule {}

        MenuRow {
            iconName: "brain"
            text: qsTr("Memory")
            ticked: scr.st.memory === true
            tickSpace: true
            onClicked: {
                moreMenu.close();
                scr.act("memory", {});
            }
        }

        MenuRow {
            iconName: "pencil"
            text: qsTr("Edit memory…")
            onClicked: {
                moreMenu.close();
                scr.memoryRequested();
            }
        }

        MenuRow {
            iconName: "plug"
            text: qsTr("MCP servers…")
            onClicked: {
                moreMenu.close();
                scr.mcpRequested();
            }
        }

        MenuRule {}

        MenuRow {
            iconName: "terminal"
            text: qsTr("Open in system terminal")
            enabled: scr.hasProject
            onClicked: {
                moreMenu.close();
                scr.act("systemTerminal", {});
            }
        }

        MenuRow {
            iconName: "folder-open"
            text: qsTr("Open another project…")
            hint: "Ctrl O"
            onClicked: {
                moreMenu.close();
                scr.openFolder();
            }
        }

        MenuRow {
            iconName: "x"
            text: qsTr("Close the project")
            enabled: scr.hasProject
            onClicked: {
                moreMenu.close();
                scr.act("closeProject", {});
            }
        }
    }

    FolderDialog {
        id: folderDialog

        title: qsTr("Open a project")
        onAccepted: scr.act("openProject", {"dir": decodeURIComponent(selectedFolder.toString().replace(/^file:\/\//, ""))})
    }

    FileDialog {
        id: picDialog

        title: qsTr("Attach pictures")
        fileMode: FileDialog.OpenFiles
        nameFilters: [qsTr("Pictures (*.png *.jpg *.jpeg *.webp *.gif *.bmp)"), qsTr("All files (*)")]
        onAccepted: Code.attach(Array.from(selectedFiles).map(u => u.toString()).join("\n"))
    }

    DropArea {
        anchors.fill: parent
        onDropped: drop => {
            if (drop.hasUrls)
                Code.attach(drop.urls.map(u => u.toString()).join("\n"));
        }
    }
}
