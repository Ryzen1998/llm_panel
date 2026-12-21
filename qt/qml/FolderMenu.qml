import QtQuick
import LlmPanel

// A folder's menu in the sidebar (a right click or the Menu key on its row), as the egui
// sidebar's: Rename, and Delete, which keeps its chats. The chat menu's parts.
PopupMenu {
    id: m

    property string folder: ""

    signal renameRequested(string folder)
    signal deleteRequested(string folder)

    MenuRow {
        iconName: "pencil"
        text: qsTr("Rename")
        hint: "F2"
        onClicked: {
            m.close();
            m.renameRequested(m.folder);
        }
    }

    MenuRule {}

    MenuRow {
        iconName: "trash-2"
        text: qsTr("Delete the folder")
        note: qsTr("its chats stay")
        danger: true
        onClicked: {
            m.close();
            m.deleteRequested(m.folder);
        }
    }
}
