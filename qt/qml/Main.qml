import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The window: our own title bar (no system frame), the sidebar, the chat with its header and
// composer, an artifact beside the chat when one is open, and the status bar.
ApplicationWindow {
    id: win

    readonly property bool maximized: visibility === Window.Maximized || visibility === Window.FullScreen
    readonly property alias chats: chatsModel
    readonly property alias messages: messagesModel
    // the artifact beside the chat: {kind, title, source, url}, or null
    property var artifact: null
    // the one shown last, for Ctrl+\ to bring back
    property var lastArtifact: null
    // a saved chat is open; a new chat has nothing to send to in this build
    property bool chatOpen: false
    // the sidebar is a rail: the user folded it, or the window is narrow
    property bool sidebarFolded: false
    readonly property bool narrow: width <= Math.round(1000 * Theme.zoom)
    // the pane takes all the room beside the sidebar
    property bool paneWide: false

    function toggleMaximized() {
        if (maximized)
            showNormal();
        else
            showMaximized();
    }

    function openArtifact(row, code = false) {
        const json = messages.artifact(row);
        if (json === "")
            return;
        if (!Backend.webengine) {
            toast.show(qsTr("Artifacts open inside the window with Qt WebEngine, which this build doesn't have."));
            return;
        }
        const a = JSON.parse(json);
        a.url = Backend.showArtifact(a.kind, a.title, a.source);
        a.code = code;
        artifact = a;
        lastArtifact = a;
        chatView.openRow = row;
    }

    function newChat() {
        sidebar.chatList.current = -1;
        chatOpen = false;
        messages.load("");
        composer.focusInput();
    }

    width: 1280
    height: 820
    // the smallest window grows with the text size, so it always has room for the same words
    minimumWidth: Math.round(760 * Theme.zoom)
    minimumHeight: Math.round(520 * Theme.zoom)
    visible: true
    title: messages.title !== "" ? messages.title + " — LLM Panel" : "LLM Panel"
    color: Theme.bg1
    flags: Qt.Window | Qt.FramelessWindowHint
    font.family: Theme.fontFamily
    font.pixelSize: Theme.fontSize
    // only stock controls read the palette; ours take their colours from Theme
    palette.window: Theme.bg1
    palette.windowText: Theme.text
    palette.base: Theme.bg2
    palette.alternateBase: Theme.bg0
    palette.text: Theme.text
    palette.button: Theme.bg3
    palette.buttonText: Theme.text
    palette.highlight: Theme.accent
    palette.highlightedText: Theme.textOnAccent
    palette.light: Theme.bg3
    palette.midlight: Theme.bg3
    palette.mid: Theme.lineStrong
    palette.dark: Theme.accentDim
    palette.placeholderText: Theme.textMuted
    palette.toolTipBase: Theme.bg4
    palette.toolTipText: Theme.text
    palette.link: Theme.accent
    palette.disabled.button: Theme.bg2
    palette.disabled.buttonText: Theme.textFaint
    onArtifactChanged: if (artifact === null) {
        chatView.openRow = -1;
        paneWide = false;
    }

    Component.onCompleted: {
        messages.setLook(Prose.look);
        chats.reload();
        if (chats.count > 0)
            sidebar.chatList.select(0);
        composer.focusInput();
    }

    ChatListModel {
        id: chatsModel
    }

    MessageModel {
        id: messagesModel
    }

    Connections {
        // the artifact in the pane is not one of another chat's rows
        function onModelReset() {
            chatView.openRow = -1;
        }

        target: win.messages
    }

    Connections {
        function onNotWired(what) {
            toast.show(qsTr("%1: not wired up in this build yet.").arg(what));
        }

        target: Placeholders
    }

    Shortcut {
        sequence: "Ctrl+B"
        onActivated: win.sidebarFolded = !win.sidebarFolded
    }

    Shortcut {
        sequence: "Ctrl+N"
        onActivated: win.newChat()
    }

    Shortcut {
        sequence: "Ctrl+K"
        onActivated: Placeholders.todo(qsTr("Search and commands"))
    }

    // Ctrl+1 is Chat, the only screen there is yet
    Shortcut {
        sequence: "Ctrl+2"
        onActivated: Placeholders.todo(qsTr("The Code screen"))
    }

    Shortcut {
        sequence: "Ctrl+\\"
        onActivated: {
            if (win.artifact !== null)
                win.artifact = null;
            else if (win.lastArtifact !== null && Backend.webengine)
                win.artifact = win.lastArtifact;
        }
    }

    Item {
        id: body

        anchors.fill: parent
        anchors.margins: win.maximized ? 0 : 1

        TitleBar {
            id: titleBar

            width: parent.width
            window: win
            title: win.messages.title
            onSearchRequested: Placeholders.todo(qsTr("Search and commands"))
        }

        Sidebar {
            id: sidebar

            y: titleBar.height
            width: implicitWidth
            height: parent.height - y
            model: win.chats
            folded: win.sidebarFolded || win.narrow
            onNewChat: win.newChat()
            onFoldClicked: {
                if (win.narrow && !win.sidebarFolded)
                    toast.show(qsTr("The window is too narrow for the sidebar: widen it to bring the sidebar back."));
                else
                    win.sidebarFolded = !win.sidebarFolded;
            }
        }

        Connections {
            function onOpened(path) {
                win.chatOpen = true;
                win.messages.load(path);
                composer.focusInput();
            }

            target: sidebar.chatList
        }

        Item {
            id: main

            x: sidebar.width
            y: titleBar.height
            width: parent.width - x
            height: parent.height - y

            Item {
                id: chatPane

                visible: width > 0
                width: parent.width - dock.width
                height: parent.height - statusBar.height

                ChatHeader {
                    id: chatHeader

                    width: parent.width
                    title: win.chatOpen ? win.messages.title : qsTr("New chat")
                    open: win.chatOpen
                    used: win.messages.messages > 0 ? Placeholders.chatTokens : 0
                    total: Placeholders.contextTokens
                    totalText: Placeholders.contextSize
                    onSearchRequested: Placeholders.todo(qsTr("Search in this chat"))
                    onMenuRequested: Placeholders.todo(qsTr("The chat's menu"))
                    onTitleClicked: Placeholders.todo(qsTr("The chat's menu"))
                }

                ChatView {
                    id: chatView

                    y: chatHeader.height
                    width: parent.width
                    height: composer.y - y
                    visible: win.messages.messages > 0 || win.messages.streaming
                    model: win.messages
                    onOpenArtifact: row => win.openArtifact(row)
                    onOpenArtifactCode: row => win.openArtifact(row, true)
                }

                EmptyChat {
                    y: chatHeader.height
                    width: parent.width
                    height: composer.y - y
                    visible: !chatView.visible
                    model: Placeholders.modelName
                    context: Placeholders.contextSize
                    onPicked: words => {
                        composer.text = words;
                        composer.focusInput();
                    }
                }

                Composer {
                    id: composer

                    y: parent.height - height
                    width: parent.width
                    streaming: win.messages.streaming
                    status: win.messages.status
                    // the design sends it by itself when the reply ends; until the backend can hold a message, the user sends it
                    placeholder: streaming ? qsTr("Write the next message: send it when this reply ends") : qsTr("Message %1").arg(Placeholders.modelShort)
                    thinkLevel: Placeholders.thinkLevel
                    memory: Placeholders.memory
                    artifacts: Placeholders.artifacts
                    onSend: text => {
                        if (!win.chatOpen) {
                            toast.show(qsTr("A new chat can't be sent from this build yet: open a saved chat."));
                            return;
                        }
                        composer.clear();
                        chatView.follow = true;
                        win.messages.send(text);
                    }
                    onStop: win.messages.stop()
                    onAttachRequested: Placeholders.todo(qsTr("Attaching files and pictures"))
                    onThinkMenuRequested: Placeholders.todo(qsTr("The Think level"))
                    onMemoryClicked: Placeholders.todo(qsTr("The memory switch"))
                    onArtifactsClicked: Placeholders.todo(qsTr("The artifacts switch"))
                }

                Toast {
                    id: toast

                    // over the composer, however tall what is typed has made it
                    anchors.horizontalCenter: parent.horizontalCenter
                    y: composer.y - height - Theme.space6
                    z: 5
                }
            }

            // the docked pane: 620 wide; when that would leave the conversation under 400, half of
            // the room, but never under 380
            Item {
                id: dock

                readonly property int room: main.width - Theme.dockWidth >= Math.round(400 * Theme.zoom) ? Theme.dockWidth : Math.max(Theme.dockMinWidth, Math.round(main.width / 2))

                x: main.width - width
                width: artifactPane.active ? (win.paneWide ? main.width : Math.min(room, main.width)) : 0
                height: parent.height - statusBar.height

                Loader {
                    id: artifactPane

                    anchors.fill: parent
                    active: Backend.webengine && win.artifact !== null
                    visible: active
                    source: "ArtifactPane.qml"
                    onLoaded: {
                        item.artifact = Qt.binding(() => win.artifact);
                        item.wide = Qt.binding(() => win.paneWide);
                        item.closed.connect(() => {
                            win.lastArtifact = null;
                            win.artifact = null;
                        });
                        item.hideClicked.connect(() => win.artifact = null);
                        item.wideClicked.connect(() => win.paneWide = !win.paneWide);
                    }
                }
            }

            StatusBar {
                id: statusBar

                y: parent.height - height
                width: parent.width
                model: Placeholders.modelId
                server: Placeholders.serverState
                address: Placeholders.serverAddress
                engine: Placeholders.engine
                streaming: win.messages.streaming
                status: win.messages.status
                speed: win.messages.streaming ? Placeholders.liveSpeed : win.messages.messages > 0 ? Placeholders.lastSpeed : ""
                think: Placeholders.thinkLevel
                memory: Placeholders.memory
            }
        }
    }

    // the window's edge (none when maximised)
    Rectangle {
        anchors.fill: parent
        color: "transparent"
        border.color: Theme.windowBorder
        border.width: win.maximized ? 0 : 1
        z: 50
    }

    ResizeEdges {
        anchors.fill: parent
        window: win
        z: 60
    }

    TestSteps {
        anchors.fill: parent
        win: win
        chatList: sidebar.chatList
        chatView: chatView
        artifactPane: artifactPane
        composer: composer
        toast: toast
        z: 70
    }
}
