import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import LlmPanel

// The window: our own title bar (no system frame), the chat list, the chat and its composer, and
// an artifact beside the chat when one is open.
ApplicationWindow {
    id: win

    readonly property bool maximized: visibility === Window.Maximized || visibility === Window.FullScreen
    readonly property alias chats: chatsModel
    readonly property alias messages: messagesModel
    // the artifact beside the chat: {kind, title, source, url}, or null
    property var artifact: null

    function toggleMaximized() {
        if (maximized)
            showNormal();
        else
            showMaximized();
    }

    function openArtifact(row) {
        const json = messages.artifact(row);
        if (json === "")
            return;
        if (!Backend.webengine) {
            notice.show(qsTr("Artifacts open inside the window with Qt WebEngine, which this build doesn't have."));
            return;
        }
        const a = JSON.parse(json);
        a.url = Backend.showArtifact(a.kind, a.title, a.source);
        artifact = a;
    }

    width: 1280
    height: 820
    minimumWidth: 760
    minimumHeight: 480
    visible: true
    title: messages.title !== "" ? messages.title + " — LLM Panel" : "LLM Panel"
    color: Theme.bg
    flags: Qt.Window | Qt.FramelessWindowHint
    font.family: Theme.fontFamily
    font.pixelSize: Theme.fontSize
    // the controls' colours (Basic style) from the theme
    palette.window: Theme.bg
    palette.windowText: Theme.text
    palette.base: Theme.surface
    palette.alternateBase: Theme.sidebar
    palette.text: Theme.text
    palette.button: Theme.selected
    palette.buttonText: Theme.text
    palette.highlight: Theme.accent
    palette.highlightedText: Theme.textOnAccent
    palette.light: Theme.hover
    palette.midlight: Theme.hover
    palette.mid: Theme.windowBorder
    palette.dark: Theme.accentDim
    palette.placeholderText: Theme.textDim
    palette.toolTipBase: Theme.surface
    palette.toolTipText: Theme.text
    palette.link: Theme.accent
    palette.disabled.button: Theme.surface
    palette.disabled.buttonText: Theme.textDim

    Component.onCompleted: {
        messages.setLook(JSON.stringify({
            text: Theme.text.toString(),
            dim: Theme.textDim.toString(),
            link: Theme.accent.toString(),
            codeBg: Theme.codeBg.toString(),
            codeFg: Theme.inlineCode.toString(),
            border: Theme.border.toString(),
            mono: Theme.monoFamily,
            syntax: Theme.syntaxTheme
        }));
        chats.reload();
        if (chats.count > 0)
            chatList.select(0);
    }

    ChatListModel {
        id: chatsModel
    }

    MessageModel {
        id: messagesModel
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: win.maximized ? 0 : 1
        spacing: 0

        TitleBar {
            id: titleBar
            Layout.fillWidth: true
            window: win
            title: win.messages.title
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: Theme.border
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            ChatList {
                id: chatList
                Layout.preferredWidth: Theme.sidebarWidth
                Layout.fillHeight: true
                model: win.chats
                onOpened: path => win.messages.load(path)
            }

            Rectangle {
                Layout.preferredWidth: 1
                Layout.fillHeight: true
                color: Theme.border
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                spacing: 0

                ChatView {
                    id: chatView
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    model: win.messages
                    onOpenArtifact: row => win.openArtifact(row)
                }

                Composer {
                    Layout.fillWidth: true
                    streaming: win.messages.streaming
                    status: win.messages.status
                    onSend: text => {
                        chatView.follow = true;
                        win.messages.send(text);
                    }
                    onStop: win.messages.stop()
                }
            }

            Rectangle {
                Layout.preferredWidth: 1
                Layout.fillHeight: true
                color: Theme.border
                visible: artifactPane.active
            }

            Loader {
                id: artifactPane
                Layout.fillHeight: true
                Layout.preferredWidth: Math.round(win.width * 0.45)
                active: Backend.webengine && win.artifact !== null
                visible: active
                source: "ArtifactPane.qml"
                onLoaded: {
                    item.artifact = Qt.binding(() => win.artifact);
                    item.closed.connect(() => win.artifact = null);
                }
            }
        }
    }

    // a short message at the bottom
    Rectangle {
        id: notice

        function show(text) {
            noticeText.text = text;
            visible = true;
            noticeTimer.restart();
        }

        visible: false
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 96
        width: noticeText.implicitWidth + 32
        height: noticeText.implicitHeight + 18
        radius: 10
        color: Theme.selected
        border.color: Theme.windowBorder
        z: 40

        Label {
            id: noticeText
            anchors.centerIn: parent
            color: Theme.text
        }

        Timer {
            id: noticeTimer
            interval: 4000
            onTriggered: notice.visible = false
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
        chatList: chatList
        chatView: chatView
        artifactPane: artifactPane
        z: 70
    }
}
