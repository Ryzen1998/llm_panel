import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Where a message is written: Enter sends, Shift+Enter starts a new line (with Settings' "Enter sends
// the message" off, Enter starts a new line and Ctrl+Enter sends); Send becomes Stop while a
// reply streams, and a message written then waits for the reply to end (`held`, shown over the
// text, with a way to take it back). While a message sent before is edited (Up when there is
// nothing in it, or the message's Edit) a line over the text says so, and Esc leaves the edit. Over the text, the files and pictures added to the next
// message (the paperclip, a drop, or Ctrl+V of a picture or files). Under it, one row of controls:
// attach, the Think level, Memory, Artifacts. Disabled (the model is stopped and nothing here can
// start it), it sinks to the canvas colour and says why in `placeholder`. It doesn't empty itself:
// whoever takes the words of `send` calls clear().
Rectangle {
    id: c

    // the chat's MessageModel: what is attached, what is held
    required property MessageModel model
    property bool streaming: false
    // Enter sends (else Ctrl+Enter does)
    property bool enterSends: true
    // the foundation's line under the box; Graphite says this in the status bar, so it isn't drawn here
    property string status: ""
    property string placeholder: qsTr("Message Qwen4")
    property string thinkLevel: qsTr("High")
    property bool memory: true
    property bool artifacts: true
    property alias text: input.text
    readonly property alias thinkChip: think
    readonly property var files: {
        try {
            return JSON.parse(model.attachments);
        } catch (e) {
            return [];
        }
    }
    readonly property alias boxWidth: box.width
    // the switches there's no room for, for the status bar: "memory on"
    readonly property string hiddenSwitches: [chips.switches < 1 ? (memory ? qsTr("memory on") : qsTr("memory off")) : "", chips.switches < 2 ? (artifacts ? qsTr("artifacts on") : qsTr("artifacts off")) : ""].filter(w => w !== "").join(" · ")
    readonly property bool hasFiles: files.length > 0 || model.attaching

    // the words to send; whoever takes them calls clear()
    signal send(string text)
    signal stop
    signal attachRequested
    signal thinkMenuRequested
    signal memoryClicked
    signal artifactsClicked
    // Up on an empty composer: the last message sent, to edit
    signal editLast
    // an attached picture or file, to see it large
    signal fileClicked(int index)

    // what was being written before an edit took the composer
    property string draft: ""

    // An edit begins (the model has its message): its words, and the draft waits.
    function edit(words: string) {
        if (draft === "")
            draft = input.text;
        input.text = words;
        focusInput();
    }

    function cancelEdit() {
        clear();
        model.cancelEdit();
        focusInput();
    }

    Connections {
        // the edit's chat was left: its words stay, and what was being written before comes after
        function onEditingChanged() {
            if (c.model.editing < 0 && c.draft !== "") {
                input.text = input.text.trim() === "" ? c.draft : input.text + "\n\n" + c.draft;
                c.draft = "";
            }
        }

        target: c.model
    }

    function submit() {
        const t = input.text.trim();
        if ((t === "" && files.length === 0) || !enabled || model.attaching)
            return;
        send(t);
    }

    function clear() {
        input.text = draft;
        draft = "";
    }

    function focusInput() {
        input.forceActiveFocus();
        input.cursorPosition = input.length;
    }

    // Puts words back (a message that wasn't sent): before what was typed since, if anything. During
    // an edit they wait with the draft, so that they don't get into the message edited.
    function restore(words: string) {
        if (words === "")
            return;
        if (model.editing >= 0) {
            draft = draft === "" ? words : words + "\n\n" + draft;
            return;
        }
        input.text = input.text.trim() === "" ? words : words + "\n\n" + input.text;
        focusInput();
    }

    // Adds words of LocalLM's own (an artifact's error, to be fixed) after what is typed, once.
    // During an edit they wait with the draft; then false.
    function add(words: string): bool {
        const into = model.editing >= 0 ? draft : input.text;
        const all = into.includes(words) ? into : into.trim() === "" ? words : into.replace(/\s+$/, "") + "\n\n" + words;
        if (model.editing >= 0) {
            draft = all;
            return false;
        }
        input.text = all;
        focusInput();
        return true;
    }

    implicitHeight: box.height + Math.round(22 * Theme.zoom)
    color: Theme.bg

    DropArea {
        anchors.fill: parent
        onDropped: drop => {
            if (drop.hasUrls) {
                c.model.attach(drop.urls.map(u => u.toString()).join("\n"));
                drop.accept();
            }
        }
    }

    Rectangle {
        id: box

        x: Math.round((c.width - width) / 2)
        y: Math.round(10 * Theme.zoom)
        width: Math.max(200, Math.min(Theme.contentWidth, c.width - 2 * Theme.pagePadding))
        height: topBox.height + Math.min(Math.round(200 * Theme.zoom), Math.max(Math.round(42 * Theme.zoom), input.implicitHeight)) + tools.height + 2
        radius: Theme.radiusLg
        color: c.enabled ? Theme.bg2 : Theme.bg1
        border.color: input.activeFocus ? Theme.accentLine : Theme.lineStrong

        // the message waiting for the reply, then the files for the next one
        Column {
            id: topBox

            x: 1
            y: 1
            width: parent.width - 2
            topPadding: c.model.held !== "" || c.model.editing >= 0 || c.hasFiles ? Theme.space8 : 0

            Item {
                visible: c.model.held !== ""
                width: parent.width
                height: Theme.control

                Icon {
                    id: waitIcon

                    x: Theme.space12
                    anchors.verticalCenter: parent.verticalCenter
                    name: "message-square"
                    size: Theme.iconSm
                    color: Theme.accent
                }

                Text {
                    anchors.left: waitIcon.right
                    anchors.leftMargin: Theme.space8
                    anchors.right: takeBack.left
                    anchors.rightMargin: Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: (c.model.compacting ? qsTr("Sent after the compaction: %1") : qsTr("Sent when this reply ends: %1")).arg(c.model.held.replace(/\s+/g, " "))
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                PushButton {
                    id: takeBack

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    size: "sm"
                    kind: "ghost"
                    iconName: "undo-2"
                    text: qsTr("Take it back")
                    onClicked: c.model.unhold()
                }
            }

            // editing a message sent before
            Item {
                visible: c.model.editing >= 0
                width: parent.width
                height: Theme.control + (c.hasFiles ? Theme.space6 : 0)

                Icon {
                    id: editIcon

                    x: Theme.space12
                    y: Math.round((Theme.control - height) / 2)
                    name: "pencil"
                    size: Theme.iconSm
                    color: Theme.accent
                }

                Text {
                    anchors.left: editIcon.right
                    anchors.leftMargin: Theme.space8
                    anchors.right: endEdit.left
                    anchors.rightMargin: Theme.space8
                    y: Math.round((Theme.control - height) / 2)
                    elide: Text.ElideRight
                    text: qsTr("Editing your message: sending makes a new version, the old one stays")
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                PushButton {
                    id: endEdit

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space8
                    y: Math.round((Theme.control - height) / 2)
                    size: "sm"
                    kind: "ghost"
                    text: qsTr("Cancel")
                    hint: "Esc"
                    onClicked: c.cancelEdit()
                }
            }

            Flow {
                visible: c.hasFiles
                x: Theme.space12
                width: parent.width - 2 * Theme.space12
                spacing: Theme.space8

                Repeater {
                    model: c.files

                    Item {
                        id: chip

                        required property int index
                        required property var modelData
                        readonly property bool picture: modelData.kind === "image"
                        readonly property string thumb: picture ? c.model.attachmentPreview(index) : ""

                        width: picture ? height : fileRow.implicitWidth + 2 * Theme.space10
                        height: Math.round(44 * Theme.zoom)

                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radius
                            color: Theme.bg3
                            border.color: Theme.lineStrong
                            clip: true

                            Image {
                                visible: chip.picture
                                anchors.fill: parent
                                anchors.margins: 1
                                source: chip.thumb
                                fillMode: Image.PreserveAspectCrop
                                asynchronous: true
                                sourceSize.width: Math.round(88 * Theme.zoom)
                            }

                            Row {
                                id: fileRow

                                visible: !chip.picture
                                x: Theme.space10
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: Theme.space8

                                Icon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    name: "file-text"
                                    size: Theme.iconSm
                                }

                                Column {
                                    anchors.verticalCenter: parent.verticalCenter

                                    Text {
                                        text: chip.modelData.name
                                        color: Theme.text
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontSizeSmall
                                    }

                                    Text {
                                        visible: text !== ""
                                        text: chip.modelData.kind === "pdf" ? "PDF" : Prose.size(chip.modelData.size)
                                        color: Theme.textMuted
                                        font.family: Theme.monoFamily
                                        font.pixelSize: Theme.monoSizeSmall
                                        font.wordSpacing: Theme.monoWordSpacing
                                    }
                                }
                            }
                        }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: c.fileClicked(chip.index)
                        }

                        // the corner's ×
                        AbstractButton {
                            id: dropButton

                            x: parent.width - width / 2 - Theme.space2
                            y: -height / 2 + Theme.space2
                            implicitWidth: Theme.control
                            implicitHeight: implicitWidth
                            hoverEnabled: true
                            focusPolicy: Qt.TabFocus
                            Accessible.name: qsTr("Take %1 off").arg(chip.modelData.name)
                            onClicked: c.model.removeAttachment(chip.index)

                            // the disc is smaller than what takes the click
                            background: Rectangle {
                                x: Theme.space4
                                y: Theme.space4
                                width: Math.round(16 * Theme.zoom)
                                height: width
                                radius: width / 2
                                color: dropButton.hovered ? Theme.bg5 : Theme.bg4
                                border.color: dropButton.visualFocus ? Theme.accent : Theme.lineStrong
                            }

                            contentItem: Item {
                                Icon {
                                    anchors.centerIn: parent
                                    name: "x"
                                    size: Math.round(10 * Theme.zoom)
                                    color: dropButton.hovered ? Theme.text : Theme.textDim
                                }
                            }
                        }
                    }
                }

                // a file being read
                Rectangle {
                    visible: c.model.attaching
                    width: height
                    height: Math.round(44 * Theme.zoom)
                    radius: Theme.radius
                    color: Theme.bg3
                    border.color: Theme.lineStrong

                    Spinner {
                        anchors.centerIn: parent
                        size: Theme.icon
                    }
                }
            }
        }

        ScrollView {
            x: 1
            y: topBox.y + topBox.height
            width: parent.width - 2
            height: parent.height - y - tools.height - 1

            TextArea {
                id: input

                leftPadding: Theme.space12
                rightPadding: Theme.space12
                // the design's line is 22 px; a plain text field keeps the font's own 17, so the room goes around it
                topPadding: Math.round(13 * Theme.zoom)
                bottomPadding: Math.round(12 * Theme.zoom)
                placeholderText: c.placeholder
                placeholderTextColor: Theme.textMuted
                wrapMode: TextArea.Wrap
                color: Theme.text
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeProse
                background: null

                // the caret: 1.5 px of the accent, 16 high; it holds still in a test, for the pictures
                cursorDelegate: Item {
                    id: caret

                    property bool lit: true

                    width: 2

                    Rectangle {
                        y: Math.round((caret.height - height) / 2)
                        width: 1.5 * Theme.zoom
                        height: Math.round(16 * Theme.zoom)
                        color: Theme.accent
                        visible: input.cursorVisible && caret.lit
                    }

                    Timer {
                        running: input.cursorVisible && !Backend.testing && Application.styleHints.cursorFlashTime > 0
                        interval: Math.max(200, Application.styleHints.cursorFlashTime / 2)
                        repeat: true
                        onTriggered: caret.lit = !caret.lit
                        onRunningChanged: caret.lit = true
                    }

                    Connections {
                        function onCursorPositionChanged() {
                            caret.lit = true;
                        }

                        target: input
                    }
                }

                Keys.onPressed: event => {
                    const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter;
                    if (enter && (c.enterSends ? !(event.modifiers & Qt.ShiftModifier) : (event.modifiers & Qt.ControlModifier))) {
                        c.submit();
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Escape && c.streaming) {
                        c.stop();
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Escape && c.model.editing >= 0) {
                        c.cancelEdit();
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Up && event.modifiers === Qt.NoModifier && input.text === "" && !c.streaming && c.model.editing < 0) {
                        c.editLast();
                        event.accepted = true;
                    } else if (event.matches(StandardKey.Paste)) {
                        // a picture or files on the clipboard are attached; text is pasted as usual
                        if (c.model.pasteAttachments())
                            event.accepted = true;
                    } else if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab) {
                        // Tab goes on to the next control, as in every other field, and types nothing
                        const back = event.key === Qt.Key_Backtab;
                        const to = input.nextItemInFocusChain(!back);
                        if (to)
                            to.forceActiveFocus(back ? Qt.BacktabFocusReason : Qt.TabFocusReason);
                        event.accepted = true;
                    }
                }
            }
        }

        Item {
            id: tools

            x: 1
            y: parent.height - height - 1
            width: parent.width - 2
            height: Theme.control + 2 * Theme.space6 + 1

            Rectangle {
                width: parent.width
                height: 1
                color: Theme.line
            }

            Row {
                id: chips

                // In a narrow conversation the two switches give way, Artifacts first: the status
                // bar says what they are set to. Think and Send always stay.
                readonly property real room: tools.width - (c.streaming ? stopButton.width : sendButton.width) - 3 * Theme.space6
                readonly property real least: clipButton.width + spacing + think.implicitWidth
                readonly property int switches: least + 2 * spacing + memoryChip.implicitWidth + artifactsChip.implicitWidth <= room ? 2 : least + spacing + memoryChip.implicitWidth <= room ? 1 : 0

                x: Theme.space6
                y: Theme.space6 + 1
                spacing: Theme.space6

                IconButton {
                    id: clipButton

                    iconName: "paperclip"
                    text: qsTr("Attach a file or picture")
                    onClicked: c.attachRequested()
                }

                Chip {
                    id: think

                    iconName: "lightbulb"
                    text: qsTr("Think")
                    value: c.thinkLevel
                    menu: true
                    onClicked: c.thinkMenuRequested()
                }

                Chip {
                    id: memoryChip

                    visible: chips.switches > 0
                    text: qsTr("Memory")
                    lamp: true
                    on: c.memory
                    onClicked: c.memoryClicked()
                }

                Chip {
                    id: artifactsChip

                    visible: chips.switches > 1
                    text: qsTr("Artifacts")
                    lamp: true
                    on: c.artifacts
                    onClicked: c.artifactsClicked()
                }
            }

            PushButton {
                id: sendButton

                visible: !c.streaming
                anchors.right: parent.right
                anchors.rightMargin: Theme.space6
                y: Theme.space6 + 1
                kind: "primary"
                text: qsTr("Send")
                hint: c.enterSends ? "" : "Ctrl Enter"
                hintIcon: c.enterSends ? "corner-down-left" : ""
                enabled: c.enabled && !c.model.attaching && (input.text.trim() !== "" || c.files.length > 0)
                onClicked: c.submit()
            }

            AbstractButton {
                id: stopButton

                visible: c.streaming
                anchors.right: parent.right
                anchors.rightMargin: Theme.space6
                y: Theme.space6 + 1
                implicitHeight: Theme.control
                implicitWidth: stopRow.implicitWidth + 2 * Theme.space8 - Theme.space4
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                text: qsTr("Stop")
                onClicked: c.stop()

                background: Rectangle {
                    radius: Theme.radiusSm
                    color: stopButton.down ? Theme.bg5 : stopButton.hovered ? Theme.bg4 : Theme.bg3
                    border.color: Theme.lineStrong
                }

                contentItem: Item {
                    Row {
                        id: stopRow

                        x: Theme.space8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.space6 + 1

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.round(8 * Theme.zoom)
                            height: width
                            radius: 1.5
                            color: Theme.bad
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: stopButton.text
                            color: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeSmall
                            font.weight: Theme.weightStrong
                        }

                        Kbd {
                            anchors.verticalCenter: parent.verticalCenter
                            text: "Esc"
                            fill: Theme.keyTint
                            ink: Theme.textDim
                        }
                    }
                }
            }
        }
    }
}
