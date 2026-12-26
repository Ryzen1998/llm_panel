pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Settings › Code agent (design/screens/settings-code.png, settings-code-limits.png): General (the
// engine, the Think level, memory, screenshots, the projects with their modes and run commands, the
// terminal) and Limits, the agent's own settings (AgentSettings, on AgentPrefs: read from the
// running DeepSeek Harness). Settings' search looks through both tabs.
SettingsSheet {
    id: pg

    property string tab: "general"
    readonly property alias prefsObj: prefs
    readonly property var engine: JSON.parse(prefs.engine())
    readonly property var projects: pg.s.code_projects || []
    readonly property var modes: pg.s.code_modes || ({})
    readonly property var runs: pg.s.code_run || ({})
    readonly property string level: pg.s.code_think === false ? "off" : (pg.s.code_effort || "high")
    readonly property var web: JSON.parse(prefs.search)
    // the key's field shows again over a saved key
    property bool replacingKey: false
    readonly property alias searchDialog: searxng
    readonly property alias keyInput: keyField
    readonly property bool limitsShown: SettingsSearch.active ? limits.shown : tab === "limits"

    signal toast(string words, bool bad)

    function home(p: string): string {
        return Backend.tilde(p);
    }

    function base(p: string): string {
        const parts = p.split("/").filter(x => x !== "");
        return parts.length ? parts[parts.length - 1] : p;
    }

    function setMode(dir: string, mode: string) {
        const m = Object.assign({}, modes);
        if (mode === "ask")
            delete m[dir];
        else
            m[dir] = mode;
        set("code_modes", m);
    }

    function setRun(dir: string, cmd: string) {
        const r = Object.assign({}, runs);
        if (cmd.trim() === "")
            delete r[dir];
        else
            r[dir] = cmd.trim();
        set("code_run", r);
    }

    function saveKey() {
        if (keyField.text.trim() !== "")
            prefs.saveSearchKey(keyField.text);
    }

    // where the agent's words go, and what to expect of it
    function searchWords(): string {
        if (web.service === "Tavily")
            return qsTr("The agent's search words go to Tavily, with your key.");
        if (web.service === "SearXNG")
            return qsTr("The agent's search words go to your own server, which asks other search engines.");
        if (web.service === "DuckDuckGo")
            return qsTr("The agent's search words go to DuckDuckGo. It needs no key, but can block searches after a few. A free Tavily key is the dependable way.");
        return "";
    }

    function forget(dir: string) {
        set("code_projects", projects.filter(p => p !== dir));
        const m = Object.assign({}, modes);
        delete m[dir];
        set("code_modes", m);
        const r = Object.assign({}, runs);
        delete r[dir];
        set("code_run", r);
    }

    // the rows as AgentSettings reads them, changed in place
    function sync(list: ListModel, json: string) {
        const rows = JSON.parse(json || "[]");
        if (list.count !== rows.length) {
            list.clear();
            for (const r of rows)
                list.append(r);
            return;
        }
        for (let i = 0; i < rows.length; i++) {
            const was = list.get(i);
            for (const k in rows[i])
                if (was[k] !== rows[i][k])
                    list.setProperty(i, k, rows[i][k]);
        }
    }

    key: "code"
    onVisibleChanged: if (visible) {
        prefs.load();
        prefs.loadSearch();
    }
    onTabChanged: if (tab === "limits")
        prefs.load()

    AgentPrefs {
        id: prefs

        onRowsChanged: pg.sync(rowModel, rows)
        onSearchChanged: if (pg.web.key && pg.web.busy === "" && !pg.web.problem && keyField.text !== "") {
            keyField.text = "";
            pg.replacingKey = false;
        }
        onChoicesChanged: pg.sync(choiceModel, choices)
    }

    ListModel {
        id: rowModel
    }

    ListModel {
        id: choiceModel
    }

    component TabButton: AbstractButton {
        id: tb

        property string key
        readonly property bool current: pg.tab === key

        height: parent ? parent.height : 0
        implicitWidth: tabText.implicitWidth + Theme.space12
        hoverEnabled: true
        focusPolicy: Qt.TabFocus
        onClicked: pg.tab = key

        background: Item {
            Rectangle {
                anchors.bottom: parent.bottom
                anchors.horizontalCenter: parent.horizontalCenter
                width: tabText.implicitWidth + Theme.space4
                height: 2
                visible: tb.current
                color: Theme.accent
            }

            FocusRing {
                visible: tb.visualFocus
            }
        }

        contentItem: Item {
            Text {
                id: tabText

                anchors.centerIn: parent
                text: tb.text
                color: tb.current || tb.hovered ? Theme.text : Theme.textDim
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: tb.current ? Theme.weightStrong : Theme.weightRegular
            }
        }
    }

    // General | Limits (none while searching: the search shows both)
    Item {
        visible: !SettingsSearch.active
        width: parent.width
        height: Math.round(36 * Theme.zoom)

        Row {
            x: -Theme.space6
            height: parent.height
            spacing: Theme.space8

            TabButton {
                objectName: "code-tab-general"
                key: "general"
                text: qsTr("General")
            }

            TabButton {
                objectName: "code-tab-limits"
                key: "limits"
                text: qsTr("Limits")
            }
        }

        Text {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            visible: pg.tab === "limits"
            text: qsTr("a change applies from the agent's next step")
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.fontSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    SettingSection {
        visible: shown && (SettingsSearch.active || pg.tab === "general")
        title: qsTr("Code agent")
        caption: qsTr("the agent on the Code screen")
        first: SettingsSearch.active

        SettingRow {
            label: qsTr("Engine")
            desc: pg.engine.installed ? qsTr("DeepSeek Harness%1, in %2. LocalLM starts it with a privacy layer that turns off everything that reaches DeepSeek.").arg(pg.engine.version ? " " + pg.engine.version : "").arg(pg.home(pg.engine.folder)) : qsTr("DeepSeek Harness isn't installed. LocalLM looks for it in %1.").arg(pg.home(pg.engine.folder))
            words: qsTr("deepseek harness dsh engine privacy installed")

            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6

                StatusDot {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: pg.engine.installed ? "ok" : "bad"
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: pg.engine.installed ? qsTr("installed") : qsTr("not installed")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }
        }

        SettingRow {
            label: qsTr("Thinking effort")
            desc: qsTr("For coding sessions. Chat keeps its own level.")
            words: qsTr("think reasoning effort level")

            Dropdown {
                id: thinkButton

                objectName: "codeThink"
                anchors.verticalCenter: parent.verticalCenter
                text: ({
                        "off": qsTr("Off"),
                        "low": qsTr("Low"),
                        "high": qsTr("High"),
                        "max": qsTr("Max")
                    })[pg.level] || qsTr("High")
                onClicked: thinkMenu.openUnder(thinkButton, true)
            }
        }

        SettingRow {
            label: qsTr("Memory in coding sessions")
            desc: qsTr("Gives the agent the same memory note as Chat.")
            words: qsTr("memory note facts")

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: pg.s.memory === true
                onClicked: pg.set("memory", !checked)
            }
        }

        SettingRow {
            label: qsTr("Screenshots")
            desc: qsTr("The agent can look at your screen with its screenshot tool; Ask mode asks first. The newest 20 are kept.")
            words: qsTr("screenshot screen picture")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                iconName: "folder-open"
                text: qsTr("Open folder")
                onClicked: Backend.openFolder("screenshots", "")
            }
        }
    }

    SettingSection {
        objectName: "webSearch"
        visible: shown && (SettingsSearch.active || pg.tab === "general")
        title: qsTr("Web search")
        caption: qsTr("for the agent, in every mode")

        SettingRow {
            label: qsTr("Used now")
            desc: pg.searchWords() + (pg.web.note !== "" && !(pg.web.problem && pg.web.problem.text === pg.web.note) ? " " + pg.web.note : "") + pg.web.error
            words: qsTr("web search internet tavily searxng duckduckgo provider")

            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space6

                StatusDot {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: pg.web.error !== "" ? "bad" : pg.web.note !== "" ? "busy" : pg.web.service !== "" ? "ok" : ""
                }

                Text {
                    objectName: "searchService"
                    anchors.verticalCenter: parent.verticalCenter
                    text: pg.web.error !== "" ? qsTr("unavailable") : pg.web.service
                    color: Theme.textDim
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }
        }

        SettingRow {
            label: qsTr("Tavily key")
            desc: pg.web.problem && pg.web.problem.of === "key" ? pg.web.problem.text : qsTr("1,000 free searches a month. Kept in a file only you can read. ") + (pg.web ? Backend.keysNote() : "")
            words: qsTr("tavily api key web search")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: !pg.web.key
                kind: "ghost"
                iconName: "external-link"
                text: "tavily.com"
                onClicked: Backend.openLink("https://tavily.com")
            }

            Field {
                id: keyField

                anchors.verticalCenter: parent.verticalCenter
                visible: !pg.web.key || pg.replacingKey
                mono: true
                echoMode: TextInput.Password
                placeholderText: qsTr("Paste your key")
                Accessible.name: qsTr("Tavily key")
                onAccepted: pg.saveKey()
            }

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: keyField.visible
                enabled: keyField.text.trim() !== ""
                loading: pg.web.busy === "key"
                text: qsTr("Save")
                onClicked: pg.saveKey()
            }

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: pg.web.key && pg.replacingKey
                text: qsTr("Keep the old one")
                onClicked: {
                    keyField.text = "";
                    pg.replacingKey = false;
                }
            }

            Row {
                anchors.verticalCenter: parent.verticalCenter
                visible: pg.web.key && !pg.replacingKey
                spacing: Theme.space8

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    name: "circle-check"
                    size: Theme.iconSm
                    color: Theme.ok
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    rightPadding: Theme.space8
                    text: qsTr("A key is set")
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                PushButton {
                    text: qsTr("Replace")
                    onClicked: {
                        pg.replacingKey = true;
                        keyField.forceActiveFocus(Qt.TabFocusReason);
                    }
                }

                PushButton {
                    kind: "ghost"
                    text: qsTr("Remove")
                    onClicked: prefs.saveSearchKey("")
                }
            }
        }

        SettingRow {
            label: qsTr("Your SearXNG server")
            desc: {
                const p = pg.web.problem;
                if (p && p.of !== "key" && !searxng.opened)
                    return p.text;
                if (pg.web.tested !== "")
                    return pg.web.tested;
                const s = pg.web.server;
                return s ? s.url + (s.user !== "" ? qsTr(" · as %1").arg(s.user) : "") : qsTr("A search engine you host yourself. Used when there's no Tavily key, or its credits are used up.");
            }
            words: qsTr("searxng server own self hosted web search password")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: !!pg.web.server
                loading: pg.web.busy === "test"
                text: qsTr("Test")
                onClicked: prefs.testSearchServer()
            }

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                text: pg.web.server ? qsTr("Change…") : qsTr("Set up…")
                onClicked: searxng.edit(pg.web.server)
            }

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: !!pg.web.server
                kind: "ghost"
                text: qsTr("Remove")
                onClicked: prefs.saveSearchServer("", "", "remove", "")
            }
        }
    }

    SettingsSearxng {
        id: searxng

        prefs: prefs
    }

    SettingSection {
        visible: shown && (SettingsSearch.active || pg.tab === "general")
        title: qsTr("Projects")
        caption: String(pg.projects.length)

        SettingRow {
            label: qsTr("Folders")
            desc: pg.projects.length ? qsTr("Each project's approval mode and the command Run starts in its terminal.") : qsTr("No project yet: open a folder on the Code screen.")
            words: qsTr("projects folders approval mode ask review turbo plan run command")
            stacked: true
            rule: false

            Column {
                width: parent.width
                visible: pg.projects.length > 0

                Row {
                    width: parent.width
                    height: Math.round(28 * Theme.zoom)

                    Repeater {
                        model: [[qsTr("FOLDER"), 0.5], [qsTr("APPROVAL MODE"), 0.18], [qsTr("RUN COMMAND"), 0.32]]

                        Text {
                            required property var modelData

                            width: parent.width * modelData[1]
                            anchors.verticalCenter: parent.verticalCenter
                            text: modelData[0]
                            color: Theme.textMuted
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeCaps
                            font.letterSpacing: 1
                        }
                    }
                }

                Repeater {
                    model: pg.projects

                    Item {
                        id: proj

                        required property string modelData
                        readonly property string mode: pg.modes[modelData] || "ask"

                        width: parent.width
                        height: Math.round(40 * Theme.zoom)

                        Rectangle {
                            width: parent.width
                            height: 1
                            color: Theme.line
                        }

                        Row {
                            width: parent.width * 0.5 - Theme.space8
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: Theme.space8
                            clip: true

                            Text {
                                text: pg.base(proj.modelData)
                                color: Theme.text
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSize
                            }

                            Text {
                                anchors.baseline: parent.children[0].baseline
                                text: pg.home(proj.modelData)
                                color: Theme.textMuted
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.fontSizeSmall
                                elide: Text.ElideMiddle
                            }
                        }

                        Dropdown {
                            id: modeButton

                            x: parent.width * 0.5
                            width: parent.width * 0.18 - Theme.space12
                            anchors.verticalCenter: parent.verticalCenter
                            text: ({
                                    "ask": qsTr("Ask"),
                                    "review": qsTr("Review"),
                                    "turbo": qsTr("Turbo"),
                                    "plan": qsTr("Plan")
                                })[proj.mode] || qsTr("Ask")
                            onClicked: {
                                modeMenu.dir = proj.modelData;
                                modeMenu.mode = proj.mode;
                                modeMenu.openUnder(modeButton);
                            }
                        }

                        Field {
                            x: parent.width * 0.68
                            width: parent.width * 0.32 - Math.round(36 * Theme.zoom)
                            anchors.verticalCenter: parent.verticalCenter
                            mono: true
                            placeholderText: qsTr("not set")
                            text: pg.runs[proj.modelData] || ""
                            onEditingFinished: if (text.trim() !== (pg.runs[proj.modelData] || ""))
                                pg.setRun(proj.modelData, text)
                        }

                        IconButton {
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            iconName: "x"
                            text: qsTr("Forget %1").arg(pg.base(proj.modelData))
                            onClicked: pg.forget(proj.modelData)
                        }
                    }
                }
            }
        }
    }

    SettingSection {
        visible: shown && (SettingsSearch.active || pg.tab === "general")
        title: qsTr("Terminal")
        caption: qsTr("the panel on the Code screen")

        SettingRow {
            label: qsTr("Shell")
            desc: Qt.platform.os === "windows" ? qsTr("Windows' command prompt. It runs in the project folder, as you: nothing in it asks for approval.") : qsTr("From $SHELL. It runs in the project folder, as you: nothing in it asks for approval.")
            words: qsTr("shell terminal bash fish zsh")

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: pg.engine.shell
                color: Theme.textDim
                font.family: Theme.monoFamily
                font.pixelSize: Theme.fontSizeSmall
            }
        }

        SettingRow {
            label: qsTr("System terminal")
            desc: qsTr("“Open in system terminal” uses the first one found on this computer.")
            words: qsTr("terminal konsole ptyxis kitty alacritty")

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: pg.engine.terminal
                color: Theme.textDim
                font.family: Theme.monoFamily
                font.pixelSize: Theme.fontSizeSmall
            }
        }
    }

    AgentSettings {
        id: limits

        objectName: "agentSettings"
        visible: pg.limitsShown
        width: parent.width
        find: SettingsSearch.active ? SettingsSearch.query : ""
        settings: rowModel
        choices: choiceModel
        phase: prefs.phase
        failure: prefs.failure
        writable: prefs.writable
        conflict: prefs.conflict
        onSaveRequested: (section, key, value) => prefs.save(section, key, value)
        onResetRequested: (section, key) => prefs.reset(section, key)
        onRetryRequested: prefs.load()
        onConflictSeen: prefs.seen()
    }

    PopupMenu {
        id: thinkMenu

        Repeater {
            model: [["off", qsTr("Off")], ["low", qsTr("Low")], ["high", qsTr("High")], ["max", qsTr("Max")]]

            MenuRow {
                required property var modelData

                text: modelData[1]
                ticked: pg.level === modelData[0]
                tickSpace: true
                onClicked: {
                    thinkMenu.close();
                    Code.act("think", JSON.stringify({
                        "level": modelData[0]
                    }));
                }
            }
        }
    }

    PopupMenu {
        id: modeMenu

        property string dir
        property string mode

        Repeater {
            model: [["ask", qsTr("Ask")], ["review", qsTr("Review")], ["turbo", qsTr("Turbo")], ["plan", qsTr("Plan")]]

            MenuRow {
                required property var modelData

                text: modelData[1]
                ticked: modeMenu.mode === modelData[0]
                tickSpace: true
                onClicked: {
                    modeMenu.close();
                    pg.setMode(modeMenu.dir, modelData[0]);
                }
            }
        }
    }
}
