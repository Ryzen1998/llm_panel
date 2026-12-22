import QtQuick
import LlmPanel

// What the artifact in the pane has saved (localStorage; src/saved.rs), and the question that clears
// it. `has`: there is something, so the pane shows its button.
Item {
    id: saves

    // the pane's: {chat, id, title}
    property var artifact: null
    property bool has: false

    // the data is gone, and the page has to start over
    signal cleared
    signal said(string words, bool bad)

    function ask() {
        dialog.ask();
    }

    function look() {
        has = artifact !== null && !!artifact.chat && Backend.artifactHasSaved(artifact.chat, artifact.id || artifact.title);
    }

    onArtifactChanged: look()

    AskDialog {
        id: dialog

        title: qsTr("Clear what this artifact saved?")
        iconName: "database"
        text: qsTr("It starts again as if new, in all its versions. The artifact stays, and an app made from it keeps its own data.")
        okText: qsTr("Clear")
        cancelText: qsTr("Keep it")
        danger: true
        onAccepted: {
            const why = Backend.clearSaved(saves.artifact.chat, saves.artifact.id || saves.artifact.title);
            saves.said(why === "" ? qsTr("Saved data cleared") : why, why !== "");
        }
    }

    // (from Settings too, where all of it goes)
    Connections {
        function onSavedCleared() {
            saves.look();
            saves.cleared();
        }

        target: Backend
    }
}
