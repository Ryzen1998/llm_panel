import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtWebEngine
import LlmPanel

// An artifact beside the chat (feature `webengine`), with the viewer's isolation (CLAUDE.md,
// "Artifacts (Chat)"): its page comes from memory on LLM Panel's own schemes, the profile keeps
// nothing and downloads nothing, the page can't navigate, open windows, ask for permissions or
// reach the app (no web channel). A link it asks to open waits for the user's click on "Open in
// browser" here. Code shows the source.
//
// NOT YET RUN: written before qt6-webengine was installed on the build machine.
Rectangle {
    id: pane

    // {kind, title, source, state, url}
    property var artifact: null
    property bool showCode: false
    // the last link the page asked to open; opened only from the button below
    property string link: ""
    property string problem: ""

    signal closed

    color: Theme.bg

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 44
            color: Theme.sidebar

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 14
                anchors.rightMargin: 8
                spacing: 8

                Label {
                    Layout.fillWidth: true
                    text: pane.artifact ? pane.artifact.title : ""
                    elide: Text.ElideRight
                    font.weight: Font.DemiBold
                    color: Theme.text
                }
                Button {
                    visible: pane.link !== ""
                    text: qsTr("Open in browser")
                    onClicked: {
                        Backend.openLink(pane.link);
                        pane.link = "";
                    }
                    ToolTip.visible: hovered
                    ToolTip.text: pane.link
                }
                Button {
                    text: pane.showCode ? qsTr("Preview") : qsTr("Code")
                    onClicked: pane.showCode = !pane.showCode
                }
                Button {
                    text: qsTr("Close")
                    onClicked: pane.closed()
                }
            }
        }

        Label {
            Layout.fillWidth: true
            visible: pane.problem !== ""
            text: pane.problem
            wrapMode: Text.Wrap
            padding: 8
            color: Theme.danger
            background: Rectangle {
                color: Theme.surface
            }
        }

        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: pane.showCode ? 1 : 0

            WebEngineView {
                id: web

                profile: ArtifactWeb.profile
                backgroundColor: Theme.bg
                url: pane.artifact ? pane.artifact.url : "about:blank"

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
                settings.webRTCPublicInterfacesOnly: true
                settings.playbackRequiresUserGesture: true

                // only the page around the artifact and its frame; a link goes nowhere by itself
                onNavigationRequested: request => {
                    if (!Backend.artifactUrlAllowed(request.url.toString()))
                        request.reject();
                }
                // no new windows (a request nobody opens is dropped)
                onNewWindowRequested: request => {}
                onPermissionRequested: permission => permission.deny()
                onContextMenuRequested: request => request.accepted = true
                onFileDialogRequested: request => {
                    request.accepted = true;
                    request.dialogReject();
                }
                onAuthenticationDialogRequested: request => {
                    request.accepted = true;
                    request.dialogReject();
                }
                onFullScreenRequested: request => request.reject()
                onRegisterProtocolHandlerRequested: request => request.reject()
                onDesktopMediaRequested: request => request.cancel()
                onWebAuthUxRequested: request => request.cancel()
                onSelectClientCertificate: selection => selection.selectNone()
                onCertificateError: error => error.rejectCertificate()
                onRenderProcessTerminated: (status, code) => pane.problem = qsTr("The artifact's page stopped (%1).").arg(code)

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
                        Backend.log("artifact " + message.slice(3));
                    if (m.t === "link")
                        pane.link = String(m.url);
                    else if (m.t === "error")
                        pane.problem = String(m.message);
                    else if (m.t === "blocked")
                        pane.problem = qsTr("The artifact tried to load %1, which artifacts can't.").arg(m.uri);
                    else if (m.t === "loaded")
                        pane.problem = "";
                }
            }

            ScrollView {
                clip: true

                TextEdit {
                    width: parent.width
                    padding: 14
                    readOnly: true
                    selectByMouse: true
                    textFormat: TextEdit.RichText
                    wrapMode: TextEdit.Wrap
                    color: Theme.text
                    selectionColor: Theme.selection
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSize
                    text: pane.showCode && pane.artifact ? Backend.highlight(pane.artifact.source, pane.artifact.kind === "react" ? "jsx" : pane.artifact.kind) : ""
                }
            }
        }
    }
}
