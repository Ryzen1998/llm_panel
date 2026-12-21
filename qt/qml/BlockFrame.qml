pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// What every row of a message has: the centred column and, to its left, the avatar's column.
// A message's first block carries the hairline that parts it from the message before (a labelled
// line where the messages before it were summarised), the avatar and the head: who wrote it; for a
// reply, "Thinking 4 s" while the model thinks, then a quiet "Thought 6 s" that opens its reasoning;
// the switch between its versions; and while the pointer is on it, the speed, Copy, Remember this
// and Try again (Edit on yours). The reasoning, and a message's files, sit between the head and the words. Its
// last block carries what came after: "stopped", what went wrong, the facts saved from it.
// Graphite has no bubbles: your messages and the model's are set the same way.
//
// What a row does goes to its list (`ChatView.act`), which tells the window.
Item {
    id: frame

    required property int index
    required property bool first
    required property bool last
    required property bool streaming
    // which message this row belongs to
    required property int msg
    // the message's own (every row of a message has them)
    required property string speed
    required property bool stopped
    required property string error
    required property string reasoning
    required property real thinkSecs
    required property bool thinking
    required property int versions
    required property int version
    required property string files
    required property string remembered
    required property bool compacted
    property bool user: false
    // the model's name in the head
    property string who: Backend.modelShort
    // the pointer is on one of this message's rows (the list says so)
    property bool hot: false
    // the block's own height, and the room over and under it; `lastBelow` is what stays under it
    // when it is the message's last block (a paragraph's own room goes, a code block's stays)
    property real contentHeight: 0
    property int above: 0
    property int below: Theme.blockGap - 1
    property int lastBelow: 0
    default property alias content: slot.data
    readonly property var view: ListView.view
    readonly property real columnWidth: Math.max(200, Math.min(Theme.contentWidth, width - 2 * Theme.pagePadding))
    readonly property real gutter: Theme.avatar + Theme.space12
    readonly property real columnX: Math.round((width - columnWidth) / 2)
    // the labelled line where the messages before were summarised
    readonly property bool marked: first && compacted && msg > 0
    readonly property int markHeight: Math.round(24 * Theme.zoom)
    readonly property real headTop: marked ? markHeight + Theme.messageGap : (index > 0 ? 1 : 0) + Theme.messageGap
    readonly property real headBottom: headTop + Theme.avatar + Math.round(3 * Theme.zoom)
    // the reasoning shows: while it thinks with Show thinking on, or opened from its pill
    readonly property bool thoughtOpen: first && !user && reasoning !== "" && view !== null && view.thoughtOpen(msg, thinking, view.thoughtsRev)
    readonly property var fileList: first && files !== "" ? JSON.parse(files) : []
    readonly property var facts: last && remembered !== "" ? JSON.parse(remembered) : []
    readonly property bool lead: thoughtOpen || fileList.length > 0
    // the chat's last message, the user's, and nothing on its way: it never got a reply
    readonly property bool unanswered: user && last && view !== null && index === view.count - 1 && !view.model.streaming
    readonly property bool foot: last && (stopped || error !== "" || facts.length > 0 || unanswered)
    // the list's match for Search in this chat
    readonly property bool found: view !== null && view.findRow === index

    // the pointer came onto this row, or left it
    signal hover(bool inside)

    function act(what: string, extra) {
        if (view !== null)
            view.act(what, msg, extra);
    }

    implicitHeight: slot.y + contentHeight + (foot ? Theme.space6 + footBox.height : 0) + (last ? Theme.messageGap - 1 + (foot ? 0 : lastBelow) : below)

    HoverHandler {
        onHoveredChanged: frame.hover(hovered)
    }

    // Search in this chat: the row it found
    Rectangle {
        visible: frame.found
        x: frame.columnX - Theme.space8
        width: frame.columnWidth + 2 * Theme.space8
        y: frame.first ? frame.headTop - Theme.space4 : 0
        height: frame.height - y - (frame.last ? Theme.messageGap - Theme.space4 : 0)
        radius: Theme.radius
        color: Theme.selectTint
        border.color: Theme.accentLine
    }

    Rectangle {
        visible: frame.first && frame.index > 0 && !frame.marked
        x: frame.columnX
        width: frame.columnWidth
        height: 1
        color: Theme.line
    }

    Loader {
        active: frame.marked
        x: frame.columnX
        width: frame.columnWidth
        height: frame.markHeight

        sourceComponent: Item {
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: (parent.width - label.width) / 2 - Theme.space12
                height: 1
                color: Theme.line
            }

            Text {
                id: label

                anchors.centerIn: parent
                text: frame.msg === 1 ? qsTr("1 earlier message summarised") : qsTr("%1 earlier messages summarised").arg(frame.msg)
                color: markButton.hovered || markButton.visualFocus ? Theme.accent : Theme.textFaint
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeCaps
                font.capitalization: Font.AllUppercase
                font.letterSpacing: Theme.capsTracking
                font.wordSpacing: Theme.monoWordSpacing
            }

            Rectangle {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                width: (parent.width - label.width) / 2 - Theme.space12
                height: 1
                color: Theme.line
            }

            // the summary the model reads in their place
            AbstractButton {
                id: markButton

                anchors.fill: label
                anchors.margins: -Theme.space4
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                Accessible.name: qsTr("Read the summary")
                onClicked: frame.act("summary", null)

                HoverHandler {
                    cursorShape: Qt.PointingHandCursor
                }
            }
        }
    }

    Rectangle {
        visible: frame.first
        x: frame.columnX
        y: frame.headTop
        width: Theme.avatar
        height: Theme.avatar
        radius: Theme.radius
        color: frame.user ? Theme.bg4 : Theme.accentSoft

        Icon {
            anchors.centerIn: parent
            name: frame.user ? "user" : "sparkles"
            size: Math.round(13 * Theme.zoom)
            color: frame.user ? Theme.textDim : Theme.accent
        }
    }

    Row {
        visible: frame.first
        x: frame.columnX + frame.gutter
        y: frame.headTop
        height: Theme.avatar
        spacing: Theme.space8

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: frame.user ? qsTr("You") : frame.who
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }

        // "Thinking 4 s" while it thinks, then "Thought 6 s"; a click opens or closes the reasoning
        Loader {
            anchors.verticalCenter: parent.verticalCenter
            active: !frame.user && (frame.thinking || frame.reasoning !== "")
            visible: active

            sourceComponent: AbstractButton {
                id: pill

                // a finished thought is at least 1 s, as the terminal UI writes it (-1: no time kept)
                readonly property int secs: frame.thinking ? Math.max(0, Backend.thinkSecs) : frame.thinkSecs < 0 ? -1 : Math.max(1, Math.round(frame.thinkSecs))

                implicitHeight: Math.round(18 * Theme.zoom)
                implicitWidth: pillRow.implicitWidth + 2 * Theme.space6
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                Accessible.name: frame.thoughtOpen ? qsTr("Hide the reasoning") : qsTr("Show the reasoning")
                onClicked: frame.view.toggleThought(frame.msg, frame.thinking)

                background: Rectangle {
                    radius: Theme.radiusSm
                    color: frame.thinking ? Theme.accentSoft : pill.hovered ? Theme.bg4 : Theme.bg3

                    FocusRing {
                        visible: pill.visualFocus
                    }
                }

                contentItem: Item {
                    Row {
                        id: pillRow

                        anchors.centerIn: parent
                        spacing: Theme.space4

                        Spinner {
                            visible: frame.thinking
                            anchors.verticalCenter: parent.verticalCenter
                            size: Math.round(10 * Theme.zoom)
                            color: Theme.accent
                            track: Theme.accentLine
                        }

                        Icon {
                            visible: !frame.thinking
                            anchors.verticalCenter: parent.verticalCenter
                            name: frame.thoughtOpen ? "chevron-down" : "chevron-right"
                            size: Math.round(10 * Theme.zoom)
                            color: Theme.textFaint
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: frame.thinking ? qsTr("Thinking %1 s").arg(pill.secs) : pill.secs >= 0 ? qsTr("Thought %1 s").arg(pill.secs) : qsTr("Thought")
                            color: frame.thinking ? Theme.accent : pill.hovered ? Theme.textDim : Theme.textMuted
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                            font.wordSpacing: Theme.monoWordSpacing
                        }
                    }
                }
            }
        }

        // ‹ 2 / 3 ›: the versions of this place in the chat (Try again, an edit)
        Loader {
            anchors.verticalCenter: parent.verticalCenter
            active: frame.versions > 1
            visible: active

            sourceComponent: Row {
                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    size: "sm"
                    iconSize: Math.round(12 * Theme.zoom)
                    iconName: "chevron-right"
                    rotation: 180
                    text: qsTr("The version before")
                    enabled: frame.version > 0 && !frame.streaming
                    onClicked: frame.act("branch", frame.version - 1)
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: (frame.version + 1) + " / " + frame.versions
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    size: "sm"
                    iconSize: Math.round(12 * Theme.zoom)
                    iconName: "chevron-right"
                    text: qsTr("The version after")
                    enabled: frame.version < frame.versions - 1 && !frame.streaming
                    onClicked: frame.act("branch", frame.version + 1)
                }
            }
        }
    }

    // a reply's speed and actions, or your message's, there while the pointer is on the message
    Loader {
        active: frame.first && frame.hot && !frame.streaming
        x: frame.columnX + frame.columnWidth - width
        y: frame.headTop + Math.round((Theme.avatar - height) / 2)

        sourceComponent: Row {
            spacing: Theme.space2

            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: frame.speed !== ""
                rightPadding: Theme.space6
                text: frame.speed
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            IconButton {
                id: copy

                property bool copied: false

                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: copied ? "check" : "copy"
                accent: copied
                text: copied ? qsTr("Copied") : qsTr("Copy")
                onClicked: {
                    frame.act("copy", null);
                    copied = true;
                    copiedTimer.restart();
                }

                Timer {
                    id: copiedTimer

                    interval: 1500
                    onTriggered: copy.copied = false
                }
            }

            IconButton {
                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: "bookmark-plus"
                text: qsTr("Remember this")
                onClicked: frame.act("remember", null)
            }

            IconButton {
                visible: frame.user && frame.view !== null && !frame.view.model.streaming
                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: "pencil"
                text: qsTr("Edit: a new version, the old one stays")
                onClicked: frame.act("edit", null)
            }

            IconButton {
                visible: !frame.user
                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: "refresh-cw"
                text: qsTr("Try again")
                onClicked: frame.act("retry", null)
            }
        }
    }

    // the reasoning (dim, with a rule at its left), or the files sent with the message
    Loader {
        id: leadBox

        active: frame.lead
        x: frame.columnX + frame.gutter
        y: frame.headBottom
        width: frame.columnWidth - frame.gutter
        sourceComponent: frame.thoughtOpen ? thoughtView : fileView
    }

    Component {
        id: thoughtView

        Item {
            implicitHeight: thought.height

            Rectangle {
                width: 2
                height: thought.height
                radius: 1
                color: Theme.lineStrong
            }

            Text {
                id: thought

                x: Theme.space12
                width: parent.width - x
                // while it thinks, its last words: the rest is there once it has answered
                text: frame.thinking && frame.reasoning.length > 1500 ? "…" + frame.reasoning.slice(-1500) : frame.reasoning
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                lineHeight: Math.round(19 * Theme.zoom)
                lineHeightMode: Text.FixedHeight
            }
        }
    }

    Component {
        id: fileView

        Flow {
            spacing: Theme.space6

            Repeater {
                model: frame.fileList

                AbstractButton {
                    id: fileButton

                    required property var modelData
                    required property int index
                    // a picture shows itself (its data is asked for: a row only names it)
                    readonly property string picture: modelData.kind === "image" ? frame.view.model.attachmentContent(frame.msg, index) : ""

                    implicitWidth: picture !== "" ? Math.max(Theme.control, Math.min(leadBox.width, Math.round(pictureView.implicitWidth * height / Math.max(1, pictureView.implicitHeight)))) : chip.implicitWidth + 2 * Theme.space8
                    implicitHeight: picture !== "" ? Math.round(120 * Theme.zoom) : Math.round(36 * Theme.zoom)
                    hoverEnabled: true
                    focusPolicy: Qt.TabFocus
                    Accessible.name: modelData.kind === "image" ? qsTr("Show %1 large").arg(modelData.name) : qsTr("Read %1").arg(modelData.name)
                    onClicked: frame.act("file", {"index": index, "files": frame.fileList})

                    background: Rectangle {
                        radius: Theme.radius
                        color: fileButton.hovered ? Theme.bg3 : Theme.bg2
                        border.color: fileButton.visualFocus ? Theme.accent : fileButton.hovered ? Theme.lineHover : Theme.lineStrong
                    }

                    HoverHandler {
                        cursorShape: Qt.PointingHandCursor
                    }

                    Image {
                        id: pictureView

                        visible: fileButton.picture !== ""
                        anchors.fill: parent
                        anchors.margins: 1
                        source: fileButton.picture
                        fillMode: Image.PreserveAspectFit
                        mipmap: true
                    }

                    Row {
                        id: chip

                        visible: fileButton.picture === ""
                        anchors.centerIn: parent
                        spacing: Theme.space8

                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            name: fileButton.modelData.kind === "image" ? "paperclip" : "file-text"
                            size: Theme.iconSm
                        }

                        Column {
                            anchors.verticalCenter: parent.verticalCenter

                            Text {
                                text: fileButton.modelData.name
                                color: Theme.text
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeSmall
                            }

                            Text {
                                visible: text !== ""
                                text: fileButton.modelData.kind === "image" ? qsTr("picture") : fileButton.modelData.kind === "pdf" ? "PDF" : Prose.size(fileButton.modelData.size)
                                color: Theme.textMuted
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                                font.wordSpacing: Theme.monoWordSpacing
                            }
                        }
                    }
                }
            }
        }
    }

    Item {
        id: slot

        x: frame.columnX + frame.gutter
        y: (frame.first ? frame.headBottom + (frame.lead ? leadBox.height + Theme.space8 : 0) : 0) + frame.above
        width: frame.columnWidth - frame.gutter
        height: frame.contentHeight
    }

    Loader {
        id: footBox

        active: frame.foot
        x: slot.x
        y: slot.y + frame.contentHeight + Theme.space6
        width: slot.width

        sourceComponent: Column {
            id: footColumn

            spacing: Theme.space6

            Text {
                visible: frame.stopped
                text: qsTr("stopped")
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            // (the app was closed, or the model stopped, before a reply came)
            PushButton {
                visible: frame.unanswered
                objectName: "getReply"
                size: "sm"
                iconName: "corner-down-left"
                text: qsTr("Get a reply")
                onClicked: frame.act("reply", null)
            }

            // what went wrong, under what failed: the first sentence, then the rest smaller
            Rectangle {
                id: errorRow

                readonly property int cut: frame.error.indexOf(". ")
                readonly property string what: cut < 0 ? frame.error : frame.error.slice(0, cut + 1)
                readonly property string more: cut < 0 ? "" : frame.error.slice(cut + 2)

                visible: frame.error !== ""
                width: parent.width
                height: words.height + Math.round(15 * Theme.zoom)
                radius: Theme.radius
                color: Theme.badSoft
                border.color: Theme.badLine

                Icon {
                    x: Math.round(12 * Theme.zoom)
                    anchors.verticalCenter: parent.verticalCenter
                    name: "info"
                    color: Theme.bad
                }

                Column {
                    id: words

                    // 18 px lines; a fixed line starts at its top, so the words sit a pixel (two for
                    // the small ones) lower than the slot
                    x: Math.round(35 * Theme.zoom)
                    y: Math.round(9 * Theme.zoom)
                    width: (retry.visible ? retry.x : parent.width) - x - Theme.space10
                    spacing: 2

                    Text {
                        width: parent.width
                        wrapMode: Text.Wrap
                        lineHeight: Math.round(18 * Theme.zoom)
                        lineHeightMode: Text.FixedHeight
                        text: errorRow.what
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }

                    Text {
                        visible: text !== ""
                        width: parent.width
                        wrapMode: Text.Wrap
                        lineHeight: Math.round(18 * Theme.zoom)
                        lineHeightMode: Text.FixedHeight
                        text: errorRow.more
                        color: Theme.textDim
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }
                }

                PushButton {
                    id: retry

                    visible: !frame.user && !frame.streaming
                    anchors.right: parent.right
                    anchors.rightMargin: Math.round(9 * Theme.zoom)
                    anchors.verticalCenter: parent.verticalCenter
                    size: "sm"
                    iconName: "refresh-cw"
                    text: qsTr("Try again")
                    onClicked: frame.act("retry", null)
                }
            }

            // Remembered: "…" Undo
            Repeater {
                model: frame.facts

                Row {
                    required property string modelData

                    spacing: Theme.space6

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "bookmark-plus"
                        size: Math.round(12 * Theme.zoom)
                        color: Theme.accent
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, footColumn.width - Math.round(80 * Theme.zoom))
                        elide: Text.ElideRight
                        text: qsTr("Remembered: “%1”").arg(modelData)
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }

                    AbstractButton {
                        id: undo

                        anchors.verticalCenter: parent.verticalCenter
                        implicitWidth: undoText.implicitWidth
                        implicitHeight: undoText.implicitHeight
                        hoverEnabled: true
                        focusPolicy: Qt.TabFocus
                        text: qsTr("Undo")
                        Accessible.name: qsTr("Undo: forget it")
                        onClicked: frame.act("forget", modelData)

                        contentItem: Text {
                            id: undoText

                            text: undo.text
                            color: undo.hovered ? Theme.text : Theme.textDim
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                            font.underline: true
                        }
                    }
                }
            }
        }
    }
}
