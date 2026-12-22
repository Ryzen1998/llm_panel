import QtQuick
import LlmPanel

// The context sizes, largest first, the one picked ticked (the model card's and Settings, Model's):
// picked while the model runs, it reloads with it. Glimmer has presets in their place: its context goes
// with how much of the card it takes.
PopupMenu {
    id: menu

    readonly property bool running: Backend.serverState === "ready" || Backend.serverState === "loading"
    readonly property var choices: JSON.parse(Backend.contextChoices())

    minWidth: Math.round(220 * Theme.zoom)
    startAtTicked: true

    Text {
        leftPadding: Theme.space8
        topPadding: Theme.space4
        bottomPadding: Theme.space4
        text: Backend.glimmer ? (menu.running ? qsTr("How it runs · reloads the model") : qsTr("How it runs · for the next start")) : menu.running ? qsTr("Context · reloads the model") : qsTr("Context · for the next start")
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    Repeater {
        model: Backend.glimmer ? JSON.parse(Backend.presetChoices()) : []

        MenuRow {
            required property var modelData

            text: qsTr("%1 · %2").arg(modelData.label).arg(modelData.context)
            note: modelData.hint
            ticked: Backend.preset === modelData.key
            tickSpace: true
            enabled: Backend.serverState !== "stopping"
            onClicked: {
                menu.close();
                Backend.setPreset(modelData.key);
            }
        }
    }

    Repeater {
        model: Backend.glimmer ? [] : menu.choices

        MenuRow {
            required property var modelData

            text: modelData.label
            note: modelData.hint
            ticked: Backend.contextChoice === modelData.tokens
            tickSpace: true
            enabled: Backend.serverState !== "stopping"
            onClicked: {
                menu.close();
                Backend.setContext(modelData.tokens);
            }
        }
    }
}
