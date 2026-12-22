import QtQuick
import QtQuick.Controls.Basic
import QtWebEngine
import LlmPanel

// An installed app's window (`llm-panel-qt --app <id>`, CLAUDE.md "Artifact apps"): AppFrame (its
// title bar, menu, banners, About and Remove) around the artifact's page. The page has the
// artifact pane's guards, with a profile of the app's own: what it saves stays in the app's folder
// (`ArtifactWeb.storagePath`), nothing loads unless the profile is exactly that. Internet access is
// the app's switch (AppHost): off, no network at all; on, the public internet only.
ApplicationWindow {
    id: win

    width: Math.round(960 * Theme.zoom)
    height: Math.round(720 * Theme.zoom)
    minimumWidth: Math.round(360 * Theme.zoom)
    minimumHeight: Math.round(240 * Theme.zoom)
    visible: true
    title: AppHost.name
    color: Theme.bg1
    flags: Qt.Window | Qt.FramelessWindowHint

    // a link the page asked to open (it opens only from the banner's button)
    property string link: ""
    property bool frameGone: false
    // the profile keeps the app's data in its folder and nowhere else, cookies and cache in memory
    readonly property bool safe: ArtifactWeb.appMode && ArtifactWeb.appProfileSafe && ArtifactWeb.profile !== null
    readonly property string unsafe: safe ? "" : qsTr("This app can't be shown: its web profile isn't kept in its own folder.")
    property string problem: unsafe
    // what a click in the page couldn't do, and why
    property string note: ""
    // pictures, fonts or sounds the offline app may not load
    property bool absent: false
    // the window closes for Remove or Restart now: nothing more to ask
    property bool leaving: false

    // the main window's theme, as the settings had it when this window came to the front last
    onActiveChanged: if (active)
        showTheme()
    Component.onCompleted: showTheme()

    // asked only while the theme goes with it
    property bool follows: false
    readonly property bool desktopDark: follows && Tools.desktopDark
    onDesktopDarkChanged: showTheme()

    function showTheme() {
        const s = JSON.parse(AppHost.themeSettings());
        follows = s.theme === "system";
        const to = Theme.asked(s, follows && Tools.desktopDark);
        if (to === Theme.key)
            return;
        const page = AppHost.showTheme(to);
        Theme.apply(to);
        web.runJavaScript("window.lpTheme && lpTheme(" + page + ")");
    }

    function reload() {
        frameGone = false;
        link = "";
        note = "";
        absent = false;
        problem = unsafe;
        AppHost.dismissProblem();
        pageZoom.reset();
        pageAsks.leave(() => web.reload());
    }

    function leave(how) {
        leaving = true;
        if (how === "remove")
            AppHost.removeApp();
        else if (how === "restart")
            AppHost.restart();
        win.close();
    }

    Shortcut {
        sequences: ["Ctrl+R", "F5"]
        onActivated: win.reload()
    }

    Connections {
        target: AppHost

        function onReloadAsked() {
            win.reload();
        }

        function onCloseAsked() {
            win.leaving = true;
            win.close();
        }
    }

    // Settings may change the switch (or the name, the desktop) while the window is open
    Timer {
        interval: 1000
        running: true
        repeat: true
        onTriggered: AppHost.poll()
    }

    AppFrame {
        id: frame

        anchors.fill: parent
        window: win
        name: AppHost.name
        kindWord: AppHost.kindWord
        version: AppHost.version
        chatTitle: AppHost.chatTitle
        installedOn: AppHost.installedOn
        folder: AppHost.folder
        savedSize: AppHost.savedSize
        onDesktop: AppHost.onDesktop
        windows: AppHost.windows
        internet: AppHost.internet
        online: AppHost.online
        link: win.link
        note: win.note
        stuck: pageAsks.stuck
        newVersion: AppHost.newVersion
        blocked: AppHost.blocked
        blockedLocal: AppHost.blockedLocal
        onReload: win.reload()
        onOpenLink: url => {
            AppHost.openLink(url);
            win.link = "";
        }
        onDismissLink: win.link = ""
        onDismissNote: win.note = ""
        onStopPage: {
            pageAsks.end();
            win.problem = qsTr("The page was stopped: it didn't answer any more. Reload starts it over.");
        }
        absent: win.absent && !AppHost.internet
        onDismissAbsent: win.absent = false
        onDismissProblem: AppHost.dismissProblem()
        onRemoveApp: win.leave("remove")
        onShowFolder: AppHost.showFolder()
        onSetInternet: on => AppHost.setInternet(on)
        onRestart: win.leave("restart")

        page: WebEngineView {
            id: web

            objectName: "appWeb"
            anchors.fill: parent
            profile: ArtifactWeb.profile
            backgroundColor: Theme.bg1
            url: win.safe ? AppHost.url : "about:blank"

            settings.javascriptCanOpenWindows: false
            settings.javascriptCanAccessClipboard: false
            settings.javascriptCanPaste: false
            settings.allowWindowActivationFromJavaScript: false
            settings.localContentCanAccessRemoteUrls: false
            settings.localContentCanAccessFileUrls: false
            settings.allowRunningInsecureContent: false
            settings.allowGeolocationOnInsecureOrigins: false
            settings.pluginsEnabled: false
            settings.pdfViewerEnabled: false
            settings.autoLoadIconsForPage: false
            settings.touchIconsEnabled: false
            settings.dnsPrefetchEnabled: false
            settings.hyperlinkAuditingEnabled: false
            settings.navigateOnDropEnabled: false
            settings.screenCaptureEnabled: false
            settings.focusOnNavigationEnabled: false
            // off, so the policy set before Qt starts counts (no UDP but through the proxy)
            settings.webRTCPublicInterfacesOnly: false
            settings.playbackRequiresUserGesture: true

            // only the page around the artifact and its frame; a link goes nowhere by itself
            onNavigationRequested: request => {
                const allowed = AppHost.urlAllowed(request.url.toString());
                if (AppHost.testing)
                    AppHost.log("app navigation " + request.url + " main=" + request.isMainFrame + (allowed ? " allowed" : " rejected"));
                if (!allowed)
                    request.reject();
            }
            onNewWindowRequested: request => {}
            onPermissionRequested: permission => permission.deny()
            onContextMenuRequested: request => request.accepted = true
            onJavaScriptDialogRequested: request => pageAsks.dialog(request)
            onFileDialogRequested: request => pageAsks.file(request)
            onAuthenticationDialogRequested: request => {
                request.accepted = true;
                request.dialogReject();
            }
            onFullScreenRequested: request => pageAsks.fullScreen(request)
            onRegisterProtocolHandlerRequested: request => request.reject()
            onDesktopMediaRequested: request => request.cancel()
            onWebAuthUxRequested: request => request.cancel()
            onSelectClientCertificate: selection => selection.selectNone()
            onCertificateError: error => error.rejectCertificate()
            onRenderProcessTerminated: (status, code) => {
                if (!pageAsks.ended())
                    win.problem = qsTr("The app's page stopped (%1). Reload starts it over.").arg(code);
            }
            onLoadingChanged: info => {
                if (AppHost.testing && info.status === WebEngineView.LoadSucceededStatus)
                    AppHost.log("app: loaded " + info.url);
            }

            // what the page around the artifact reports (errors, blocked loads, link clicks), from
            // that page only and for showing only
            onJavaScriptConsoleMessage: (level, message, line, source) => {
                // (under test the artifact's own lines too: the checks' pages report through them)
                if (AppHost.testing && source.startsWith("lpart://localhost/"))
                    AppHost.log("app page: " + message);
                if (!source.startsWith("llmpanel://localhost/show/") || !message.startsWith("lp:"))
                    return;
                let m = null;
                try {
                    m = JSON.parse(message.slice(3));
                } catch (e) {
                    return;
                }
                if (AppHost.testing)
                    AppHost.log("app " + message.slice(3, 1000));
                if (pageAsks.message(m) || pageZoom.message(m))
                    return;
                if (m.t === "start")
                    pageAsks.loading = true;
                else if (m.t === "loaded")
                    pageAsks.loading = false;
                else if (m.t === "missing")
                    win.note = qsTr("“%1” isn't here: the app is one page.").arg(m.uri);
                else if (m.t === "form")
                    win.note = qsTr("The form's answers went nowhere: the app has no code that takes them.");
                else if (m.t === "link")
                    win.link = String(m.url);
                else if (m.t === "blocked" && m.soft && !AppHost.online)
                    win.absent = true;
                else if (m.t === "blocked")
                    AppHost.pageBlocked(String(m.uri));
                else if (m.t === "left") {
                    win.frameGone = true;
                    AppHost.pageBlocked(String(m.uri));
                }
            }
        }
    }

    PageAsks {
        id: pageAsks

        web: web
        home: frame.pageHome
        window: win
        pageName: AppHost.name
        testing: AppHost.testing
        onSaid: (words, bad) => win.note = words
        onLogged: line => AppHost.log("app: " + line)
    }

    PageZoom {
        id: pageZoom

        parent: frame.pageHome
        web: web
        kind: AppHost.kind
        visible: win.problem === "" && !pageAsks.wholeScreen
        keys: true
        onExportAsked: pageAsks.unwanted = 0
    }

    // why nothing is shown, over where the page would be
    Text {
        visible: win.problem !== ""
        anchors.centerIn: parent
        width: Math.min(parent.width - 2 * Theme.space32, Math.round(420 * Theme.zoom))
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        text: win.problem
        color: Theme.bad
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
    }

    // Test only: steps from stdin (`AppHost.listen`), each logged.
    //   wait:MS  shot:PATH  menu  menuclose  about  aboutclose  internet:1|0  removeask  remove
    //   restart  reload  state  rect:TEXT  storage (where the profile keeps things)  quit
    Item {
        id: steps

        property var queue: []

        function log(s) {
            AppHost.log("app: " + s);
        }

        // every button named `text` that is on screen, in the order they are drawn
        function buttons(item, text, out) {
            if (!item || !item.visible)
                return out;
            if (item.text === text && typeof item.clicked === "function" && item.width > 0)
                out.push(item);
            for (let i = 0; i < item.children.length; i++)
                buttons(item.children[i], text, out);
            return out;
        }

        function rect(item) {
            if (!item || !item.visible)
                return "none";
            const p = item.mapToItem(null, 0, 0);
            return Math.round(p.x) + "," + Math.round(p.y) + "," + Math.round(item.width) + "," + Math.round(item.height);
        }

        function next() {
            if (queue.length === 0)
                return;
            const s = queue.shift();
            const i = s.indexOf(":");
            const cmd = i < 0 ? s : s.slice(0, i);
            const arg = i < 0 ? "" : s.slice(i + 1);
            let wait = 1;
            switch (cmd) {
            case "wait":
                wait = parseInt(arg);
                break;
            case "log":
                log(arg);
                break;
            case "shot":
                log("shot " + arg + " " + Tools.grab(win, arg));
                break;
            case "menu":
                frame.menu.open();
                break;
            case "menuclose":
                frame.menu.close();
                break;
            case "about":
                frame.aboutDialog.open();
                break;
            case "aboutclose":
                frame.aboutDialog.close();
                break;
            case "internet":
                AppHost.setInternet(arg === "1");
                break;
            case "removeask":
                frame.removeDialog.open();
                break;
            case "remove":
                log("removing");
                win.leave("remove");
                return;
            case "restart":
                log("restarting");
                win.leave("restart");
                return;
            case "reload":
                win.reload();
                break;
            case "state":
                log("state name=" + AppHost.name + " id=" + AppHost.appId + " internet=" + AppHost.internet + " online=" + AppHost.online + " blocked=" + AppHost.blocked + " local=" + AppHost.blockedLocal + " restartBanner=" + frame.restartToApply + " link=" + win.link + " title=" + win.title + " saved=" + AppHost.savedSize + " version=" + AppHost.version + " newVersion=" + AppHost.newVersion + " stuck=" + pageAsks.stuck + " problem=" + win.problem + " note=" + win.note + " absent=" + frame.absent);
                break;
            case "zoom":
                if (arg.startsWith("png") || arg === "svg")
                    pageZoom.exportAs(arg);
                else if (arg !== "")
                    pageZoom.go(arg);
                log("zoom " + pageZoom.percent + " " + pageZoom.mode + " drawing=" + pageZoom.drawing + " usable=" + pageZoom.usable);
                break;
            case "pagesave":
                pageAsks.saveFile(arg);
                break;
            case "pagefile":
                pageAsks.answerFile(arg === "" ? [] : [arg]);
                break;
            case "storage":
                log("storage path=" + ArtifactWeb.storagePath + " profile=" + (ArtifactWeb.profile ? ArtifactWeb.profile.persistentStoragePath : "none") + " offTheRecord=" + (ArtifactWeb.profile ? ArtifactWeb.profile.offTheRecord : "-") + " safe=" + win.safe);
                break;
            case "rect":
                {
                    const found = buttons(Overlay.overlay, arg, buttons(win.contentItem, arg, []));
                    log("rect " + rect(found[0]) + " of " + found.length);
                    break;
                }
            case "quit":
                log("quit");
                win.leaving = true;
                win.close();
                return;
            default:
                log("unknown step " + s);
            }
            timer.interval = Math.max(1, wait);
            timer.start();
        }

        Timer {
            id: timer

            onTriggered: steps.next()
        }

        Connections {
            target: AppHost

            function onStep(line) {
                steps.queue.push(line);
                if (!timer.running)
                    steps.next();
            }
        }

        Component.onCompleted: if (AppHost.testing) {
            AppHost.listen();
            Qt.callLater(() => steps.log("first-frame"));
        }
    }
}
