import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The saved chats as the egui sidebar lists them: the pinned ones, the folders (a click folds or
// unfolds one), then the rest by day. The chat in the window is lit; a chat with a reply on its
// way has a dot. F2 or a double click renames a chat in place; a right click opens its menu.
// F2 renames a folder too, and a right click opens its own menu.
Item {
    id: root

    required property ChatListModel model
    // the chat in the window ("" for a new one)
    property string currentId: ""
    // the chat being renamed in place
    property string renamingId: ""

    signal opened(string path)
    // the folder being renamed in place
    property string renamingFolder: ""

    signal menuRequested(string id, Item row, real x, real y)
    signal folderMenuRequested(string folder, Item row, real x, real y)

    // Opens the chat in this row (a folder's row folds or unfolds it).
    function select(row) {
        if (row < 0 || row >= list.count)
            return;
        const p = model.path(row);
        if (p === "")
            return;
        list.positionViewAtIndex(row, ListView.Contain);
        opened(p);
    }

    // The first chat's row, or -1.
    function firstChat(): int {
        for (let i = 0; i < list.count; i++)
            if (model.path(i) !== "")
                return i;
        return -1;
    }

    function rename(id: string) {
        const row = model.rowOf(id);
        if (row < 0)
            return;
        list.positionViewAtIndex(row, ListView.Contain);
        renamingId = id;
    }

    function renameFolder(name: string) {
        renamingFolder = name;
    }

    ListView {
        id: list

        anchors.fill: parent
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        model: root.model
        section.property: "group"

        section.delegate: Item {
            required property string section

            width: ListView.view.width
            height: Theme.rowHeight

            Text {
                x: Theme.space12
                anchors.bottom: parent.bottom
                anchors.bottomMargin: Theme.space6
                text: parent.section
                color: Theme.textFaint
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeCaps
                font.capitalization: Font.AllUppercase
                font.letterSpacing: Theme.capsTracking
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        delegate: ListRow {
            id: row

            required property int index
            required property string kind
            required property string title
            required property string chatId
            required property string group
            required property string when
            required property bool replying
            required property int count
            required property bool collapsed
            readonly property bool isFolder: kind === "folder"
            readonly property bool renaming: isFolder ? title === root.renamingFolder : chatId === root.renamingId

            width: ListView.view.width
            text: renaming ? "" : title
            iconName: isFolder ? (collapsed ? "folder" : "folder-open") : ""
            indent: !isFolder && group === "Folders" ? Math.round(14 * Theme.zoom) : 0
            meta: isFolder ? String(count) : when
            tailIcon: !isFolder && group === "Pinned" ? "pin" : ""
            live: replying ? "working" : ""
            selected: !isFolder && chatId !== "" && chatId === root.currentId
            Accessible.name: isFolder ? qsTr("Folder %1, %2 chats").arg(title).arg(count) : title
            onClicked: {
                if (isFolder)
                    root.model.toggleFolder(title);
                else
                    root.select(index);
            }
            onDoubleClicked: if (!isFolder)
                root.renamingId = chatId
            Keys.onPressed: event => {
                if (event.key === Qt.Key_F2) {
                    if (isFolder)
                        root.renamingFolder = title;
                    else
                        root.renamingId = chatId;
                    event.accepted = true;
                } else if (event.key === Qt.Key_Menu) {
                    if (isFolder)
                        root.folderMenuRequested(title, row, Theme.space12, height);
                    else
                        root.menuRequested(chatId, row, Theme.space12, height);
                    event.accepted = true;
                }
            }

            TapHandler {
                acceptedButtons: Qt.RightButton
                onTapped: point => {
                    if (row.isFolder)
                        root.folderMenuRequested(row.title, row, point.position.x, point.position.y);
                    else
                        root.menuRequested(row.chatId, row, point.position.x, point.position.y);
                }
            }

            Loader {
                active: row.renaming
                x: Theme.space6 + row.indent
                width: row.width - x - Theme.space6
                anchors.verticalCenter: parent.verticalCenter

                sourceComponent: Field {
                    property bool done: false

                    function finish(keep: bool) {
                        if (done)
                            return;
                        done = true;
                        const t = text.trim();
                        if (keep && t !== "" && t !== row.title) {
                            if (row.isFolder)
                                root.model.renameFolder(row.title, t);
                            else
                                root.model.rename(row.chatId, t);
                        }
                        root.renamingId = "";
                        root.renamingFolder = "";
                    }

                    text: row.title
                    Accessible.name: row.isFolder ? qsTr("The folder's name") : qsTr("The chat's name")
                    Component.onCompleted: {
                        forceActiveFocus();
                        selectAll();
                    }
                    onAccepted: finish(true)
                    onActiveFocusChanged: if (!activeFocus)
                        finish(true)
                    Keys.onEscapePressed: finish(false)
                }
            }
        }

        ScrollBar.vertical: Scroller {}
    }

    Text {
        visible: list.count === 0
        x: Theme.space12
        y: Theme.space12
        text: qsTr("No chats yet")
        color: Theme.textFaint
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
    }
}
