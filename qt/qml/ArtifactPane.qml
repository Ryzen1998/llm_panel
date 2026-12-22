import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import QtWebEngine
import LlmPanel
import "AppText.js" as AppText

// An artifact beside the chat (feature `webengine`), with the viewer's isolation (CLAUDE.md,
// "Artifacts (Chat)"): its page comes from memory on LLM Panel's own schemes, the profile keeps
// nothing and downloads nothing, the page can't navigate, open windows, ask for permissions or
// reach the app (no web channel). A link it asks to open is shown under the bar and opens only
// from the user's click on "Open in browser" there, as in the viewer. Code shows the source. An
// artifact the chat has more than one version of has a picker ("v1 of 2"), and an earlier one says
// so under the bar, with the way to the latest; its Code shows what changed between two of them too.
// What went wrong in the page can be put into the composer ("Ask for a fix").
Rectangle {
    id: pane

    // {kind, title, source, state, id, version, versions, row, url, code, block}; `code` opens it on
    // its source, `block`: a code block of a reply opened as one
    property var artifact: null
    // the versions of this artifact in the chat, [{row, version, done, shown}] (the window keeps it
    // current), and whether none of them is the one here (its reply was written again)
    property var versions: []
    property bool gone: false
    readonly property var current: versions.find(v => v.shown)
    readonly property bool hasVersions: current !== undefined && versions.length > 1
    readonly property var latest: versions.length > 0 ? versions[versions.length - 1] : undefined
    readonly property bool older: current !== undefined && latest !== undefined && current.version < latest.version
    // set once the artifact tried to send its frame elsewhere: an error page stands in its place,
    // and that page's load mustn't clear the problem that says why
    property bool frameGone: false
    property bool showCode: false
    // the last link the page asked to open; opened only from the button below
    property string link: ""
    property string problem: ""
    // the problem as the chat's model is told of it ("Ask for a fix"), or null: {what, words, where}
    property var fault: null
    // pictures, fonts and sounds from the internet that stay out, [{soft, uri}]: the page works
    // without them, so it's said quietly, and only while nothing is wrong
    property var absent: []
    readonly property string absentWords: {
        const of = soft => absent.filter(a => a.soft === soft).length;
        const pictures = of("picture"), sounds = of("sound");
        if (absent.length === 0)
            return "";
        if (pictures > 0 && sounds === 0)
            return pictures === 1 ? qsTr("A picture on this page is on the internet, which artifacts can't reach, so its place stays empty.") : qsTr("%1 pictures on this page are on the internet, which artifacts can't reach, so their places stay empty.").arg(pictures);
        if (pictures === 0 && sounds === 0)
            return qsTr("This page wants a font from the internet, which artifacts can't reach. It uses another one.");
        return qsTr("Pictures, sounds or videos on this page are on the internet, which artifacts can't reach. It runs without them.");
    }
    // the chat on show is the artifact's, and it still has this version
    property bool askable: false
    // the source in a row of the chat (the window gives it), for what changed between versions
    property var sourceOf: row => ""
    // the keyboard is in the pane, over its page: the page's size goes by the keys then
    readonly property bool zoomKeys: {
        if (showCode)
            return false;
        for (let i = Window.activeFocusItem; i; i = i.parent)
            if (i === pane)
                return true;
        return false;
    }
    readonly property alias pageZoom: pageZoom
    readonly property alias compare: compare
    // what a click in the page couldn't do, and why; no fault of the page's
    property string note: ""
    readonly property alias pageAsks: pageAsks
    readonly property alias saves: saves
    // the pane has the whole width beside the sidebar
    property bool wide: false
    // the chat the artifact is in, for an app made from it ("from “…”")
    property string chatTitle
    // the app made from this artifact, if one is installed (Apps.list's entry)
    readonly property var app: {
        const a = artifact;
        if (a === null || !a.id || !a.chat)
            return undefined;
        return JSON.parse(Apps.list).find(x => x.chat === a.chat && x.artifact === a.id);
    }
    readonly property alias installButton: installButton
    readonly property alias installDialog: installDialog
    readonly property alias outsideDialog: outsideDialog
    readonly property string kindWord: artifact ? ({
            "html": qsTr("page"),
            "react": qsTr("app"),
            "svg": qsTr("image"),
            "mermaid": qsTr("diagram"),
            "markdown": qsTr("document")
        })[artifact.kind] || qsTr("artifact") : ""
    readonly property string kindIcon: artifact ? ({
            "html": "app-window",
            "react": "app-window",
            "svg": "shapes",
            "mermaid": "share-2",
            "markdown": "file-text"
        })[artifact.kind] || "app-window" : "app-window"

    // Saves the artifact at `path`: a page that keeps the pane's rules, or its source. (`what`: the
    // artifact as it was when a file of that name was asked about, to replace it.)
    function saveTo(path: string, what) {
        const a = what || artifact;
        const r = JSON.parse(Backend.saveArtifact(a.kind, a.title, a.source, path, what !== undefined));
        if (r.exists) {
            replaceDialog.artifact = a;
            replaceDialog.path = path;
            replaceDialog.file = r.exists;
            replaceDialog.ask();
        } else if (r.error)
            said(r.error, true);
        else if (r.path)
            said(qsTr("Saved %1").arg(r.path), false);
    }

    function openOutside() {
        const why = Backend.openArtifactOutside(artifact.kind, artifact.title, artifact.source);
        if (why !== "")
            said(why, true);
    }

    // something to tell the user for a moment
    signal said(string words, bool bad)
    // the tab's cross: the artifact is closed
    signal closed
    // the pane is put away; Ctrl+\ brings it back
    signal hideClicked
    signal wideClicked
    // a version from the picker or the banner: the row of its card
    signal versionPicked(int row)
    // what went wrong, in words for the model, to be put into the composer
    signal fixAsked(string words)

    function askFix() {
        const a = artifact;
        if (a === null || fault === null)
            return;
        askAbout(fault);
    }

    function askAbout(what) {
        const a = artifact;
        fixAsked(Backend.fixRequest(JSON.stringify(Object.assign({
            kind: a.kind,
            title: a.title,
            id: a.id || "",
            block: a.block === true,
            version: current ? current.version : a.version || 1
        }, what))));
    }

    color: Theme.bg1
    onArtifactChanged: {
        showCode = artifact !== null && artifact.code === true;
        const id = artifact !== null ? artifact.chat + "/" + artifact.id : "";
        if (compare.of !== id) {
            compare.of = id;
            compare.picked = 0;
            compare.wanted = false;
        }
        web.show();
    }

    // What the page before said is over: its link, its errors, its questions.
    function clean() {
        frameGone = false;
        link = "";
        note = "";
        fault = null;
        absent = [];
        if (web.safe)
            problem = "";
    }

    // While a page loads the first thing that goes wrong is the one to know (a library that's
    // blocked, not the ten errors for want of it); after that the latest is.
    function wentWrong(words, what) {
        if (pageAsks.loading && problem !== "")
            return;
        problem = words;
        fault = what;
    }

    Rectangle {
        width: 1
        height: parent.height
        color: Theme.line
        z: 2
    }

    Column {
        id: bars

        x: 1
        width: parent.width - 1

        // the tab strip: the artifact that is open, then the pane's own buttons
        Rectangle {
            width: parent.width
            height: Theme.barHeight
            color: Theme.bg0

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }

            Rectangle {
                id: tab

                width: Math.min(tabRow.implicitWidth + 1, parent.width - ends.width - Theme.space8)
                height: parent.height
                color: Theme.bg1

                Rectangle {
                    width: parent.width
                    height: 2
                    color: Theme.accent
                }

                Rectangle {
                    anchors.right: parent.right
                    width: 1
                    height: parent.height
                    color: Theme.line
                }

                Row {
                    id: tabRow

                    height: parent.height
                    leftPadding: Theme.space12
                    rightPadding: Math.round(5 * Theme.zoom)
                    spacing: Theme.space8

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: pane.kindIcon
                        size: Math.round(13 * Theme.zoom)
                        color: Theme.text
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, Math.max(40, bars.width - ends.width - Math.round(84 * Theme.zoom)))
                        elide: Text.ElideRight
                        text: pane.artifact ? pane.artifact.title : ""
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }

                    IconButton {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.space16
                        height: width
                        iconSize: Math.round(11 * Theme.zoom)
                        iconName: "x"
                        text: qsTr("Close")
                        onClicked: pane.closed()
                    }
                }
            }

            Row {
                id: ends

                anchors.right: parent.right
                anchors.rightMargin: Theme.space6
                height: parent.height - 1
                spacing: Theme.space2

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: pane.wide ? "columns-2" : "maximize-2"
                    text: pane.wide ? qsTr("Show it beside the chat") : qsTr("Use the whole width")
                    onClicked: pane.wideClicked()
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "panel-right-close"
                    text: qsTr("Hide the pane")
                    hint: "Ctrl \\"
                    onClicked: pane.hideClicked()
                }
            }
        }

        // Preview | Code, and what can be done with the artifact
        Item {
            width: parent.width
            height: Theme.barHeight

            // v1 of 2 ⌄
            PickButton {
                id: picker

                x: Theme.space10
                y: Math.round((parent.height - 1 - height) / 2)
                visible: pane.hasVersions
                words: pane.hasVersions && pane.current && pane.latest ? qsTr("v%1 of %2").arg(pane.current.version).arg(pane.latest.version) : ""
                open: versionMenu.opened
                Accessible.name: qsTr("Versions")
                onClicked: versionMenu.openUnder(picker)
            }

            PopupMenu {
                id: versionMenu

                minWidth: Math.round(120 * Theme.zoom)

                Repeater {
                    model: versionMenu.opened ? pane.versions : []

                    MenuRow {
                        required property var modelData

                        text: modelData.version === pane.latest.version ? qsTr("v%1, the latest").arg(modelData.version) : qsTr("v%1").arg(modelData.version)
                        ticked: pane.current !== undefined && modelData.row === pane.current.row
                        tickSpace: true
                        onClicked: {
                            versionMenu.close();
                            pane.versionPicked(modelData.row);
                        }
                    }
                }
            }

            Segmented {
                x: picker.visible ? picker.x + picker.width + Theme.space8 : Theme.space10
                y: Math.round((parent.height - 1 - height) / 2)
                options: [qsTr("Preview"), qsTr("Code")]
                current: pane.showCode ? 1 : 0
                onPicked: index => pane.showCode = index === 1
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                height: parent.height - 1
                spacing: Theme.space6

                // Install as app; Open app once it is one; Update app while this is a later version
                AppInstallButton {
                    id: installButton

                    objectName: "installApp"
                    anchors.verticalCenter: parent.verticalCenter
                    visible: pane.artifact !== null && !!pane.artifact.id && !!pane.artifact.chat
                    // its icon alone where the words would run into Preview and Code
                    tight: pane.width < Math.round(((picker.visible ? 470 : 380) + (saves.has ? 34 : 0)) * Theme.zoom)
                    installed: pane.app !== undefined
                    appVersion: pane.app !== undefined ? pane.app.version : 0
                    shownVersion: pane.current ? pane.current.version : pane.artifact ? pane.artifact.version || 1 : 0
                    rewritten: pane.app !== undefined && pane.app.rewritten
                    onClicked: {
                        const a = pane.artifact;
                        if (!installed) {
                            installDialog.name = "";
                            installDialog.phase = "ask";
                            installDialog.open();
                        } else if (behind) {
                            Apps.update(pane.app.id, a.kind, a.title, a.source, a.version);
                        } else {
                            Apps.open(pane.app.id);
                        }
                    }
                }

                Rectangle {
                    visible: installButton.visible
                    anchors.verticalCenter: parent.verticalCenter
                    width: 1
                    height: Math.round(16 * Theme.zoom)
                    color: Theme.line
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "rotate-cw"
                    text: qsTr("Run it again")
                    enabled: !pane.showCode && web.safe
                    objectName: "runAgain"
                    onClicked: {
                        pane.clean();
                        pageAsks.leave(() => web.reload());
                    }
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: saves.has
                    iconName: "database"
                    text: qsTr("Clear its saved data")
                    objectName: "clearSaved"
                    onClicked: saves.ask()
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "copy"
                    text: qsTr("Copy its code")
                    onClicked: if (pane.artifact)
                        Tools.copy(pane.artifact.source)
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "download"
                    text: qsTr("Save as…")
                    objectName: "saveArtifact"
                    onClicked: {
                        saveDialog.selectedFile = saveDialog.currentFolder + "/" + encodeURIComponent(Backend.artifactFileName(pane.artifact.title) + ".html");
                        saveDialog.open();
                    }
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "external-link"
                    text: qsTr("Open in the browser")
                    objectName: "openOutside"
                    onClicked: outsideDialog.ask()
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        // the code of one version, or what changed between two: this one and the one before it, or
        // another. From the older to the newer, whichever of them is open.
        Rectangle {
            id: compare

            // the other versions, those that are written to their end
            readonly property var others: pane.current ? pane.versions.filter(v => v.done && v.version !== pane.current.version) : []
            property bool wanted: false
            // the artifact that was asked of: another starts with all of its code
            property string of
            readonly property bool on: visible && wanted
            // the version picked to compare with (0: the one before this, or after the first)
            property int picked: 0
            readonly property var other: {
                if (others.length === 0)
                    return undefined;
                const before = others.filter(v => v.version < pane.current.version);
                return others.find(v => v.version === picked) || before[before.length - 1] || others[0];
            }
            readonly property var older: other === undefined ? undefined : other.version < pane.current.version ? other : pane.current
            readonly property var newer: other === undefined ? undefined : older === other ? pane.current : other
            property var diff: null
            // what `diff` is of (the versions are listed anew with each block of a reply that streams)
            property string from
            property string to

            function look() {
                if (!on || other === undefined) {
                    diff = null;
                    from = to = "";
                    return;
                }
                const a = pane.sourceOf(older.row), b = pane.sourceOf(newer.row);
                if (diff !== null && a === from && b === to)
                    return;
                from = a;
                to = b;
                diff = JSON.parse(Backend.compare(a, b));
            }

            // (once all of them have their new values)
            onOnChanged: Qt.callLater(look)
            onOlderChanged: Qt.callLater(look)
            onNewerChanged: Qt.callLater(look)
            visible: pane.showCode && others.length > 0
            width: parent.width
            height: Theme.barHeight
            color: Theme.bg1

            Segmented {
                id: which

                objectName: "compareWhich"
                x: Theme.space10
                y: Math.round((parent.height - 1 - height) / 2)
                options: [qsTr("All of it"), qsTr("What changed")]
                current: compare.wanted ? 1 : 0
                onPicked: index => compare.wanted = index === 1
            }

            PickButton {
                id: pickOther

                anchors.left: which.right
                anchors.leftMargin: Theme.space8
                y: Math.round((parent.height - 1 - height) / 2)
                visible: compare.on && compare.other !== undefined
                words: compare.older && compare.newer ? qsTr("v%1 to v%2").arg(compare.older.version).arg(compare.newer.version) : ""
                open: otherMenu.opened
                Accessible.name: qsTr("Compare with")
                onClicked: otherMenu.openUnder(pickOther)
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                height: parent.height - 1
                spacing: Theme.space8
                visible: compare.on && compare.diff !== null && x > pickOther.x + pickOther.width + Theme.space6

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "+" + (compare.diff ? compare.diff.added : 0)
                    color: Theme.ok
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "−" + (compare.diff ? compare.diff.removed : 0)
                    color: Theme.bad
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }

            PopupMenu {
                id: otherMenu

                minWidth: Math.round(120 * Theme.zoom)
                startAtTicked: true

                Repeater {
                    model: otherMenu.opened ? compare.others : []

                    MenuRow {
                        required property var modelData

                        text: pane.latest && modelData.version === pane.latest.version ? qsTr("v%1, the latest").arg(modelData.version) : qsTr("v%1").arg(modelData.version)
                        ticked: compare.other !== undefined && modelData.version === compare.other.version
                        tickSpace: true
                        onClicked: {
                            otherMenu.close();
                            compare.picked = modelData.version;
                        }
                    }
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        // an earlier version: which, and the way to the latest
        Rectangle {
            visible: pane.older || pane.gone
            width: parent.width
            height: Math.round(31 * Theme.zoom) + 1
            color: Qt.tint(Theme.bg1, Theme.accentSoft)

            Icon {
                id: olderIcon

                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                anchors.verticalCenterOffset: -1
                name: "info"
                size: Math.round(13 * Theme.zoom)
                color: Theme.accent
            }

            Text {
                anchors.left: olderIcon.right
                anchors.leftMargin: Theme.space8
                anchors.right: showLatest.left
                anchors.rightMargin: Theme.space10
                height: parent.height - 1
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                // (a message's time isn't kept, so not "v1, from 13:58")
                text: pane.older && pane.current && pane.latest ? qsTr("This is v%1. The latest is v%2.").arg(pane.current.version).arg(pane.latest.version) : qsTr("This is from an answer the chat no longer shows.")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            PushButton {
                id: showLatest

                anchors.right: parent.right
                anchors.rightMargin: Theme.space10
                anchors.verticalCenter: parent.verticalCenter
                anchors.verticalCenterOffset: -1
                size: "sm"
                visible: pane.latest !== undefined && pane.latest.done
                text: pane.latest ? qsTr("Show v%1").arg(pane.latest.version) : ""
                onClicked: pane.versionPicked(pane.latest.row)
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        // a link the page asked to open: where it goes, and the only way it opens
        ArtifactBanner {
            width: parent.width
            visible: pane.link !== ""
            iconName: "external-link"
            text: qsTr("This page wants to open %1").arg(AppText.mono(pane.link, Theme.monoFamily, Theme.text))
            buttons: [
                PushButton {
                    objectName: "openLink"
                    size: "sm"
                    text: qsTr("Open in browser")
                    onClicked: {
                        Backend.openLink(pane.link);
                        pane.link = "";
                    }
                },
                PushButton {
                    size: "sm"
                    kind: "ghost"
                    text: qsTr("Dismiss")
                    onClicked: pane.link = ""
                }
            ]
        }

        ArtifactBanner {
            objectName: "artifactNote"
            width: parent.width
            visible: pane.note !== ""
            tone: "info"
            text: AppText.esc(pane.note)
            closable: true
            onClosed: pane.note = ""
        }

        ArtifactBanner {
            objectName: "artifactStuck"
            width: parent.width
            visible: pageAsks.stuck
            text: qsTr("The page isn't answering. It may be in a loop that never ends.")
            buttons: [
                PushButton {
                    objectName: "stopPage"
                    size: "sm"
                    text: qsTr("Stop it")
                    onClicked: {
                        pane.clean();
                        pageAsks.end();
                        pane.wentWrong(qsTr("The page was stopped: it didn't answer any more. Run it again starts it over."), {
                            what: "stuck"
                        });
                    }
                }
            ]
        }

        // what went wrong in the artifact, or why it isn't shown: why nothing is shown stays, what a
        // page reported can be put away. The page's words are shown escaped.
        ArtifactBanner {
            objectName: "artifactProblem"
            width: parent.width
            visible: pane.problem !== ""
            tone: "bad"
            text: AppText.esc(pane.problem)
            closable: web.safe
            onClosed: pane.problem = ""
            buttons: PushButton {
                objectName: "askFix"
                visible: pane.fault !== null && pane.askable
                size: "sm"
                text: qsTr("Ask for a fix")
                onClicked: pane.askFix()
            }
        }

        // no fault of the page's, so it's calm, and never in the way of one
        ArtifactBanner {
            objectName: "artifactAbsent"
            width: parent.width
            visible: pane.absent.length > 0 && pane.problem === ""
            tone: "info"
            text: pane.absentWords
            closable: true
            onClosed: pane.absent = []
            buttons: PushButton {
                objectName: "askWithout"
                // (a font is replaced well enough by another)
                visible: pane.askable && pane.absent.some(a => a.soft !== "font")
                size: "sm"
                kind: "ghost"
                text: qsTr("Ask for one without")
                onClicked: pane.askAbout({
                    what: "picture",
                    words: pane.absent.filter(a => a.soft !== "font").map(a => a.uri).join(" ")
                })
            }
        }
    }

    Item {
        id: stage

        x: 1
        y: bars.height
        width: parent.width - 1
        height: parent.height - y

        WebEngineView {
            id: web

            objectName: "artifactWeb"
            anchors.fill: parent
            visible: !pane.showCode
            profile: ArtifactWeb.profile
            backgroundColor: Theme.bg1
            // nothing unless the profile keeps nothing on disk
            readonly property bool safe: ArtifactWeb.profile !== null && ArtifactWeb.profile.offTheRecord
            // (set, not bound: a page that is stuck has to be ended before another can show)
            url: "about:blank"
            Component.onCompleted: {
                if (!safe)
                    pane.problem = qsTr("Artifacts can't be shown: the web profile would keep their data on disk.");
                show();
            }

            function show() {
                const to = pane.artifact && safe ? pane.artifact.url : "about:blank";
                if (to === url.toString())
                    return;
                pane.clean();
                pageZoom.reset();
                pageAsks.leave(() => {
                    // (the one asked for last, if another was picked meanwhile)
                    url = pane.artifact && safe ? pane.artifact.url : "about:blank";
                });
            }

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
            // off, so the policy set before Qt starts counts (no UDP but through the dead proxy)
            settings.webRTCPublicInterfacesOnly: false
            settings.playbackRequiresUserGesture: true

            // only the page around the artifact and its frame; a link goes nowhere by itself
            onNavigationRequested: request => {
                const allowed = Backend.artifactUrlAllowed(request.url.toString());
                if (Backend.testing)
                    Backend.log("artifact navigation " + request.url + " main=" + request.isMainFrame + (allowed ? " allowed" : " rejected"));
                if (!allowed) {
                    request.reject();
                    if (request.url.toString().startsWith("lpart:"))
                        pane.note = qsTr("“%1” isn't here: an artifact is one page.").arg(request.url.toString().replace(/^lpart:\/\/[^/]*(\/a\/[^/]*)?\/?/, "/"));
                }
            }
            // no new windows (a request nobody opens is dropped)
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
                    pane.wentWrong(qsTr("The artifact's page stopped (%1). Run it again starts it over.").arg(code), {
                        what: "crash"
                    });
            }

            // what the page around the artifact reports (errors, blocked requests, link clicks),
            // from that page only and for showing only
            onJavaScriptConsoleMessage: (level, message, line, source) => {
                if (!source.startsWith("llmpanel://localhost/show/") || !message.startsWith("lp:"))
                    return;
                let m = null;
                try {
                    m = JSON.parse(message.slice(3));
                } catch (e) {
                    return;
                }
                if (Backend.testing)
                    Backend.log("artifact " + message.slice(3, 1000));
                if (pageAsks.message(m) || pageZoom.message(m))
                    return;
                if (m.t === "link")
                    pane.link = String(m.url);
                else if (m.t === "saved")
                    saves.has = m.some === true;
                else if (m.t === "start") {
                    pane.clean();
                    pageAsks.loading = true;
                } else if (m.t === "error")
                    pane.wentWrong(String(m.message) + (m.where ? " (" + m.where + ")" : ""), {
                        what: "error",
                        words: String(m.message),
                        where: String(m.where || "")
                    });
                else if (m.t === "missing")
                    pane.note = qsTr("“%1” isn't here: an artifact is one page.").arg(m.uri);
                else if (m.t === "form")
                    pane.note = qsTr("The form's answers went nowhere: the page has no code that takes them, and artifacts can't reach a server.");
                else if (m.t === "blocked" && m.soft) {
                    if (pane.absent.length < 50 && !pane.absent.some(a => a.uri === m.uri))
                        pane.absent = pane.absent.concat([{
                                soft: m.soft,
                                uri: String(m.uri)
                            }]);
                } else if (m.t === "blocked")
                    pane.wentWrong(qsTr("The artifact tried to load %1, which artifacts can't: they have no access to the internet.").arg(m.uri) + (m.near ? " " + m.near : ""), {
                        what: "blocked",
                        words: String(m.uri) + (m.near ? " " + m.near : "")
                    });
                else if (m.t === "left") {
                    pane.frameGone = true;
                    pane.problem = qsTr("The artifact tried to go to %1, which artifacts can't.").arg(m.uri);
                    pane.fault = {
                        what: "left",
                        words: String(m.uri)
                    };
                } else if (m.t === "loaded") {
                    pageAsks.loading = false;
                    // the theme changed while the page was on its way
                    if (madeIn !== Theme.key)
                        tellTheme();
                }
            }

            // the theme the page was made in. A page LocalLM made (a document, a diagram) follows
            // the theme where it stands; one the model wrote keeps its own colours.
            property string madeIn: Theme.key
            onUrlChanged: madeIn = Theme.key

            function tellTheme() {
                madeIn = Theme.key;
                runJavaScript("window.lpTheme && lpTheme(" + Backend.pageTheme() + ")");
            }

            Connections {
                function onKeyChanged() {
                    web.tellTheme();
                }

                target: Theme
            }
        }

        PageAsks {
            id: pageAsks

            web: web
            home: stage
            window: pane.Window.window
            pageName: pane.artifact ? pane.artifact.title : ""
            testing: Backend.testing
            onSaid: (words, bad) => pane.said(words, bad)
            onLogged: line => Backend.log("qt: " + line)
        }

        ArtifactSaves {
            id: saves

            artifact: pane.artifact
            onSaid: (words, bad) => pane.said(words, bad)
            onCleared: if (pane.artifact !== null && web.safe) {
                pane.clean();
                pageAsks.leave(() => web.reload());
            }
        }

        PageZoom {
            id: pageZoom

            web: web
            kind: pane.artifact ? pane.artifact.kind : ""
            visible: !pane.showCode && !pageAsks.wholeScreen
            keys: pane.zoomKeys
            onExportAsked: pageAsks.unwanted = 0
        }

        // what changed between two versions
        Rectangle {
            anchors.fill: parent
            visible: compare.on
            color: Theme.inset

            CodeCompare {
                objectName: "codeCompare"
                anchors.fill: parent
                anchors.topMargin: Theme.space4
                diff: compare.diff
            }

            Text {
                visible: compare.diff !== null && compare.diff.lines.length === 0
                anchors.centerIn: parent
                text: qsTr("The code is the same in both.")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }
        }

        // the source, with line numbers that stay in view
        Rectangle {
            anchors.fill: parent
            visible: pane.showCode && !compare.on
            color: Theme.inset
            clip: true

            Flickable {
                id: flick

                anchors.fill: parent
                contentWidth: Math.max(width, code.x + code.implicitWidth + Theme.space16)
                contentHeight: code.height + 2 * Theme.space8
                boundsBehavior: Flickable.StopAtBounds
                // dragging selects the code; the wheel, a touchpad and the bars scroll it
                acceptedButtons: Qt.NoButton

                TextEdit {
                    id: code

                    Component.onCompleted: Tools.aim(code)

                    x: Math.round(52 * Theme.zoom)
                    // Qt sets a fixed line's text a pixel lower than the design's pictures do
                    y: Theme.space8 - 1
                    readOnly: true
                    selectByMouse: true
                    textFormat: TextEdit.RichText
                    wrapMode: TextEdit.NoWrap
                    color: Theme.textCode
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.text
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSize
                    text: pane.showCode && pane.artifact ? Prose.paneCode(Backend.highlight(pane.artifact.source, pane.artifact.kind === "react" ? "jsx" : pane.artifact.kind)) : ""
                }

                ScrollBar.vertical: Scroller {
                    atEdge: true
                }
                ScrollBar.horizontal: Scroller {}
            }

            Rectangle {
                width: Math.round(44 * Theme.zoom)
                height: parent.height
                color: Theme.inset

                Text {
                    y: Theme.space8 - 1 - flick.contentY
                    width: Math.round(36 * Theme.zoom)
                    textFormat: Text.RichText
                    color: Theme.textFaint
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    text: pane.showCode && pane.artifact ? Prose.numbers(1, pane.artifact.source.split("\n").length) : ""
                }
            }
        }
    }

    // a web page's or an image's source would run in a browser without the pane's rules: those are
    // saved as the page that keeps them (Copy its code gives the source)
    FileDialog {
        id: saveDialog

        readonly property var source: ({
                "react": qsTr("Its source (*.jsx)"),
                "mermaid": qsTr("Its source (*.mmd)"),
                "markdown": qsTr("Its source (*.md)")
            })[pane.artifact ? pane.artifact.kind : ""]

        title: qsTr("Save the artifact")
        fileMode: FileDialog.SaveFile
        nameFilters: source !== undefined ? [qsTr("Web page that works offline (*.html)"), source] : [qsTr("Web page that works offline (*.html)")]
        onAccepted: pane.saveTo(selectedFile.toString())
    }

    // the name got its ".html" after the save dialog had asked about the one typed
    AskDialog {
        id: replaceDialog

        property var artifact
        property string path
        property string file

        title: qsTr("Replace the file?")
        iconName: "download"
        text: qsTr("%1 is there already. Its content would be lost.").arg(file)
        okText: qsTr("Replace")
        cancelText: qsTr("Keep it")
        danger: true
        onAccepted: pane.saveTo(path, artifact)
    }

    AskDialog {
        id: outsideDialog

        title: qsTr("Open it in your browser?")
        iconName: "external-link"
        text: qsTr("The page keeps its rules there: no network, no files, links ask first. But it's your browser that holds it to them, not LocalLM. A page made to get around them could still let a server know it was opened.")
        okText: qsTr("Open in browser")
        onAccepted: pane.openOutside()
    }

    InstallAppDialog {
        id: installDialog

        // the app installed from here, for Open it
        property string installedId

        artifactTitle: pane.artifact ? pane.artifact.title : ""
        kindWord: pane.kindWord
        version: pane.current ? pane.current.version : pane.artifact ? pane.artifact.version || 1 : 1
        versions: pane.versions.length || (pane.artifact ? pane.artifact.versions || 1 : 1)
        chatTitle: pane.chatTitle
        hasSaved: saves.has
        windows: Apps.windows
        canDesktop: Apps.canDesktop
        onInstall: (name, desktop, internet) => {
            phase = "busy";
            iconGrab.start(name, icons => {
                const a = pane.artifact;
                if (icons === "" || a === null) {
                    installDialog.failure = qsTr("Its icon couldn't be drawn.");
                    installDialog.phase = "failed";
                    return;
                }
                Apps.install(JSON.stringify({
                    name: name,
                    desktop: desktop,
                    internet: internet,
                    kind: a.kind,
                    title: a.title,
                    source: a.source,
                    version: a.version || 1,
                    chat: a.chat,
                    artifact: a.id,
                    chatTitle: pane.chatTitle,
                    icons: icons
                }));
            });
        }
        onOpenApp: {
            close();
            Apps.open(installedId);
        }

        Connections {
            target: Apps

            function onFinished(op, id, error) {
                if (op !== "install" || installDialog.phase !== "busy")
                    return;
                installDialog.installedId = id;
                installDialog.failure = error;
                installDialog.phase = error === "" ? "done" : "failed";
                if (Backend.testing)
                    Backend.log("qt: installed " + (error === "" ? id : "failed: " + error));
            }
        }
    }

    // The launchers' icon: AppIcon drawn at each of artifact_apps::ICON_SIZES (a sixteenth of its
    // side left around the tile, as other apps' icons have), grabbed at exactly that many pixels
    // and saved as PNGs into a folder Apps gives. Behind the page, so it is never seen.
    AppIcon {
        id: iconGrab

        readonly property var sizes: [16, 20, 24, 32, 40, 48, 64, 128, 256, 512]
        property int at: -1
        property string folder
        property var done: null

        function start(name, then) {
            folder = Apps.iconFolder();
            done = then;
            if (folder === "") {
                then("");
                return;
            }
            iconGrab.name = name;
            at = 0;
            grabNext();
        }

        function grabNext() {
            if (at >= sizes.length) {
                at = -1;
                done(folder);
                return;
            }
            const n = sizes[at];
            size = n;
            margin = n / 16;
            Qt.callLater(() => {
                if (!iconGrab.grabToImage(result => {
                        if (!result.saveToFile(iconGrab.folder + "/" + n + ".png")) {
                            iconGrab.at = -1;
                            iconGrab.done("");
                            return;
                        }
                        iconGrab.at++;
                        iconGrab.grabNext();
                    }, Qt.size(n, n))) {
                    at = -1;
                    done("");
                }
            });
        }

        z: -1
        x: 1
        y: bars.height
    }
}
