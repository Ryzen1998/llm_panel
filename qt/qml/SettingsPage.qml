pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Settings, a page in place of the chat (design/screens/settings-*.png, SPEC section 7): a header
// with the search, the pages down the left, and the page picked in a 704 px column. While the search
// has words, every page shows the sections that have them. Esc clears the search, then closes.
// MCP servers is a page of its own over the whole content (McpPage); the search still finds it.
// Code agent comes with a later step. Setup wizard… asks the window to show the wizard.
Rectangle {
    id: page

    property string current: "general"
    readonly property alias search: searchField
    readonly property alias flick: flickable
    readonly property alias memorySheet: memoryPg
    readonly property alias modelSheet: modelPg
    readonly property alias chatSheet: chatPg
    readonly property alias appsSheet: appsPg
    readonly property alias codeSheet: codePg
    readonly property alias mcp: mcpPg
    // the MCP page fills the content while it is picked and the search is empty
    readonly property bool mcpShown: current === "mcp" && !SettingsSearch.active
    readonly property var pages: [
        {
            key: "general",
            icon: "sliders-horizontal",
            text: qsTr("General")
        },
        {
            key: "chat",
            icon: "message-square",
            text: qsTr("Chat")
        },
        {
            key: "model",
            icon: "cpu",
            text: qsTr("Model")
        },
        {
            key: "code",
            icon: "code-xml",
            text: qsTr("Code agent")
        },
        {
            key: "mcp",
            icon: "plug",
            text: qsTr("MCP servers"),
            count: mcpPg.count
        },
        {
            key: "apps",
            icon: "app-window",
            text: qsTr("Apps"),
            count: appsPg.apps.length
        },
        {
            key: "memory",
            icon: "brain",
            text: qsTr("Memory"),
            count: memoryPg.note.facts.length
        },
        {
            key: "shortcuts",
            icon: "keyboard",
            text: qsTr("Shortcuts")
        }
    ]

    signal closed
    signal logAsked
    signal toast(string words, bool bad)
    signal setupAsked
    signal glimmerAsked

    // opens on a page ("" keeps the last one), with the search empty and the page at its top
    function show(which: string) {
        if (which !== "")
            current = which;
        searchField.clear();
        if (current === "mcp")
            mcpPg.open();
        flickable.contentY = 0;
        memoryPg.refresh();
        visible = true;
        // the page has the keys (Esc), not the search: the design shows it at rest
        Qt.callLater(() => page.forceActiveFocus(Qt.OtherFocusReason));
    }

    function pick(which: string) {
        current = which;
        searchField.clear();
        flickable.contentY = 0;
        if (which === "mcp")
            mcpPg.open();
    }

    // Esc: the search is cleared, then the page closes
    function back() {
        if (searchField.text !== "")
            searchField.clear();
        else
            page.closed();
    }

    color: Theme.bg1
    visible: false
    Keys.onEscapePressed: back()
    // (from the page itself, which has the keys when it opens)
    Keys.onTabPressed: firstFence.step(true)
    Keys.onBacktabPressed: lastFence.step(false)

    TabFence {
        id: firstFence

        other: lastFence
    }

    // a page in the list: its icon and name, a count or the version at the right
    component NavRow: AbstractButton {
        id: nav

        property string key
        property string iconName
        property string count: ""
        readonly property bool picked: page.current === key && !SettingsSearch.active

        width: parent ? parent.width : 0
        height: Math.round(28 * Theme.zoom)
        hoverEnabled: true
        focusPolicy: Qt.TabFocus

        background: Rectangle {
            color: nav.picked ? Theme.selectTint : nav.down ? Theme.pressTint : nav.hovered ? Theme.hoverTint : "transparent"

            Rectangle {
                visible: nav.picked
                width: 2
                height: parent.height
                color: Theme.accent
            }

            FocusRing {
                visible: nav.visualFocus
            }
        }

        contentItem: Item {
            Icon {
                x: Math.round(13 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                name: nav.iconName
                size: Theme.iconSm
                color: nav.picked ? Theme.text : Theme.textMuted
            }

            Text {
                x: Math.round(33 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                text: nav.text
                color: nav.picked || nav.hovered ? Theme.text : Theme.textDim
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            Text {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                text: nav.count
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
            }
        }
    }

    Item {
        id: head

        width: parent.width
        height: Math.round(36 * Theme.zoom)

        Row {
            x: Math.round(16 * Theme.zoom)
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space8

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: "settings"
                size: Theme.iconSm
                color: Theme.textDim
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Settings")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }
        }

        Field {
            id: searchField

            objectName: "settingsSearch"
            anchors.right: close.left
            anchors.rightMargin: Theme.space6
            anchors.verticalCenter: parent.verticalCenter
            width: Math.round(220 * Theme.zoom)
            iconName: "search"
            placeholderText: qsTr("Search settings")
            onTextChanged: {
                SettingsSearch.query = text;
                flickable.contentY = 0;
            }
            Keys.onEscapePressed: event => {
                if (text !== "") {
                    clear();
                    event.accepted = true;
                } else {
                    event.accepted = false;
                }
            }
        }

        IconButton {
            id: close

            anchors.right: parent.right
            anchors.rightMargin: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            size: "sm"
            iconName: "x"
            text: qsTr("Close Settings")
            hint: "Esc"
            onClicked: page.closed()
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    Item {
        id: side

        y: head.height
        width: Theme.settingsNavWidth
        height: parent.height - y

        Column {
            y: Theme.space10
            width: parent.width - 1

            Repeater {
                model: page.pages

                NavRow {
                    required property var modelData

                    objectName: "nav-" + modelData.key
                    key: modelData.key
                    iconName: modelData.icon
                    text: modelData.text
                    count: modelData.count !== undefined && modelData.count > 0 ? String(modelData.count) : ""
                    onClicked: page.pick(key)
                }
            }

            Item {
                width: parent.width
                height: 2 * Theme.space8 + 1

                Rectangle {
                    y: Theme.space8
                    width: parent.width
                    height: 1
                    color: Theme.line
                }
            }

            NavRow {
                key: "setup"
                iconName: "wand-sparkles"
                text: qsTr("Setup wizard…")
                onClicked: page.setupAsked()
            }

            NavRow {
                objectName: "nav-about"
                key: "about"
                iconName: "info"
                text: qsTr("About")
                count: Backend.version
                onClicked: page.pick(key)
            }
        }

        Rectangle {
            anchors.right: parent.right
            width: 1
            height: parent.height
            color: Theme.line
        }
    }

    Flickable {
        id: flickable

        x: side.width
        y: head.height
        width: parent.width - x
        height: parent.height - y
        visible: !page.mcpShown
        clip: true
        contentWidth: width
        contentHeight: sheets.height + Math.round(19 * Theme.zoom) + Theme.space32
        boundsBehavior: Flickable.StopAtBounds

        ScrollBar.vertical: Scroller {}

        Column {
            id: sheets

            readonly property int column: Math.min(Math.round(704 * Theme.zoom), flickable.width - 2 * Theme.space32)
            readonly property bool anyFound: {
                for (const c of children)
                    if (c.found === true)
                        return true;
                return false;
            }

            x: Math.round((flickable.width - column) / 2)
            y: Math.round(19 * Theme.zoom)
            width: column
            spacing: SettingsSearch.active ? Math.round(15 * Theme.zoom) : 0

            SettingsGeneral {
                current: page.current
            }

            SettingsChat {
                id: chatPg

                current: page.current
                onMemoryAsked: page.pick("memory")
            }

            SettingsModel {
                id: modelPg

                current: page.current
                onLogAsked: page.logAsked()
                onGlimmerAsked: page.glimmerAsked()
            }

            SettingsCode {
                id: codePg

                current: page.current
                onToast: (words, bad) => page.toast(words, bad)
            }

            // what the search finds of the MCP page
            SettingsSheet {
                key: "mcp"
                current: page.current

                SettingSection {
                    title: qsTr("MCP servers")
                    caption: qsTr("tools for the coding agent")
                    first: true

                    SettingRow {
                        label: qsTr("Your servers")
                        desc: qsTr("Add, check, switch off or remove the servers the coding agent can use; copy one from another app, or install one from the catalog.")
                        words: qsTr("mcp servers tools install catalog registry paste json add server project")
                        rule: false

                        PushButton {
                            text: qsTr("Open")
                            onClicked: page.pick("mcp")
                        }
                    }
                }
            }

            SettingsApps {
                id: appsPg

                current: page.current
                onToast: (words, bad) => page.toast(words, bad)
            }

            SettingsMemory {
                id: memoryPg

                current: page.current
                onToast: (words, bad) => page.toast(words, bad)
            }

            SettingsShortcuts {
                current: page.current
            }

            SettingsAbout {
                current: page.current
                onSetupAsked: page.setupAsked()
            }

            Text {
                visible: SettingsSearch.active && !sheets.anyFound
                width: parent.width
                topPadding: Theme.space32
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("No setting has “%1”.").arg(SettingsSearch.query.trim())
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }
        }
    }

    McpPage {
        id: mcpPg

        objectName: "mcp-page"
        x: side.width
        y: head.height
        width: parent.width - x
        height: parent.height - y
        visible: page.mcpShown
        onToast: (words, bad) => page.toast(words, bad)
    }

    TabFence {
        id: lastFence

        last: true
        other: firstFence
    }
}
