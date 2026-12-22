pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Settings › Chat (design/screens/settings-chat.png): what the model is told and how it answers:
// the system prompt, the temperature, auto-compact, memory, artifacts, the thinking; the sampling
// settings; the prompt presets.
SettingsSheet {
    id: pg

    property var memory: ({
            facts: [],
            tokens: 0,
            budget: 2048
        })
    // what artifacts have saved on disk
    property var saved: ({
            count: 0,
            bytes: 0
        })
    readonly property var presets: pg.s.presets || []

    readonly property alias presetEditor: presetDialog

    signal memoryAsked

    function sampling(name: string, v) {
        pg.set(name, v);
    }

    key: "chat"
    onVisibleChanged: if (visible) {
        memory = JSON.parse(Backend.memoryFacts());
        saved = JSON.parse(Backend.savedData());
    }

    SettingSection {
        title: qsTr("Chat")
        caption: qsTr("what the model is told, and how it answers")
        first: true

        SettingRow {
            label: qsTr("System prompt")
            desc: qsTr("Used in every chat. A chat can add its own instructions on top.")
            words: qsTr("instructions prompt")
            stacked: true

            Rectangle {
                width: parent.width
                height: Math.min(Math.round(200 * Theme.zoom), Math.max(Math.round(58 * Theme.zoom), system.implicitHeight + 2))
                radius: Theme.radius
                color: Theme.field
                border.color: system.activeFocus ? Theme.accent : Theme.lineStrong

                ScrollView {
                    anchors.fill: parent
                    anchors.margins: 1

                    TextArea {
                        id: system

                        objectName: "systemPrompt"
                        topPadding: Theme.space8
                        bottomPadding: Theme.space8
                        leftPadding: Theme.space10
                        rightPadding: Theme.space10
                        wrapMode: TextArea.Wrap
                        text: pg.s.system || ""
                        color: Theme.text
                        selectionColor: Theme.selection
                        selectedTextColor: Theme.text
                        placeholderText: qsTr("Nothing: the model's own manners.")
                        placeholderTextColor: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                        background: null
                        onTextChanged: if (activeFocus)
                            saveSystem.restart()
                        onActiveFocusChanged: if (!activeFocus && saveSystem.running) {
                            saveSystem.stop();
                            pg.set("system", text);
                        }

                        Timer {
                            id: saveSystem

                            interval: 700
                            onTriggered: pg.set("system", system.text)
                        }
                    }
                }
            }
        }

        SettingRow {
            label: qsTr("Temperature")
            desc: qsTr("Lower is more exact, higher more varied.")

            ValueSlider {
                width: Math.min(implicitWidth, Math.round(pg.width * 0.24))
                anchors.verticalCenter: parent.verticalCenter
                from: 0
                to: 1.5
                stepSize: 0.05
                setting: pg.s.temperature || 0
                onMoved: pg.set("temperature", Math.round(value * 100) / 100)
            }

            NumberField {
                anchors.verticalCenter: parent.verticalCenter
                value: pg.s.temperature || 0
                from: 0
                to: 1.5
                decimals: 2
                onCommitted: v => v !== null && pg.set("temperature", v)
            }

            // where the others have their switch
            Item {
                width: Math.round(26 * Theme.zoom)
                height: 1
            }
        }

        SettingRow {
            label: qsTr("Auto-compact")
            desc: qsTr("Summarises older messages when the context is this full.")
            words: qsTr("compact summary context full")

            ValueSlider {
                width: Math.min(implicitWidth, Math.round(pg.width * 0.24))
                anchors.verticalCenter: parent.verticalCenter
                enabled: pg.s.auto_compact === true
                from: 50
                to: 95
                stepSize: 1
                setting: pg.s.compact_at || 85
                onMoved: pg.set("compact_at", Math.round(value))
            }

            NumberField {
                anchors.verticalCenter: parent.verticalCenter
                enabled: pg.s.auto_compact === true
                value: pg.s.compact_at || 85
                from: 50
                to: 95
                unit: "%"
                onCommitted: v => v !== null && pg.set("compact_at", v)
            }

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: pg.s.auto_compact === true
                onClicked: pg.set("auto_compact", !checked)
            }
        }

        SettingRow {
            label: qsTr("Memory")
            desc: {
                const n = pg.memory.facts.length;
                const facts = n === 1 ? qsTr("1 fact") : qsTr("%1 facts").arg(n);
                return qsTr("Uses the facts you saved in every chat. %1, %2 of %3 tokens.").arg(facts).arg(pg.memory.tokens.toLocaleString(Qt.locale("en_GB"), "f", 0)).arg(pg.memory.budget.toLocaleString(Qt.locale("en_GB"), "f", 0));
            }
            words: qsTr("facts remember")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Edit memory…")
                onClicked: pg.memoryAsked()
            }

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: pg.s.memory === true
                onClicked: pg.set("memory", !checked)
            }
        }

        SettingRow {
            label: qsTr("Artifacts")
            desc: qsTr("Lets the model make pages, small apps, charts and diagrams, shown in a pane beside the chat.")

            Toggle {
                checkable: false
                checked: pg.s.artifacts === true
                onClicked: pg.set("artifacts", !checked)
            }
        }

        SettingRow {
            label: qsTr("What artifacts saved")
            desc: {
                const n = pg.saved.count, b = pg.saved.bytes;
                const size = b >= 1048576 ? qsTr("%1 MB").arg((b / 1048576).toFixed(1)) : qsTr("%1 KB").arg(Math.max(1, Math.round(b / 1024)));
                return qsTr("A page's own data, such as a to-do list. It's kept until its chat is deleted.") + " " + (n === 0 ? qsTr("Nothing yet.") : n === 1 ? qsTr("1 artifact, %1.").arg(size) : qsTr("%1 artifacts, %2.").arg(n).arg(size));
            }
            words: qsTr("artifacts saved data storage localstorage clear delete disk")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                objectName: "clearAllSaved"
                enabled: pg.saved.count > 0
                text: qsTr("Clear…")
                onClicked: clearSaved.ask()
            }
        }

        SettingRow {
            label: qsTr("Show thinking")
            desc: qsTr("Opens the model's reasoning while it thinks.")
            words: qsTr("reasoning think")

            Toggle {
                checkable: false
                checked: pg.s.show_thinking === true
                onClicked: pg.set("show_thinking", !checked)
            }
        }
    }

    SettingSection {
        title: qsTr("Sampling")
        caption: qsTr("advanced")
        tools: [
            PushButton {
                kind: "ghost"
                iconName: "rotate-ccw"
                text: qsTr("Reset")
                onClicked: {
                    pg.set("top_p", 0.95);
                    pg.set("min_p", 0.05);
                    pg.set("repeat_penalty", 1.0);
                    pg.set("max_tokens", 0);
                    pg.set("seed", null);
                }
            }
        ]

        Grid {
            id: grid

            readonly property int cell: (width - columnSpacing) / 2
            readonly property int high: Math.round(43 * Theme.zoom)

            width: parent.width
            columns: 2
            columnSpacing: Math.round(32 * Theme.zoom)

            SettingRow {
                width: grid.cell
                minHeight: grid.high
                label: qsTr("Top-p")
                words: "top_p nucleus"

                NumberField {
                    value: pg.s.top_p || 0
                    from: 0.1
                    to: 1
                    decimals: 2
                    onCommitted: v => v !== null && pg.sampling("top_p", v)
                }
            }

            SettingRow {
                width: grid.cell
                minHeight: grid.high
                label: qsTr("Min-p")
                words: "min_p"

                NumberField {
                    value: pg.s.min_p || 0
                    from: 0
                    to: 0.5
                    decimals: 2
                    onCommitted: v => v !== null && pg.sampling("min_p", v)
                }
            }

            SettingRow {
                width: grid.cell
                minHeight: grid.high
                label: qsTr("Repeat penalty")
                words: "repeat_penalty repetition"

                NumberField {
                    value: pg.s.repeat_penalty || 1
                    from: 1
                    to: 1.5
                    decimals: 2
                    onCommitted: v => v !== null && pg.sampling("repeat_penalty", v)
                }
            }

            SettingRow {
                width: grid.cell
                minHeight: grid.high
                label: qsTr("Max tokens")
                words: qsTr("length limit max_tokens")

                NumberField {
                    implicitWidth: Math.round(84 * Theme.zoom)
                    value: pg.s.max_tokens || 0
                    none: !(pg.s.max_tokens > 0)
                    noneOk: true
                    noneWord: qsTr("unlimited")
                    from: 0
                    to: 32768
                    onCommitted: v => pg.sampling("max_tokens", v === null ? 0 : v)
                }
            }

            SettingRow {
                width: grid.cell
                minHeight: grid.high
                label: qsTr("Seed")
                words: qsTr("random")

                NumberField {
                    value: pg.s.seed !== null && pg.s.seed !== undefined ? pg.s.seed : 0
                    none: pg.s.seed === null || pg.s.seed === undefined
                    noneOk: true
                    noneWord: qsTr("random")
                    from: 0
                    to: 2147483647
                    onCommitted: v => pg.sampling("seed", v)
                }
            }

            // the empty cell keeps its line, as in the design
            Item {
                readonly property bool hit: false

                width: grid.cell
                height: grid.high + 1
                visible: !SettingsSearch.active

                Rectangle {
                    anchors.bottom: parent.bottom
                    width: parent.width
                    height: 1
                    color: Theme.line
                }
            }
        }
    }

    SettingSection {
        title: qsTr("Prompt presets")
        caption: pg.presets.length
        tools: [
            PushButton {
                iconName: "plus"
                text: qsTr("New preset")
                // (not before the settings are here: the dialog saves the whole list)
                enabled: pg.s.presets !== undefined
                onClicked: presetDialog.edit(pg.presets, -1)
            }
        ]

        Repeater {
            model: pg.presets

            Item {
                id: preset

                required property var modelData
                required property int index
                readonly property bool inUse: (pg.s.system || "").trim() !== "" && modelData.prompt.trim() === (pg.s.system || "").trim()
                readonly property bool hit: SettingsSearch.shows(preset, [modelData.name, modelData.prompt])

                visible: hit
                width: parent ? parent.width : 0
                height: Math.round(36 * Theme.zoom) + 1

                Text {
                    width: Math.round(150 * Theme.zoom)
                    height: parent.height - 1
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    text: preset.modelData.name
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Text {
                    x: Math.round(162 * Theme.zoom)
                    width: tail.x - x - Theme.space12
                    height: parent.height - 1
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    text: preset.modelData.prompt.replace(/\s+/g, " ")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }

                Row {
                    id: tail

                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.verticalCenterOffset: -1
                    spacing: Theme.space12

                    Tag {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: preset.inUse
                        text: qsTr("In use")
                        tone: "accent"
                    }

                    IconButton {
                        anchors.verticalCenter: parent.verticalCenter
                        size: "sm"
                        iconName: "pencil"
                        text: qsTr("Edit %1").arg(preset.modelData.name)
                        onClicked: presetDialog.edit(pg.presets, preset.index)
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
    }

    PresetEditor {
        id: presetDialog
    }

    AskDialog {
        id: clearSaved

        title: qsTr("Clear what all artifacts saved?")
        iconName: "database"
        text: qsTr("To-do lists, notes, scores: every artifact in every chat starts again as if new. Installed apps keep theirs.")
        okText: qsTr("Clear")
        cancelText: qsTr("Keep it")
        danger: true
        onAccepted: {
            const why = Backend.clearSaved("", "");
            if (why !== "")
                Backend.toast(why, true);
            pg.saved = JSON.parse(Backend.savedData());
        }
    }
}
