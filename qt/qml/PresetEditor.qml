import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A prompt preset, to add or change: its name and the words. A chat takes one as its own
// instructions (Apply preset, in the chat's menu); the one whose words are the system prompt's is
// marked IN USE.
FormDialog {
    id: ed

    property var presets: []
    // the preset being edited, or -1 for a new one
    property int index: -1

    function edit(all, i: int) {
        presets = all;
        index = i;
        error = "";
        nameField.text = i >= 0 ? all[i].name : qsTr("New preset");
        promptArea.text = i >= 0 ? all[i].prompt : "";
        open();
        nameField.forceActiveFocus(Qt.TabFocusReason);
        nameField.selectAll();
    }

    function store(list) {
        Backend.setSetting("presets", JSON.stringify(list));
        close();
    }

    title: index < 0 ? qsTr("New preset") : qsTr("Edit the preset")
    iconName: "file-pen-line"
    actionText: index < 0 ? qsTr("Add") : qsTr("Save")
    actionEnabled: nameField.text.trim() !== "" && promptArea.text.trim() !== ""
    canDelete: index >= 0
    onAct: {
        const list = presets.slice();
        const p = {
            name: nameField.text.trim(),
            prompt: promptArea.text.trim()
        };
        if (index < 0)
            list.push(p);
        else
            list[index] = p;
        store(list);
    }
    onDeleteAsked: {
        const list = presets.slice();
        list.splice(index, 1);
        store(list);
    }

    FormRow {
        label: qsTr("Name")

        Field {
            id: nameField

            width: parent.width
        }
    }

    FormRow {
        label: qsTr("Prompt")

        Rectangle {
            width: parent.width
            height: Math.round(132 * Theme.zoom)
            radius: Theme.radius
            color: Theme.inset
            border.color: promptArea.activeFocus ? Theme.accent : Theme.lineStrong

            ScrollView {
                anchors.fill: parent
                anchors.margins: 1

                TextArea {
                    id: promptArea

                    padding: Theme.space8
                    wrapMode: TextArea.Wrap
                    color: Theme.text
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.text
                    placeholderText: qsTr("What a chat should be told, in a few lines")
                    placeholderTextColor: Theme.textFaint
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    background: null
                }
            }
        }
    }
}
