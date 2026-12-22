pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The setup wizard (design/screens/setup*.png): the graphics card, the four things setup fetches
// into ~/local-llm, and one button. It covers the window below the title bar: at the first run, and
// from Settings › Setup wizard… The work and what it says are `Setup` (setup_page.rs), the egui
// app's installer; under test every step is a stand-in and nothing is downloaded.
Rectangle {
    id: page

    // at the first run the way out is Skip for now / Quit; from Settings it is Close
    property bool firstRun: false
    readonly property var v: JSON.parse(Setup.view !== "" ? Setup.view : "{}")
    readonly property string phase: v.phase || "looking"
    readonly property bool gpuOk: !!v.gpu && v.gpu.ok
    property int ctx: 0
    property bool opencode: true
    // the second model's page (GlimmerSetupPage) in place of the first's
    property bool glimmer: false
    readonly property alias glimmerPage: glimmerPart

    readonly property alias asking: fullDialog.opened

    signal closed
    signal quitAsked
    signal remoteAsked
    signal toast(string words, bool bad)

    function show(second: bool) {
        glimmer = second && GlimmerSetup.offered;
        visible = true;
        Setup.look();
        GlimmerSetup.look();
        Qt.callLater(() => page.forceActiveFocus(Qt.OtherFocusReason));
    }

    // the buttons' way in: a disk without the room is asked about first
    function install() {
        if (v.full)
            fullDialog.ask();
        else
            begin();
    }

    function begin() {
        Setup.begin(opencode, ctx > 0 ? ctx : v.ctx);
    }

    function finish() {
        if (Setup.apply())
            closed();
    }

    color: Theme.bg1
    visible: false
    onVisibleChanged: {
        if (visible)
            ctx = 0;
    }
    Keys.onReturnPressed: {
        if (glimmer) {
            if (glimmerPart.phase === "done")
                closed();
        } else if (phase === "done") {
            finish();
        }
    }
    Keys.onEscapePressed: back()
    // (from the page itself, which has the keys when it opens)
    Keys.onTabPressed: firstFence.step(true)
    Keys.onBacktabPressed: lastFence.step(false)

    // Esc: closes, but for the first run and while it works
    function back() {
        if (phase !== "running" && !glimmerPart.busy && (glimmer || phase !== "done") && !firstRun)
            closed();
    }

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

    // a mono line: the sizes, the times, the foot
    component Mono: Text {
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
        textFormat: Text.PlainText
    }

    Flickable {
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
            spacing: 0

            // the mark, the title and what setup does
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
                        text: page.glimmer ? qsTr("Set up Glimmer") : page.phase === "done" ? qsTr("LocalLM is ready") : qsTr("Set up LocalLM")
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeDisplay
                        font.weight: Theme.weightStrong
                    }

                    Text {
                        width: parent.width
                        wrapMode: Text.Wrap
                        textFormat: Text.RichText
                        lineHeight: 1.2
                        text: page.glimmer ? qsTr("A second model for this computer, with its own engine. It takes turns with Qwen4: the card holds one at a time.") : page.phase === "done" ? qsTr("The model is on this computer and starts with one click. Nothing you write leaves it.") : qsTr("A private model on your own graphics card. Setup fetches four things into %1 and needs no administrator rights.").arg("<span style=\"font-family: '" + Theme.monoFamily + "'; font-size: " + Theme.monoSizeSmall + "px\">" + (page.v.home || "~/local-llm") + "</span>")
                        color: Theme.textDim
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }
                }
            }

            Item {
                width: 1
                height: Theme.space20
            }

            // which model
            Segmented {
                objectName: "setup-which"
                visible: GlimmerSetup.offered
                enabled: page.phase !== "running" && !glimmerPart.busy
                size: "lg"
                options: [qsTr("Qwen4 35B"), qsTr("Muse Glimmer 1.5 30B")]
                current: page.glimmer ? 1 : 0
                onPicked: i => page.glimmer = i === 1
            }

            Item {
                visible: GlimmerSetup.offered
                width: 1
                height: Theme.space16
            }

            GlimmerSetupPage {
                id: glimmerPart

                visible: page.glimmer
                width: parent.width
                onClosed: page.closed()
            }

            // still looking at the machine
            Row {
                visible: !page.glimmer && page.phase === "looking"
                spacing: Theme.space8

                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                }

                Text {
                    text: qsTr("Looking at this computer…")
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }
            }

            // the graphics card
            Rectangle {
                visible: !page.glimmer && page.phase !== "looking"
                width: parent.width
                height: Math.round(58 * Theme.zoom)
                radius: Theme.radius
                color: page.gpuOk ? Theme.bg2 : Theme.badSoft
                border.color: page.gpuOk ? Theme.lineStrong : Theme.badLine

                Rectangle {
                    x: Theme.space12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(28 * Theme.zoom)
                    height: width
                    radius: Theme.radiusSm
                    color: Theme.bg1
                    border.color: Theme.lineStrong

                    Icon {
                        anchors.centerIn: parent
                        name: "cpu"
                        size: Theme.iconSm
                        color: page.gpuOk ? Theme.textDim : Theme.bad
                    }
                }

                Column {
                    x: Math.round(52 * Theme.zoom)
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - x - Theme.space12
                    spacing: Theme.space2

                    Row {
                        spacing: Theme.space8

                        Text {
                            text: page.v.gpu ? page.v.gpu.name : ""
                            textFormat: Text.PlainText
                            color: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                            font.weight: Theme.weightStrong
                        }

                        Tag {
                            anchors.verticalCenter: parent.verticalCenter
                            text: page.v.gpu ? page.v.gpu.tag : ""
                            tone: page.gpuOk ? "ok" : "bad"
                        }
                    }

                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: page.v.gpu ? page.v.gpu.line : ""
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }
                }
            }

            Item {
                visible: !page.glimmer
                width: 1
                height: Theme.space16
            }

            Rectangle {
                visible: !page.glimmer && page.phase !== "looking"
                width: parent.width
                height: 1
                color: Theme.line
            }

            // the four rows
            Repeater {
                model: page.glimmer || page.phase === "looking" ? [] : page.v.rows

                Item {
                    id: row

                    required property var modelData
                    required property int index
                    readonly property bool bar: modelData.frac >= 0 && (modelData.state === "running" || modelData.state === "failed") && modelData.key === "model"
                    // at the start, OpenCode's mark is its check box
                    readonly property bool choice: modelData.key === "opencode" && page.phase === "start" && page.gpuOk && modelData.state !== "already"
                    readonly property bool quiet: !page.gpuOk || modelData.state === "waiting" || modelData.state === "off"

                    width: body.width
                    height: Math.round(52 * Theme.zoom) + (bar ? Math.round(28 * Theme.zoom) : 0) + 1

                    StepMark {
                        y: Math.round(18 * Theme.zoom)
                        visible: !row.choice
                        step: row.modelData.state
                    }

                    Check {
                        objectName: "setup-opencode"
                        y: Math.round(18 * Theme.zoom)
                        visible: row.choice
                        checked: page.opencode
                        Accessible.name: row.modelData.title
                        onToggled: page.opencode = checked
                    }

                    Column {
                        x: Math.round(28 * Theme.zoom)
                        y: Math.round(9 * Theme.zoom)
                        width: parent.width - x - right.width - Theme.space16
                        spacing: Theme.space2

                        Text {
                            text: row.modelData.title
                            color: row.quiet ? Theme.textDim : Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                            font.weight: Theme.weightStrong
                        }

                        Text {
                            width: parent.width
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: row.modelData.detail
                            color: row.modelData.state === "failed" ? Theme.bad : row.quiet ? Theme.textMuted : Theme.textDim
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeSmall
                        }
                    }

                    Mono {
                        id: right

                        anchors.right: parent.right
                        y: Math.round(20 * Theme.zoom)
                        text: row.modelData.right
                    }

                    Rectangle {
                        x: Math.round(28 * Theme.zoom)
                        y: Math.round(62 * Theme.zoom)
                        visible: row.bar
                        width: parent.width - x
                        height: Math.round(3 * Theme.zoom)
                        radius: height / 2
                        color: Theme.bg4

                        Rectangle {
                            width: Math.max(0, Math.min(1, row.modelData.frac)) * parent.width
                            height: parent.height
                            radius: height / 2
                            color: row.modelData.state === "failed" ? Theme.bad : Theme.accent
                        }
                    }

                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: 1
                        color: Theme.line
                    }
                }
            }

            Item {
                visible: !page.glimmer
                width: 1
                height: Theme.space16
            }

            // what the install says, the last five lines
            Rectangle {
                visible: !page.glimmer && page.phase === "running" && (page.v.log || []).length > 0
                width: parent.width
                height: logText.implicitHeight + 2 * Theme.space12
                radius: Theme.radius
                color: Theme.inset
                border.color: Theme.lineStrong

                Column {
                    id: logText

                    x: Theme.space12
                    y: Theme.space12
                    width: parent.width - 2 * Theme.space12
                    spacing: Math.round(3 * Theme.zoom)

                    Repeater {
                        model: page.v.log || []

                        Mono {
                            required property string modelData
                            required property int index

                            width: logText.width
                            elide: Text.ElideRight
                            text: modelData
                            color: index === (page.v.log || []).length - 1 ? Theme.textDim : Theme.textMuted
                        }
                    }
                }
            }

            Item {
                width: 1
                height: Theme.space16
                visible: !page.glimmer && page.phase === "running" && (page.v.log || []).length > 0
            }

            // the buttons
            Item {
                visible: !page.glimmer && page.phase !== "looking"
                width: parent.width
                height: Theme.controlLg

                Row {
                    id: buttons

                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space8

                    PushButton {
                        objectName: "setup-install"
                        visible: page.phase === "start" && page.gpuOk
                        size: "lg"
                        kind: "primary"
                        iconName: "download"
                        text: qsTr("Install and set up")
                        onClicked: page.install()
                    }

                    PushButton {
                        objectName: "setup-remote"
                        visible: page.phase === "start" && !page.gpuOk
                        size: "lg"
                        kind: "primary"
                        iconName: "globe"
                        text: qsTr("Use a model on another computer…")
                        onClicked: page.remoteAsked()
                    }

                    PushButton {
                        objectName: "setup-retry"
                        visible: page.phase === "error"
                        size: "lg"
                        kind: "primary"
                        iconName: "refresh-cw"
                        text: qsTr("Try again")
                        onClicked: page.install()
                    }

                    PushButton {
                        objectName: "setup-chat"
                        visible: page.phase === "done"
                        size: "lg"
                        kind: "primary"
                        text: qsTr("Start chatting")
                        hintIcon: "corner-down-left"
                        onClicked: page.finish()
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
                        visible: page.phase === "error" || (page.phase === "start" && (!page.firstRun || !page.gpuOk))
                        size: "lg"
                        text: page.firstRun && !page.gpuOk ? qsTr("Quit") : qsTr("Close")
                        onClicked: page.firstRun && !page.gpuOk ? page.quitAsked() : page.closed()
                    }

                    PushButton {
                        objectName: "setup-skip"
                        visible: page.phase === "start" && page.firstRun && page.gpuOk
                        size: "lg"
                        kind: "ghost"
                        text: qsTr("Skip for now")
                        onClicked: page.closed()
                    }

                }

                Mono {
                    anchors.left: buttons.right
                    anchors.leftMargin: Theme.space12
                    anchors.right: ctxRow.visible ? ctxRow.left : parent.right
                    anchors.rightMargin: Theme.space12
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    visible: page.gpuOk
                    text: page.v.foot || ""
                    color: page.v.full && page.phase === "start" ? Theme.warn : Theme.textMuted
                }

                Row {
                    id: ctxRow

                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    visible: page.phase === "start" && page.gpuOk
                    spacing: Theme.space12

                    Mono {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("context")
                    }

                    Dropdown {
                        id: ctxButton

                        objectName: "setup-context"
                        anchors.verticalCenter: parent.verticalCenter
                        text: {
                            const c = ctxMenu.choices.find(c => c.tokens === (page.ctx > 0 ? page.ctx : page.v.ctx));
                            return c ? c.label : (page.v.ctxLabel || "");
                        }
                        onClicked: ctxMenu.openUnder(ctxButton, true)
                    }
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
                ticked: (page.ctx > 0 ? page.ctx : page.v.ctx) === modelData.tokens
                tickSpace: true
                onClicked: {
                    ctxMenu.close();
                    page.ctx = modelData.tokens;
                }
            }
        }
    }

    AskDialog {
        id: fullDialog

        title: qsTr("Not enough room on this disk")
        iconName: "circle-alert"
        text: page.v.full || ""
        okText: qsTr("Download anyway")
        cancelText: qsTr("Not now")
        danger: true
        onAccepted: page.begin()
    }

    TabFence {
        id: lastFence

        last: true
        other: firstFence
    }
}
