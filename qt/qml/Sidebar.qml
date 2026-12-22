import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The sidebar: Chat | Code, New chat, the saved chats, the model, and a foot row with Settings,
// Tools and the server's log. Folded, it is a rail of icons (Ctrl+B, or by itself in a narrow
// window). The model card's name opens the model menu (the profiles, and Models and endpoints),
// its context the context menu.
Rectangle {
    id: side

    required property ChatListModel model
    property bool folded: false
    // the chat in the window ("" for a new one)
    property string currentId: ""
    readonly property alias chatList: list
    readonly property alias modelCard: card
    readonly property alias modelMenu: modelMenu
    readonly property alias contextMenu: contextMenu
    readonly property alias toolsButton: toolsButton
    readonly property var profiles: JSON.parse(Backend.profiles)

    // "chat" | "code": the Code screen's sidebar is CodeSide
    property string screen: "chat"
    property var codeState: ({})
    readonly property alias codeSide: codeSide

    signal newChat
    signal screenPicked(string key)
    signal codeAct(string name, var args)
    signal codeOpenFolder
    signal foldClicked
    signal searchClicked
    // Settings is open: its buttons show it
    property bool settingsOpen: false

    // a page of Settings ("" for the one shown last)
    signal settingsClicked(string page)
    signal toolsClicked(Item button)
    signal logClicked

    function openModelMenu() {
        if (folded)
            modelMenu.openOver(railModel);
        else
            modelMenu.openUnder(card.nameItem);
    }

    implicitWidth: folded ? Theme.railWidth : Theme.sidebarWidth
    color: Theme.bg0

    component Rule: Rectangle {
        width: parent ? parent.width : 0
        height: 1
        color: Theme.line
    }

    // a line on the rail, with 2 px over and under it
    component RailRule: Item {
        width: parent ? parent.width : 0
        height: Theme.space4 + 1

        Rule {
            y: Theme.space2
        }
    }

    Item {
        visible: !side.folded
        width: side.width - 1
        height: side.height

        SidebarTabs {
            id: tabs

            width: parent.width
            current: side.screen
            onPicked: key => side.screenPicked(key)
        }

        CodeSide {
            id: codeSide

            visible: side.screen === "code"
            y: tabs.height
            width: parent.width
            height: card.y - y
            st: side.codeState
            onAct: (name, args) => side.codeAct(name, args)
            onOpenFolder: side.codeOpenFolder()
        }

        AbstractButton {
            id: fresh

            visible: side.screen === "chat"
            x: Theme.space8
            y: tabs.height + Theme.space8
            width: parent.width - 2 * Theme.space8
            height: Theme.controlLg
            hoverEnabled: true
            focusPolicy: Qt.TabFocus
            Accessible.name: qsTr("New chat")
            onClicked: side.newChat()

            background: Rectangle {
                radius: Theme.radiusSm
                color: fresh.down ? Theme.bg4 : fresh.hovered ? Theme.bg3 : Theme.bg2
                border.color: fresh.visualFocus ? Theme.accent : fresh.hovered || fresh.down ? Theme.bg5 : Theme.lineStrong

                FocusRing {
                    visible: fresh.visualFocus
                }
            }

            contentItem: Item {
                Icon {
                    id: plus

                    x: Theme.space8 + 1
                    anchors.verticalCenter: parent.verticalCenter
                    name: "plus"
                    color: Theme.textMuted
                }

                Text {
                    anchors.left: plus.right
                    anchors.leftMargin: Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("New chat")
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Kbd {
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space6 + 1
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Ctrl N"
                }
            }
        }

        ChatList {
            id: list

            visible: side.screen === "chat"
            y: fresh.y + fresh.height + Theme.space4
            width: parent.width
            height: card.y - y
            model: side.model
            currentId: side.currentId
        }

        ModelCard {
            id: card

            y: foot.y - height
            width: parent.width
            name: Backend.modelName
            server: Backend.serverState
            context: Backend.contextSize
            ramUsed: Backend.ramUsed
            ramTotal: Backend.ramTotal
            vramUsed: Backend.vramUsed
            vramTotal: Backend.vramTotal
            remote: Backend.remote
            detail: Backend.serverDetail
            preset: Backend.presetNow
            sideName: Backend.sideName
            sideState: Backend.sideState
            onSidePowerClicked: sideRunning ? Backend.stopModel() : Backend.startModel()
            onPowerClicked: {
                if (running)
                    Backend.stopModel();
                else
                    Backend.startModel();
            }
            onNameClicked: side.openModelMenu()
            onContextClicked: contextMenu.openUnder(card.contextItem)
            onLogClicked: side.logClicked()
        }

        Item {
            id: foot

            y: parent.height - height
            width: parent.width
            height: Math.round(34 * Theme.zoom)

            Rule {}

            Row {
                x: Theme.space6
                y: 1
                height: parent.height - 1
                spacing: Theme.space2

                IconButton {
                    id: settingsButton

                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(26 * Theme.zoom)
                    height: width
                    iconName: "settings"
                    text: qsTr("Settings")
                    hint: "Ctrl ,"
                    checkable: true
                    onClicked: side.settingsClicked("")

                    Binding {
                        target: settingsButton
                        property: "checked"
                        value: side.settingsOpen
                        restoreMode: Binding.RestoreNone
                    }
                }

                IconButton {
                    id: toolsButton

                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(26 * Theme.zoom)
                    height: width
                    iconName: "wrench"
                    text: qsTr("Tools")
                    onClicked: side.toolsClicked(toolsButton)
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(26 * Theme.zoom)
                    height: width
                    iconName: "scroll-text"
                    text: qsTr("The server's log")
                    hint: "Ctrl L"
                    onClicked: side.logClicked()
                }
            }

            IconButton {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space6
                y: 1 + Math.round((parent.height - 1 - height) / 2)
                width: Math.round(26 * Theme.zoom)
                height: width
                iconName: "panel-left-close"
                text: qsTr("Hide the sidebar")
                hint: "Ctrl B"
                onClicked: side.foldClicked()
            }
        }
    }

    // the rail
    Column {
        visible: side.folded
        width: side.width - 1
        spacing: Theme.space2

        SidebarTabs {
            width: parent.width
            vertical: true
            current: side.screen
            onPicked: key => side.screenPicked(key)
        }

        RailRule {}

        IconButton {
            anchors.horizontalCenter: parent.horizontalCenter
            size: "lg"
            iconName: "plus"
            text: qsTr("New chat")
            hint: "Ctrl N"
            onClicked: side.newChat()
        }

        IconButton {
            anchors.horizontalCenter: parent.horizontalCenter
            size: "lg"
            iconName: "search"
            text: qsTr("Search chats")
            hint: "Ctrl K"
            onClicked: side.searchClicked()
        }
    }

    Column {
        visible: side.folded
        y: side.height - height - Theme.space4
        width: side.width - 1
        spacing: Theme.space2

        // the model's state; its menu starts and stops the model here, where its card has no room
        IconButton {
            id: railModel

            objectName: "rail-model"
            anchors.horizontalCenter: parent.horizontalCenter
            size: "lg"
            text: qsTr("Model: %1").arg(Backend.modelName !== "" ? Backend.modelName : Backend.modelId)
            onClicked: side.openModelMenu()

            StatusDot {
                anchors.centerIn: parent
                tone: Backend.serverState === "ready" ? "ok" : Backend.serverState === "loading" || Backend.serverState === "stopping" ? "busy" : Backend.serverState === "failed" ? "bad" : ""
            }
        }

        RailRule {}

        IconButton {
            id: railSettings

            anchors.horizontalCenter: parent.horizontalCenter
            size: "lg"
            iconName: "settings"
            text: qsTr("Settings")
            hint: "Ctrl ,"
            checkable: true
            onClicked: side.settingsClicked("")

            Binding {
                target: railSettings
                property: "checked"
                value: side.settingsOpen
                restoreMode: Binding.RestoreNone
            }
        }

        IconButton {
            id: railTools

            anchors.horizontalCenter: parent.horizontalCenter
            size: "lg"
            iconName: "wrench"
            text: qsTr("Tools")
            onClicked: side.toolsClicked(railTools)
        }

        IconButton {
            anchors.horizontalCenter: parent.horizontalCenter
            size: "lg"
            iconName: "scroll-text"
            text: qsTr("The server's log")
            hint: "Ctrl L"
            onClicked: side.logClicked()
        }

        IconButton {
            anchors.horizontalCenter: parent.horizontalCenter
            size: "lg"
            iconName: "panel-left-open"
            text: qsTr("Show the sidebar")
            hint: "Ctrl B"
            onClicked: side.foldClicked()
        }
    }

    Rectangle {
        anchors.right: parent.right
        width: 1
        height: parent.height
        color: Theme.line
    }

    // the profiles, the one in use ticked; a local one is "local", a remote one its host
    PopupMenu {
        id: modelMenu

        minWidth: Math.round(240 * Theme.zoom)
        startAtTicked: true

        // (the sidebar's card has these as its button)
        MenuRow {
            readonly property string at: Backend.remote ? Backend.sideState : Backend.serverState
            readonly property bool runs: at === "ready" || at === "loading" || at === "stopping"
            readonly property string who: Backend.remote ? Backend.sideName : Backend.modelName

            objectName: "rail-power"
            visible: side.folded && (!Backend.remote || Backend.sideName !== "")
            enabled: at !== "stopping"
            iconName: runs ? "octagon-pause" : "play"
            text: at === "stopping" ? qsTr("Stopping…") : runs ? qsTr("Stop %1").arg(who) : qsTr("Start %1").arg(who)
            onClicked: {
                modelMenu.close();
                if (runs)
                    Backend.stopModel();
                else
                    Backend.startModel();
            }
        }

        MenuRule {
            visible: side.folded && (!Backend.remote || Backend.sideName !== "")
        }

        Repeater {
            model: side.profiles

            MenuRow {
                required property var modelData
                required property int index

                text: modelData.name
                note: modelData.where
                ticked: modelData.active
                tickSpace: true
                onClicked: {
                    modelMenu.close();
                    if (!modelData.active)
                        Backend.selectProfile(index);
                }
            }
        }

        MenuRule {}

        MenuRow {
            iconName: "settings"
            text: qsTr("Models and endpoints…")
            onClicked: {
                modelMenu.close();
                side.settingsClicked("model");
            }
        }
    }

    // the context sizes, largest first; picked while the model runs, it reloads with it
    ContextMenu {
        id: contextMenu
    }
}
