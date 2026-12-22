pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The Code screen's docked pane: Changes (Review in Review mode) · Terminal · Running.
// - Changes: what the session's steps changed, newest first, each with its diff.
// - Review: the files the task changed, each with Accept and Reject, Accept all and Reject all; a
//   file that may hold your own work (tagged, with a line over the list that says why) asks
//   before Reject.
// - Terminal: your shell in the project folder, and the project's Run command (CodeConsole). A green
//   dot on its tab while a command runs in it.
// - Running: every process the coding agent started (RunningPane).
Rectangle {
    id: pane

    property var st: ({})
    required property RunningWatch watch
    required property ProcessListModel procs
    // "changes" | "terminal" | "running"
    property string tab: "changes"
    readonly property bool review: st.mode === "review" || (!!st.review && !!st.review.rows && st.review.rows.length > 0)
    readonly property var rows: st.review ? st.review.rows : []
    // the changes of the session's steps: how many, and their lines; `changeList` holds them
    readonly property var changes: st.changes || {"n": 0, "added": 0, "removed": 0}
    property int picked: 0

    signal act(string name, var args)
    signal closeRequested
    signal wideRequested

    color: Theme.bg1

    CodeItems {
        id: changeList

        Component.onCompleted: show("changes")
    }

    function count(list: var, key: string): int {
        let n = 0;
        for (const r of list)
            n += r[key] || 0;
        return n;
    }

    Rectangle {
        width: 1
        height: parent.height
        color: Theme.line
    }

    // the tabs
    Item {
        id: tabs

        x: 1
        width: parent.width - 1
        height: Theme.barHeight

        Row {
            height: parent.height

            Repeater {
                model: [
                    {"key": "changes", "icon": pane.review ? "eye" : "git-compare", "label": pane.review ? qsTr("Review") : qsTr("Changes"), "n": pane.review ? pane.rows.length : pane.changes.n},
                    {"key": "terminal", "icon": "square-terminal", "label": qsTr("Terminal"), "n": 0},
                    {"key": "running", "icon": "activity", "label": qsTr("Running"), "n": pane.watch.alive}
                ]

                AbstractButton {
                    id: t

                    required property var modelData
                    readonly property bool on: pane.tab === modelData.key

                    objectName: "code-tab-" + modelData.key
                    height: tabs.height
                    width: tRow.implicitWidth + 2 * Theme.space12
                    leftPadding: Theme.space12
                    rightPadding: Theme.space12
                    hoverEnabled: true
                    onClicked: pane.tab = modelData.key

                    background: Rectangle {
                        color: t.on ? Theme.bg1 : t.hovered ? Theme.bg2 : Theme.bg0

                        Rectangle {
                            visible: t.on
                            width: parent.width
                            height: 2
                            color: Theme.accent
                        }

                        Rectangle {
                            x: parent.width - 1
                            width: 1
                            height: parent.height
                            color: Theme.line
                        }
                    }

                    contentItem: Row {
                        id: tRow

                        spacing: Theme.space8

                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            name: t.modelData.icon
                            size: Theme.iconSm
                            color: t.on ? Theme.text : Theme.textMuted
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: t.modelData.label
                            color: t.on ? Theme.text : Theme.textMuted
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                        }

                        CountPill {
                            visible: t.modelData.n > 0
                            anchors.verticalCenter: parent.verticalCenter
                            text: t.modelData.n
                            tone: t.modelData.key === "changes" ? "accent" : ""
                        }

                        StatusDot {
                            visible: t.modelData.key === "terminal" && !!pane.st.term && pane.st.term.busy
                            anchors.verticalCenter: parent.verticalCenter
                            tone: "ok"
                        }
                    }
                }
            }
        }

        Row {
            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space2

            IconButton {
                iconName: "maximize-2"
                text: qsTr("Make the pane wide")
                onClicked: pane.wideRequested()
            }

            IconButton {
                iconName: "panel-right-close"
                text: qsTr("Hide the pane")
                onClicked: pane.closeRequested()
            }
        }

        Rectangle {
            y: parent.height - 1
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    // ------------------------------------------------------------ Changes / Review
    Item {
        visible: pane.tab === "changes"
        x: 1
        y: tabs.height
        width: parent.width - 1
        height: parent.height - y

        // the tool row
        Item {
            id: tool

            // (nothing to count yet: the words under it say what comes here)
            visible: (pane.review ? pane.rows.length : pane.changes.n) > 0
            width: parent.width
            height: visible ? Theme.barHeight : 0

            Row {
                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6

                Text {
                    // no translations are loaded, so "%n" plurals would read "file(s)": the words are chosen here
                    text: pane.review ? (pane.rows.length === 1 ? qsTr("1 file") : qsTr("%1 files").arg(pane.rows.length)) : (pane.changes.n === 1 ? qsTr("1 change") : qsTr("%1 changes").arg(pane.changes.n))
                    color: Theme.text
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Text {
                    text: pane.review ? qsTr("changed") : qsTr("so far, newest first")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Text {
                    text: "+" + (pane.review ? pane.count(pane.rows, "added") : pane.changes.added)
                    color: Theme.ok
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Text {
                    text: "−" + (pane.review ? pane.count(pane.rows, "removed") : pane.changes.removed)
                    color: Theme.bad
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }

            Row {
                visible: pane.review && pane.rows.length > 0
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6

                PushButton {
                    objectName: "code-reject-all"
                    size: "sm"
                    iconName: "undo-2"
                    text: qsTr("Reject all")
                    enabled: !!pane.st.review && pane.st.review.idle === true
                    onClicked: pane.act("rejectAll", {})
                }

                PushButton {
                    objectName: "code-accept-all"
                    size: "sm"
                    kind: "primary"
                    iconName: "check"
                    text: qsTr("Accept all")
                    enabled: !!pane.st.review && pane.st.review.idle === true
                    onClicked: pane.act("acceptAll", {})
                }
            }

            Rectangle {
                y: parent.height - 1
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Flickable {
            id: flick

            y: tool.height
            width: parent.width
            height: parent.height - y
            clip: true
            contentHeight: body.implicitHeight
            boundsBehavior: Flickable.StopAtBounds

            ScrollBar.vertical: Scroller {}

            Column {
                id: body

                width: parent.width

                // some files may be the user's own work
                Rectangle {
                    visible: pane.review && pane.rows.some(r => r.yours)
                    width: parent.width
                    height: warnText.implicitHeight + 2 * Theme.space8
                    color: Theme.warnSoft

                    Icon {
                        x: Theme.space12
                        y: Theme.space8 + 2
                        name: "circle-alert"
                        size: Theme.iconSm
                        color: Theme.warn
                    }

                    Text {
                        id: warnText

                        x: Theme.space12 + Theme.iconSm + Theme.space8
                        y: Theme.space8
                        width: parent.width - x - Theme.space12
                        wrapMode: Text.Wrap
                        text: pane.st.review ? pane.st.review.banner : ""
                        color: Theme.warn
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }
                }

                // Review: a row per file, its diff under it when open
                Repeater {
                    model: pane.review ? pane.rows : []

                    Column {
                        id: rv

                        required property var modelData

                        width: body.width

                        AbstractButton {
                            id: rvHead

                            width: parent.width
                            height: Math.round(28 * Theme.zoom)
                            hoverEnabled: true
                            onClicked: pane.act("reviewToggle", {"i": rv.modelData.i})

                            background: Rectangle {
                                color: rv.modelData.open ? Theme.bg2 : rvHead.hovered ? Theme.hover : "transparent"

                                Rectangle {
                                    y: parent.height - 1
                                    width: parent.width
                                    height: 1
                                    color: Theme.line
                                }
                            }

                            contentItem: Item {
                                Text {
                                    id: letter

                                    x: Theme.space12
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: rv.modelData.kind === "added" ? "A" : rv.modelData.kind === "deleted" ? "D" : "M"
                                    color: rv.modelData.kind === "added" ? Theme.ok : rv.modelData.kind === "deleted" ? Theme.bad : Theme.warn
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                }

                                Text {
                                    id: path

                                    x: letter.x + Theme.space20
                                    width: Math.min(implicitWidth, rvRight.x - x - Theme.space8 - (tag.visible ? tag.width + Theme.space8 : 0))
                                    anchors.verticalCenter: parent.verticalCenter
                                    elide: Text.ElideMiddle
                                    text: rv.modelData.path
                                    color: Theme.text
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                }

                                Tag {
                                    id: tag

                                    visible: rv.modelData.yours
                                    anchors.left: path.right
                                    anchors.leftMargin: Theme.space8
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: rv.modelData.tag || ""
                                    tone: "warn"
                                }

                                Row {
                                    id: rvRight

                                    anchors.right: parent.right
                                    anchors.rightMargin: Theme.space8
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: Theme.space6

                                    Text {
                                        visible: rv.modelData.added > 0
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: "+" + rv.modelData.added
                                        color: Theme.ok
                                        font.family: Theme.monoFamily
                                        font.pixelSize: Theme.monoSizeSmall
                                    }

                                    Text {
                                        visible: rv.modelData.removed > 0
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: "−" + rv.modelData.removed
                                        color: Theme.bad
                                        font.family: Theme.monoFamily
                                        font.pixelSize: Theme.monoSizeSmall
                                    }

                                    IconButton {
                                        anchors.verticalCenter: parent.verticalCenter
                                        iconName: "undo-2"
                                        text: rv.modelData.canReject ? qsTr("Reject: put it back as it was") : qsTr("Too big to put back")
                                        enabled: rv.modelData.canReject && pane.st.review.idle
                                        onClicked: rv.modelData.yours ? pane.act("rejectAsk", {"file": rv.modelData.path}) : pane.act("reject", {"files": [rv.modelData.path]})
                                    }

                                    IconButton {
                                        anchors.verticalCenter: parent.verticalCenter
                                        iconName: "check"
                                        text: qsTr("Accept: keep it")
                                        enabled: pane.st.review.idle
                                        onClicked: pane.act("accept", {"files": [rv.modelData.path]})
                                    }
                                }
                            }
                        }

                        CodeDiff {
                            visible: rv.modelData.open && rv.modelData.diff !== null && rv.modelData.diff !== undefined
                            width: parent.width
                            framed: false
                            diff: rv.modelData.open ? rv.modelData.diff : null
                            onShowAll: pane.act("reviewAll", {"i": rv.modelData.i})
                        }

                        Text {
                            visible: rv.modelData.open && rv.modelData.binary
                            x: Theme.space12
                            height: Math.round(28 * Theme.zoom)
                            verticalAlignment: Text.AlignVCenter
                            text: qsTr("A binary file, or too big to show.")
                            color: Theme.textMuted
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeSmall
                        }
                    }
                }

                // Changes: each step's diff, drawn only near the part on show (a long session has
                // hundreds, each up to 80 lines); the others keep their exact room
                Repeater {
                    model: pane.review ? null : changeList

                    Column {
                        id: ch

                        required property var model
                        required property string row
                        readonly property var d: JSON.parse(row)

                        width: body.width

                        Rectangle {
                            width: parent.width
                            height: Math.round(28 * Theme.zoom)
                            color: Theme.bg2

                            Row {
                                x: Theme.space12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: Theme.space8

                                Icon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    name: "chevron-down"
                                    size: Theme.iconSm
                                }

                                Text {
                                    text: ch.d.path
                                    color: Theme.text
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                }

                                Text {
                                    visible: ch.d.added > 0
                                    text: "+" + ch.d.added
                                    color: Theme.ok
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                }

                                Text {
                                    visible: ch.d.removed > 0
                                    text: "−" + ch.d.removed
                                    color: Theme.bad
                                    font.family: Theme.monoFamily
                                    font.pixelSize: Theme.monoSizeSmall
                                }
                            }
                        }

                        Loader {
                            width: parent.width
                            height: ch.d.lines * Math.round(19 * Theme.zoom) + (ch.d.more > 0 ? Math.round(22 * Theme.zoom) : 0)
                            active: flick.visible && ch.y + y < flick.contentY + 2 * flick.height && ch.y + y + height > flick.contentY - flick.height

                            sourceComponent: CodeDiff {
                                framed: false
                                diff: JSON.parse(ch.model.diff)
                            }
                        }
                    }
                }

                Text {
                    visible: (pane.review ? pane.rows.length : pane.changes.n) === 0
                    x: Theme.space16
                    width: parent.width - 2 * Theme.space16
                    topPadding: Theme.space24
                    wrapMode: Text.Wrap
                    text: pane.review ? qsTr("Review mode: when a task ends, the files it changed are listed here, to accept or put back.") : qsTr("What the agent changes in this session shows here.")
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }
            }
        }
    }

    // ------------------------------------------------------------ Terminal
    CodeConsole {
        id: console_

        visible: pane.tab === "terminal"
        x: 1
        y: tabs.height
        width: parent.width - 1
        height: parent.height - y
        st: pane.st
        onAct: (name, args) => pane.act(name, args)
    }

    // ------------------------------------------------------------ Running
    RunningPane {
        visible: pane.tab === "running"
        x: 1
        y: tabs.height
        width: parent.width - 1
        height: parent.height - y
        watch: pane.watch
        onStopRequested: key => pane.procs.stop(key)
        onStopAllRequested: pane.procs.stopAll()
        onStopLeftoverRequested: pane.procs.stopLeftover()
        onDismissRequested: key => pane.procs.dismiss(key)
        onClearEndedRequested: pane.procs.clearEnded()
        onOpenRequested: url => Backend.openLink(url)
    }

    // Reject a file that may hold your own work: asks first, Keep it focused
    AskDialog {
        id: rejectAsk

        title: qsTr("Reject this file?")
        iconName: "undo-2"
        okText: qsTr("Reject anyway")
        cancelText: qsTr("Keep it")
        danger: true
        // (it closes, then says yes; a file that changed meanwhile is asked about again, which a
        // cancel sent after the yes would undo)
        property bool yes: false
        // the file it asks about: a yes is for no other
        property string file: ""

        onAccepted: {
            yes = true;
            pane.act("reject", {"files": [file]});
        }
        onClosed: Qt.callLater(() => {
            if (!rejectAsk.yes)
                pane.act("rejectCancel", {});
            rejectAsk.yes = false;
        })
    }

    Connections {
        function onStChanged() {
            const want = pane.st.review ? pane.st.review.confirm : null;
            if (want) {
                rejectAsk.file = want;
                rejectAsk.text = pane.st.review.question || "";
                if (!rejectAsk.opened)
                    rejectAsk.ask();
            } else if (rejectAsk.opened) {
                rejectAsk.close();
            }
        }

        target: pane
    }
}
