import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A chat's own instructions: words the model is told in this chat only, after the global ones
// (Settings › Chat). As the egui app's "Chat instructions…": Save keeps them, Clear takes them
// away. The design has no picture of it: the kit's form dialog, as the preset editor.
FormDialog {
    id: ed

    // what the chat has now
    property string current: ""
    property alias text: area.text

    signal saved(string text)

    function edit(text: string) {
        current = text;
        area.text = text;
        error = "";
        open();
        area.forceActiveFocus(Qt.TabFocusReason);
        area.cursorPosition = area.length;
    }

    title: qsTr("Chat instructions")
    iconName: "scroll-text"
    actionText: qsTr("Save")
    actionEnabled: area.text.trim() !== current.trim()
    canDelete: current.trim() !== ""
    deleteText: qsTr("Clear")
    onAct: {
        close();
        saved(area.text.trim());
    }
    onDeleteAsked: {
        close();
        saved("");
    }

    FormRow {
        label: qsTr("This chat")
        note: qsTr("Told to the model in this chat only, after the instructions in Settings › Chat.")

        Rectangle {
            width: parent.width
            height: Math.round(160 * Theme.zoom)
            radius: Theme.radius
            color: Theme.inset
            border.color: area.activeFocus ? Theme.accent : Theme.lineStrong

            ScrollView {
                anchors.fill: parent
                anchors.margins: 1

                TextArea {
                    id: area

                    objectName: "instructions-area"
                    padding: Theme.space8
                    wrapMode: TextArea.Wrap
                    color: Theme.text
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.text
                    placeholderText: qsTr("How the model should answer here: a role, a tone, what to leave out")
                    placeholderTextColor: Theme.textFaint
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    background: null
                }
            }
        }
    }
}
