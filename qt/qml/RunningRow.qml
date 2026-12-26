pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One process the coding agent started, or a subagent of its at work. Line 1: its status and the command. Line 2: the address it
// listens on, then what it is and its project. Right: how long it has run, then Stop. Only the
// address, Stop and the cross take the pointer and the keyboard; the row itself is not a button.
Item {
    id: row

    // the model's roles; RunningWatch.qml says what each one is
    required property string key
    required property string kind
    required property string label
    required property string project
    required property string status
    required property var exitCode
    required property real startedMs
    required property real endedMs
    required property var addresses
    // the clock, and how a length of time is written
    required property RunningWatch watch
    // nothing to press: the quit prompt's list
    property bool plain: false
    // the room right of Stop: less in a popover, whose own edge is near
    property real edgeRight: Theme.space8
    // the last row of a popover or a well has no hairline under it
    property bool last: false
    readonly property bool alive: status === "running" || status === "stopping"
    readonly property bool bad: watch.endedBadly(status, exitCode)
    // the project's folder by its name: "/home/you/code/tollbooth" is "tollbooth"
    readonly property string folder: {
        const parts = project.split(/[\\/]+/).filter(p => p !== "");
        return parts.length > 0 ? parts[parts.length - 1] : project;
    }
    readonly property var places: typeof addresses === "string" ? addresses.split(" ").filter(a => a !== "") : addresses ? Array.from(addresses) : []
    readonly property string kindWord: kind === "terminal" ? qsTr("terminal") : kind === "process" ? qsTr("process") : kind === "helper" ? qsTr("subagent") : kind === "desktop" ? qsTr("opened on your desktop") : qsTr("background")
    readonly property string statusWord: status === "stopping" ? qsTr("stopping…") : status === "exited" && kind === "helper" ? qsTr("finished") : status === "exited" ? (watch.coded(exitCode) ? qsTr("exited %1").arg(exitCode) : qsTr("exited")) : status === "failed" ? qsTr("failed") : status === "stopped" ? qsTr("stopped") : ""

    signal stopRequested(key: string)
    signal dismissRequested(key: string)
    // an http or https address, to open in the default browser
    signal openRequested(url: string)

    // The page behind an address, or "" when it isn't a web address. One that listens on every
    // interface ("0.0.0.0:8000") is opened under this machine's own name.
    function page(address: string): string {
        const m = /^(?:(https?):\/\/)?(\[[0-9a-f:.]+\]|[a-z0-9*][a-z0-9.-]*)(:\d{1,5})?(\/\S*)?$/i.exec(address);
        if (!m)
            return "";
        const host = m[2] === "0.0.0.0" || m[2] === "[::]" || m[2] === "*" ? "localhost" : m[2];
        return (m[1] || "http").toLowerCase() + "://" + host + (m[3] || "") + (m[4] || "");
    }

    // An address as the row writes it: no "http://", no last "/".
    function written(address: string): string {
        return address.replace(/^http:\/\//i, "").replace(/\/$/, "");
    }

    // A value in the metadata voice: mono, small, muted.
    component Meta: Text {
        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        color: Theme.textMuted
        textFormat: Text.PlainText
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
    }

    // An address. With a page behind it and something to press, it is a link.
    component Place: AbstractButton {
        id: place

        property string address
        property string url
        readonly property bool link: enabled && url !== ""
        readonly property color ink: !link ? Theme.textDim : hovered || down ? Theme.accentHover : Theme.accent

        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        implicitWidth: words.implicitWidth + (link ? Theme.space4 + arrow.width : 0)
        implicitHeight: words.implicitHeight
        padding: 0
        hoverEnabled: link
        focusPolicy: link ? Qt.TabFocus : Qt.NoFocus
        Accessible.name: link ? qsTr("Open %1 in your browser").arg(url) : address
        Keys.onReturnPressed: click()
        Keys.onEnterPressed: click()

        background: Item {
            FocusRing {
                visible: place.visualFocus
                gap: 1
                corner: Theme.radiusXs
            }
        }

        contentItem: Item {
            Text {
                id: words

                text: place.address
                color: place.ink
                textFormat: Text.PlainText
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing

                Rectangle {
                    y: words.baselineOffset + Math.round(3 * Theme.zoom)
                    width: parent.width
                    height: 1
                    visible: place.link && place.hovered
                    color: Theme.accentLine
                }
            }

            Icon {
                id: arrow

                anchors.left: words.right
                anchors.leftMargin: Theme.space4
                anchors.verticalCenter: parent.verticalCenter
                visible: place.link
                name: "external-link"
                size: Math.round(10 * Theme.zoom)
                stroke: 2
                color: place.ink
            }
        }

        HoverHandler {
            enabled: place.link
            cursorShape: Qt.PointingHandCursor
        }

        Loader {
            anchors.fill: parent
            active: place.link && place.hovered

            sourceComponent: Tip {
                x: 0
                text: qsTr("Open %1 in your browser").arg(place.url)
                visible: !place.down
            }
        }
    }

    implicitWidth: Theme.dockMinWidth
    implicitHeight: Math.round((plain ? 42 : 44) * Theme.zoom)

    HoverHandler {
        id: over

        enabled: !row.plain
    }

    Rectangle {
        anchors.fill: parent
        anchors.bottomMargin: row.last ? 0 : 1
        visible: over.hovered
        color: Theme.hoverTint
    }

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        visible: !row.last
        color: Theme.line
    }

    Item {
        id: sign

        x: row.plain ? Theme.space10 : Theme.space12
        y: lines.y
        width: Math.round(14 * Theme.zoom)
        height: name.height

        StatusDot {
            anchors.centerIn: parent
            visible: row.status !== "stopping"
            tone: row.status === "running" ? "ok" : row.bad ? "bad" : ""
        }

        Spinner {
            anchors.centerIn: parent
            visible: row.status === "stopping"
        }
    }

    Column {
        id: lines

        x: sign.x + sign.width + Math.round(9 * Theme.zoom)
        y: Math.round((row.height - (row.last ? 0 : 1) - height) / 2)
        width: side.x - x - Math.round(9 * Theme.zoom)
        spacing: Math.round(1 * Theme.zoom)

        Text {
            id: name

            width: parent.width
            height: Math.round(17 * Theme.zoom)
            verticalAlignment: Text.AlignVCenter
            // a command is one line here, whatever it holds
            text: row.label.replace(/\s+/g, " ")
            textFormat: Text.PlainText
            elide: Text.ElideMiddle
            maximumLineCount: 1
            color: row.status === "running" ? Theme.text : row.status === "stopping" ? Theme.textDim : Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSize

            HoverHandler {
                id: overName
            }

            // the command in full, when the row had no room for it
            Loader {
                anchors.fill: parent
                active: overName.hovered && name.truncated

                sourceComponent: Tip {
                    id: full

                    x: 0
                    // a script pasted as a command can be pages long: its start is enough
                    text: row.label.length > 600 ? row.label.slice(0, 600) + "…" : row.label
                    width: Math.min(implicitWidth, Math.round(520 * Theme.zoom))
                    topPadding: Theme.space4
                    bottomPadding: Theme.space4
                    rightPadding: Theme.space8
                    implicitHeight: Math.max(Theme.control, implicitContentHeight + topPadding + bottomPadding)
                    visible: true

                    contentItem: Text {
                        text: full.text
                        textFormat: Text.PlainText
                        wrapMode: Text.WrapAnywhere
                        verticalAlignment: Text.AlignVCenter
                        color: Theme.text
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }
        }

        Item {
            id: second

            width: parent.width
            height: Math.round(15 * Theme.zoom)

            // clipped where the row ends, with room around it for a link's focus ring
            Item {
                x: -Theme.space4
                y: -Theme.space4
                width: parent.width + Theme.space4
                height: parent.height + 2 * Theme.space4
                clip: true

                Row {
                    x: Theme.space4
                    y: Theme.space4
                    height: parent.height - 2 * Theme.space4
                    spacing: Theme.space10

                    Meta {
                        visible: row.statusWord !== ""
                        text: row.statusWord
                        color: row.bad ? Theme.bad : row.status === "stopping" ? Theme.textDim : Theme.textMuted
                    }

                    // the address is there while it runs; two at most, then how many more
                    Repeater {
                        model: row.status === "running" ? row.places.slice(0, 2) : []

                        delegate: Place {
                            required property string modelData

                            address: row.written(modelData)
                            url: row.page(modelData)
                            enabled: !row.plain
                            onClicked: {
                                if (link)
                                    row.openRequested(url);
                            }
                        }
                    }

                    Meta {
                        visible: row.status === "running" && row.places.length > 2
                        text: "+" + (row.places.length - 2)

                        HoverHandler {
                            id: overMore
                        }

                        Loader {
                            anchors.fill: parent
                            active: overMore.hovered

                            sourceComponent: Tip {
                                text: row.places.slice(2).map(a => row.written(a)).join("  ")
                                visible: true
                            }
                        }
                    }

                    Tag {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: row.kind === "leftover"
                        tone: "warn"
                        text: qsTr("From last time")
                    }

                    // what it is and where; these words give way first
                    Meta {
                        width: Math.max(0, Math.min(implicitWidth, second.width - x))
                        elide: Text.ElideRight
                        text: row.kind === "leftover" ? row.folder : row.folder === "" ? row.kindWord : row.kindWord + " · " + row.folder
                    }
                }
            }
        }
    }

    Row {
        id: side

        anchors.right: parent.right
        anchors.rightMargin: row.plain ? Theme.space10 : row.edgeRight
        height: parent.height - (row.last ? 0 : 1)
        spacing: Math.round(9 * Theme.zoom)

        // how long it has run; on an ended row, how long it ran
        Meta {
            id: time

            width: Math.max(implicitWidth, Math.round(50 * Theme.zoom))
            horizontalAlignment: Text.AlignRight
            text: row.watch.span((row.endedMs > 0 ? row.endedMs : row.watch.now) - row.startedMs)
            color: row.alive ? Theme.textDim : Theme.textMuted

            HoverHandler {
                id: overTime
            }

            Loader {
                anchors.fill: parent
                active: overTime.hovered

                sourceComponent: Tip {
                    text: qsTr("Started %1").arg(row.watch.startedAt(row.startedMs))
                    visible: true
                }
            }
        }

        Item {
            visible: !row.plain
            width: stop.implicitWidth
            height: parent.height

            RunningStop {
                id: stop

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                visible: row.alive
                enabled: row.status === "running"
                Accessible.name: qsTr("Stop %1").arg(row.label)
                onClicked: row.stopRequested(row.key)
            }

            IconButton {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                visible: !row.alive
                size: "sm"
                iconName: "x"
                text: qsTr("Take off the list")
                Keys.onReturnPressed: click()
                Keys.onEnterPressed: click()
                onClicked: row.dismissRequested(row.key)
            }
        }
    }
}
