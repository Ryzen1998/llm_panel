pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Settings › Memory (design/screens/settings-memory.png): the memory note's facts, as a list to
// add to, change and delete from, or as its text; how much of the budget they take. Only the user
// saves facts. The note is ~/local-llm/memory.md, which the Code screen reads too.
SettingsSheet {
    id: pg

    property var note: ({
            facts: [],
            tokens: 0,
            budget: 2048,
            path: "~/local-llm/memory.md"
        })
    // List | Text
    property int mode: 0
    // the facts added here since the page opened, for their NEW tag
    property var added: []
    // the fact being changed, by its line, or -1
    property int editing: -1
    property string loaded: ""

    signal toast(string words, bool bad)

    function refresh() {
        const n = JSON.parse(Backend.memoryFacts());
        if (n.error !== undefined) {
            toast(n.error, true);
            return;
        }
        note = n;
    }

    // `was`: the fact shown at `line`, so that another one there by now isn't changed instead
    function change(op: string, line: int, text: string, was: string): bool {
        const n = JSON.parse(Backend.memoryChange(op, line, text, was));
        if (n.error !== undefined) {
            toast(n.error, true);
            return false;
        }
        note = n;
        return true;
    }

    function openText() {
        const n = JSON.parse(Backend.memoryText());
        // a note that can't be read isn't shown as an empty one, which Save would then write
        if (n.error !== undefined) {
            toast(n.error, true);
            return;
        }
        loaded = n.text;
        noteText.text = loaded;
        mode = 1;
    }

    // Saves the text, unless the note has changed since it was opened (a chat's Remember this, another
    // program): then it says so, and a second Save replaces it.
    function saveText() {
        const n = JSON.parse(Backend.memoryText());
        if (n.error !== undefined) {
            toast(n.error, true);
            return;
        }
        if (n.text !== loaded) {
            loaded = n.text;
            toast(qsTr("The note has changed since you opened it. Revert shows it as it is now; Save again replaces it with yours."), true);
            return;
        }
        if (change("text", -1, noteText.text, ""))
            openText();
    }

    key: "memory"
    onVisibleChanged: if (visible) {
        refresh();
        added = [];
        editing = -1;
    }

    SettingSection {
        title: qsTr("Memory")
        caption: pg.note.facts.length === 1 ? qsTr("1 fact") : qsTr("%1 facts").arg(pg.note.facts.length)
        first: true
        tools: [
            Segmented {
                objectName: "memoryMode"
                options: [qsTr("List"), qsTr("Text")]
                current: pg.mode
                onPicked: i => {
                    if (i === 1) {
                        pg.openText();
                    } else {
                        pg.mode = 0;
                        pg.refresh();
                    }
                }
            }
        ]

        SettingRow {
            label: qsTr("Use memory")
            desc: qsTr("Adds these facts to every chat. Only you save facts: nothing is added in the background. Coding sessions that already have them keep them.")
            words: qsTr("facts remember")

            Toggle {
                checkable: false
                checked: pg.s.memory === true
                onClicked: pg.set("memory", !checked)
            }
        }

        SettingRow {
            label: qsTr("Room used")
            desc: qsTr("Over the budget, the oldest facts are left out first.")
            words: qsTr("budget tokens")

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("%1 of %2 tokens").arg(pg.note.tokens.toLocaleString(Qt.locale("en_GB"), "f", 0)).arg(pg.note.budget.toLocaleString(Qt.locale("en_GB"), "f", 0))
                color: Theme.textDim
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            Meter {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.round(168 * Theme.zoom)
                cells: 24
                value: pg.note.budget > 0 ? pg.note.tokens / pg.note.budget : 0
                tone: value > 0.95 ? "warn" : ""
            }
        }

        Item {
            readonly property bool hit: false

            width: parent ? parent.width : 0
            height: Theme.space12
            visible: pg.mode === 0
        }

        Repeater {
            model: pg.mode === 0 ? pg.note.facts : []

            Item {
                id: fact

                required property var modelData
                required property int index
                readonly property bool hit: SettingsSearch.shows(fact, [modelData.text])
                readonly property bool editing: pg.editing === modelData.line
                readonly property bool lit: hover.hovered || editing || pencil.visualFocus || trash.visualFocus

                visible: hit
                width: parent ? parent.width : 0
                height: Math.round(31 * Theme.zoom) + 1

                HoverHandler {
                    id: hover
                }

                Rectangle {
                    x: -Theme.space8
                    width: parent.width + 2 * Theme.space8
                    height: parent.height + 1
                    y: -1
                    radius: Theme.radius
                    color: fact.lit ? Theme.bg2 : "transparent"
                }

                Rectangle {
                    x: Math.round(6 * Theme.zoom)
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(4 * Theme.zoom)
                    height: width
                    radius: 1
                    color: fact.modelData.out ? Theme.textFaint : Theme.textMuted
                }

                Text {
                    x: Math.round(20 * Theme.zoom)
                    width: tools.x - x - Theme.space12
                    height: parent.height - 1
                    visible: !fact.editing
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    text: fact.modelData.text
                    color: fact.modelData.out ? Theme.textFaint : Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Field {
                    id: edit

                    x: Math.round(14 * Theme.zoom)
                    width: tools.x - x - Theme.space12
                    anchors.verticalCenter: parent.verticalCenter
                    visible: fact.editing
                    onVisibleChanged: if (visible) {
                        text = fact.modelData.text;
                        forceActiveFocus(Qt.TabFocusReason);
                        selectAll();
                    }
                    onAccepted: if (pg.change("edit", fact.modelData.line, text, fact.modelData.text))
                        pg.editing = -1
                    Keys.onEscapePressed: pg.editing = -1
                }

                Row {
                    id: tools

                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space4

                    Tag {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: fact.modelData.out && !fact.lit
                        text: qsTr("Left out")
                    }

                    Tag {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: pg.added.indexOf(fact.modelData.text) >= 0 && !fact.lit
                        text: qsTr("New")
                        tone: "accent"
                    }

                    IconButton {
                        id: pencil

                        anchors.verticalCenter: parent.verticalCenter
                        opacity: fact.lit ? 1 : 0
                        size: "sm"
                        iconName: fact.editing ? "check" : "pencil"
                        text: fact.editing ? qsTr("Save the fact") : qsTr("Change this fact")
                        onClicked: {
                            if (!fact.editing)
                                pg.editing = fact.modelData.line;
                            else if (pg.change("edit", fact.modelData.line, edit.text, fact.modelData.text))
                                pg.editing = -1;
                        }
                    }

                    IconButton {
                        id: trash

                        anchors.verticalCenter: parent.verticalCenter
                        opacity: fact.lit ? 1 : 0
                        size: "sm"
                        iconName: fact.editing ? "x" : "trash-2"
                        text: fact.editing ? qsTr("Cancel") : qsTr("Delete this fact")
                        onClicked: {
                            if (fact.editing)
                                pg.editing = -1;
                            else
                                pg.change("delete", fact.modelData.line, "", fact.modelData.text);
                        }
                    }
                }

                Rectangle {
                    anchors.bottom: parent.bottom
                    width: parent.width
                    height: 1
                    color: Theme.line
                    visible: !fact.lit
                }
            }
        }

        Text {
            readonly property bool hit: !SettingsSearch.active

            visible: pg.mode === 0 && pg.note.facts.length === 0
            width: parent ? parent.width : 0
            topPadding: Theme.space8
            bottomPadding: Theme.space8
            text: qsTr("No facts yet. Add one below, or use Remember this on a message.")
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }

        Row {
            readonly property bool hit: !SettingsSearch.active

            visible: pg.mode === 0 && hit
            topPadding: Theme.space12
            spacing: Theme.space8

            Field {
                id: addField

                objectName: "addFact"
                width: (parent.parent ? parent.parent.width : 0) - addButton.width - Theme.space8
                size: "lg"
                placeholderText: qsTr("Add a fact, in one line")
                onAccepted: addButton.clicked()
            }

            PushButton {
                id: addButton

                size: "lg"
                text: qsTr("Add")
                enabled: addField.text.trim() !== ""
                onClicked: {
                    const t = addField.text.trim();
                    if (t === "" || !pg.change("add", -1, t, ""))
                        return;
                    pg.added = pg.added.concat([t.replace(/\s+/g, " ")]);
                    addField.clear();
                }
            }
        }

        Column {
            readonly property bool hit: !SettingsSearch.active

            visible: pg.mode === 1 && hit
            width: parent ? parent.width : 0
            topPadding: Theme.space12
            spacing: Theme.space8

            Rectangle {
                width: parent.width
                height: Math.round(320 * Theme.zoom)
                radius: Theme.radius
                color: Theme.inset
                border.color: noteText.activeFocus ? Theme.accent : Theme.lineStrong

                ScrollView {
                    anchors.fill: parent
                    anchors.margins: 1

                    TextArea {
                        id: noteText

                        objectName: "memoryText"
                        padding: Theme.space10
                        wrapMode: TextArea.Wrap
                        color: Theme.text
                        selectionColor: Theme.selection
                        selectedTextColor: Theme.text
                        placeholderText: qsTr("- One fact a line, like this")
                        placeholderTextColor: Theme.textFaint
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSize
                        background: null
                    }
                }
            }

            Row {
                anchors.right: parent.right
                spacing: Theme.space8

                PushButton {
                    text: qsTr("Revert")
                    enabled: noteText.text !== pg.loaded
                    onClicked: noteText.text = pg.loaded
                }

                PushButton {
                    kind: "primary"
                    text: qsTr("Save")
                    enabled: noteText.text !== pg.loaded
                    onClicked: pg.saveText()
                }
            }
        }

        Text {
            readonly property bool hit: !SettingsSearch.active

            visible: hit
            topPadding: Theme.space12
            text: qsTr("Kept in %1 · one fact per line").arg(pg.note.path)
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }
    }
}
