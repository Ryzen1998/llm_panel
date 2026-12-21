import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A chat's menu, as the egui sidebar's: Pin, Move to folder (a page of the folders), Rename, and
// Delete last. For the chat in the window (`inView`) also a temporary chat, the chat's own
// instructions, a preset (a page of them), Make a title and Export as Markdown; a chat the list
// doesn't have yet (a new one, a temporary one) has only those. It opens from the "…" in the
// chat's header, from its title, and on a right click in the sidebar.
PopupMenu {
    id: m

    required property ChatListModel chats
    // the chat it is for, and what the list knows of it: {title, pinned, folder}
    property string chatId: ""
    property var info: ({})
    property bool inView: false
    // the list has it (a saved chat): Pin, Move, Rename and Delete
    property bool listed: true
    // the chat in the window is temporary (Save keeps it), and has messages
    property bool temporary: false
    property bool hasMessages: false
    // the prompt presets (Settings › Chat): [{name, prompt}]
    property var presets: []
    // "main" | "folders" | "presets"
    property string page: "main"
    readonly property var folderList: {
        try {
            return JSON.parse(chats.folders);
        } catch (e) {
            return [];
        }
    }

    // (after a page turn the row that had the focus is gone: the menu keeps the keys)
    onPageChanged: if (opened)
        contentItem.forceActiveFocus()

    signal renameRequested(string id)
    signal deleteRequested(string id, string title)
    signal newFolderRequested(string id)
    signal titleRequested
    signal exportRequested(string title)
    signal tempRequested
    signal saveRequested
    signal instructionsRequested
    signal presetPicked(string name, string prompt)

    // Opens it for the chat `id` (false when the list doesn't have it and it isn't the one in
    // the window).
    function prepare(id: string, shown: bool): bool {
        const j = id === "" ? "" : chats.chat(id);
        if (j === "" && !shown)
            return false;
        chatId = id;
        listed = j !== "";
        info = listed ? JSON.parse(j) : {};
        inView = shown;
        page = "main";
        return true;
    }

    MenuRow {
        visible: m.page === "main" && m.inView && m.temporary
        enabled: m.hasMessages
        iconName: "check"
        text: qsTr("Save this chat")
        onClicked: {
            m.close();
            m.saveRequested();
        }
    }

    MenuRow {
        visible: m.page === "main" && m.inView
        iconName: "message-square"
        text: qsTr("Temporary chat")
        hint: "Ctrl Shift N"
        onClicked: {
            m.close();
            m.tempRequested();
        }
    }

    MenuRow {
        visible: m.page === "main" && m.inView
        iconName: "scroll-text"
        text: qsTr("Chat instructions…")
        onClicked: {
            m.close();
            m.instructionsRequested();
        }
    }

    MenuRow {
        visible: m.page === "main" && m.inView && m.presets.length > 0
        iconName: "layers"
        text: qsTr("Apply a preset")
        onClicked: m.page = "presets"

        Icon {
            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            name: "chevron-right"
            size: Theme.iconSm
            color: Theme.textFaint
        }
    }

    MenuRule {
        visible: m.page === "main" && m.inView
    }

    MenuRow {
        visible: m.page === "main" && m.listed
        iconName: "pin"
        text: m.info.pinned ? qsTr("Unpin") : qsTr("Pin")
        onClicked: {
            m.close();
            m.chats.togglePin(m.chatId);
        }
    }

    MenuRow {
        visible: m.page === "main" && m.listed
        iconName: "folder"
        text: qsTr("Move to folder")
        onClicked: m.page = "folders"

        Icon {
            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            name: "chevron-right"
            size: Theme.iconSm
            color: Theme.textFaint
        }
    }

    MenuRow {
        visible: m.page === "main" && m.listed
        iconName: "pencil"
        text: qsTr("Rename")
        hint: "F2"
        onClicked: {
            m.close();
            m.renameRequested(m.chatId);
        }
    }

    MenuRow {
        visible: m.page === "main" && m.inView && m.hasMessages
        iconName: "wand-sparkles"
        text: qsTr("Make a title")
        onClicked: {
            m.close();
            m.titleRequested();
        }
    }

    MenuRow {
        visible: m.page === "main" && m.inView && m.hasMessages
        iconName: "download"
        text: qsTr("Export as Markdown…")
        onClicked: {
            m.close();
            m.exportRequested(m.info.title || "");
        }
    }

    MenuRule {
        visible: m.page === "main" && m.listed
    }

    MenuRow {
        visible: m.page === "main" && m.listed
        iconName: "trash-2"
        text: qsTr("Delete")
        danger: true
        onClicked: {
            m.close();
            m.deleteRequested(m.chatId, m.info.title || "");
        }
    }

    // the folders page
    MenuRow {
        visible: m.page === "folders"
        // (there is no chevron-left: the right one, turned)
        iconName: "chevron-right"
        iconTurn: 180
        text: qsTr("Move to folder")
        onClicked: m.page = "main"
    }

    MenuRule {
        visible: m.page === "folders"
    }

    Repeater {
        model: m.page === "folders" ? m.folderList : []

        MenuRow {
            required property string modelData

            iconName: "folder"
            text: modelData
            ticked: m.info.folder === modelData
            tickSpace: true
            onClicked: {
                m.close();
                if (m.info.folder !== modelData)
                    m.chats.moveToFolder(m.chatId, modelData);
            }
        }
    }

    MenuRow {
        visible: m.page === "folders" && (m.info.folder || "") !== ""
        tickSpace: true
        iconName: "x"
        text: qsTr("Take it out of the folder")
        onClicked: {
            m.close();
            m.chats.moveToFolder(m.chatId, "");
        }
    }

    MenuRow {
        visible: m.page === "folders"
        tickSpace: true
        iconName: "plus"
        text: qsTr("New folder…")
        onClicked: {
            m.close();
            m.newFolderRequested(m.chatId);
        }
    }

    // the presets page: one becomes the chat's instructions
    MenuRow {
        visible: m.page === "presets"
        iconName: "chevron-right"
        iconTurn: 180
        text: qsTr("Apply a preset")
        onClicked: m.page = "main"
    }

    MenuRule {
        visible: m.page === "presets"
    }

    Repeater {
        model: m.page === "presets" ? m.presets : []

        MenuRow {
            required property var modelData

            iconName: "layers"
            text: modelData.name
            onClicked: {
                m.close();
                m.presetPicked(modelData.name, modelData.prompt);
            }
        }
    }
}
