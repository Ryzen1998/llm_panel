pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel
import "AppText.js" as AppText

// The window of an installed app (`llm-panel-qt --app <id>`): its title bar, the banners the pane
// has (a link the page wants to open, a load it may not make), and the artifact's page, which is
// `page` (the app's WebEngineView; a stand-in in the gallery). Its menu has Reload, About this app,
// the internet access switch and Remove app…; removing asks first, then `removeApp` does it.
// Internet access turned on while the window has none comes at its next start: a banner says so
// and offers to restart. `link` and `blocked` come from the page: they are shown escaped (AppText.js).
Rectangle {
    id: f

    required property Window window
    property string name
    // where it came from, for About
    property string kindWord: "app"
    property int version: 1
    property string chatTitle
    property string installedOn
    property string folder
    property string savedSize
    property bool onDesktop: false
    property bool windows: false
    // the page, and what it asked for
    property alias page: pageSlot.data
    property string link
    // what a click in it couldn't do; it doesn't answer; the version installed since it opened
    property string note
    property bool stuck: false
    property int newVersion: 0
    readonly property alias pageHome: pageSlot
    // internet access: the switch as saved, and whether this window has it now (it started with
    // it on, and it wasn't turned off since)
    property bool internet: false
    property bool online: false
    readonly property bool restartToApply: internet && !online
    // an address the page tried to load and may not; `blockedLocal`: refused although the window is
    // online, as this computer or the local network
    property string blocked
    property bool blockedLocal: false
    // pictures, fonts or sounds from the internet stay out: the app works without them
    property bool absent: false
    readonly property bool maximized: window.visibility === Window.Maximized || window.visibility === Window.FullScreen
    readonly property alias menu: appMenu
    readonly property alias aboutDialog: about
    readonly property alias removeDialog: removal

    signal reload
    signal openLink(string url)
    signal dismissLink
    signal dismissNote
    signal stopPage
    signal dismissProblem
    signal dismissAbsent
    signal removeApp
    signal showFolder
    signal setInternet(bool on)
    signal restart

    color: Theme.bg1
    border.width: maximized ? 0 : 1
    border.color: Theme.windowBorder

    Column {
        id: column

        anchors.fill: parent
        anchors.margins: f.maximized ? 0 : 1

        AppTitleBar {
            id: titleBar

            width: parent.width
            window: f.window
            name: f.name
            online: f.online
            onMenuRequested: appMenu.open()
        }

        ArtifactBanner {
            width: parent.width
            visible: f.link !== ""
            iconName: "external-link"
            text: qsTr("This page wants to open %1").arg(AppText.mono(f.link, Theme.monoFamily, Theme.text))
            buttons: [
                PushButton {
                    size: "sm"
                    text: qsTr("Open in browser")
                    onClicked: f.openLink(f.link)
                },
                PushButton {
                    size: "sm"
                    kind: "ghost"
                    text: qsTr("Dismiss")
                    onClicked: f.dismissLink()
                }
            ]
        }

        ArtifactBanner {
            width: parent.width
            visible: f.note !== ""
            tone: "info"
            text: AppText.esc(f.note)
            closable: true
            onClosed: f.dismissNote()
        }

        ArtifactBanner {
            width: parent.width
            visible: f.stuck
            text: qsTr("The page isn't answering. It may be in a loop that never ends.")
            buttons: [
                PushButton {
                    size: "sm"
                    text: qsTr("Stop it")
                    onClicked: f.stopPage()
                }
            ]
        }

        ArtifactBanner {
            width: parent.width
            visible: f.newVersion > 0
            tone: "info"
            iconName: "arrow-up"
            text: qsTr("v%1 is installed. It starts when the app restarts.").arg(f.newVersion)
            buttons: [
                PushButton {
                    size: "sm"
                    iconName: "rotate-cw"
                    text: qsTr("Restart now")
                    onClicked: f.restart()
                }
            ]
        }

        ArtifactBanner {
            width: parent.width
            visible: f.restartToApply
            tone: "info"
            iconName: "globe"
            text: qsTr("Internet access is on. It starts when the app restarts.")
            buttons: [
                PushButton {
                    size: "sm"
                    iconName: "rotate-cw"
                    text: qsTr("Restart now")
                    onClicked: f.restart()
                }
            ]
        }

        ArtifactBanner {
            width: parent.width
            visible: f.blocked !== "" && !f.blockedLocal
            tone: "bad"
            text: qsTr("The app tried to load %1, but it has no internet access.").arg(AppText.mono(f.blocked, Theme.monoFamily, ""))
            buttons: [
                PushButton {
                    size: "sm"
                    visible: !f.internet
                    text: qsTr("Turn on internet")
                    onClicked: f.setInternet(true)
                },
                PushButton {
                    size: "sm"
                    kind: "ghost"
                    text: qsTr("Dismiss")
                    onClicked: f.dismissProblem()
                }
            ]
        }

        ArtifactBanner {
            objectName: "appAbsent"
            width: parent.width
            visible: f.absent && f.blocked === ""
            tone: "info"
            text: qsTr("Pictures, fonts or sounds of this app are on the internet, and it has no internet access. It runs without them.")
            closable: true
            onClosed: f.dismissAbsent()
            buttons: PushButton {
                size: "sm"
                visible: !f.internet
                text: qsTr("Turn on internet")
                onClicked: f.setInternet(true)
            }
        }

        ArtifactBanner {
            width: parent.width
            visible: f.blocked !== "" && f.blockedLocal
            tone: "bad"
            text: qsTr("The app tried to reach %1, on this computer or your local network. Apps never can, even with internet access.").arg(AppText.mono(f.blocked, Theme.monoFamily, ""))
            closable: true
            onClosed: f.dismissProblem()
        }

        Item {
            id: pageSlot

            width: parent.width
            height: column.height - y
            clip: true
        }
    }

    ResizeEdges {
        anchors.fill: parent
        window: f.window
    }

    MenuPopup {
        id: appMenu

        parent: titleBar.menuButton
        x: parent.width - width
        y: parent.height + Theme.space4

        MenuRow {
            width: parent.width
            iconName: "rotate-cw"
            text: qsTr("Reload")
            hint: "Ctrl R"
            onClicked: {
                appMenu.close();
                f.reload();
            }
        }

        MenuRow {
            width: parent.width
            iconName: "info"
            text: qsTr("About this app")
            onClicked: {
                appMenu.close();
                about.open();
            }
        }

        MenuPopup.Line {}

        // a switch in the menu: the menu stays open to show it moved
        MenuRow {
            width: parent.width
            iconName: "globe"
            text: qsTr("Internet access")
            onClicked: f.setInternet(!f.internet)

            Toggle {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: f.internet
                focusPolicy: Qt.NoFocus
                onClicked: f.setInternet(!f.internet)
            }
        }

        MenuPopup.Line {}

        MenuRow {
            width: parent.width
            iconName: "trash-2"
            text: qsTr("Remove app…")
            danger: true
            onClicked: {
                appMenu.close();
                removal.open();
            }
        }
    }

    DialogPopup {
        id: about

        iconName: "info"
        title: qsTr("About this app")

        Item {
            width: about.bodyWidth
            height: Math.round(40 * Theme.zoom)

            AppIcon {
                name: f.name
                size: Math.round(40 * Theme.zoom)
            }

            Text {
                id: aboutName

                x: Math.round(52 * Theme.zoom)
                y: Theme.space2
                width: parent.width - x
                text: f.name
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }

            Text {
                x: aboutName.x
                y: aboutName.y + aboutName.implicitHeight + Theme.space4
                width: parent.width - x
                text: f.kindWord + " · v" + f.version + " · installed " + f.installedOn
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        Text {
            width: about.bodyWidth
            text: qsTr("Made in LocalLM from the chat “%1”. It runs on its own, without LocalLM or the model.").arg(AppText.esc(f.chatTitle)) + "<br><br>" + (f.online ? qsTr("It can use the internet, but never this computer or your local network.") : f.internet ? qsTr("Its internet access starts when it restarts.") : qsTr("It can't reach the internet.")) + " " + qsTr("A link it wants to open goes to your browser only when you say so. What it saves stays in its folder, %1:").arg(AppText.esc(f.savedSize)) + "<br>" + AppText.mono(f.folder, Theme.monoFamily, Theme.textDim)
            textFormat: Text.RichText
            wrapMode: Text.Wrap
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
            lineHeight: Math.round(17 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }

        leftButtons: [
            PushButton {
                size: "lg"
                kind: "ghost"
                iconName: "folder-open"
                text: qsTr("Show its folder")
                onClicked: f.showFolder()
            }
        ]
        buttons: [
            PushButton {
                size: "lg"
                text: qsTr("Close")
                onClicked: about.close()
            }
        ]
    }

    DialogPopup {
        id: removal

        iconName: "trash-2"
        title: qsTr("Remove %1?").arg(f.name)
        onOpened: keep.forceActiveFocus()

        Text {
            width: removal.bodyWidth
            text: qsTr("It leaves %1%2, and what it saved (%3) is deleted. This window closes.").arg(f.windows ? qsTr("the Start menu") : qsTr("your app menu")).arg(f.onDesktop ? qsTr(" and your desktop") : "").arg(f.savedSize) + " " + qsTr("The chat it came from still has the artifact, so you can install it again.")
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Theme.textDim
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            lineHeight: Math.round(19 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }

        buttons: [
            PushButton {
                id: keep

                size: "lg"
                text: qsTr("Keep it")
                onClicked: removal.close()
            },
            PushButton {
                size: "lg"
                kind: "danger"
                text: qsTr("Remove")
                onClicked: {
                    removal.close();
                    f.removeApp();
                }
            }
        ]
    }
}
