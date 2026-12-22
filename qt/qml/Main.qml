import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import LlmPanel

// The window: our own title bar (no system frame), the sidebar, the chat with its header and
// composer, an artifact beside the chat when one is open, and the status bar. Over them: the
// chat's menu, the Think menu, Search in this chat, the command palette and the dialogs.
ApplicationWindow {
    id: win

    readonly property bool maximized: visibility === Window.Maximized || visibility === Window.FullScreen
    readonly property alias chats: chatsModel
    readonly property alias messages: messagesModel
    // the artifact beside the chat: {kind, title, source, id, version, versions, row, chat, url, code}, or null
    property var artifact: null
    // the one shown last, for Ctrl+\ to bring back
    property var lastArtifact: null
    // the versions of the artifact in the pane, in this chat: [{row, version}]
    property var artVersions: []
    // the chat it's from doesn't show it any more
    property bool artGone: false
    // the sidebar is a rail: the user folded it, or the window is narrow
    property bool sidebarFolded: false
    // "chat" | "code" (Ctrl+1, Ctrl+2, the sidebar's tabs)
    property string screen: "chat"
    // the Code screen's pane (changes, terminal, running) is open
    property bool codePane: false
    readonly property alias code: codeScreen
    readonly property alias instructionsDialog: instructionsDialog
    // why nothing can be sent
    readonly property string note: placed(Backend.serverNote)
    // the system asks for less motion: nothing glides
    property bool calm: Application.styleHints.accessibility.motionPreference === Qt.MotionPreference.ReducedMotion
    readonly property bool narrow: width <= Math.round(1000 * Theme.zoom)
    // the pane takes all the room beside the sidebar
    property bool paneWide: false
    // a message to show once its chat is open (a search result), or -1, and that chat
    property int pendingMsg: -1
    property string pendingChat: ""
    property string pendingWords: ""
    // the message Remember this is for
    property int rememberMsg: -1
    // the server is on this machine
    readonly property bool local: /^(127\.|localhost|\[::1\])/.test(Backend.serverAddress)
    readonly property var settings: JSON.parse(Backend.settings !== "" ? Backend.settings : "{}")
    // Settings › General › Text size: the egui app's text_size (14.5 px at 100 %), as Theme.zoom
    readonly property real textSize: settings.text_size !== undefined ? settings.text_size : 14.5

    // the text size's step nearest to a text_size: 90, 100, 110 or 125 %
    function zoomFor(size: real): real {
        let best = 1;
        for (const z of [0.9, 1, 1.1, 1.25])
            if (Math.abs(z * 14.5 - size) < Math.abs(best * 14.5 - size))
                best = z;
        return best;
    }

    // Settings, on a page ("" for the one shown last)
    function openSettings(page: string) {
        settingsPage.show(page);
    }

    // the setup wizard (`firstRun`: its way out is Skip for now or Quit)
    function openSetup(firstRun: bool) {
        setupPage.firstRun = firstRun;
        setupPage.show(false);
    }

    function openGlimmerSetup() {
        setupPage.firstRun = false;
        setupPage.show(true);
    }

    function closeSetup() {
        setupPage.visible = false;
        if (settingsPage.visible)
            settingsPage.forceActiveFocus(Qt.OtherFocusReason);
        else
            composer.focusInput();
    }

    function closeSettings() {
        if (!settingsPage.visible)
            return;
        settingsPage.visible = false;
        composer.focusInput();
    }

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
        a.code = code;
        a.chat = messages.chatId;
        // what its page saves is the artifact's own, the same for all its versions
        a.url = Backend.showArtifact(a.kind, a.title, a.source, a.chat, a.id || a.title, messages.temporary);
        artifact = a;
        lastArtifact = a;
        chatView.openRow = row;
        refreshVersions();
    }

    // The versions of the artifact in the pane, while its chat is the one in the window; which of
    // them it is goes by what it holds, as Try again and an edit write a version anew.
    function refreshVersions() {
        const a = artifact;
        if (a === null || !a.id || a.chat !== messages.chatId) {
            artVersions = [];
            artGone = false;
            return;
        }
        const all = JSON.parse(messages.artifactVersions(a.id, a.source)), same = all.filter(v => v.same);
        const now = same.find(v => v.row === a.row) || same[same.length - 1];
        if (now)
            now.shown = true;
        artGone = now === undefined;
        artVersions = all;
        chatView.openRow = now ? now.row : -1;
    }

    function newChat() {
        closeSettings();
        pendingMsg = -1;
        messages.newChat();
        composer.focusInput();
    }

    // A temporary chat (Ctrl+Shift+N): not saved, listed or searched until Save; leaving it drops
    // it and stops its reply.
    function newTempChat() {
        closeSettings();
        if (screen !== "chat")
            showScreen("chat");
        pendingMsg = -1;
        messages.newTempChat();
        composer.focusInput();
    }

    // Edit on a message sent before (or Up in an empty composer): its words and files go to the
    // composer, and sending them makes a new version of it.
    function editMessage(msg: int) {
        if (msg < 0 || messages.streaming)
            return;
        composer.edit(messages.beginEdit(msg));
    }

    // (another version, or another reply, is asked for: the edit isn't of what shows any more)
    function leaveEdit() {
        if (messages.editing >= 0)
            composer.cancelEdit();
    }

    // Attachment `index` of message `msg` (-1: of the composer's), large. `files`: that message's.
    function showFile(msg: int, index: int, files) {
        const f = files[index];
        if (f === undefined)
            return;
        const content = messages.attachmentContent(msg, index);
        if (f.kind === "image")
            pictureView.show(content);
        else
            textView.showFile(f.name, content);
    }

    // (for the test steps: which of the views over the window are open, and closing them)
    function openViews(): string {
        return [["picture", pictureView], ["text", textView], ["folder", folderMenu], ["meter", meterMenu], ["instructions", instructionsDialog]].filter(v => v[1].opened).map(v => v[0]).join(" ");
    }

    function closeViews() {
        for (const v of [pictureView, textView, folderMenu, meterMenu, instructionsDialog])
            v.close();
    }

    // The text size's next step up (1) or down (-1), or 100 % (0): Settings › General's steps.
    function stepText(by: int) {
        const steps = [0.9, 1, 1.1, 1.25];
        const at = steps.indexOf(zoomFor(textSize));
        const z = by === 0 ? 1 : steps[Math.max(0, Math.min(steps.length - 1, at + by))];
        Backend.setSetting("text_size", JSON.stringify(Math.round(14.5 * z * 1000) / 1000));
    }

    // Esc that nothing under the pointer or the cursor took: what is on its way stops, else the
    // edit ends, else the pane closes.
    function escaped(): bool {
        if (setupPage.visible || settingsPage.visible) {
            (setupPage.visible ? setupPage : settingsPage).back();
            return true;
        }
        if (screen === "code") {
            if (codeScreen.st.running)
                codeScreen.act("stop", {});
            else if (codeScreen.st.waits)
                codeScreen.act("unsend", {});
            else if (codeScreen.st.compacting)
                codeScreen.act("stop", {});
            else if (win.codePane)
                win.codePane = false;
            else
                return false;
            return true;
        }
        if (messages.streaming)
            messages.stop();
        else if (messages.editing >= 0)
            composer.cancelEdit();
        else if (artifact !== null)
            artifact = null;
        else
            return false;
        return true;
    }

    // Ctrl+Shift+C: the last reply, as its Copy gives it
    function copyLastReply() {
        const m = messages.lastReply();
        if (m < 0)
            return;
        Tools.copy(messages.copyText(m));
        toast.show(qsTr("Copied the last reply"));
    }

    // Opens a chat, and shows message `msg` of it (-1: its end), lit for a moment: the row of it
    // that has `words`, else its first.
    function openChat(id: string, msg: int, words: string) {
        closeSettings();
        pendingMsg = msg;
        pendingChat = id;
        pendingWords = words;
        if (id !== messages.chatId)
            messages.open(id);
        showPending();
        composer.focusInput();
    }

    // (the chat's rows may come after `open` returns: then the next reset shows it)
    function showPending() {
        if (pendingMsg < 0 || messages.chatId !== pendingChat)
            return;
        const first = messages.firstRow(pendingMsg);
        const next = messages.firstRow(pendingMsg + 1);
        pendingMsg = -1;
        if (first < 0)
            return;
        const hit = pendingWords === "" ? undefined : JSON.parse(messages.find(pendingWords)).find(r => r >= first && (next < 0 || r < next));
        const row = hit === undefined ? first : hit;
        chatView.jumpTo(row);
        chatView.findRow = row;
        unlight.restart();
    }

    function chatMenuAt(fromHeader: bool) {
        if (!chatMenu.prepare(messages.chatId, true))
            return;
        chatMenu.temporary = messages.temporary;
        chatMenu.hasMessages = messages.messages > 0;
        chatMenu.presets = settings.presets || [];
        chatMenu.fromList = false;
        if (fromHeader)
            chatMenu.openUnder(chatHeader.menuButton, true);
        else
            chatMenu.openAt(chatHeader, Theme.space16, chatHeader.height - Theme.space4);
    }

    function remember(msg: int) {
        rememberMsg = msg;
        rememberDialog.value = messages.draftFact(msg);
        rememberDialog.extraBusy = false;
        rememberDialog.caption = qsTr("Saved to your memory note and used in every chat and coding session. %1.").arg(Backend.memoryNote()) + (Backend.memory ? "" : " " + qsTr("Memory is off now: turn it on in the composer to use it."));
        rememberDialog.ask();
    }

    width: 1280
    height: 820
    // the smallest window grows with the text size, so it always has room for the same words
    minimumWidth: Math.round(760 * Theme.zoom)
    minimumHeight: Math.round(520 * Theme.zoom)
    visible: true
    title: messages.title !== "" ? messages.title + " — LocalLM" : "LocalLM"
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
    palette.link: Theme.link
    palette.disabled.button: Theme.bg2
    palette.disabled.buttonText: Theme.textFaint
    onArtifactChanged: if (artifact === null) {
        chatView.openRow = -1;
        paneWide = false;
    }
    onTextSizeChanged: Theme.zoom = zoomFor(textSize)
    // the theme to show: the settings', or with "system" the one for the desktop's dark or light
    readonly property string theme: Theme.asked(settings, settings.theme === "system" && Tools.desktopDark)
    onThemeChanged: showTheme()

    // the Rust side first (the terminal, an artifact's page), then every colour of the window; what
    // is on the screen already changes where it is
    function showTheme() {
        Backend.showTheme(theme);
        Theme.apply(theme);
    }

    Connections {
        function onLookChanged() {
            win.messages.setLook(Prose.look);
        }

        target: Prose
    }
    // a reply that ends while the window isn't in front may be told of (Settings › General)
    onActiveChanged: Backend.setWindowActive(active)
    // how much of the window the user sees: how often the model server and the card are looked at
    readonly property string seen: !visible || visibility === Window.Minimized || !Tools.exposed ? "hidden" : active ? "inUse" : "shown"
    onSeenChanged: {
        Backend.setWindowSeen(seen);
        Backend.log("qt: seen " + seen);
    }

    // Quitting asks while something LLM Panel started runs, or a reply is on its way (QuitPrompt):
    // `quitting` once it was asked.
    property bool quitting: false
    property bool drawn: false

    onClosing: close => {
        if (quitting)
            return;
        // what can keep running (the local model, the tools), a reply on its way
        const r = JSON.parse(Backend.running());
        // the coding agent's: its processes (rows from last time too), MCP servers, a task
        const c = JSON.parse(Code.quitInfo());
        const st = JSON.parse(Code.state || "{}");
        const ask = {
            processes: c.processes || [],
            servers: c.servers || [],
            task: st.running === true,
            taskTitle: st.title || "",
            taskProject: st.project || "",
            generating: r.generating === true,
            replyChat: r.replyChat || "",
            devices: r.devices || [],
            keeps: r.items || []
        };
        // MCP servers alone don't ask: they end with the agent, as they would anyway
        if (ask.processes.length === 0 && !ask.task && !ask.generating && ask.devices.length === 0 && ask.keeps.length === 0)
            return;
        close.accepted = false;
        quitPrompt.ask(ask);
    }

    // Words that name the button that starts the model, for the window as it is: with the sidebar
    // folded that button is in the rail's menu. Whatever shows the core's words goes through here.
    function placed(words: string): string {
        return sidebarFolded || narrow ? words.replace("press Start, under the chats", "click the dot at the left to start it") : words;
    }

    // whether an item is `of` or in it
    function inside(item, of): bool {
        for (let i = item; i; i = i.parent)
            if (i === of)
                return true;
        return false;
    }

    // Quits, stopping what runs first (`stopAll`) or leaving it.
    function quitNow(stopAll: bool) {
        if (stopAll)
            Backend.stopAllOnQuit();
        quitting = true;
        win.close();
    }

    // The Code screen opens its coding agent; leaving it lets the agent go once nothing runs.
    function showScreen(key: string) {
        if (key === screen) {
            if (settingsPage.visible)
                closeSettings();
            return;
        }
        if (settingsPage.visible)
            closeSettings();
        screen = key;
        if (key === "code") {
            Code.open();
            codeScreen.composer.focusInput();
        } else {
            Code.left();
            composer.focusInput();
        }
    }

    Component.onCompleted: {
        Theme.zoom = zoomFor(textSize);
        showTheme();
        messages.setLook(Prose.look);
        Tools.watchExposed(win);
        chats.reload();
        // installed apps: what an earlier run left half done is finished, and the list read
        Apps.refresh();
        const first = sidebar.chatList.firstChat();
        if (first >= 0)
            sidebar.chatList.select(first);
        composer.focusInput();
        if (Setup.firstRun)
            openSetup(true);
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
            findBar.hide();
            win.refreshVersions();
            Qt.callLater(win.showPending);
        }

        // (it can change after the rows do)
        function onChatIdChanged() {
            win.refreshVersions();
        }

        // a new version of the artifact in the pane, or one gone
        function onRowsInserted() {
            if (win.artifact !== null)
                win.refreshVersions();
        }

        function onRowsRemoved() {
            if (win.artifact !== null)
                win.refreshVersions();
        }

        // a message that wasn't sent comes back to the composer, and says why
        // (one that was an edit is that edit again: what was typed since waits)
        function onSendRejected(text, reason, edit) {
            if (edit)
                composer.edit(text);
            else
                composer.restore(text);
            if (reason !== "")
                toast.show(win.placed(reason), true);
        }

        function onFactSuggested(msg, fact) {
            if (msg !== win.rememberMsg)
                return;
            rememberDialog.extraBusy = false;
            if (fact !== "")
                rememberDialog.value = fact;
        }

        // (the status comes first)
        function onStatusChanged() {
            statusBar.failed = false;
        }

        function onReplyDone(error) {
            win.refreshVersions();
            statusBar.failed = error !== "";
        }

        target: win.messages
    }

    // the window has been drawn once: a message's time starts no sooner
    Connections {
        function onFrameSwapped() {
            win.drawn = true;
        }

        target: win
        enabled: !win.drawn
    }

    Connections {
        function onToast(text, error, stay) {
            toast.show(win.placed(text), error, stay);
        }

        // one local model has to stop for another, and someone is using it
        function onSwitchAsked(id, from, to, why) {
            switchDialog.model = id;
            switchDialog.title = qsTr("Stop %1?").arg(from);
            switchDialog.text = qsTr("%1 Both models don't fit on the graphics card, so %2 stops before %3 starts. What it's doing ends there.").arg(why).arg(from).arg(to);
            switchDialog.okText = qsTr("Stop it and switch");
            switchDialog.ask();
        }

        target: Backend
    }

    // a search result's message is lit for a moment
    Timer {
        id: unlight

        interval: 2000
        onTriggered: if (!findBar.visible)
            chatView.findRow = -1
    }

    Shortcut {
        sequence: "Ctrl+B"
        onActivated: win.sidebarFolded = !win.sidebarFolded
    }

    Shortcut {
        sequence: "Ctrl+N"
        onActivated: win.screen === "code" ? codeScreen.act("newSession", {}) : win.newChat()
    }

    Shortcut {
        sequence: "Ctrl+O"
        enabled: win.screen === "code"
        onActivated: codeScreen.openFolder()
    }

    Shortcut {
        sequence: "Ctrl+`"
        enabled: win.screen === "code"
        onActivated: {
            // shows the terminal, whatever tab the pane was on; on the terminal already, hides the pane
            if (!win.codePane || codePane.tab !== "terminal") {
                codePane.tab = "terminal";
                win.codePane = true;
            } else {
                // the terminal had the keyboard: it goes back to the message
                win.codePane = false;
                codeScreen.focusComposer();
            }
        }
    }

    Shortcut {
        sequence: "Ctrl+Shift+N"
        onActivated: win.newTempChat()
    }

    Shortcut {
        sequence: "Ctrl+Shift+C"
        enabled: win.screen === "chat" && !settingsPage.visible
        onActivated: win.copyLastReply()
    }

    // (with the keyboard in the artifact pane these are its page's)
    readonly property bool pageKeys: artifactPane.item !== null && artifactPane.item.zoomKeys

    Shortcut {
        sequences: ["Ctrl+=", "Ctrl++"]
        enabled: !win.pageKeys
        onActivated: win.stepText(1)
    }

    Shortcut {
        sequence: "Ctrl+-"
        enabled: !win.pageKeys
        onActivated: win.stepText(-1)
    }

    Shortcut {
        sequence: "Ctrl+0"
        enabled: !win.pageKeys
        onActivated: win.stepText(0)
    }

    // Plan mode, from anywhere on the Code screen but its pane (the terminal has its own keys there)
    Shortcut {
        sequence: "Shift+Tab"
        enabled: win.screen === "code" && !settingsPage.visible && !setupPage.visible && codeScreen.hasProject && !win.inside(win.activeFocusItem, codeDock)
        onActivated: codeScreen.act("planKey", {})
    }

    Shortcut {
        sequence: "Ctrl+K"
        onActivated: cmdPalette.show()
    }

    // in Settings, its search
    Shortcut {
        sequence: "Ctrl+F"
        onActivated: {
            if (settingsPage.visible)
                settingsPage.search.forceActiveFocus(Qt.ShortcutFocusReason);
            else if (win.messages.messages > 0)
                findBar.show();
        }
    }

    // a chat's row in the sidebar when it has the focus, else the chat in the window
    Shortcut {
        sequence: "F2"
        onActivated: {
            const it = win.activeFocusItem;
            if (it && it.isFolder === true)
                sidebar.chatList.renameFolder(it.title);
            else if (it && it.isFolder === false && it.chatId)
                sidebar.chatList.rename(it.chatId);
            else
                chatHeader.rename();
        }
    }

    Shortcut {
        sequence: "Ctrl+,"
        onActivated: settingsPage.visible ? win.closeSettings() : win.openSettings("")
    }

    Shortcut {
        sequence: "Ctrl+1"
        onActivated: win.showScreen("chat")
    }

    Shortcut {
        sequence: "Ctrl+L"
        onActivated: serverLog.opened ? serverLog.close() : serverLog.show()
    }

    Shortcut {
        sequence: "Ctrl+2"
        onActivated: win.showScreen("code")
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
        focus: true
        // keys nothing with the focus took
        Keys.onPressed: event => {
            if (event.key === Qt.Key_Escape)
                event.accepted = win.escaped();
            else if (win.screen === "code" && !settingsPage.visible && !setupPage.visible && event.modifiers === Qt.NoModifier)
                codeScreen.cardKey(event);
        }

        TitleBar {
            id: titleBar

            width: parent.width
            window: win
            title: win.screen === "code" ? (codeScreen.st.title || codeScreen.st.projectName || qsTr("Code")) : win.messages.title
            search: !setupPage.visible
            onSearchRequested: cmdPalette.show()
        }

        Sidebar {
            id: sidebar

            y: titleBar.height
            width: implicitWidth
            height: parent.height - y
            model: win.chats
            currentId: win.messages.chatId
            folded: win.sidebarFolded || win.narrow
            onNewChat: win.newChat()
            screen: win.screen
            codeState: codeScreen.st
            onScreenPicked: key => win.showScreen(key)
            onCodeAct: (name, args) => codeScreen.act(name, args)
            onCodeOpenFolder: codeScreen.openFolder()
            onSearchClicked: cmdPalette.show()
            settingsOpen: settingsPage.visible
            onSettingsClicked: page => settingsPage.visible && page === "" ? win.closeSettings() : win.openSettings(page)
            onToolsClicked: button => {
                toolsMenu.prepare();
                toolsMenu.openOver(button);
            }
            onLogClicked: serverLog.show()
            onFoldClicked: {
                if (win.narrow && !win.sidebarFolded)
                    toast.show(qsTr("The window is too narrow for the sidebar: widen it to bring the sidebar back."));
                else
                    win.sidebarFolded = !win.sidebarFolded;
            }
        }

        Connections {
            function onOpened(path) {
                win.closeSettings();
                win.pendingMsg = -1;
                win.messages.load(path);
                composer.focusInput();
            }

            function onMenuRequested(id, row, x, y) {
                if (!chatMenu.prepare(id, id === win.messages.chatId))
                    return;
                chatMenu.fromList = true;
                chatMenu.openAt(row, x, y);
            }

            function onFolderMenuRequested(folder, row, x, y) {
                folderMenu.folder = folder;
                folderMenu.openAt(row, x, y);
            }

            target: sidebar.chatList
        }

        // the setup wizard: at the first run, and from Settings › Setup wizard…; over everything
        // below the title bar
        SetupPage {
            id: setupPage

            objectName: "setup-page"
            y: titleBar.height
            z: 20
            width: parent.width
            height: parent.height - y
            onClosed: win.closeSetup()
            onQuitAsked: win.close()
            onRemoteAsked: {
                win.closeSetup();
                win.openSettings("model");
                settingsPage.modelSheet.editor.edit(-1);
                settingsPage.modelSheet.editor.setRemote(true);
            }
            onToast: (words, bad) => toast.show(words, bad)
        }

        Item {
            id: main

            x: sidebar.width
            y: titleBar.height
            width: parent.width - x
            height: parent.height - y

            Item {
                id: chatPane

                visible: width > 0 && !settingsPage.visible && win.screen === "chat"
                width: parent.width - dock.width
                height: parent.height - statusBar.height

                ChatHeader {
                    id: chatHeader

                    width: parent.width
                    title: win.messages.temporary ? qsTr("Temporary chat") : win.messages.title !== "" ? win.messages.title : qsTr("New chat")
                    // a saved chat: a new one has no menu and nothing to search
                    open: win.messages.messages > 0 && win.messages.chatId !== ""
                    hasMessages: win.messages.messages > 0
                    listed: open && !win.messages.temporary
                    temporary: win.messages.temporary
                    custom: win.messages.instructions.trim() !== ""
                    meterOpen: meterMenu.opened
                    onSaveRequested: win.messages.saveChat()
                    onInstructionsRequested: instructionsDialog.edit(win.messages.instructions)
                    onMeterClicked: meterMenu.openUnder(chatHeader.meterButton, true)
                    used: win.messages.chatTokens
                    total: Backend.contextTokens
                    totalText: Backend.contextSize
                    onSearchRequested: findBar.show()
                    onMenuRequested: win.chatMenuAt(true)
                    onTitleClicked: win.chatMenuAt(false)
                    onRenamed: title => win.chats.rename(win.messages.chatId, title)
                }

                ChatView {
                    id: chatView

                    y: chatHeader.height
                    width: parent.width
                    // (to the composer's place at the foot, also while it's still on its way there)
                    height: parent.height - composer.height - y
                    visible: win.messages.messages > 0 || win.messages.streaming
                    model: win.messages
                    onOpenArtifact: row => win.openArtifact(row)
                    onOpenArtifactCode: row => win.openArtifact(row, true)
                    onAction: (what, msg, extra) => {
                        switch (what) {
                        case "copy":
                            Tools.copy(win.messages.copyText(msg));
                            break;
                        case "remember":
                            win.remember(msg);
                            break;
                        case "retry":
                            chatView.follow = true;
                            win.leaveEdit();
                            win.messages.retry(msg);
                            break;
                        case "reply":
                            chatView.follow = true;
                            win.messages.reply();
                            break;
                        case "edit":
                            win.editMessage(msg);
                            break;
                        case "file":
                            win.showFile(msg, extra.index, extra.files);
                            break;
                        case "summary":
                            textView.showSummary(win.messages.summary(), win.messages.summaryText());
                            break;
                        case "branch":
                            win.leaveEdit();
                            win.messages.switchBranch(msg, extra);
                            break;
                        case "forget":
                            win.messages.forget(msg, extra);
                            break;
                        }
                    }
                }

                EmptyChat {
                    id: emptyChat

                    y: chatHeader.height
                    width: parent.width
                    height: parent.height - y
                    composerHeight: composer.height
                    boxWidth: composer.boxWidth
                    visible: !chatView.visible
                    line: {
                        if (!Backend.canSend)
                            return win.note;
                        const name = Backend.modelName !== "" ? Backend.modelName : qsTr("The model");
                        let s;
                        if (Backend.serverState === "ready")
                            s = Backend.contextSize !== "" ? qsTr("%1 is ready, with a %2 context.").arg(name).arg(Backend.contextSize) : qsTr("%1 is ready.").arg(name);
                        else if (Backend.serverState === "loading")
                            s = Backend.serverDetail !== "" ? qsTr("%1 is loading: %2.").arg(name).arg(Backend.serverDetail) : qsTr("%1 is loading.").arg(name);
                        else if (Backend.serverState === "stopping")
                            s = qsTr("%1 is stopping.").arg(name);
                        else
                            s = qsTr("%1 isn't running: sending a message starts it.").arg(name);
                        if (win.messages.temporary)
                            s = qsTr("A temporary chat: nothing is saved, listed or searched unless you press Save.") + " " + s;
                        return win.local ? s + " " + qsTr("It runs on this machine: nothing you write leaves it.") : s;
                    }
                    onPicked: words => {
                        composer.text = words;
                        composer.focusInput();
                    }
                }

                FindBar {
                    id: findBar

                    model: win.messages
                    view: chatView
                    x: parent.width - width - Theme.space16
                    y: chatHeader.height + Theme.space8
                    z: 4
                    onClosed: composer.focusInput()
                }

                Composer {
                    id: composer

                    // In a new chat it stands in the middle, under the greeting; the first message
                    // sends it to the foot (at once with the system's reduced motion on, or when
                    // another chat opens).
                    readonly property bool fresh: !chatView.visible
                    property bool sent: false
                    // where it left from, and how far it has come (0 to 1)
                    property real from: 0
                    property real way: 1

                    onFreshChanged: {
                        if (!fresh && sent && !win.calm)
                            settle.restart();
                        else
                            settle.stop();
                        sent = false;
                    }
                    y: Math.round(settle.running ? from + (parent.height - height - from) * way : fresh ? emptyChat.y + emptyChat.composerY : parent.height - height)
                    width: parent.width
                    model: win.messages
                    // with the model stopped and nothing here to start it, it sinks and says why
                    enabled: Backend.canSend
                    streaming: win.messages.streaming
                    enterSends: win.settings.enter_sends !== false
                    status: win.messages.status
                    placeholder: !Backend.canSend ? win.note : win.messages.compacting ? qsTr("Write the next message: it is sent after the compaction") : streaming ? qsTr("Write the next message: it is sent when this reply ends") : qsTr("Message %1").arg(Backend.modelShort)
                    thinkLevel: Backend.thinkLevel
                    memory: Backend.memory
                    artifacts: Backend.artifacts
                    onSend: text => {
                        composer.sent = fresh;
                        composer.from = y;
                        composer.clear();
                        chatView.follow = true;
                        win.messages.send(text);
                    }
                    onStop: win.messages.stop()
                    onEditLast: win.editMessage(win.messages.lastSent())
                    onFileClicked: index => win.showFile(-1, index, composer.files)
                    onAttachRequested: attachDialog.open()
                    onThinkMenuRequested: thinkMenu.openUnder(composer.thinkChip)
                    onMemoryClicked: Backend.setMemory(!Backend.memory)
                    onArtifactsClicked: Backend.setArtifacts(!Backend.artifacts)

                    NumberAnimation {
                        id: settle

                        target: composer
                        property: "way"
                        from: 0
                        to: 1
                        duration: Theme.durSlow
                        easing.type: Theme.easeMove
                    }
                }

                Binding {
                    target: composer.thinkChip
                    property: "open"
                    value: thinkMenu.opened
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
                visible: !settingsPage.visible && win.screen === "chat"

                Loader {
                    id: artifactPane

                    anchors.fill: parent
                    active: Backend.webengine && win.artifact !== null
                    visible: active
                    source: "ArtifactPane.qml"
                    onLoaded: {
                        item.artifact = Qt.binding(() => win.artifact);
                        item.versions = Qt.binding(() => win.artVersions);
                        item.gone = Qt.binding(() => win.artGone);
                        item.wide = Qt.binding(() => win.paneWide);
                        item.askable = Qt.binding(() => win.artifact !== null && !win.artGone && win.artifact.chat === win.messages.chatId);
                        item.sourceOf = row => {
                            const a = win.messages.artifact(row);
                            return a === "" ? "" : JSON.parse(a).source;
                        };
                        item.fixAsked.connect(words => {
                            // (the composer is behind a pane that has the whole width)
                            win.paneWide = false;
                            if (!composer.add(words))
                                toast.show(qsTr("The error report is in the composer when this edit ends."));
                        });
                        item.chatTitle = Qt.binding(() => win.messages.title);
                        item.closed.connect(() => {
                            win.lastArtifact = null;
                            win.artifact = null;
                        });
                        item.said.connect((words, bad) => toast.show(words, bad));
                        item.hideClicked.connect(() => win.artifact = null);
                        item.wideClicked.connect(() => win.paneWide = !win.paneWide);
                        item.versionPicked.connect(row => win.openArtifact(row, item.showCode));
                    }
                }
            }

            // the Code screen, and its docked pane
            CodeScreen {
                id: codeScreen

                objectName: "code-screen"
                visible: !settingsPage.visible && win.screen === "code"
                width: parent.width - codeDock.width
                height: parent.height - statusBar.height
                paneOpen: win.codePane
                onPaneToggled: win.codePane = !win.codePane
                // (a pane that is open already stays on its tab: Review's count is on it)
                onReviewReady: {
                    if (win.codePane)
                        return;
                    codePane.tab = "changes";
                    win.codePane = true;
                }
                // (the servers it has, whatever tab was open last; with none, what other apps have)
                onMcpRequested: {
                    settingsPage.mcp.tab = "installed";
                    win.openSettings("mcp");
                }
                onMemoryRequested: win.openSettings("memory")
                onModelsRequested: win.openSettings("model")
                onToast: (words, bad) => toast.show(words, bad)
            }

            Item {
                id: codeDock

                readonly property int room: main.width - Theme.dockWidth >= Math.round(400 * Theme.zoom) ? Theme.dockWidth : Math.max(Theme.dockMinWidth, Math.round(main.width / 2))

                x: main.width - width
                width: win.screen === "code" && win.codePane && codeScreen.hasProject ? (win.paneWide ? main.width : Math.min(room, main.width)) : 0
                height: parent.height - statusBar.height
                visible: !settingsPage.visible && width > 0

                CodePane {
                    id: codePane

                    objectName: "code-pane"
                    anchors.fill: parent
                    st: codeScreen.st
                    watch: running
                    procs: processes
                    onAct: (name, args) => codeScreen.act(name, args)
                    onCloseRequested: win.codePane = false
                    onWideRequested: win.paneWide = !win.paneWide
                }
            }

            SettingsPage {
                id: settingsPage

                width: parent.width
                height: parent.height - statusBar.height
                onClosed: win.closeSettings()
                onLogAsked: serverLog.show()
                onToast: (words, bad) => toast.show(words, bad)
                onSetupAsked: win.openSetup(false)
                onGlimmerAsked: win.openGlimmerSetup()
            }

            // over whichever screen shows: above the chat's composer, however tall what is typed has
            // made it, else near the foot
            Toast {
                id: toast

                seen: win.drawn && win.visibility !== Window.Minimized && !setupPage.visible
                readonly property Item over: chatPane.visible ? chatPane : codeScreen.visible ? codeScreen : settingsPage

                width: Math.min(implicitWidth, over.width - 2 * Theme.space12)
                x: over.x + Math.round((over.width - width) / 2)
                y: (chatPane.visible ? (composer.fresh ? chatPane.height - Theme.space6 : composer.y) : codeScreen.visible ? codeScreen.height - codeScreen.composer.height : settingsPage.height - Theme.space12) - height - Theme.space6
                z: 5
            }

            StatusBar {
                id: statusBar

                // on the Code screen: the model at work there, when it isn't Chat's
                readonly property var worker: {
                    const m = win.screen === "code" && !settingsPage.visible ? codeScreen.st.models : null;
                    return m && m.now && m.list[0].id !== m.now.id ? m.now : null;
                }

                y: parent.height - height
                width: parent.width
                showModel: sidebar.folded
                model: worker ? worker.name : Backend.modelName !== "" ? Backend.modelName : Backend.modelId
                server: !worker ? Backend.serverState : worker.off !== "" ? "stopped" : worker.ours ? Backend.sideState || "stopped" : "ready"
                streaming: win.messages.streaming
                // (what the composer says already isn't said twice)
                status: Backend.canSend || win.messages.status.toLowerCase() !== Backend.serverNote.toLowerCase() ? win.placed(win.messages.status) : ""
                speed: win.messages.streaming ? Backend.liveSpeed : win.messages.messages > 0 ? Backend.lastSpeed : ""
                thinkSecs: Backend.thinkSecs
                switches: composer.hiddenSwitches
                screen: settingsPage.visible ? "settings" : win.screen
                branch: codeScreen.st.branch || ""
                agentStopped: !!codeScreen.st.down && codeScreen.st.down.reason !== "notInstalled"
                compacting: win.screen === "code" ? codeScreen.summing : win.messages.compacting
                watch: running
                onRunningClicked: chip => {
                    runningPop.parent = chip;
                    chip.open = true;
                    runningPop.open();
                }
            }
        }
    }

    ChatMenu {
        id: chatMenu

        // opened from the sidebar (Rename happens in the row), else from the chat's header
        property bool fromList: false

        chats: win.chats
        onRenameRequested: id => {
            if (fromList && !sidebar.folded && win.chats.rowOf(id) >= 0)
                sidebar.chatList.rename(id);
            else if (id === win.messages.chatId)
                chatHeader.rename();
        }
        onDeleteRequested: (id, title) => {
            deleteDialog.chatId = id;
            deleteDialog.text = qsTr("“%1” and all its messages are deleted. This can't be undone.").arg(title);
            deleteDialog.ask();
        }
        onNewFolderRequested: id => {
            folderDialog.chatId = id;
            folderDialog.value = "";
            folderDialog.ask();
        }
        onTitleRequested: win.messages.genTitle()
        onExportRequested: title => exportDialog.open()
        onTempRequested: win.newTempChat()
        onSaveRequested: win.messages.saveChat()
        onInstructionsRequested: instructionsDialog.edit(win.messages.instructions)
        onPresetPicked: (name, prompt) => win.messages.setInstructions(prompt)
    }

    // the chat's own instructions (the chat's menu, the header's "instructions")
    InstructionsDialog {
        id: instructionsDialog

        objectName: "instructions-dialog"
        onSaved: text => win.messages.setInstructions(text)
    }

    // a folder's menu in the sidebar
    FolderMenu {
        id: folderMenu

        objectName: "folder-menu"
        onRenameRequested: folder => sidebar.chatList.renameFolder(folder)
        onDeleteRequested: folder => win.chats.deleteFolder(folder)
    }

    PictureView {
        id: pictureView

        objectName: "picture-view"
    }

    TextView {
        id: textView

        objectName: "text-view"
    }

    Connections {
        // a picture clicked on the Code screen
        function onPicture(src) {
            pictureView.show(src);
        }

        target: Code
    }

    // the context meter's menu: Compact
    PopupMenu {
        id: meterMenu

        objectName: "meter-menu"
        minWidth: Math.round(240 * Theme.zoom)

        Text {
            leftPadding: Theme.space8
            topPadding: Theme.space4
            bottomPadding: Theme.space4
            text: qsTr("Context · %1 of %2").arg(chatHeader.amount(win.messages.chatTokens)).arg(Backend.contextSize)
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.capitalization: Font.AllUppercase
            font.letterSpacing: Theme.capsTracking
            font.wordSpacing: Theme.monoWordSpacing
        }

        MenuRow {
            objectName: "compact-row"
            iconName: "layers"
            text: win.messages.compacting ? qsTr("Compacting…") : qsTr("Compact the chat")
            note: qsTr("summarise what came before")
            enabled: win.messages.messages > 0 && !win.messages.streaming && Backend.serverState === "ready"
            onClicked: {
                meterMenu.close();
                chatView.follow = true;
                win.messages.compact();
            }
        }
    }

    // Think: how hard the model thinks before it answers
    PopupMenu {
        id: thinkMenu

        minWidth: Math.round(220 * Theme.zoom)

        Text {
            leftPadding: Theme.space8
            topPadding: Theme.space4
            bottomPadding: Theme.space4
            text: qsTr("Thinking effort")
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.capitalization: Font.AllUppercase
            font.letterSpacing: Theme.capsTracking
            font.wordSpacing: Theme.monoWordSpacing
        }

        Repeater {
            model: [
                {
                    "level": "Off",
                    "name": qsTr("Off"),
                    "note": Backend.glimmer && !Backend.remote ? qsTr("nearly: thinks a word or two, unseen") : qsTr("answers at once"),
                    "bars": 0
                },
                {
                    "level": "Low",
                    "name": qsTr("Low"),
                    "note": "",
                    "bars": 1
                },
                {
                    "level": "High",
                    "name": qsTr("High"),
                    "note": qsTr("default"),
                    "bars": 3
                },
                {
                    "level": "Max",
                    "name": qsTr("Max"),
                    "note": qsTr("slowest"),
                    "bars": 4
                }
            ]

            MenuRow {
                id: level

                required property var modelData
                // the levels the model in use has
                readonly property var levels: {
                    for (const p of JSON.parse(Backend.profiles !== "" ? Backend.profiles : "[]"))
                        if (p.active)
                            return p.levels;
                    return null;
                }

                visible: !levels || levels.length === 0 || levels.indexOf(modelData.level.toLowerCase()) >= 0
                enabled: !levels || levels.length > 0
                text: modelData.name
                ticked: Backend.thinkLevel === modelData.level
                tickSpace: true
                onClicked: {
                    thinkMenu.close();
                    Backend.setThink(modelData.level);
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space8

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: level.modelData.note
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }

                    // four bars, as many lit as the effort is high
                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 2

                        Repeater {
                            model: 4

                            Rectangle {
                                required property int index

                                anchors.bottom: parent.bottom
                                width: 2
                                height: Math.round((4 + 2 * index) * Theme.zoom)
                                radius: 1
                                color: index < level.modelData.bars ? Theme.accent : Theme.bg5
                            }
                        }
                    }
                }
            }
        }
    }

    CommandPalette {
        id: cmdPalette

        chats: win.chats
        onChatPicked: (id, msg, query) => win.openChat(id, msg, query)
        onCommandPicked: key => {
            if (key.startsWith("theme:")) {
                Backend.setSetting("theme", JSON.stringify(key.slice(6)));
                return;
            }
            switch (key) {
            case "new":
                win.newChat();
                break;
            case "find":
                if (win.messages.messages > 0)
                    findBar.show();
                break;
            case "sidebar":
                win.sidebarFolded = !win.sidebarFolded;
                break;
            case "temp":
                win.newTempChat();
                break;
            case "mcp":
                win.openSettings("mcp");
                break;
            case "settings":
                win.openSettings("");
                break;
            }
        }
    }

    ServerLog {
        id: serverLog
    }

    AskDialog {
        id: rememberDialog

        title: qsTr("Remember this")
        iconName: "bookmark-plus"
        asks: true
        selects: false
        okText: qsTr("Remember")
        extraText: qsTr("Make it one line")
        extraIcon: "wand-sparkles"
        onExtra: {
            extraBusy = true;
            win.messages.suggestFact(win.rememberMsg);
        }
        onAccepted: value => win.messages.remember(win.rememberMsg, value)
    }

    AskDialog {
        id: switchDialog

        property string model

        objectName: "switch-dialog"
        iconName: "cpu"
        cancelText: qsTr("Keep it running")
        danger: true
        onAccepted: Backend.switchModel(model)
    }

    AskDialog {
        id: deleteDialog

        property string chatId

        title: qsTr("Delete this chat?")
        iconName: "trash-2"
        okText: qsTr("Delete")
        cancelText: qsTr("Keep it")
        danger: true
        onAccepted: {
            const open = chatId === win.messages.chatId;
            win.chats.remove(chatId);
            if (open)
                win.newChat();
        }
    }

    AskDialog {
        id: folderDialog

        property string chatId

        title: qsTr("New folder")
        iconName: "folder"
        asks: true
        placeholder: qsTr("The folder's name")
        okText: qsTr("Move it there")
        onAccepted: value => win.chats.moveToFolder(chatId, value)
    }

    ToolsMenu {
        id: toolsMenu

        onFolderAsked: tool => {
            toolFolder.tool = tool;
            toolFolder.open();
        }
    }

    // Tools, Open folder…: the project to open the tool in
    FolderDialog {
        id: toolFolder

        property string tool: ""

        title: qsTr("Open a project")
        onAccepted: Backend.openTool(tool, decodeURIComponent(selectedFolder.toString().replace(/^file:\/\//, "")))
    }

    // what the coding agent started, for the Running tab, the status bar's item and quitting
    ProcessListModel {
        id: processes
    }

    RunningWatch {
        id: running

        model: processes
    }

    RunningPopover {
        id: runningPop

        watch: running
        onClosed: if (parent && parent.open !== undefined)
            parent.open = false
        onStopRequested: key => processes.stop(key)
        onStopAllRequested: processes.stopAll()
        onDismissRequested: key => processes.dismiss(key)
        onOpenRequested: url => Backend.openLink(url)
    }

    QuitPrompt {
        id: quitPrompt

        // (on its own clock: the Running list's stands still when only the terminal has something running)
        // either way the coding agent stops at exit (main.rs, code::shutdown) with what it started;
        // "stop" also stops the model server and the tools (Backend.stopAllOnQuit)
        onAnswered: choice => {
            if (choice !== "cancel")
                win.quitNow(choice === "stop");
        }
    }

    FileDialog {
        id: attachDialog

        title: qsTr("Attach files or pictures")
        fileMode: FileDialog.OpenFiles
        onAccepted: win.messages.attach(Array.from(selectedFiles).map(u => u.toString()).join("\n"))
    }

    FileDialog {
        id: exportDialog

        title: qsTr("Export the chat as Markdown")
        fileMode: FileDialog.SaveFile
        nameFilters: [qsTr("Markdown (*.md)")]
        // (the dialog has asked about a file that is there already, but not about one whose name
        // gets its ending here)
        onAccepted: {
            const file = selectedFile.toString();
            const whole = /\.[^\/.]+$/.test(file);
            win.messages.exportChat(whole ? file : file + ".md", whole);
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
        commandPalette: cmdPalette
        findBar: findBar
        chatMenu: chatMenu
        thinkMenu: thinkMenu
        rememberDialog: rememberDialog
        switchDialog: switchDialog
        chatHeader: chatHeader
        sidebar: sidebar
        serverLog: serverLog
        settingsPage: settingsPage
        setupPage: setupPage
        toolsMenu: toolsMenu
        quitPrompt: quitPrompt
        codePane: codePane
        running: running
        runningPop: runningPop
        statusBar: statusBar
        z: 70
    }
}
