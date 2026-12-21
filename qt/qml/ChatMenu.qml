import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A chat's menu, as the egui sidebar's: Pin, Move to folder (a page of the folders), Rename, and
// Delete last. For the chat in the window (`inView`) also Make a title and Export as Markdown. It
// opens from the "…" in the chat's header, from its title, and on a right click in the sidebar.
PopupMenu {
    id: m

    required property ChatListModel chats
    // the chat it is for, and what the list knows of it: {title, pinned, folder}
    property string chatId: ""
    property var info: ({})
    property bool inView: false
    // "main" | "folders"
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

    // Opens it for the chat `id` (false when the list doesn't have it: a new chat).
    function prepare(id: string, shown: bool): bool {
        const j = chats.chat(id);
        if (j === "")
            return false;
        chatId = id;
        info = JSON.parse(j);
        inView = shown;
        page = "main";
        return true;
    }

    MenuRow {
        visible: m.page === "main"
        iconName: "pin"
        text: m.info.pinned ? qsTr("Unpin") : qsTr("Pin")
        onClicked: {
            m.close();
            m.chats.togglePin(m.chatId);
        }
    }

    MenuRow {
        visible: m.page === "main"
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
        visible: m.page === "main"
        iconName: "pencil"
        text: qsTr("Rename")
        hint: "F2"
        onClicked: {
            m.close();
            m.renameRequested(m.chatId);
        }
    }

    MenuRow {
        visible: m.page === "main" && m.inView
        iconName: "wand-sparkles"
        text: qsTr("Make a title")
        onClicked: {
            m.close();
            m.titleRequested();
        }
    }

    MenuRow {
        visible: m.page === "main" && m.inView
        iconName: "download"
        text: qsTr("Export as Markdown…")
        onClicked: {
            m.close();
            m.exportRequested(m.info.title || "");
        }
    }

    MenuRule {
        visible: m.page === "main"
    }

    MenuRow {
        visible: m.page === "main"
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
}
