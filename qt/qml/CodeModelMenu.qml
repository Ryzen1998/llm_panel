pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The Code screen's models (the composer's model chip): who plans, who builds. One that runs
// elsewhere says whose it is, since what the agent reads goes there; one that can't be used now
// says why. `models` is the Code thread's JSON (code_models.rs, `json`).
PopupMenu {
    id: menu

    property var models: null
    readonly property var list: models ? models.list : []

    signal picked(string part, string id)
    signal modelsRequested

    minWidth: Math.round(290 * Theme.zoom)

    component Caps: Text {
        leftPadding: Theme.space8
        topPadding: Theme.space4
        bottomPadding: Theme.space4
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    component ModelRow: MenuRow {
        required property var modelData
        property string part
        property var now: null

        iconName: modelData.goesTo !== "" ? "globe" : "cpu"
        text: modelData.name
        note: modelData.off !== "" ? modelData.off : modelData.goesTo !== "" ? modelData.goesTo : qsTr("this computer")
        enabled: modelData.off === ""
        ticked: !!now && now.id === modelData.id
        tickSpace: true
        onClicked: {
            menu.close();
            menu.picked(part, modelData.id);
        }
    }

    Caps {
        text: qsTr("Plan with")
    }

    Repeater {
        model: menu.list

        ModelRow {
            part: "plan"
            now: menu.models ? menu.models.plan : null
        }
    }

    MenuRule {}

    Caps {
        text: qsTr("Build with · Ask, Review, Turbo")
    }

    Repeater {
        model: menu.list

        ModelRow {
            part: "build"
            now: menu.models ? menu.models.build : null
        }
    }

    MenuRule {}

    MenuRow {
        visible: !!menu.models && menu.models.picked
        iconName: "undo-2"
        text: qsTr("One for both: the model Chat uses")
        onClicked: {
            menu.close();
            menu.picked("both", "");
        }
    }

    MenuRow {
        iconName: "settings"
        text: qsTr("Models and endpoints…")
        onClicked: {
            menu.close();
            menu.modelsRequested();
        }
    }
}
