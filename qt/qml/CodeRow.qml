pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One item of the Code screen's transcript (`CodeItems`): your message, the agent's thinking, its
// words, a step (one tool call: READ, EDIT, RUN, ASK…), a note, or the line that ends a turn.
// The Code thread's (code_rows.rs): `row` is its short parts as JSON; what can be long comes apart,
// so a word added to a message changes `text` alone.
// Set as Chat sets a message (BlockFrame): a hairline, the avatar and the name over each turn,
// `blockGap` between its parts; steps stand close together on their rail. A thought's chip is in
// the turn's head, or in the step that came of it.
Item {
    id: r

    required property int index
    required property string kind
    required property string row
    // a message, a thought, a note; an open step's output
    required property string text
    // a message's words as MessageBody takes them
    required property string blocks
    // a message's pictures (a JSON array of data URLs) and an open step's diff (CodeDiff's JSON), or ""
    required property string pics
    required property string diff
    readonly property var d: JSON.parse(row)
    readonly property var shownDiff: diff !== "" ? JSON.parse(diff) : null
    // the agent's name over its first item after yours
    property string agent: qsTr("Qwen4")
    // more of its words are on their way
    property bool writing: false

    readonly property bool headed: kind === "user" || d.head === true
    readonly property bool hidden: d.hidden === true
    // the room over the row: a turn's head has the hairline and as much on both its sides; steps
    // keep together, and stand a little nearer to the words over them than those to the next
    readonly property real lead: hidden ? 0 : headed ? Theme.messageGap + (index > 0 ? Theme.messageGap : 0) : over === "" ? Theme.messageGap : over === "head" ? 0 : kind === "step" ? (over === "step" ? 0 : Theme.space6) : over === kind && kind === "note" ? Theme.space4 : Theme.blockGap
    readonly property string over: d.over || ""
    readonly property real gutter: Theme.avatar + Theme.space12
    readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, width - 2 * Theme.pagePadding))
    readonly property real columnX: Math.round((width - columnWidth) / 2)

    signal act(string name, var args)

    // full width (the list's), its column centred as the composer is
    width: ListView.view ? ListView.view.width : 0
    implicitHeight: hidden ? 0 : lead + (headed ? Theme.avatar + Math.round(3 * Theme.zoom) : 0) + (body.item ? body.item.implicitHeight : 0)
    visible: !hidden

    Rectangle {
        visible: r.headed && r.index > 0
        x: r.columnX
        y: Theme.messageGap - 1
        width: r.columnWidth
        height: 1
        color: Theme.line
    }

    Loader {
        active: r.headed && !r.hidden
        x: r.columnX
        y: r.lead

        sourceComponent: Row {
            spacing: Theme.space12

            Avatar {
                user: r.kind === "user"
            }

            Row {
                height: Theme.avatar
                spacing: Theme.space8

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: r.kind === "user" ? (r.d.steer ? qsTr("You · steering") : qsTr("You")) : r.d.who ? r.d.who : r.agent
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: r.d.queued === true
                    text: qsTr("goes with its next step")
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                Loader {
                    anchors.verticalCenter: parent.verticalCenter
                    active: r.kind === "think" && !r.d.blank
                    visible: active
                    sourceComponent: pill
                }
            }
        }
    }

    Component {
        id: pill

        ThoughtPill {
            thinking: r.d.live === true
            open: r.d.open === true
            secs: r.d.secs
            onClicked: r.act("thought", {"i": r.index})
        }
    }

    Loader {
        id: body

        active: !r.hidden
        x: r.columnX + r.gutter
        y: r.lead + (r.headed ? Theme.avatar + Math.round(3 * Theme.zoom) : 0)
        width: r.columnWidth - r.gutter
        sourceComponent: r.kind === "user" ? yours : r.kind === "text" ? words : r.kind === "step" ? stepView : r.kind === "think" ? thought : r.kind === "model" ? modelLine : r.kind === "note" ? note : end
    }

    HoverHandler {
        id: hover

        enabled: r.kind === "user" || r.kind === "text"
    }

    // ------------------------------------------------------------ yours
    Component {
        id: yours

        Column {
            id: yoursCol

            readonly property var shownPics: r.pics !== "" ? JSON.parse(r.pics) : []

            spacing: Theme.space8

            Flow {
                visible: yoursCol.shownPics.length > 0
                width: parent.width
                spacing: Theme.space6

                Repeater {
                    model: yoursCol.shownPics

                    Image {
                        id: pic

                        required property string modelData
                        required property int index

                        height: Math.round(120 * Theme.zoom)
                        fillMode: Image.PreserveAspectFit
                        source: modelData
                        asynchronous: true

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: r.act("openPic", {
                                "i": r.index,
                                "n": pic.index
                            })
                        }
                    }
                }
            }

            MessageBody {
                visible: r.text !== ""
                width: parent.width
                blocks: r.blocks
                ink: r.d.queued ? Theme.textMuted : Theme.textProse
            }
        }
    }

    // ------------------------------------------------------------ the agent's words
    Component {
        id: words

        MessageBody {
            blocks: r.blocks
            writing: r.writing
        }
    }

    // its thinking: a chip where no head and no step has it, and the words once open
    Component {
        id: thought

        Column {
            spacing: Theme.space6

            Loader {
                active: !r.headed && !r.d.carried
                visible: active
                sourceComponent: pill
            }

            Loader {
                active: r.d.open === true && r.text !== ""
                visible: active
                width: parent.width

                sourceComponent: ThoughtText {
                    text: r.text
                }
            }
        }
    }

    // the model that works from here, and where what it reads goes
    Component {
        id: modelLine

        Item {
            implicitHeight: modelWords.implicitHeight

            Icon {
                y: Math.round((Theme.lineHeightCode - height) / 2) - 1
                name: r.d.goesTo ? "globe" : "cpu"
                size: Theme.iconSm
                color: r.d.goesTo ? Theme.accent : Theme.textMuted
            }

            Text {
                id: modelWords

                x: Theme.iconSm + Theme.space8
                width: parent.width - x
                wrapMode: Text.Wrap
                text: r.d.goesTo ? qsTr("%1 works from here · not on this computer: what it reads goes to %2").arg(r.d.name).arg(r.d.goesTo) : qsTr("%1 works from here · on this computer").arg(r.d.name)
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
                lineHeight: Theme.lineHeightCode
                lineHeightMode: Text.FixedHeight
            }
        }
    }

    // a step: VERB  what                                   result
    Component {
        id: stepView

        Item {
            implicitHeight: step.implicitHeight

            // the rail, unbroken from step to step
            Rectangle {
                x: Theme.space2
                width: 1
                height: parent.height
                color: Theme.lineStrong
            }

            Column {
                id: step

                x: Theme.space12
                width: parent.width - x

                AbstractButton {
                    id: stepHead

                    readonly property bool working: r.d.state === "running" || r.d.state === "preparing"
                    readonly property bool said: r.d.verb === "ask" || r.d.verb === "plan"

                    width: parent.width
                    height: Math.round(25 * Theme.zoom)
                    hoverEnabled: r.d.details
                    enabled: r.d.details
                    focusPolicy: Qt.TabFocus
                    Accessible.name: (r.d.open ? qsTr("Close") : qsTr("Open")) + " " + r.d.verb + " " + r.d.target
                    onClicked: r.act("toggle", {"i": r.index})

                    background: Item {
                        Rectangle {
                            x: -Theme.space6
                            width: parent.width + 2 * Theme.space6
                            height: parent.height
                            radius: Theme.radiusXs
                            color: stepHead.down ? Theme.pressTint : stepHead.hovered ? Theme.hoverTint : "transparent"

                            FocusRing {
                                visible: stepHead.visualFocus
                            }
                        }
                    }

                    contentItem: Item {
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: r.d.verb
                            color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : Theme.textMuted
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeCaps
                            font.capitalization: Font.AllUppercase
                            font.letterSpacing: Theme.capsTracking
                        }

                        Text {
                            objectName: "step-target"
                            x: Theme.verbWidth
                            width: rightSide.x - x - Theme.space12
                            anchors.verticalCenter: parent.verticalCenter
                            elide: stepHead.said ? Text.ElideRight : Text.ElideMiddle
                            textFormat: Text.PlainText
                            text: r.d.target !== "" ? r.d.target : r.d.label
                            color: r.d.state === "denied" || r.d.state === "stopped" ? Theme.textMuted : r.d.tone === "err" ? Theme.bad : Theme.text
                            font.family: stepHead.said ? Theme.fontFamily : Theme.monoFamily
                            font.pixelSize: stepHead.said ? Theme.fontSize : Theme.monoSize
                            font.strikeout: r.d.state === "denied"
                        }

                        Row {
                            id: rightSide

                            x: parent.width - width
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: Theme.space8

                            // what it thought before this step
                            Loader {
                                anchors.verticalCenter: parent.verticalCenter
                                active: !!r.d.thought
                                visible: active

                                sourceComponent: ThoughtPill {
                                    bare: true
                                    open: r.d.thought.open
                                    secs: r.d.thought.secs
                                    onClicked: r.act("thought", {"i": r.index - r.d.thought.back})
                                }
                            }

                            Text {
                                visible: r.d.reply !== null && r.d.reply !== undefined && r.d.reply !== ""
                                text: r.d.reply || ""
                                width: Math.min(implicitWidth, Math.round(260 * Theme.zoom), Math.round(stepHead.width * 0.42))
                                elide: Text.ElideRight
                                color: Theme.textMuted
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                            }

                            Row {
                                visible: r.d.bgText !== ""
                                spacing: Theme.space4

                                StatusDot {
                                    anchors.verticalCenter: parent.verticalCenter
                                    tone: r.d.bgStatus === "running" ? "ok" : r.d.bgStatus === "failed" ? "bad" : ""
                                }

                                Text {
                                    // (a narrow transcript keeps room for the command)
                                    width: Math.min(implicitWidth, Math.max(0, Math.round(stepHead.width * 0.42)))
                                    elide: Text.ElideRight
                                    text: r.d.bgText || ""
                                    color: r.d.bgStatus === "running" ? Theme.ok : Theme.textMuted
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                }
                            }

                            Text {
                                visible: r.d.added > 0
                                text: "+" + r.d.added
                                color: Theme.ok
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                            }

                            Text {
                                visible: r.d.removed > 0
                                text: "−" + r.d.removed
                                color: Theme.bad
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                            }

                            Row {
                                visible: r.d.right !== "" || stepHead.working
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: Theme.space6

                                StatusDot {
                                    visible: r.d.tone === "warn"
                                    anchors.verticalCenter: parent.verticalCenter
                                    tone: "busy"
                                }

                                Loader {
                                    active: stepHead.working
                                    visible: active
                                    anchors.verticalCenter: parent.verticalCenter

                                    sourceComponent: Spinner {
                                        size: Math.round(10 * Theme.zoom)
                                    }
                                }

                                Text {
                                    // (an error's words leave room for the file's name)
                                    width: Math.min(implicitWidth, Math.round(stepHead.width * 0.42))
                                    elide: Text.ElideRight
                                    text: r.d.right || ""
                                    color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : stepHead.working ? Theme.accent : Theme.textMuted
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                    font.wordSpacing: Theme.monoWordSpacing
                                }
                            }
                        }
                    }
                }

                // the plan, as a checklist
                Column {
                    visible: r.d.todos !== null && r.d.todos !== undefined && r.d.verb === "plan" && !r.d.ask
                    x: Theme.verbWidth
                    width: parent.width - x
                    bottomPadding: Theme.space4

                    Repeater {
                        model: r.d.todos ? r.d.todos : []

                        Row {
                            required property var modelData

                            height: Math.round(21 * Theme.zoom)
                            spacing: Theme.space8

                            Rectangle {
                                anchors.verticalCenter: parent.verticalCenter
                                width: Math.round(12 * Theme.zoom)
                                height: width
                                radius: 2
                                color: parent.modelData.status === "completed" ? Theme.ok : "transparent"
                                border.color: parent.modelData.status === "completed" ? Theme.ok : parent.modelData.status === "in_progress" ? Theme.accent : Theme.textFaint

                                Rectangle {
                                    visible: parent.parent.modelData.status === "in_progress"
                                    anchors.centerIn: parent
                                    width: Math.round(6 * Theme.zoom)
                                    height: width
                                    color: Theme.accent
                                }

                                Icon {
                                    visible: parent.parent.modelData.status === "completed"
                                    anchors.centerIn: parent
                                    name: "check"
                                    size: Math.round(10 * Theme.zoom)
                                    color: Theme.bg0
                                }
                            }

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: parent.modelData.text
                                color: parent.modelData.status === "completed" ? Theme.textMuted : parent.modelData.status === "cancelled" ? Theme.textMuted : Theme.textProse
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeSmall
                                font.strikeout: parent.modelData.status === "cancelled"
                            }
                        }
                    }
                }

                // what it did, when open: the diff, or what it printed
                Column {
                    // (nothing yet: no room either)
                    visible: r.d.open && (r.shownDiff !== null || (r.text !== "" && !(r.d.verb === "plan" && r.d.todos)) || !!r.d.error)
                    x: Theme.verbWidth
                    width: parent.width - x
                    spacing: Theme.space6
                    topPadding: Theme.space2
                    bottomPadding: Theme.space8

                    CodeDiff {
                        visible: r.shownDiff !== null
                        width: parent.width
                        diff: r.shownDiff
                        onShowAll: r.act("showAll", {
                            "i": r.index
                        })
                    }

                    Loader {
                        active: r.d.open === true && r.d.found === true && r.text !== ""
                        visible: active
                        width: parent.width

                        sourceComponent: WebResults {
                            found: JSON.parse(r.text)
                            onShowAll: r.act("showAll", {
                                "i": r.index
                            })
                        }
                    }

                    Rectangle {
                        // (what the plan tool answers is for the model: the checklist says it)
                        visible: r.d.open && !r.d.found && r.text !== "" && r.shownDiff === null && !(r.d.verb === "plan" && r.d.todos)
                        width: parent.width
                        height: out.implicitHeight + 2 * Theme.space8
                        radius: Theme.radiusSm
                        color: Theme.inset
                        border.color: Theme.line

                        Text {
                            id: out

                            x: Theme.space8
                            y: Theme.space8
                            width: parent.width - 2 * Theme.space8
                            wrapMode: Text.WrapAnywhere
                            textFormat: Text.PlainText
                            maximumLineCount: r.d.all ? 100000 : 24
                            elide: Text.ElideRight
                            text: r.text
                            color: Theme.textCode
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                        }
                    }

                    Text {
                        visible: r.d.error !== null && r.d.error !== undefined && r.d.error !== ""
                        width: parent.width
                        wrapMode: Text.Wrap
                        text: r.d.error || ""
                        color: Theme.bad
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }
        }
    }

    // a note
    Component {
        id: note

        Item {
            implicitHeight: noteWords.implicitHeight

            Icon {
                y: Math.round((Theme.lineHeightCode - height) / 2)
                name: {
                    switch (r.d.icon) {
                    case "stop":
                        return "octagon-pause";
                    case "warning":
                        return "circle-alert";
                    case "compact":
                        return "layers";
                    case "undo":
                        return "undo-2";
                    case "plug":
                        return "plug";
                    case "camera":
                        return "app-window";
                    default:
                        return "info";
                    }
                }
                size: Theme.iconSm
                color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : Theme.textMuted
            }

            Text {
                id: noteWords

                x: Theme.iconSm + Theme.space8
                width: parent.width - x
                wrapMode: Text.Wrap
                text: r.text
                color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
                lineHeight: Theme.lineHeightCode
                lineHeightMode: Text.FixedHeight
            }
        }
    }

    // the end of a turn
    Component {
        id: end

        Row {
            spacing: Theme.space8

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: r.d.ok ? "circle-check" : "octagon-pause"
                size: Theme.iconSm
                color: r.d.ok ? Theme.ok : Theme.warn
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: r.text
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }
    }

    // Copy, while the pointer is on a message: in the head's line, or over the words' corner
    Loader {
        active: hover.hovered && !r.writing && !r.hidden && r.text !== ""
        x: r.columnX + r.columnWidth - width
        y: r.lead

        sourceComponent: Rectangle {
            width: copy.width
            height: copy.height
            radius: Theme.radiusSm
            color: Theme.bg1

            IconButton {
                id: copy

                property bool copied: false

                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: copied ? "check" : "copy"
                accent: copied
                text: copied ? qsTr("Copied") : qsTr("Copy")
                onClicked: {
                    Tools.copy(r.text);
                    copied = true;
                    copiedTimer.restart();
                }

                Timer {
                    id: copiedTimer

                    interval: 1500
                    onTriggered: copy.copied = false
                }
            }
        }
    }
}
