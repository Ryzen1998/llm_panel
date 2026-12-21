import QtQuick
import LlmPanel

// The sidebar's Tools menu, as the egui app's Tools dialog: Hermes Agent's own screen, and
// OpenCode, DeepSeek Harness and Aider in a project's folder (a page of the recent projects and
// Open folder…), each opened in a terminal and wired to the model in use. A tool that isn't
// installed is faint and says so. Right and Left go into a tool's page and back.
PopupMenu {
    id: m

    // what Backend.tools() says: {model, tools: [{key, name, installed, perProject}], recent: [{label, path}]}
    property var info: ({
            model: "",
            tools: [],
            recent: []
        })
    // "main" | a tool's key
    property string page: "main"
    readonly property var tool: info.tools.find(t => t.key === page) ?? null
    readonly property var icons: ({
            hermes: "sparkles",
            opencode: "code-xml",
            dsh: "square-terminal",
            aider: "git-branch"
        })

    // Open folder…: the window asks for the folder, then opens `tool` in it
    signal folderAsked(string tool)

    // Reads what there is, and starts at the tools.
    function prepare() {
        info = JSON.parse(Backend.tools());
        page = "main";
    }

    // Opens a tool in a folder (Hermes Agent: "").
    function launch(key: string, path: string) {
        m.close();
        Backend.openTool(key, path);
    }

    minWidth: Math.round(236 * Theme.zoom)

    // (after a page turn the row that had the focus is gone: the menu keeps the keys)
    onPageChanged: if (opened)
        contentItem.forceActiveFocus()

    Text {
        leftPadding: Theme.space8
        topPadding: Theme.space4
        bottomPadding: Theme.space4
        visible: m.page === "main"
        text: m.info.model === "" ? qsTr("In a terminal") : qsTr("In a terminal · %1").arg(m.info.model)
        elide: Text.ElideRight
        color: Theme.textFaint
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    Repeater {
        model: m.page === "main" ? m.info.tools : []

        MenuRow {
            id: toolRow

            required property var modelData

            iconName: m.icons[modelData.key] ?? "wrench"
            text: modelData.name
            enabled: modelData.installed
            note: modelData.installed ? "" : qsTr("not installed")
            onClicked: {
                if (modelData.perProject)
                    m.page = modelData.key;
                else
                    m.launch(modelData.key, "");
            }
            Keys.onRightPressed: if (modelData.perProject)
                m.page = modelData.key

            Icon {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                visible: toolRow.modelData.perProject && toolRow.enabled
                name: "chevron-right"
                size: Theme.iconSm
                color: Theme.textFaint
            }
        }
    }

    // a tool's page
    MenuRow {
        visible: m.page !== "main"
        // (there is no chevron-left: the right one, turned)
        iconName: "chevron-right"
        iconTurn: 180
        text: m.tool ? m.tool.name : ""
        onClicked: m.page = "main"
        Keys.onLeftPressed: m.page = "main"
    }

    MenuRule {
        visible: m.page !== "main"
    }

    Text {
        leftPadding: Theme.space8
        topPadding: Theme.space4
        bottomPadding: Theme.space4
        visible: m.page !== "main" && m.info.recent.length > 0
        text: qsTr("Recent projects")
        color: Theme.textFaint
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    Repeater {
        model: m.page !== "main" ? m.info.recent : []

        MenuRow {
            required property var modelData

            iconName: "folder"
            text: modelData.label
            onClicked: m.launch(m.page, modelData.path)
            Keys.onLeftPressed: m.page = "main"
        }
    }

    MenuRule {
        visible: m.page !== "main" && m.info.recent.length > 0
    }

    MenuRow {
        visible: m.page !== "main"
        iconName: "folder-open"
        text: qsTr("Open folder…")
        onClicked: {
            const key = m.page;
            m.close();
            m.folderAsked(key);
        }
        Keys.onLeftPressed: m.page = "main"
    }
}
