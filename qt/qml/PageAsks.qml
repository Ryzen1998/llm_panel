import QtCore
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import QtWebEngine
import LlmPanel

// What an artifact's page asks its window for, the same in the pane and in an installed app's window
// (feature `webengine`): alert, confirm and prompt in LocalLM's own dialog; words to copy; a file to
// save, which is written only where the user says; a file to open, of which the page gets only the
// one picked; the whole screen, always under a bar of ours and always left with Esc. And a page that
// stopped answering (an endless loop) is ended before another takes its place.
//
// Every word of a page's is shown as plain text.
Item {
    id: asks

    required property WebEngineView web
    // the item the view is in while it doesn't fill the screen
    required property Item home
    required property Window window
    property string pageName
    property bool testing: false
    // it hasn't answered for a while
    property bool stuck: false
    readonly property bool wholeScreen: cover.visible

    signal said(string words, bool bad)
    signal logged(string line)

    // ---- a page starts, or goes

    // dialogs since the page started, and whether the user wants no more of them
    property int talked: 0
    property bool hushed: false
    // files it offered that the user didn't want
    property int unwanted: 0
    property bool loading: false

    // Nothing of the page before is left waiting: called as another starts.
    function reset() {
        talked = 0;
        hushed = false;
        unwanted = 0;
        stuck = false;
        talk.close();
        openDialog.close();
        answerFile([]);
        saveDialog.close();
        dropFile();
        leaveScreen();
    }

    property var next: null

    // Runs `then` once the page on show can be left: at once, or if it doesn't answer (its process
    // is busy in a loop, and would show the next page never) once that process has ended.
    function leave(then) {
        reset();
        // (a page that waits on a dialog answers when it closes)
        if (web.renderProcessPid <= 0) {
            then();
            return;
        }
        next = then;
        ping.ask();
    }

    function go() {
        const then = next;
        next = null;
        if (then !== null)
            then();
    }

    function end() {
        if (testing)
            logged("ended the page");
        stuck = false;
        ending.restart();
        if (!ArtifactWeb.endPage(web.renderProcessPid)) {
            ending.stop();
            go();
        }
    }

    // The page's process ended; whether that was asked for here.
    function ended(): bool {
        leaveScreen();
        const ours = ending.running;
        ending.stop();
        Qt.callLater(go);
        return ours;
    }

    Timer {
        id: ending

        interval: 1500
        onTriggered: asks.go()
    }

    // whether the page answers: a word to it that a busy one leaves unread
    Timer {
        id: ping

        property int turn: 0

        function ask() {
            const mine = ++turn;
            restart();
            asks.web.runJavaScript("1", () => {
                if (mine !== ping.turn)
                    return;
                ping.stop();
                asks.go();
            });
        }

        interval: 800
        onTriggered: {
            turn++;
            asks.end();
        }
    }

    // While the user is at it the page is asked now and then (nothing runs otherwise), and once while
    // it loads: it is stuck when it doesn't answer for five seconds.
    function look() {
        if (silent.running || recent.running || !web.visible || web.renderProcessPid <= 0 || talk.opened)
            return;
        silent.start();
        recent.start();
        web.runJavaScript("1", () => {
            silent.stop();
            asks.stuck = false;
        });
    }

    onLoadingChanged: if (loading)
        look()

    Timer {
        id: silent

        interval: 5000
        onTriggered: asks.stuck = !talk.opened
    }

    Timer {
        id: recent

        interval: 3000
    }

    // ---- alert, confirm, prompt

    function dialog(request) {
        request.accepted = true;
        if (request.type === JavaScriptDialogRequest.DialogTypeBeforeUnload) {
            request.dialogAccept();
            return;
        }
        if (hushed) {
            request.dialogReject();
            return;
        }
        talked++;
        talk.request = request;
        talk.alert = request.type === JavaScriptDialogRequest.DialogTypeAlert;
        talk.asks = request.type === JavaScriptDialogRequest.DialogTypePrompt;
        // (a page can send a book)
        const words = String(request.message);
        talk.text = words.length > 1200 ? words.slice(0, 1200) + "…" : words;
        talk.value = request.defaultText;
        talk.ask();
    }

    AskDialog {
        id: talk

        property var request: null
        property bool alert: true

        title: qsTr("“%1” says").arg(asks.pageName)
        iconName: "app-window"
        plain: true
        blankOk: true
        cancels: !alert
        maxTextHeight: Math.round(asks.window.height / 2)
        extraText: asks.talked > 2 ? qsTr("No more of these") : ""
        onExtra: {
            asks.hushed = true;
            close();
        }
        onAccepted: value => {
            const r = request;
            request = null;
            if (r)
                r.dialogAccept(alert ? "" : value);
        }
        onClosed: Qt.callLater(() => {
            const r = request;
            if (opened || !r)
                return;
            request = null;
            r.dialogReject();
        })
    }

    // ---- words from the page around the artifact (it lets them through only after a click in the page)

    function message(m): bool {
        if (m.t === "copy")
            Tools.copy(String(m.text));
        else if (m.t === "save")
            offerFile(String(m.name));
        else if (m.t === "nosave")
            said(qsTr("The file is too large for a page here to save."), true);
        else
            return false;
        return true;
    }

    // ---- a file the page made

    property string offered

    function offerFile(name) {
        if (unwanted > 1 || offered !== "") {
            if (offered === "")
                ArtifactWeb.dropFile();
            return;
        }
        offered = ArtifactWeb.fileName(name);
        if (testing) {
            logged("page saves " + offered);
            return;
        }
        saveDialog.selectedFile = saveDialog.currentFolder + "/" + encodeURIComponent(offered);
        saveDialog.open();
    }

    function dropFile() {
        offered = "";
        ArtifactWeb.dropFile();
    }

    function saveFile(path: string) {
        if (offered === "")
            return;
        if (path === "") {
            unwanted++;
            dropFile();
            return;
        }
        const why = ArtifactWeb.saveFile(path);
        offered = "";
        said(why === "" ? qsTr("Saved %1").arg(ArtifactWeb.shortPath(path)) : why, why !== "");
    }

    FileDialog {
        id: saveDialog

        title: qsTr("Save the file “%1” made").arg(asks.pageName)
        fileMode: FileDialog.SaveFile
        currentFolder: StandardPaths.writableLocation(StandardPaths.DownloadLocation)
        onAccepted: asks.saveFile(selectedFile.toString())
        onRejected: asks.saveFile("")
    }

    // ---- a file for the page

    property var fileRequest: null

    function file(request) {
        request.accepted = true;
        const many = request.mode === FileDialogRequest.FileModeOpenMultiple;
        if (fileRequest !== null || !(many || request.mode === FileDialogRequest.FileModeOpen)) {
            request.dialogReject();
            return;
        }
        fileRequest = request;
        const kinds = ArtifactWeb.patterns(request.acceptedMimeTypes);
        openDialog.nameFilters = kinds !== "" ? [qsTr("What the page takes (%1)").arg(kinds), qsTr("All files (*)")] : [qsTr("All files (*)")];
        openDialog.fileMode = many ? FileDialog.OpenFiles : FileDialog.OpenFile;
        if (testing)
            logged("page opens a file " + kinds);
        else
            openDialog.open();
    }

    function answerFile(files) {
        const r = fileRequest;
        fileRequest = null;
        if (r === null)
            return;
        if (files.length > 0)
            // (the dialog gives addresses, the page's engine takes paths)
            r.dialogAccept(Array.from(files).map(f => ArtifactWeb.localPath(f.toString())));
        else
            r.dialogReject();
    }

    FileDialog {
        id: openDialog

        title: qsTr("Open a file in “%1”").arg(asks.pageName)
        onAccepted: asks.answerFile(selectedFiles)
        onRejected: asks.answerFile([])
    }

    // ---- the whole screen

    property bool wasMaximized: false

    function fullScreen(request) {
        request.accept();
        if (request.toggleOn) {
            wasMaximized = window.visibility === Window.Maximized;
            cover.visible = true;
            // Esc before anything else sees it, the page included
            ArtifactWeb.takesEsc = true;
            web.parent = stage;
            window.showFullScreen();
            web.forceActiveFocus();
        } else {
            putBack();
        }
        if (testing)
            logged("whole screen " + request.toggleOn);
    }

    function putBack() {
        if (!cover.visible)
            return;
        cover.visible = false;
        ArtifactWeb.takesEsc = false;
        web.parent = home;
        if (wasMaximized)
            window.showMaximized();
        else
            window.showNormal();
    }

    function leaveScreen() {
        if (!cover.visible)
            return;
        // the page is told, and what it says to that changes nothing
        web.triggerWebAction(WebEngineView.ExitFullScreen);
        putBack();
    }

    Connections {
        target: ArtifactWeb

        function onUsed() {
            asks.look();
        }

        function onEsc() {
            asks.leaveScreen();
        }
    }

    Rectangle {
        id: cover

        parent: asks.window.contentItem
        anchors.fill: parent
        z: 1000
        visible: false
        color: Theme.bg0

        // ours, over the page and never under it: it can't pass for the app, or for the desktop
        Rectangle {
            id: strip

            width: parent.width
            height: Theme.barHeight
            color: Theme.bg0

            Icon {
                id: stripIcon

                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                name: "app-window"
                size: Theme.iconSm
            }

            Text {
                anchors.left: stripIcon.right
                anchors.leftMargin: Theme.space8
                anchors.right: back.left
                anchors.rightMargin: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("“%1”, a page in LocalLM. Esc leaves the full screen.").arg(asks.pageName)
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Theme.textDim
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            PushButton {
                id: back

                anchors.right: parent.right
                anchors.rightMargin: Theme.space10
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                text: qsTr("Leave")
                onClicked: asks.leaveScreen()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Item {
            id: stage

            anchors.fill: parent
            anchors.topMargin: strip.height
        }
    }
}
