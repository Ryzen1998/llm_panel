pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The setup page: which models, the coding agent, OpenCode; what's missing for them; one button and
// one progress. It covers the window below the title bar: at the first run, and from Settings › Setup
// wizard… The work and the words are `Setup` (setup_page.rs, the engine's setup::all).
Rectangle {
    id: page

    // at the first run the way out is Skip for now; from Settings it is Close
    property bool firstRun: false
    readonly property var v: JSON.parse(Setup.view !== "" ? Setup.view : "{}")
    readonly property string phase: v.phase || "looking"
    readonly property bool asks: phase === "start" || phase === "error"
    readonly property var needs: v.needs || []
    readonly property alias asking: fullDialog.opened

    signal closed
    signal remoteAsked
    signal toast(string words, bool bad)

    function show(also: string) {
        visible = true;
        Setup.open(also);
        Qt.callLater(() => page.forceActiveFocus(Qt.OtherFocusReason));
    }

    // the button's way in: a disk without the room is asked about first
    function install() {
        if (v.full)
            fullDialog.ask();
        else
            Setup.begin();
    }

    function leave() {
        if (firstRun && !v.models)
            Setup.skip();
        closed();
    }

    // Esc: closes, but for the first run and while it works
    function back() {
        if (phase !== "running" && !firstRun)
            closed();
    }

    color: Theme.bg1
    visible: false
    Keys.onReturnPressed: if (phase === "done")
        closed()
    Keys.onEscapePressed: back()
    // (from the page itself, which has the keys when it opens)
    Keys.onTabPressed: firstFence.step(true)
    Keys.onBacktabPressed: lastFence.step(false)

    TabFence {
        id: firstFence

        other: lastFence
    }

    Connections {
        function onSaid(text, bad) {
            page.toast(text, bad);
        }

        target: Setup
    }

    // back from the terminal: what was missing may be here
    Connections {
        function onActiveChanged() {
            if (page.visible && page.asks && page.needs.length > 0 && page.Window.window.active)
                Setup.look();
        }

        target: page.Window.window
    }

    component Words: Text {
        color: Theme.textDim
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
    }

    component Mono: Text {
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
        textFormat: Text.PlainText
    }

    component Gap: Item {
        width: 1
        height: Theme.space16
    }

    component Link: PushButton {
        required property string url

        kind: "ghost"
        size: "sm"
        iconName: "external-link"
        Accessible.role: Accessible.Link
        onClicked: Backend.openLink(url)
    }

    Flickable {
        id: flick

        // what the keyboard is on stays in view
        readonly property Item at: page.Window.activeFocusItem

        onAtChanged: {
            if (!at || contentHeight <= height || !page.visible)
                return;
            for (let p = at; p; p = p.parent) {
                if (p === body) {
                    const y = at.mapToItem(contentItem, 0, 0).y;
                    if (y < contentY + Theme.space16)
                        contentY = Math.max(0, y - Theme.space16);
                    else if (y + at.height > contentY + height - Theme.space16)
                        contentY = Math.min(contentHeight - height, y + at.height - height + Theme.space16);
                    return;
                }
            }
        }

        anchors.fill: parent
        contentWidth: width
        contentHeight: Math.max(height, body.height + 2 * Theme.space32)
        boundsBehavior: Flickable.StopAtBounds
        clip: true

        ScrollBar.vertical: Scroller {}

        Column {
            id: body

            x: Math.round((parent.width - width) / 2)
            y: Math.max(Theme.space32, Math.round((page.height - height) / 2) - Math.round(30 * Theme.zoom))
            width: Math.min(Math.round(640 * Theme.zoom), page.width - 2 * Theme.space32)

            // the mark, the title and what this is
            Item {
                width: parent.width
                height: Math.max(mark.height, intro.height)

                Mark {
                    id: mark

                    y: Math.round(4 * Theme.zoom)
                    size: Math.round(36 * Theme.zoom)
                }

                Column {
                    id: intro

                    x: Math.round(52 * Theme.zoom)
                    width: parent.width - x
                    spacing: Theme.space4

                    Text {
                        text: page.phase === "done" && page.v.models ? qsTr("LocalLM is ready") : qsTr("Set up LocalLM")
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeDisplay
                        font.weight: Theme.weightStrong
                    }

                    Words {
                        width: parent.width
                        font.pixelSize: Theme.fontSize
                        text: page.phase === "done" && page.v.models ? qsTr("The model is on this computer and starts with one click. Nothing you write to it leaves this computer.") : page.phase === "running" ? qsTr("Everything goes into %1.").arg(page.v.home) : qsTr("A private model on your own graphics card. Choose what to install; you can add the rest later in Settings.")
                    }

                    Mono {
                        visible: page.asks
                        width: parent.width
                        elide: Text.ElideRight
                        text: page.v.card || ""
                    }
                }
            }

            Gap {}

            Row {
                visible: page.phase === "looking"
                spacing: Theme.space8

                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                }

                Words {
                    text: qsTr("Looking at this computer…")
                    font.pixelSize: Theme.fontSize
                }
            }

            Rectangle {
                visible: page.phase !== "looking"
                width: parent.width
                height: 1
                color: Theme.line
            }

            // the parts
            Repeater {
                model: page.v.parts ? page.v.parts.length : 0

                Item {
                    id: row

                    required property int index
                    readonly property var part: (page.v.parts || [])[index] || ({})
                    readonly property bool choice: page.asks && part.can === true
                    readonly property bool quiet: part.state === "refused" || !page.asks && (part.state === "todo" || part.state === "waiting")

                    width: body.width
                    height: words.height + 2 * Math.round(9 * Theme.zoom) + 1

                    // (the whole row ticks its box)
                    MouseArea {
                        anchors.fill: parent
                        enabled: row.choice
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: tick.click()
                    }

                    StepMark {
                        y: Math.round(11 * Theme.zoom)
                        visible: !row.choice
                        step: row.part.state === "refused" ? "off" : row.part.state || ""
                    }

                    Check {
                        id: tick

                        objectName: "setup-" + (row.part.key || "")
                        x: Math.round(1 * Theme.zoom)
                        y: Math.round(12 * Theme.zoom)
                        visible: row.choice
                        // (a click sets it; what's shown is what `Setup` says)
                        checkable: false
                        checked: row.part.on === true
                        Accessible.role: Accessible.CheckBox
                        Accessible.name: row.part.title || ""
                        Accessible.description: row.part.detail || ""
                        onClicked: Setup.choose(row.part.key, !row.part.on)
                    }

                    Column {
                        id: words

                        x: Math.round(28 * Theme.zoom)
                        y: Math.round(9 * Theme.zoom)
                        width: parent.width - x - Math.round(84 * Theme.zoom)
                        spacing: Theme.space2

                        Text {
                            width: parent.width
                            elide: Text.ElideRight
                            text: row.part.title || ""
                            color: row.quiet ? Theme.textDim : Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                            font.weight: Theme.weightStrong
                        }

                        Words {
                            width: parent.width
                            maximumLineCount: 5
                            elide: Text.ElideRight
                            text: row.part.detail || ""
                            color: row.part.state === "failed" ? Theme.bad : row.part.state === "running" ? Theme.textDim : Theme.textMuted
                        }
                    }

                    Mono {
                        anchors.right: parent.right
                        y: Math.round(11 * Theme.zoom)
                        text: row.part.right || ""
                    }

                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: 1
                        color: Theme.line
                    }
                }
            }

            Gap {
                visible: page.phase !== "looking"
            }

            SetupNeeds {
                visible: page.asks && page.needs.length > 0
                width: parent.width
                needs: page.needs
                command: page.v.command || ""
                waits: page.v.blocked === false && page.needs.some(n => n.name !== "Node.js")
                onLookAsked: Setup.look()
            }

            Gap {
                visible: page.asks && page.needs.length > 0
            }

            // how far all of it is, and the last lines of what it says
            ProgressLine {
                visible: page.phase === "running"
                width: parent.width
                frac: page.v.frac || 0
            }

            Gap {
                visible: page.phase === "running"
            }

            Rectangle {
                visible: page.phase === "running"
                width: parent.width
                height: 4 * Math.round(17 * Theme.zoom) + 2 * Theme.space8
                radius: Theme.radius
                color: Theme.inset
                border.color: Theme.lineStrong

                Column {
                    x: Theme.space12
                    y: Theme.space8
                    width: parent.width - 2 * Theme.space12

                    Repeater {
                        model: page.phase === "running" ? page.v.log || [] : []

                        Mono {
                            required property string modelData
                            required property int index

                            width: parent ? parent.width : 0
                            height: Math.round(17 * Theme.zoom)
                            verticalAlignment: Text.AlignVCenter
                            elide: Text.ElideRight
                            text: modelData
                            color: index === (page.v.log || []).length - 1 ? Theme.textDim : Theme.textMuted
                        }
                    }
                }
            }

            Gap {
                visible: page.phase === "running"
            }

            // whose Glimmer is
            Flow {
                visible: page.v.terms === true
                width: parent.width
                spacing: Theme.space4

                Words {
                    height: Theme.controlSm
                    verticalAlignment: Text.AlignVCenter
                    text: qsTr("Glimmer's engine is under the AGPL, its model has terms of its own.")
                    color: Theme.textMuted
                }

                Link {
                    text: qsTr("Engine")
                    url: page.v.engine || ""
                }

                Link {
                    text: qsTr("Model")
                    url: page.v.model || ""
                }
            }

            Gap {
                visible: page.v.terms === true
            }

            Mono {
                visible: text !== ""
                width: parent.width
                wrapMode: Text.Wrap
                bottomPadding: Theme.space12
                text: page.v.full ? page.v.full : page.v.foot || ""
                color: page.v.full ? Theme.warn : Theme.textMuted
            }

            // the buttons
            Flow {
                visible: page.phase !== "looking"
                width: parent.width
                spacing: Theme.space8

                PushButton {
                    objectName: "setup-remote"
                    visible: page.asks && page.v.possible === false
                    size: "lg"
                    kind: "primary"
                    iconName: "globe"
                    text: qsTr("Use a model on another computer…")
                    onClicked: page.remoteAsked()
                }

                PushButton {
                    objectName: "setup-install"
                    visible: page.asks
                    enabled: page.v.blocked === false
                    size: "lg"
                    kind: page.v.possible === false ? "default" : "primary"
                    iconName: page.phase === "error" ? "refresh-cw" : "download"
                    text: page.phase === "error" ? qsTr("Try again") : qsTr("Install")
                    onClicked: page.install()
                }

                PushButton {
                    objectName: "setup-chat"
                    visible: page.phase === "done" || page.phase === "error" && page.v.models === true
                    size: "lg"
                    kind: page.phase === "done" ? "primary" : "default"
                    text: page.v.models ? qsTr("Start chatting") : qsTr("Done")
                    hintIcon: page.phase === "done" ? "corner-down-left" : ""
                    onClicked: page.closed()
                }

                PushButton {
                    objectName: "setup-cancel"
                    visible: page.phase === "running"
                    size: "lg"
                    text: qsTr("Cancel")
                    onClicked: Setup.cancel()
                }

                PushButton {
                    objectName: "setup-close"
                    visible: page.asks && !(page.phase === "error" && page.v.models === true)
                    size: "lg"
                    kind: page.firstRun ? "ghost" : "default"
                    text: page.firstRun ? qsTr("Skip for now") : qsTr("Close")
                    onClicked: page.leave()
                }

                Dropdown {
                    id: ctxButton

                    objectName: "setup-context"
                    visible: page.asks && (page.v.parts || []).some(p => p.key === "qwen" && p.on && p.can)
                    height: Theme.controlLg
                    text: qsTr("Context: %1").arg(page.v.ctxLabel || "")
                    onClicked: ctxMenu.openUnder(ctxButton, true)
                }
            }
        }
    }

    PopupMenu {
        id: ctxMenu

        readonly property var choices: JSON.parse(Setup.contextChoices())

        minWidth: Math.round(240 * Theme.zoom)
        startAtTicked: true

        Repeater {
            model: ctxMenu.choices

            MenuRow {
                required property var modelData

                text: modelData.label
                note: modelData.hint
                ticked: page.v.ctx === modelData.tokens
                tickSpace: true
                onClicked: {
                    ctxMenu.close();
                    Setup.setContext(modelData.tokens);
                }
            }
        }
    }

    AskDialog {
        id: fullDialog

        title: qsTr("Not enough room on this disk")
        iconName: "circle-alert"
        text: (page.v.full || "") + " " + qsTr("What's downloaded is kept, so you can also carry on later.")
        okText: qsTr("Start anyway")
        cancelText: qsTr("Not now")
        danger: true
        onAccepted: Setup.begin()
    }

    TabFence {
        id: lastFence

        last: true
        other: firstFence
    }
}
