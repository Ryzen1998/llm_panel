import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Search chats or run a command (Ctrl+K, or the title bar's field): 560 wide, hanging from the
// title bar. What is typed searches every chat's title and messages (the words found are marked)
// and the commands; arrows move, Enter opens, Esc closes.
Popup {
    id: p

    required property ChatListModel chats
    property string query: ""
    // the chats found for `query`: [{id, title, msg, snippet, when}]
    property var results: []
    property int current: 0
    // what can be run from here; `key` goes to `commandPicked`
    readonly property var allCommands: [
        {
            "key": "new",
            "icon": "plus",
            "text": qsTr("New chat"),
            "hint": "Ctrl N"
        },
        {
            "key": "temp",
            "icon": "message-square",
            "text": qsTr("Temporary chat"),
            "hint": "Ctrl Shift N"
        },
        {
            "key": "find",
            "icon": "search",
            "text": qsTr("Search in this chat"),
            "hint": "Ctrl F"
        },
        {
            "key": "sidebar",
            "icon": "panel-left",
            "text": qsTr("Show or hide the sidebar"),
            "hint": "Ctrl B"
        },
        {
            "key": "mcp",
            "icon": "plug",
            "text": qsTr("MCP servers…"),
            "hint": ""
        },
        {
            "key": "settings",
            "icon": "settings",
            "text": qsTr("Settings"),
            "hint": "Ctrl ,"
        }
    ]
    // more, listed only once their words are typed
    readonly property var themeCommands: Theme.list.map(t => ({
                "key": "theme:" + t.key,
                "icon": "theme",
                "text": (t.dark ? qsTr("Theme: %1 (dark)") : qsTr("Theme: %1 (light)")).arg(t.name),
                "hint": ""
            })).concat([
        {
            "key": "theme:system",
            "icon": "theme",
            "text": qsTr("Theme: go with the desktop"),
            "hint": ""
        }
    ])
    // the commands with the words in their names; when none has them, all of them, as the design
    // shows, with none lit, so that Enter never runs a command nobody asked for
    readonly property var matching: {
        const q = query.trim().toLowerCase();
        return q === "" ? allCommands : allCommands.concat(themeCommands).filter(c => c.text.toLowerCase().includes(q));
    }
    readonly property bool unasked: matching.length === 0
    readonly property var commands: unasked ? allCommands : matching
    readonly property int count: results.length + commands.length

    // `query`: what was typed, to find in the chat once it is open
    signal chatPicked(string id, int msg, string query)
    signal commandPicked(string key)

    function show() {
        field.text = "";
        query = "";
        results = [];
        current = 0;
        open();
    }

    // (tests) types into the field and searches at once
    function type(words: string) {
        field.text = words;
        typing.stop();
        typing.triggered();
    }

    // the row lit when the list changes: the first, unless only the unasked commands are there
    function first(): int {
        return results.length > 0 || !unasked ? 0 : -1;
    }

    // a marked snippet cut after `keep` of its letters, with "…" (rich text can't elide, so a row
    // measures the plain words and cuts the marked ones to match: a mark changes no width)
    function cut(html: string, keep: int): string {
        let out = "", shown = 0, open = false;
        for (let i = 0; i < html.length && shown < keep;) {
            if (html.startsWith("<b>", i)) {
                out += "<b>";
                open = true;
                i += 3;
            } else if (html.startsWith("</b>", i)) {
                out += "</b>";
                open = false;
                i += 4;
            } else {
                const semi = html.indexOf(";", i);
                const end = html[i] === "&" && semi > i ? semi + 1 : i + 1;
                out += html.slice(i, end);
                shown++;
                i = end;
            }
        }
        return out + (open ? "</b>" : "") + "…";
    }

    function pick(at: int) {
        if (at < 0 || at >= count)
            return;
        close();
        if (at < results.length)
            chatPicked(results[at].id, results[at].msg, query.trim());
        else
            commandPicked(commands[at - results.length].key);
    }

    // Enter: what is lit (before the search came back, the commands as typed)
    function go() {
        typing.stop();
        if (query !== field.text) {
            query = field.text;
            current = first();
        }
        pick(current);
    }

    function move(by: int) {
        if (count === 0)
            return;
        current = current < 0 ? (by > 0 ? 0 : count - 1) : (current + by + count) % count;
        const row = current < results.length ? chatRows.itemAt(current) : commandRows.itemAt(current - results.length);
        if (row)
            scroller.contentY = Math.max(Math.min(scroller.contentY, row.y + list.y), row.y + list.y + row.height - scroller.height);
    }

    parent: Overlay.overlay
    x: Math.round((parent.width - width) / 2)
    y: Math.round(4 * Theme.zoom)
    width: Math.min(Math.round(560 * Theme.zoom), parent.width - 2 * Theme.space16)
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onOpened: field.forceActiveFocus()

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
    }

    Timer {
        id: typing

        interval: 120
        onTriggered: {
            p.query = field.text;
            if (p.query.trim() === "") {
                p.results = [];
                p.current = p.first();
            } else {
                p.chats.search(p.query);
            }
        }
    }

    Connections {
        function onFound(query, results) {
            if (query !== p.query)
                return;
            p.results = JSON.parse(results);
            p.current = p.first();
            scroller.contentY = 0;
        }

        target: p.chats
    }

    // a caps header: "CHATS · 3", "COMMANDS"
    component Caps: Text {
        x: Theme.space12
        topPadding: Theme.space8
        bottomPadding: Theme.space4
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    contentItem: Column {
        Item {
            width: parent.width
            height: Math.round(38 * Theme.zoom)

            Icon {
                id: lens

                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                name: "search"
                size: Theme.iconSm
            }

            TextInput {
                id: field

                anchors.left: lens.right
                anchors.leftMargin: Theme.space8
                anchors.right: esc.left
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                clip: true
                color: Theme.text
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                Accessible.name: qsTr("Search chats or run a command")
                onTextChanged: typing.restart()
                Keys.onUpPressed: p.move(-1)
                Keys.onDownPressed: p.move(1)
                Keys.onReturnPressed: p.go()
                Keys.onEnterPressed: p.go()

                Text {
                    visible: field.text === ""
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Search chats or run a command")
                    color: Theme.textMuted
                    font: field.font
                }
            }

            Kbd {
                id: esc

                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                text: "Esc"
            }
        }

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.line
        }

        Flickable {
            id: scroller

            width: parent.width
            height: Math.min(list.height, Math.round(420 * Theme.zoom))
            contentHeight: list.height
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: list

                width: parent.width
                bottomPadding: Theme.space4

                Caps {
                    visible: p.results.length > 0
                    text: qsTr("Chats · %1").arg(p.results.length)
                }

                Repeater {
                    id: chatRows

                    model: p.results

                    AbstractButton {
                        id: hit

                        required property int index
                        required property var modelData
                        readonly property bool lit: p.current === index

                        width: list.width
                        height: Math.round(46 * Theme.zoom)
                        hoverEnabled: true
                        focusPolicy: Qt.NoFocus
                        onHoveredChanged: if (hovered)
                            p.current = index
                        onClicked: p.pick(index)

                        background: Rectangle {
                            color: hit.lit ? Theme.selectTint : "transparent"

                            Rectangle {
                                visible: hit.lit
                                width: 2
                                height: parent.height
                                color: Theme.accent
                            }
                        }

                        contentItem: Item {
                            Text {
                                id: hitTitle

                                x: Theme.space12
                                y: Math.round(6 * Theme.zoom)
                                width: Math.min(implicitWidth, parent.width - 2 * Theme.space12 - hitWhen.width - Theme.space8)
                                elide: Text.ElideRight
                                text: hit.modelData.title
                                color: Theme.text
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSize
                            }

                            Text {
                                id: hitWhen

                                anchors.right: parent.right
                                anchors.rightMargin: Theme.space12
                                anchors.baseline: hitTitle.baseline
                                text: hit.modelData.when || ""
                                color: Theme.textMuted
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                                font.wordSpacing: Theme.monoWordSpacing
                            }

                            Text {
                                id: snip

                                // the words cut to fit, as elide would (see `cut`)
                                readonly property string shown: fit.elidedText === fit.text ? hit.modelData.snippet : p.cut(hit.modelData.snippet, fit.elidedText.length - (fit.elidedText.endsWith("…") ? 1 : 3))

                                x: Theme.space12
                                anchors.top: hitTitle.bottom
                                anchors.topMargin: 1
                                width: parent.width - 2 * Theme.space12
                                maximumLineCount: 1
                                textFormat: Text.RichText
                                text: Prose.marked(snip.shown, hit.lit ? Qt.tint(Theme.bg2, Theme.selectTint) : Theme.bg2)
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeSmall

                                TextMetrics {
                                    id: fit

                                    font: snip.font
                                    elide: Text.ElideRight
                                    elideWidth: snip.width
                                    text: hit.modelData.text || ""
                                }
                            }
                        }
                    }
                }

                Text {
                    visible: p.query.trim() !== "" && p.results.length === 0
                    x: Theme.space12
                    topPadding: Theme.space8
                    text: qsTr("No chat has “%1”").arg(p.query.trim())
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                Caps {
                    visible: p.commands.length > 0
                    text: qsTr("Commands")
                }

                Repeater {
                    id: commandRows

                    model: p.commands

                    AbstractButton {
                        id: cmd

                        required property int index
                        required property var modelData
                        readonly property int at: p.results.length + index
                        readonly property bool lit: p.current === at

                        width: list.width
                        height: Math.round(28 * Theme.zoom)
                        hoverEnabled: true
                        focusPolicy: Qt.NoFocus
                        onHoveredChanged: if (hovered)
                            p.current = at
                        onClicked: p.pick(at)

                        background: Rectangle {
                            color: cmd.lit ? Theme.selectTint : "transparent"

                            Rectangle {
                                visible: cmd.lit
                                width: 2
                                height: parent.height
                                color: Theme.accent
                            }
                        }

                        contentItem: Item {
                            Icon {
                                id: cmdIcon

                                x: Theme.space12
                                anchors.verticalCenter: parent.verticalCenter
                                name: cmd.modelData.icon
                                size: Theme.iconSm
                                color: cmd.lit ? Theme.textDim : Theme.textMuted
                            }

                            Text {
                                anchors.left: cmdIcon.right
                                anchors.leftMargin: Theme.space8
                                anchors.verticalCenter: parent.verticalCenter
                                text: cmd.modelData.text
                                color: cmd.lit ? Theme.text : Theme.textDim
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSize
                            }

                            Kbd {
                                visible: cmd.modelData.hint !== ""
                                anchors.right: parent.right
                                anchors.rightMargin: Theme.space12
                                anchors.verticalCenter: parent.verticalCenter
                                text: cmd.modelData.hint
                            }
                        }
                    }
                }
            }
        }

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.line
        }

        Item {
            width: parent.width
            height: Math.round(28 * Theme.zoom)

            Row {
                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space4

                Kbd {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "arrow-up"
                }

                Kbd {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "arrow-up"
                    rotation: 180
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    rightPadding: Theme.space10
                    text: qsTr("move")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Kbd {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "corner-down-left"
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("open")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }

            Text {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                visible: p.query.trim() !== ""
                text: p.results.length === 1 ? qsTr("1 chat") : qsTr("%1 chats").arg(p.results.length)
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }
    }
}
