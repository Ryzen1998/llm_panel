pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Test only: the artifact apps' screens, one picture per `shot` (apps_gallery.py sets it and takes
// the picture). The screens are the real QML from qt/qml; what is around them is a stand-in: a
// design picture behind (design/screens), the pane's tool row, the Settings frame, an artifact's
// row in a reply, and the app's page (a still of the design's Pomodoro mock).
ApplicationWindow {
    id: win

    // set by apps_gallery.py before loading
    readonly property string shot: shotName
    readonly property string screens: screensUrl
    readonly property string page: pageUrl
    readonly property var size: ({
            "install": [1440, 900],
            "install-states": [1540, 420],
            "pane": [1440, 900],
            "pane-states": [700, 300],
            "offer": [600, 470],
            "app": [1000, 700],
            "app-menu": [1000, 700],
            "app-banners": [1000, 700],
            "app-remove": [1000, 700],
            "app-about": [1000, 700],
            "app-internet": [1000, 700],
            "app-restart": [1000, 700],
            "apps": [1440, 900],
            "apps-menu": [1440, 900],
            "apps-remove": [1440, 900],
            "apps-empty": [1440, 900],
            "icons": [1000, 620]
        })[shot]
    readonly property var apps: [
        {
            id: "budget-planner-k2p9",
            name: "Budget planner",
            kindWord: "app",
            version: 3,
            latest: 3,
            chatTitle: "A monthly budget with categories",
            saved: "48 KB",
            desktop: false,
            internet: true,
            pending: true
        },
        {
            id: "pomodoro-timer-x1y2",
            name: "Pomodoro Timer",
            kindWord: "app",
            version: 1,
            latest: 2,
            chatTitle: "Pomodoro timer for deep work",
            saved: "14 KB",
            desktop: true,
            internet: true,
            pending: false
        },
        {
            id: "unit-converter-7d3a",
            name: "Unit converter",
            kindWord: "page",
            version: 1,
            latest: 1,
            chatTitle: "Cooking unit conversions",
            saved: "nothing",
            desktop: false,
            internet: false,
            pending: false
        }
    ]

    width: size[0]
    height: size[1]
    visible: true
    color: Theme.bg1
    title: "apps gallery: " + shot

    // ---- stand-ins: what is around the new screens --------------------------------------------

    // a small mono caption over a part of a sheet
    component Caption: Text {
        color: Theme.textFaint
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    // the artifact pane's tool row (design: .ptool), with the new button
    component ToolRow: Rectangle {
        id: tool

        property alias button: installButton

        width: 618
        height: Theme.barHeight
        color: Theme.bg1

        Row {
            x: Theme.space10
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space6

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: ver.implicitWidth + Math.round(9 * Theme.zoom) + Theme.space6 + Math.round(11 * Theme.zoom) + Theme.space8
                height: Theme.controlSm
                radius: Theme.radiusSm
                color: "transparent"
                border.color: Theme.lineStrong

                Text {
                    id: ver

                    x: Math.round(9 * Theme.zoom)
                    anchors.verticalCenter: parent.verticalCenter
                    text: "v2 of 2"
                    color: Theme.textDim
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }

                Icon {
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space6
                    anchors.verticalCenter: parent.verticalCenter
                    name: "chevron-down"
                    size: Math.round(11 * Theme.zoom)
                }
            }

            Segmented {
                anchors.verticalCenter: parent.verticalCenter
                options: ["Preview", "Code"]
            }
        }

        Row {
            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space6

            AppInstallButton {
                id: installButton

                anchors.verticalCenter: parent.verticalCenter
                shownVersion: 2
            }

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: 1
                height: Math.round(16 * Theme.zoom)
                color: Theme.line
            }

            Repeater {
                model: ["rotate-cw", "copy", "download", "external-link"]

                IconButton {
                    required property string modelData

                    anchors.verticalCenter: parent.verticalCenter
                    iconName: modelData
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

    // an artifact's row in a reply (design: .artrow), with room under it for the offer
    component ArtifactRow: Rectangle {
        id: art

        property int version: 2
        property bool latest: true
        default property alias under: underSlot.data

        width: 494
        height: Math.round(38 * Theme.zoom) + underSlot.childrenRect.height
        radius: Theme.radius
        color: latest ? Theme.bg2 : "transparent"
        border.color: Theme.lineStrong

        Row {
            x: Theme.space12
            height: Math.round(38 * Theme.zoom)
            spacing: Theme.space10

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: "app-window"
                color: art.latest ? Theme.accent : Theme.textMuted
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: "Pomodoro Timer"
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: "app · v" + art.version + " of 2"
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        Row {
            anchors.right: parent.right
            anchors.rightMargin: Theme.space6
            y: Math.round((38 * Theme.zoom - Theme.controlSm) / 2)
            spacing: Theme.space4

            PushButton {
                kind: "ghost"
                size: "sm"
                iconName: "panel-right"
                text: "Open"
            }

            IconButton {
                size: "sm"
                iconName: "code-xml"
                text: "Code"
            }
        }

        Item {
            id: underSlot

            y: Math.round(38 * Theme.zoom)
            width: parent.width
            height: childrenRect.height
        }
    }

    // the Settings page around a section (design: _settings.j2), Apps chosen
    component SettingsFrame: Rectangle {
        id: frame

        default property alias section: col.data

        color: Theme.bg1

        Rectangle {
            id: head

            width: parent.width
            height: Theme.barHeight
            color: Theme.bg1

            Row {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    name: "settings"
                    size: Theme.iconSm
                    color: Theme.textFaint
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Settings"
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                Field {
                    width: 220
                    size: "md"
                    iconName: "search"
                    placeholderText: "Search settings"
                    focusPolicy: Qt.NoFocus
                }

                IconButton {
                    iconName: "x"
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Rectangle {
            id: nav

            y: head.height
            width: Theme.settingsNavWidth
            height: parent.height - y
            color: Theme.bg1

            Column {
                y: Theme.space10
                width: parent.width - 1

                Repeater {
                    model: [["sliders-horizontal", "General", ""], ["message-square", "Chat", ""], ["app-window", "Apps", win.shot === "apps-empty" ? "" : "3"], ["cpu", "Model", ""], ["code-xml", "Code agent", ""], ["plug", "MCP servers", "6"], ["brain", "Memory", "15"], ["keyboard", "Shortcuts", ""]]

                    ListRow {
                        required property var modelData

                        width: parent.width
                        iconName: modelData[0]
                        text: modelData[1]
                        meta: modelData[2]
                        selected: modelData[1] === "Apps"
                    }
                }

                Item {
                    width: parent.width
                    height: 17

                    Rectangle {
                        y: 8
                        width: parent.width
                        height: 1
                        color: Theme.line
                    }
                }

                ListRow {
                    width: parent.width
                    iconName: "wand-sparkles"
                    text: "Setup wizard…"
                }

                ListRow {
                    width: parent.width
                    iconName: "info"
                    text: "About"
                    meta: "0.3.0"
                }
            }

            Rectangle {
                anchors.right: parent.right
                width: 1
                height: parent.height
                color: Theme.line
            }
        }

        Item {
            x: nav.width
            y: head.height
            width: parent.width - nav.width
            height: parent.height - y

            Column {
                id: col

                anchors.horizontalCenter: parent.horizontalCenter
                y: Theme.space4
                width: Math.min(parent.width - 56, 704)
            }
        }
    }

    // the app's page: a still of the design's Pomodoro mock, on the page's colour
    component PageStandIn: Rectangle {
        color: "#111214"

        Image {
            anchors.centerIn: parent
            source: win.page
        }
    }

    // ---- the shots ----------------------------------------------------------------------------

    Loader {
        anchors.fill: parent
        sourceComponent: ({
                "install": install,
                "install-states": installStates,
                "pane": pane,
                "pane-states": paneStates,
                "offer": offer,
                "app": app,
                "app-menu": app,
                "app-banners": app,
                "app-remove": app,
                "app-about": app,
                "app-internet": app,
                "app-restart": app,
                "apps": appsShot,
                "apps-menu": appsShot,
                "apps-remove": appsShot,
                "apps-empty": appsShot,
                "icons": icons
            })[win.shot]
    }

    Component {
        id: install

        Item {
            Image {
                source: win.screens + "/chat.png"
            }

            InstallAppDialog {
                id: dialog

                artifactTitle: "Pomodoro Timer"
                kindWord: "app"
                version: 2
                versions: 2
                chatTitle: "Pomodoro timer for deep work"
                Component.onCompleted: open()
            }
        }
    }

    Component {
        id: installStates

        Item {
            Repeater {
                model: [
                    {
                        name: "",
                        phase: "ask",
                        failure: "",
                        desk: false,
                        caption: "no name"
                    },
                    {
                        name: "Pomodoro Timer",
                        phase: "failed",
                        failure: "Couldn't write ~/.local/share/applications/llm-panel-app-pomodoro-timer-x1y2.desktop: no space left on the disk.",
                        desk: true,
                        net: true,
                        caption: "it failed"
                    },
                    {
                        name: "Pomodoro Timer",
                        phase: "done",
                        failure: "",
                        desk: true,
                        caption: "installed"
                    }
                ]

                Item {
                    id: cell

                    required property var modelData
                    required property int index

                    Caption {
                        x: 40 + cell.index * 500
                        y: 24
                        text: cell.modelData.caption
                    }

                    InstallAppDialog {
                        centered: false
                        modal: false
                        dim: false
                        closePolicy: Popup.NoAutoClose
                        x: 40 + cell.index * 500
                        y: 52
                        artifactTitle: "Pomodoro Timer"
                        version: 2
                        versions: 2
                        chatTitle: "Pomodoro timer for deep work"
                        name: cell.modelData.name
                        desktop: cell.modelData.desk
                        internet: cell.modelData.net === true
                        phase: cell.modelData.phase
                        failure: cell.modelData.failure
                        onAboutToShow: name = cell.modelData.name
                        Component.onCompleted: open()
                    }
                }
            }
        }
    }

    Component {
        id: pane

        Item {
            Image {
                source: win.screens + "/chat.png"
            }

            ToolRow {
                x: 822
                y: 72
            }
        }
    }

    Component {
        id: paneStates

        Column {
            x: 40
            y: 28
            spacing: 10

            Repeater {
                model: [["not installed", false, 0], ["installed, the same version", true, 2], ["installed from v1", true, 1]]

                Column {
                    id: state

                    required property var modelData

                    spacing: 6

                    Caption {
                        text: state.modelData[0]
                    }

                    Rectangle {
                        width: 620
                        height: Theme.barHeight + 2
                        color: Theme.line

                        ToolRow {
                            x: 1
                            y: 1
                            button.installed: state.modelData[1]
                            button.appVersion: state.modelData[2]
                        }
                    }
                }
            }
        }
    }

    Component {
        id: offer

        Column {
            x: 53
            y: 28
            spacing: 10

            Caption {
                text: "the latest version, an app from v1 installed"
            }

            ArtifactRow {
                AppUpdateOffer {
                    width: parent.width
                    appName: "Pomodoro Timer"
                    appVersion: 1
                    version: 2
                }
            }

            Item {
                width: 1
                height: 8
            }

            Caption {
                text: "after Update"
            }

            ArtifactRow {
                AppUpdateOffer {
                    width: parent.width
                    appName: "Pomodoro Timer"
                    appVersion: 1
                    version: 2
                    phase: "done"
                }
            }

            Item {
                width: 1
                height: 8
            }

            Caption {
                text: "it failed"
            }

            ArtifactRow {
                AppUpdateOffer {
                    width: parent.width
                    appName: "Pomodoro Timer"
                    appVersion: 1
                    version: 2
                    phase: "failed"
                    failure: "its folder is read-only."
                }
            }

            Item {
                width: 1
                height: 8
            }

            Caption {
                text: "the version the app runs: no offer"
            }

            ArtifactRow {
                version: 1
                latest: false
            }
        }
    }

    Component {
        id: app

        AppFrame {
            id: frame

            window: win
            name: "Pomodoro Timer"
            kindWord: "app"
            version: 2
            chatTitle: "Pomodoro timer for deep work"
            installedOn: "21 Dec 2026"
            folder: "~/local-llm/apps/pomodoro-timer-x1y2"
            savedSize: "14 KB"
            onDesktop: true
            link: win.shot === "app-banners" ? "https://example.org/sounds/chime" : ""
            internet: win.shot === "app-internet" || win.shot === "app-restart"
            online: win.shot === "app-internet"
            blocked: win.shot === "app-banners" ? "cdn.example.com/chime.mp3" : win.shot === "app-internet" ? "192.168.1.1:443" : ""
            blockedLocal: win.shot === "app-internet"
            page: PageStandIn {
                anchors.fill: parent
            }
            Component.onCompleted: {
                if (win.shot === "app-menu" || win.shot === "app-internet")
                    menu.open();
                else if (win.shot === "app-remove")
                    removeDialog.open();
                else if (win.shot === "app-about")
                    aboutDialog.open();
            }
        }
    }

    Component {
        id: appsShot

        Item {
            Image {
                source: win.screens + "/settings-general.png"
            }

            SettingsFrame {
                x: 252
                y: 36
                width: 1188
                height: 840

                InstalledApps {
                    id: list

                    width: parent.width
                    apps: win.shot === "apps-empty" ? [] : win.apps
                    Component.onCompleted: {
                        if (win.shot === "apps-menu")
                            Qt.callLater(() => list.rows.itemAt(1).openMenu());
                        else if (win.shot === "apps-remove")
                            list.askRemove(win.apps[1]);
                    }
                }
            }
        }
    }

    Component {
        id: icons

        Item {
            Caption {
                x: 40
                y: 28
                text: "in LLM Panel: 16 · 18 title bar · 24 · 28 list · 32 · 48 dialog · 64"
            }

            Column {
                x: 40
                y: 52
                spacing: 14

                Repeater {
                    model: ["Pomodoro Timer", "Budget planner", "Unit converter", "Color picker", "Markdown notes", "Notes", "Таймер"]

                    Row {
                        id: line

                        required property string modelData

                        spacing: 14

                        Repeater {
                            model: [16, 18, 24, 28, 32, 48, 64]

                            AppIcon {
                                required property int modelData

                                anchors.bottom: parent.bottom
                                name: line.modelData
                                size: modelData
                            }
                        }
                    }
                }
            }

            Caption {
                x: 560
                y: 28
                text: "launchers (1/16 margin), dark and light menus"
            }

            Row {
                x: 560
                y: 52
                spacing: 0

                Repeater {
                    model: [Theme.bg2, "#f3f3f5"]

                    Rectangle {
                        id: menuBack

                        required property color modelData

                        width: 200
                        height: 330
                        color: modelData

                        Column {
                            anchors.centerIn: parent
                            spacing: 12

                            Repeater {
                                model: [["Pomodoro Timer", 128], ["Budget planner", 64], ["Unit converter", 48], ["Notes", 32]]

                                AppIcon {
                                    required property var modelData

                                    anchors.horizontalCenter: parent.horizontalCenter
                                    name: modelData[0]
                                    size: modelData[1]
                                    margin: modelData[1] / 16
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
