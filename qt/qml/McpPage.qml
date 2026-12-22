pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Settings › MCP servers (design/screens/mcp.png, mcp-machine.png, mcp-catalog.png): three tabs over
// the whole of Settings' content. Installed: the user's list (~/local-llm/mcp.json) and the project's
// own servers with the user's answer for each. On this machine: what other apps have set up, read
// only, looked for each time the page opens; Add copies one in, and an empty Installed tab offers them
// too. Catalog: the official MCP Registry, searched only when the tab is opened.
// Paste JSON and Add server open their dialogs; the data and its files are `Mcp` (mcp_page.rs).
Item {
    id: page

    // "installed" | "machine" | "catalog"
    property string tab: "installed"
    readonly property var installed: JSON.parse(Mcp.installed !== "" ? Mcp.installed : "{}")
    readonly property var machine: JSON.parse(Mcp.machine !== "" ? Mcp.machine : "{}")
    readonly property var catalog: JSON.parse(Mcp.catalog !== "" ? Mcp.catalog : "{}")
    readonly property int count: installed.count || 0
    // the user's own list is empty: other apps' servers are offered under it, and stay there while
    // they are added one by one, until the page is opened again
    readonly property bool bare: !installed.error && (installed.servers || []).length + (installed.broken || []).length === 0
    property bool offering: false
    readonly property var offer: machine.offer || ({count: 0, apps: "", rows: []})
    // the most of them shown there
    readonly property int offerMost: 6
    readonly property alias editor: editDialog
    readonly property alias paste: pasteDialog
    readonly property alias installer: installDialog
    readonly property alias searchField: catalogSearch
    readonly property int pad: Math.round(28 * Theme.zoom)
    // now, for "checked 2 min ago" (moves on every half minute)
    property double now: Date.now()

    signal toast(string words, bool bad)

    onBareChanged: {
        if (bare)
            offering = true;
    }

    function open() {
        Mcp.reload();
        Mcp.scan();
        offering = bare;
        pick(tab);
    }

    function pick(which: string) {
        tab = which;
        if (which === "catalog" && !catalog.shown)
            Mcp.search(catalogSearch.text, false);
        if (which === "catalog")
            Qt.callLater(() => catalogSearch.forceActiveFocus(Qt.OtherFocusReason));
    }

    function edit(name: string) {
        editDialog.load(JSON.parse(Mcp.editor(name)));
    }

    // "checked 2 min ago"
    function ago(at: double): string {
        const s = Math.max(0, Math.round((now - at) / 1000));
        if (s < 60)
            return qsTr("checked just now");
        if (s < 3600)
            return qsTr("checked %1 min ago").arg(Math.round(s / 60));
        return qsTr("checked %1 h ago").arg(Math.round(s / 3600));
    }

    Timer {
        interval: 30000
        repeat: true
        running: page.visible
        onTriggered: page.now = Date.now()
    }

    Connections {
        function onSaid(text, bad) {
            page.toast(text, bad);
            page.now = Date.now();
        }

        target: Mcp
    }

    // a tab: its name, a count, the accent line under the current one
    component TabButton: AbstractButton {
        id: tb

        property string key
        property int count: -1
        readonly property bool current: page.tab === key

        height: parent ? parent.height : 0
        implicitWidth: tabRow.implicitWidth + Theme.space12
        hoverEnabled: true
        focusPolicy: Qt.TabFocus
        onClicked: page.pick(key)

        background: Item {
            Rectangle {
                anchors.bottom: parent.bottom
                anchors.horizontalCenter: parent.horizontalCenter
                width: tabRow.implicitWidth + Theme.space4
                height: 2
                visible: tb.current
                color: Theme.accent
            }

            FocusRing {
                visible: tb.visualFocus
            }
        }

        contentItem: Item {
            Row {
                id: tabRow

                anchors.centerIn: parent
                spacing: Theme.space6

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: tb.text
                    color: tb.current ? Theme.text : tb.hovered ? Theme.text : Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: tb.current ? Theme.weightStrong : Theme.weightRegular
                }

                CountPill {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: tb.count >= 0
                    text: String(Math.max(0, tb.count))
                }
            }
        }
    }

    // a group's heading: "YOUR SERVERS  ~/local-llm/mcp.json"
    component Heading: Row {
        property string title
        property string where: ""

        spacing: Theme.space10
        height: Math.round(32 * Theme.zoom)

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: parent.title
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.capitalization: Font.AllUppercase
            font.letterSpacing: Theme.capsTracking
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: parent.where
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }
    }

    // the icon of a server, in its square
    component ServerIcon: Rectangle {
        property string name: "plug"

        width: Math.round(28 * Theme.zoom)
        height: width
        radius: Theme.radiusSm
        color: Theme.bg2
        border.color: Theme.lineStrong

        Icon {
            anchors.centerIn: parent
            name: parent.name
            size: Theme.iconSm
            color: Theme.textDim
        }
    }

    // one line of mono text: what a server runs
    component Target: Text {
        elide: Text.ElideRight
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
        textFormat: Text.PlainText
    }

    // a line of words under a row: a server's problem, why it didn't start
    component Note: Text {
        property string tone: "bad"

        visible: text !== ""
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        color: tone === "bad" ? Theme.bad : tone === "warn" ? Theme.warn : tone === "ok" ? Theme.ok : Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    // "✓ in your list"
    component InList: Row {
        spacing: Theme.space4

        Icon {
            anchors.verticalCenter: parent.verticalCenter
            name: "check"
            size: Theme.iconSm
            color: Theme.ok
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("in your list")
            color: Theme.ok
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }
    }

    // a server on the user's list, or one of the project's own: icon, name and tag, what it runs, a
    // line of trouble; at the right its state, Check, edit and remove (the user's), its switch
    component ServerRow: Item {
        id: row

        required property var server
        // the project's: its switch is the answer, and it can't be edited here
        property bool project: false
        readonly property var check: server.check || ({})
        readonly property bool checking: check.state === "running"
        readonly property bool failed: check.state === "failed"
        readonly property string standing: server.standing || ""
        readonly property bool on: project ? standing === "on" : !server.disabled
        readonly property string trouble: server.problem ? server.problem : failed ? check.message : standing === "changed" ? qsTr("It runs something else than when you answered, so it's off until you allow it again.") : ""
        readonly property string tag: {
            if (server.problem)
                return qsTr("can't be used");
            if (failed)
                return qsTr("didn't start");
            if (check.state === "ok")
                return check.tools.length === 1 ? qsTr("1 tool") : qsTr("%1 tools").arg(check.tools.length);
            if (standing === "off")
                return qsTr("not allowed");
            if (standing === "new")
                return qsTr("not answered");
            if (standing === "changed")
                return qsTr("changed");
            return "";
        }
        readonly property string tagTone: server.problem || failed ? "bad" : check.state === "ok" ? "ok" : "warn"
        readonly property string state: {
            if (checking)
                return qsTr("checking…");
            if (!project && server.disabled)
                return qsTr("switched off");
            if (project && standing === "on")
                return server.at ? qsTr("allowed on %1").arg(Qt.formatDate(new Date(server.at + "T12:00:00"), "d MMM")) : qsTr("allowed");
            if (check.state === "ok")
                return page.ago(check.at);
            return "";
        }

        width: parent ? parent.width : 0
        height: Math.max(Math.round(52 * Theme.zoom), info.height + 2 * Theme.space10)

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }

        ServerIcon {
            y: Theme.space12
            name: row.server.icon || "plug"
        }

        Column {
            id: info

            x: Math.round(40 * Theme.zoom)
            y: Theme.space10
            width: tools.x - x - Theme.space16
            spacing: Theme.space2

            Row {
                spacing: Theme.space8

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: row.server.name
                    textFormat: Text.PlainText
                    color: row.on ? Theme.text : Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }

                Tag {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: row.tag !== ""
                    text: row.tag
                    tone: row.tagTone
                }
            }

            Target {
                width: parent.width
                text: row.server.target
                color: Theme.textMuted
            }

            Note {
                width: parent.width
                text: row.trouble
                tone: row.standing === "changed" ? "warn" : "bad"
            }

            Note {
                width: parent.width
                tone: "warn"
                text: row.server.envRefs && row.server.envRefs.length > 0 ? qsTr("Uses %1 from the environment, which the agent doesn't pass on: put the values in the server's settings instead.").arg(row.server.envRefs.join(", ")) : ""
            }
        }

        Row {
            id: tools

            anchors.right: parent.right
            y: Math.round(14 * Theme.zoom)
            spacing: Theme.space10

            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6
                visible: row.state !== ""

                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: row.checking
                    size: Theme.iconSm
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: row.state
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                text: qsTr("Check")
                enabled: !row.checking && !row.server.problem
                onClicked: Mcp.check(row.server.key)
            }

            Row {
                anchors.verticalCenter: parent.verticalCenter
                visible: !row.project
                spacing: Theme.space6

                IconButton {
                    size: "sm"
                    iconName: "pencil"
                    text: qsTr("Edit %1").arg(row.server.name)
                    onClicked: page.edit(row.server.name)
                }

                IconButton {
                    size: "sm"
                    iconName: "trash-2"
                    text: qsTr("Remove %1").arg(row.server.name)
                    onClicked: removeDialog.confirm(row.server.name)
                }
            }

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checked: row.on
                enabled: row.standing !== "unusable"
                Accessible.name: row.server.name
                onToggled: {
                    if (row.project)
                        Mcp.setAnswer(row.server.name, checked);
                    else if (!Mcp.setOn(row.server.name, checked))
                        checked = Qt.binding(() => row.on);
                }
            }
        }
    }

    // a server another app has: icon, name, what it runs, notes; at the right its app (where the rows
    // are of several) and Add, or that it's in the list already
    component FoundRow: Item {
        id: found

        required property var modelData
        // its place in what Mcp found
        property int section
        property int server
        property string app: ""
        readonly property var row: modelData.row || modelData

        width: parent ? parent.width : 0
        height: Math.max(Math.round(52 * Theme.zoom), foundInfo.height + 2 * Theme.space10)

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }

        ServerIcon {
            y: Theme.space12
            name: found.row.icon
        }

        Column {
            id: foundInfo

            x: Math.round(40 * Theme.zoom)
            y: Theme.space10
            width: foundTools.x - x - Theme.space16
            spacing: Theme.space2

            Row {
                spacing: Theme.space8

                Text {
                    text: found.row.name
                    textFormat: Text.PlainText
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }

                Tag {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: found.row.off
                    text: qsTr("off there")
                }
            }

            Target {
                width: parent.width
                text: found.row.target
            }

            Repeater {
                model: found.row.notes

                Note {
                    required property string modelData

                    width: foundInfo.width
                    tone: ""
                    text: modelData
                }
            }

            Note {
                width: parent.width
                text: found.row.problem
            }
        }

        Row {
            id: foundTools

            anchors.right: parent.right
            y: Math.round(14 * Theme.zoom)
            height: addButton.height
            spacing: Theme.space12

            Target {
                anchors.verticalCenter: parent.verticalCenter
                visible: found.app !== ""
                text: found.app
            }

            InList {
                anchors.verticalCenter: parent.verticalCenter
                visible: found.row.added
            }

            PushButton {
                id: addButton

                objectName: "mcp-add-" + found.row.name
                anchors.verticalCenter: parent.verticalCenter
                visible: !found.row.added
                size: "sm"
                iconName: "plus"
                text: qsTr("Add")
                enabled: !found.row.problem && !page.installed.error
                Accessible.name: qsTr("Add %1").arg(found.row.name)
                onClicked: Mcp.addFound(found.section, found.server)
            }
        }
    }

    // the tabs, and the buttons that add a server (Paste JSON by its icon where there is less room)
    Item {
        id: bar

        readonly property bool tight: width < Math.round(620 * Theme.zoom)

        width: parent.width
        height: Math.round(40 * Theme.zoom)

        Row {
            x: page.pad - Theme.space6
            height: parent.height
            spacing: Theme.space8

            TabButton {
                objectName: "mcp-tab-installed"
                key: "installed"
                text: qsTr("Installed")
                count: page.count
            }

            TabButton {
                objectName: "mcp-tab-machine"
                key: "machine"
                text: qsTr("On this machine")
                count: page.machine.scanned ? page.machine.count : -1
            }

            TabButton {
                objectName: "mcp-tab-catalog"
                key: "catalog"
                text: qsTr("Catalog")
            }
        }

        Row {
            anchors.right: parent.right
            anchors.rightMargin: page.pad
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space12

            IconButton {
                visible: bar.tight
                iconName: "clipboard-paste"
                text: qsTr("Paste JSON")
                enabled: !page.installed.error
                onClicked: pasteDialog.ask()
            }

            PushButton {
                visible: !bar.tight
                iconName: "clipboard-paste"
                text: qsTr("Paste JSON")
                enabled: !page.installed.error
                onClicked: pasteDialog.ask()
            }

            PushButton {
                kind: "primary"
                iconName: "plus"
                text: qsTr("Add server")
                enabled: !page.installed.error
                onClicked: page.edit("")
            }
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    // ---------------------------------------------------------------- Installed
    Flickable {
        id: installedView

        y: bar.height
        width: parent.width
        height: parent.height - y
        visible: page.tab === "installed"
        clip: true
        contentWidth: width
        contentHeight: installedColumn.height + Theme.space32
        boundsBehavior: Flickable.StopAtBounds

        ScrollBar.vertical: Scroller {}

        Column {
            id: installedColumn

            x: page.pad
            y: Theme.space12
            width: parent.width - 2 * page.pad

            Heading {
                title: qsTr("Your servers")
                where: page.installed.path || ""
            }

            Rectangle {
                width: parent.width
                height: 1
                color: Theme.line
            }

            Note {
                width: parent.width
                topPadding: Theme.space10
                bottomPadding: Theme.space10
                text: page.installed.error || ""
            }

            PushButton {
                visible: !!page.installed.error
                iconName: "refresh-cw"
                text: qsTr("Read it again")
                onClicked: Mcp.reload()
            }

            Text {
                width: parent.width
                visible: !page.installed.error && page.count === 0 && page.machine.scanned === true && page.offer.count === 0
                topPadding: Theme.space12
                bottomPadding: Theme.space12
                wrapMode: Text.Wrap
                text: qsTr("No servers yet. Add one, paste a server's settings, copy one from another app on this machine, or install one from the catalog.")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            Repeater {
                model: page.installed.servers || []

                ServerRow {
                    required property var modelData

                    server: modelData
                }
            }

            Repeater {
                model: page.installed.broken || []

                Item {
                    id: broken

                    required property var modelData

                    width: installedColumn.width
                    height: brokenInfo.height + 2 * Theme.space10

                    Rectangle {
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: 1
                        color: Theme.line
                    }

                    ServerIcon {
                        y: Theme.space12
                    }

                    Column {
                        id: brokenInfo

                        x: Math.round(40 * Theme.zoom)
                        y: Theme.space10
                        width: parent.width - x - Math.round(40 * Theme.zoom)
                        spacing: Theme.space2

                        Row {
                            spacing: Theme.space8

                            Text {
                                text: broken.modelData.name
                                textFormat: Text.PlainText
                                color: Theme.text
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSize
                                font.weight: Theme.weightStrong
                            }

                            Tag {
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTr("can't be used")
                                tone: "bad"
                            }
                        }

                        Note {
                            width: parent.width
                            text: broken.modelData.why
                        }
                    }

                    IconButton {
                        anchors.right: parent.right
                        y: Math.round(14 * Theme.zoom)
                        size: "sm"
                        iconName: "trash-2"
                        text: qsTr("Remove %1").arg(broken.modelData.name)
                        onClicked: removeDialog.confirm(broken.modelData.name)
                    }
                }
            }

            // an empty list: what other apps have, to add from here
            Column {
                width: parent.width
                visible: page.offering && !page.installed.error && page.offer.count > 0

                Text {
                    objectName: "mcp-offer"
                    width: parent.width
                    topPadding: Theme.space12
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: (page.bare ? page.offer.count === 1 ? qsTr("1 server found in %2") : qsTr("%1 servers found in %2") : qsTr("%1 more found in %2")).replace("%1", page.offer.count).replace("%2", page.offer.apps)
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }

                Text {
                    width: parent.width
                    topPadding: Theme.space2
                    bottomPadding: Theme.space12
                    wrapMode: Text.Wrap
                    text: qsTr("LocalLM uses only the servers in your own list. Add copies one into it; the other app stays as it is.")
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                Rectangle {
                    width: parent.width
                    height: 1
                    color: Theme.line
                }

                Repeater {
                    model: page.offering ? page.offer.rows.slice(0, page.offerMost) : []

                    FoundRow {
                        section: modelData.section
                        server: modelData.server
                        app: page.offer.rows.some(r => r.app !== page.offer.rows[0].app) ? modelData.app : ""
                    }
                }

                Item {
                    visible: page.offer.count > page.offerMost
                    width: parent.width
                    height: allButton.height + Theme.space8

                    PushButton {
                        id: allButton

                        objectName: "mcp-offer-all"
                        y: Theme.space8
                        size: "sm"
                        text: qsTr("Show all on this machine")
                        onClicked: page.pick("machine")
                    }
                }
            }

            // the project's own servers
            Column {
                width: parent.width
                visible: page.installed.project !== null && page.installed.project !== undefined
                topPadding: Theme.space12

                Heading {
                    title: qsTr("This project")
                    where: page.installed.project ? page.installed.project.name + " · " + page.installed.project.files : ""
                }

                Rectangle {
                    width: parent.width
                    height: 1
                    color: Theme.line
                }

                Repeater {
                    model: page.installed.project ? page.installed.project.errors.concat([page.installed.project.answersNote]).filter(e => e !== "") : []

                    Note {
                        required property string modelData

                        width: parent.width
                        topPadding: Theme.space6
                        bottomPadding: Theme.space6
                        text: modelData
                        tone: modelData.indexOf("can't be read") >= 0 ? "bad" : "warn"
                    }
                }

                Repeater {
                    model: page.installed.project ? page.installed.project.rows : []

                    ServerRow {
                        required property var modelData

                        server: modelData
                        project: true
                    }
                }

                Repeater {
                    model: page.installed.project ? page.installed.project.broken : []

                    Note {
                        required property var modelData

                        width: parent.width
                        topPadding: Theme.space6
                        text: modelData.name + ": " + modelData.file + ": " + modelData.why
                    }
                }
            }

            Text {
                width: parent.width
                topPadding: Theme.space20
                wrapMode: Text.Wrap
                lineHeight: 1.4
                text: page.installed.project ? qsTr("A project's servers come from its own files, which LocalLM never edits. If what a server runs changes, it asks again.\nThe agent only gets servers that are switched on here.") : qsTr("A server runs on your computer with your permissions; a remote one gets what the agent sends it. Add only servers you trust.\nThe agent only gets servers that are switched on here.")
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }
    }

    // ---------------------------------------------------------------- On this machine
    Flickable {
        y: bar.height
        width: parent.width
        height: parent.height - y
        visible: page.tab === "machine"
        clip: true
        contentWidth: width
        contentHeight: machineColumn.y + machineColumn.height + Theme.space32
        boundsBehavior: Flickable.StopAtBounds

        ScrollBar.vertical: Scroller {}

        Rectangle {
            id: banner

            width: parent.width
            height: bannerText.implicitHeight + 2 * Theme.space10
            color: Theme.bg0

            Icon {
                x: Math.round(12 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                name: "info"
                size: Theme.iconSm
                color: Theme.accent
            }

            Text {
                id: bannerText

                x: Theme.space32
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width - x - Theme.space16
                wrapMode: Text.Wrap
                text: qsTr("Servers that other apps on this computer are set up with. LocalLM only reads their settings: Add copies a server into your own list, and the other app stays as it is.")
                color: Theme.textDim
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Column {
            id: machineColumn

            x: page.pad
            y: banner.height + Theme.space12
            width: parent.width - 2 * page.pad

            Repeater {
                model: page.machine.sections || []

                Column {
                    id: machineSection

                    required property var modelData
                    required property int index

                    width: machineColumn.width
                    bottomPadding: Theme.space12

                    Heading {
                        title: machineSection.modelData.app
                        where: machineSection.modelData.path + (machineSection.modelData.scope ? " · " + machineSection.modelData.scope : "")
                    }

                    Rectangle {
                        width: parent.width
                        height: 1
                        color: Theme.line
                    }

                    Note {
                        width: parent.width
                        topPadding: Theme.space6
                        bottomPadding: Theme.space6
                        text: machineSection.modelData.error
                    }

                    Repeater {
                        model: machineSection.modelData.servers

                        FoundRow {
                            required property int index

                            section: machineSection.index
                            server: index
                        }
                    }
                }
            }

            Text {
                width: parent.width
                visible: page.machine.scanned === true && (page.machine.sections || []).length === 0
                topPadding: Theme.space12
                wrapMode: Text.Wrap
                text: qsTr("None found: no other app on this computer has MCP servers set up in a place LocalLM knows.")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            Row {
                topPadding: Theme.space8
                spacing: Theme.space12

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: (page.machine.nothing || "") !== "" && (page.machine.sections || []).length > 0
                    text: qsTr("Also looked in %1: nothing found.").arg(page.machine.nothing)
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }

                PushButton {
                    anchors.verticalCenter: parent.verticalCenter
                    kind: "ghost"
                    size: "sm"
                    iconName: "refresh-cw"
                    text: qsTr("Look again")
                    onClicked: Mcp.scan()
                }
            }
        }
    }

    // ---------------------------------------------------------------- Catalog
    Item {
        y: bar.height
        width: parent.width
        height: parent.height - y
        visible: page.tab === "catalog"

        Field {
            id: catalogSearch

            objectName: "mcp-catalog-search"
            x: page.pad
            y: Theme.space16
            width: parent.width - x - page.pad - registryNote.width - Theme.space12
            size: "lg"
            iconName: "search"
            placeholderText: qsTr("Search the catalog")
            onTextEdited: searchLater.restart()
            onAccepted: {
                searchLater.stop();
                Mcp.search(text, false);
            }
        }

        Timer {
            id: searchLater

            interval: 450
            onTriggered: Mcp.search(catalogSearch.text, false)
        }

        Row {
            id: registryNote

            anchors.right: parent.right
            anchors.rightMargin: page.pad
            anchors.verticalCenter: catalogSearch.verticalCenter
            spacing: Theme.space6

            Spinner {
                anchors.verticalCenter: parent.verticalCenter
                visible: page.catalog.loading === true
                size: Theme.iconSm
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: {
                    const n = (page.catalog.results || []).length;
                    return qsTr("MCP Registry · %1").arg(n === 1 ? qsTr("1 result") : qsTr("%1 results").arg(n + (page.catalog.more ? "+" : "")));
                }
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        ListView {
            id: catalogList

            objectName: "mcp-catalog-list"
            y: catalogSearch.y + catalogSearch.height + Theme.space8
            width: parent.width
            height: parent.height - y
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: page.catalog.results || []

            ScrollBar.vertical: Scroller {}

            header: Column {
                width: catalogList.width

                Note {
                    x: page.pad
                    width: parent.width - 2 * page.pad
                    topPadding: Theme.space8
                    bottomPadding: Theme.space8
                    text: page.catalog.error ? qsTr("The catalog couldn't be reached: %1").arg(page.catalog.error) : ""
                }

                Text {
                    x: page.pad
                    visible: page.catalog.shown === true && !page.catalog.loading && !page.catalog.error && (page.catalog.results || []).length === 0
                    topPadding: Theme.space12
                    text: qsTr("Nothing found: try another word.")
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }

            footer: Item {
                width: catalogList.width
                height: page.catalog.more ? Math.round(52 * Theme.zoom) : Theme.space16

                PushButton {
                    x: page.pad
                    anchors.verticalCenter: parent.verticalCenter
                    visible: page.catalog.more === true && !page.catalog.loading
                    text: qsTr("Show more")
                    onClicked: Mcp.search(catalogSearch.text, true)
                }
            }

            delegate: Item {
                id: entry

                required property var modelData

                width: catalogList.width
                height: entryInfo.height + 2 * Theme.space10 + 1

                HoverHandler {
                    id: entryHover
                }

                Rectangle {
                    x: page.pad - Theme.space10
                    width: parent.width - 2 * page.pad + 2 * Theme.space10
                    height: parent.height - 1
                    radius: Theme.radiusSm
                    color: entryHover.hovered ? Theme.bg2 : "transparent"
                }

                Rectangle {
                    x: page.pad
                    anchors.bottom: parent.bottom
                    width: parent.width - 2 * page.pad
                    height: 1
                    color: Theme.line
                }

                ServerIcon {
                    x: page.pad
                    y: Math.round(20 * Theme.zoom)
                    name: entry.modelData.icon
                }

                Column {
                    id: entryInfo

                    x: page.pad + Math.round(40 * Theme.zoom)
                    y: Theme.space10
                    width: parent.width - x - page.pad - Math.round(110 * Theme.zoom)
                    spacing: Theme.space2

                    Row {
                        spacing: Theme.space8

                        Text {
                            text: entry.modelData.title
                            textFormat: Text.PlainText
                            color: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                            font.weight: Theme.weightStrong
                        }

                        Text {
                            anchors.baseline: parent.children[0].baseline
                            text: entry.modelData.publisher
                            textFormat: Text.PlainText
                            color: Theme.textMuted
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                        }
                    }

                    Text {
                        width: parent.width
                        visible: text !== ""
                        text: entry.modelData.description
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                        elide: Text.ElideRight
                        color: Theme.textDim
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }

                    Target {
                        width: parent.width
                        visible: text !== ""
                        text: entry.modelData.target
                    }

                    Note {
                        width: parent.width
                        tone: ""
                        text: entry.modelData.why
                    }
                }

                InList {
                    anchors.right: parent.right
                    anchors.rightMargin: page.pad
                    anchors.verticalCenter: parent.verticalCenter
                    visible: entry.modelData.inList
                }

                PushButton {
                    anchors.right: parent.right
                    anchors.rightMargin: page.pad
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !entry.modelData.inList
                    size: "sm"
                    iconName: "download"
                    text: qsTr("Install")
                    enabled: entry.modelData.installable
                    onClicked: installDialog.ask(entry.modelData.n)
                }
            }
        }
    }

    McpEditor {
        id: editDialog

        onDeleteAsked: name => removeDialog.confirm(name)
    }

    McpPaste {
        id: pasteDialog

        onEditAsked: fields => editDialog.load(fields)
    }

    McpInstall {
        id: installDialog

        onAdded: page.pick("installed")
    }

    AskDialog {
        id: removeDialog

        property string name

        function confirm(which: string) {
            name = which;
            title = qsTr("Remove %1?").arg(which);
            text = qsTr("%1 leaves your list in ~/local-llm/mcp.json. Add it again any time.").arg(which);
            open();
        }

        iconName: "trash-2"
        okText: qsTr("Remove")
        cancelText: qsTr("Keep it")
        danger: true
        onAccepted: {
            editDialog.close();
            Mcp.remove(name);
        }
    }
}
