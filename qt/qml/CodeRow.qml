pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One item of the Code screen's transcript (`CodeItems`): your message, the agent's thinking, its
// words, a step (one tool call: READ, EDIT, RUN, ASK…), a note, or the line that ends a turn.
// The Code thread's (code_rows.rs): `row` is its short parts as JSON; what can be long comes apart,
// so a word added to a message changes `text` alone.
Item {
    id: r

    required property int index
    required property string kind
    required property string row
    // a message, a thought, a note; an open step's output
    required property string text
    // a message's pictures (a JSON array of data URLs) and an open step's diff (CodeDiff's JSON), or ""
    required property string pics
    required property string diff
    readonly property var d: JSON.parse(row)
    readonly property var shownPics: pics !== "" ? JSON.parse(pics) : []
    readonly property var shownDiff: diff !== "" ? JSON.parse(diff) : null
    // the agent's name over its first item after yours
    property string agent: qsTr("Qwen4")
    readonly property real rail: Math.round(14 * Theme.zoom)

    signal act(string name, var args)

    // Markdown with its headings as bold lines: Qt's own heading sizes are far larger than the
    // transcript's type
    function flat(md: string): string {
        return md.replace(/^#{1,6}[ \t]+(.+?)[ \t]*#*[ \t]*$/gm, "**$1**");
    }

    // full width (the list's), its column centred as the composer is
    width: ListView.view ? ListView.view.width : 0
    readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, width - 2 * Theme.space16))
    implicitHeight: body.implicitHeight + (d.head ? Theme.space12 : 0) + (kind === "user" ? Theme.space16 : 0)

    component Head: Row {
        id: h

        property string who
        property bool you: false

        height: Math.round(26 * Theme.zoom)
        spacing: Theme.space10

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: Theme.avatar
            height: Theme.avatar
            radius: Theme.radiusSm
            color: h.you ? Theme.bg3 : Theme.accentSoft
            border.color: h.you ? Theme.lineStrong : Theme.accentLine

            Icon {
                anchors.centerIn: parent
                name: h.you ? "user" : "sparkles"
                size: Theme.iconSm
                color: h.you ? Theme.textMuted : Theme.accent
            }
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: h.who
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }
    }

    Column {
        id: body

        x: Math.round((r.width - r.columnWidth) / 2)
        y: (r.d.head ? Theme.space12 : 0) + (r.kind === "user" ? Theme.space16 : 0)
        width: r.columnWidth
        spacing: Theme.space6

        // ------------------------------------------------------------ yours
        Head {
            visible: r.kind === "user"
            who: r.d.steer ? qsTr("You · steering") : qsTr("You")
            you: true
        }

        Flow {
            visible: r.shownPics.length > 0
            x: Theme.avatar + Theme.space10
            width: parent.width - x
            spacing: Theme.space6

            Repeater {
                model: r.shownPics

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

        TextEdit {
            visible: r.kind === "user" && r.text !== ""
            x: Theme.avatar + Theme.space10
            width: parent.width - x
            readOnly: true
            selectByMouse: true
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: r.kind === "user" ? r.text : ""
            color: r.d.queued ? Theme.textMuted : Theme.textProse
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeProse
            selectionColor: Theme.selection
        }

        // ------------------------------------------------------------ the agent's
        Head {
            visible: r.kind !== "user" && r.d.head === true
            who: r.d.who ? r.d.who : r.agent
        }

        // the model that works from here, and where what it reads goes
        Row {
            visible: r.kind === "model"
            x: Theme.avatar + Theme.space10
            height: visible ? Math.round(24 * Theme.zoom) : 0
            spacing: Theme.space6

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: r.kind === "model" && r.d.goesTo ? "globe" : "cpu"
                size: Theme.iconSm
                color: r.d.goesTo ? Theme.accent : Theme.textFaint
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: r.kind !== "model" ? "" : r.d.goesTo ? qsTr("%1 works from here · not on this computer: what it reads goes to %2").arg(r.d.name).arg(r.d.goesTo) : qsTr("%1 works from here · on this computer").arg(r.d.name)
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }
        }

        // its thinking: "› Thought 4 s", open to read it
        Column {
            visible: r.kind === "think"
            x: Theme.avatar + Theme.space10
            width: parent.width - x
            spacing: Theme.space4

            AbstractButton {
                id: thought

                height: Math.round(20 * Theme.zoom)
                width: thoughtRow.implicitWidth + 2 * Theme.space6
                hoverEnabled: true
                onClicked: r.act("thought", {
                    "i": r.index
                })

                background: Rectangle {
                    radius: Theme.radiusXs
                    color: thought.hovered ? Theme.bg3 : Theme.bg2
                    border.color: Theme.line
                }

                contentItem: Row {
                    id: thoughtRow

                    x: Theme.space6
                    spacing: Theme.space4

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: r.d.open ? "chevron-down" : "chevron-right"
                        size: Theme.iconSm
                        color: Theme.textFaint
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: r.d.live ? qsTr("Thinking %1 s").arg(r.d.secs) : qsTr("Thought %1 s").arg(r.d.secs)
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }

            Text {
                visible: r.kind === "think" && r.d.open
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: r.kind === "think" ? r.text : ""
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
                lineHeight: 1.35
            }
        }

        // its words
        TextEdit {
            visible: r.kind === "text"
            x: Theme.avatar + Theme.space10
            width: parent.width - x
            readOnly: true
            selectByMouse: true
            wrapMode: Text.Wrap
            textFormat: TextEdit.MarkdownText
            text: r.kind === "text" ? r.flat(r.text) : ""
            color: Theme.textProse
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeProse
            selectionColor: Theme.selection
            onLinkActivated: link => Backend.openLink(link)
        }

        // a step: VERB  what                                   result
        Item {
            visible: r.kind === "step"
            x: Theme.avatar + Theme.space10
            width: parent.width - x
            height: step.implicitHeight

            Rectangle {
                x: Math.round(r.rail / 2)
                width: 1
                height: parent.height
                color: Theme.line
            }

            Column {
                id: step

                x: r.rail + Theme.space4
                width: parent.width - x

                AbstractButton {
                    id: stepHead

                    width: parent.width
                    height: Math.round(25 * Theme.zoom)
                    hoverEnabled: r.kind === "step" && r.d.details
                    enabled: r.kind === "step" && r.d.details
                    onClicked: r.act("toggle", {
                        "i": r.index
                    })

                    background: Rectangle {
                        radius: Theme.radiusXs
                        color: stepHead.hovered ? Theme.hoverTint : "transparent"
                    }

                    contentItem: Item {
                        Text {
                            id: verb

                            x: Theme.space4
                            width: Math.round(46 * Theme.zoom)
                            anchors.verticalCenter: parent.verticalCenter
                            text: r.kind === "step" ? r.d.verb : ""
                            color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : Theme.textFaint
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeCaps
                            font.capitalization: Font.AllUppercase
                            font.letterSpacing: Theme.capsTracking
                        }

                        Spinner {
                            id: working

                            visible: r.d.state === "running" || r.d.state === "preparing"
                            x: verb.x + Math.max(verb.width - width - Theme.space6, verb.contentWidth + Theme.space4)
                            anchors.verticalCenter: parent.verticalCenter
                            size: Theme.iconSm
                        }

                        Text {
                            x: Math.max(verb.x + verb.width, working.visible ? working.x + working.width + Theme.space6 : 0)
                            width: rightSide.x - x - Theme.space12
                            anchors.verticalCenter: parent.verticalCenter
                            elide: Text.ElideMiddle
                            textFormat: Text.PlainText
                            text: r.kind !== "step" ? "" : r.d.target !== "" ? r.d.target : r.d.label
                            color: r.d.state === "denied" || r.d.state === "stopped" ? Theme.textFaint : Theme.text
                            font.family: r.d.verb === "ask" || r.d.verb === "plan" ? Theme.fontFamily : Theme.monoFamily
                            font.pixelSize: r.d.verb === "ask" || r.d.verb === "plan" ? Theme.fontSize : Theme.monoSize
                        }

                        Row {
                            id: rightSide

                            x: parent.width - width - Theme.space4
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: Theme.space8

                            Text {
                                visible: r.kind === "step" && r.d.reply !== null && r.d.reply !== undefined && r.d.reply !== ""
                                text: r.d.reply || ""
                                width: Math.min(implicitWidth, Math.round(260 * Theme.zoom))
                                elide: Text.ElideRight
                                color: Theme.textMuted
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                            }

                            Row {
                                visible: r.kind === "step" && r.d.bgText !== ""
                                spacing: Theme.space4

                                StatusDot {
                                    anchors.verticalCenter: parent.verticalCenter
                                    tone: r.d.bgStatus === "running" ? "ok" : r.d.bgStatus === "failed" ? "bad" : ""
                                }

                                Text {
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
                                visible: r.kind === "step" && r.d.right !== ""
                                spacing: Theme.space4

                                StatusDot {
                                    visible: r.d.tone === "warn"
                                    anchors.verticalCenter: parent.verticalCenter
                                    tone: "busy"
                                }

                                Text {
                                    text: r.d.right || ""
                                    color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : Theme.textMuted
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                }
                            }
                        }
                    }
                }

                // the plan, as a checklist
                Column {
                    visible: r.kind === "step" && r.d.todos !== null && r.d.todos !== undefined && r.d.verb === "plan" && !r.d.ask
                    x: Math.round(46 * Theme.zoom) + Theme.space4
                    width: parent.width - x
                    bottomPadding: Theme.space4

                    Repeater {
                        model: r.kind === "step" && r.d.todos ? r.d.todos : []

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
                                color: parent.modelData.status === "completed" ? Theme.textMuted : parent.modelData.status === "cancelled" ? Theme.textFaint : Theme.textProse
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeSmall
                                font.strikeout: parent.modelData.status === "cancelled"
                            }
                        }
                    }
                }

                // what it did, when open: the diff, or what it printed
                Column {
                    visible: r.kind === "step" && r.d.open
                    width: parent.width
                    spacing: Theme.space4
                    bottomPadding: Theme.space6

                    CodeDiff {
                        visible: r.shownDiff !== null
                        width: parent.width
                        diff: r.shownDiff
                        onShowAll: r.act("showAll", {
                            "i": r.index
                        })
                    }

                    Rectangle {
                        visible: r.kind === "step" && r.d.open && r.text !== "" && r.shownDiff === null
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
                            text: r.kind === "step" ? r.text : ""
                            color: Theme.textCode
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                        }
                    }

                    Text {
                        visible: r.kind === "step" && r.d.error !== null && r.d.error !== undefined && r.d.error !== ""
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

        // a note
        Row {
            visible: r.kind === "note"
            x: Theme.avatar + Theme.space10
            width: parent.width - x
            spacing: Theme.space8
            topPadding: Theme.space4
            bottomPadding: Theme.space4

            Icon {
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
                color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : Theme.textFaint
            }

            Text {
                width: parent.width - Theme.iconSm - Theme.space8
                wrapMode: Text.Wrap
                text: r.kind === "note" ? r.text : ""
                color: r.d.tone === "err" ? Theme.bad : r.d.tone === "warn" ? Theme.warn : Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }
        }

        // the end of a turn
        Text {
            visible: r.kind === "end"
            x: Theme.avatar + Theme.space10
            topPadding: Theme.space4
            bottomPadding: Theme.space4
            text: r.kind === "end" ? r.text : ""
            color: Theme.textFaint
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
        }
    }
}
