pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The coding agent's own settings: the Limits tab of Settings › Code agent
// (design/components/settings.png). They are the engine's, read from the running agent; the page
// shows them under their sections' headings and asks for one change at a time. Nothing here keeps
// a value: after `saveRequested` or `resetRequested` a control shows what was asked for until the
// row's `busy` falls, its `value` changes or its `problem` does.
//
// `settings` is the engine's settings in the page's order, with the roles
//   section   string  the engine's name of the setting's section; rows next to each other with the
//                     same one stand under one heading
//   title     string  that heading: "Agent loop"
//   key       string  the engine's name of the setting: "maxParallelToolCalls"
//   label     string  its name: "Tool calls at once"
//   hint      string  what it does, in a sentence or two
//   kind      string  "whole" (a number) | "flag" (on or off) | "model" (a model, or none) |
//                     "models" (a list of models) | "provider" (the Web section's: no control)
//   unit      string  of a number: "" | "ms" | "bytes"
//   value     string  the value now, as JSON: 10, true, null, {"provider": "…", "model": "…"}, a
//                     list of those, "http"
//   standard  string  the default, as JSON
//   min, max  string  a number's limits, in what the engine stores; "" for none
//   served    bool    the agent runs this section's part; when it doesn't, the row can't be changed
//   busy      bool    a change of this setting is on its way to the agent
//   problem   string  why its last change didn't land; "" when nothing is wrong
// The kind is read without regard to case, and by its start: the engine's `Whole` and
// `Provider(Fetch)` are fine as they are.
//
// `choices` is the models the agent offers, with the roles provider and model (the two that name a
// model to the engine) and name (what it is called).
//
// Settings' search reaches it through `find` (the words searched for) and `shown` (whether
// anything here has them), which is what the Settings page's own sections say of themselves.
Item {
    id: page

    property var settings: null
    property var choices: null
    // "reading" | "ready" | "failed" (the settings couldn't be read: `failure` says why)
    property string phase: "ready"
    property string failure: ""
    // false: the agent's profile is read-only, and nothing here can be changed
    property bool writable: true
    // the settings changed elsewhere, so the last change wasn't saved and they were read again
    property bool conflict: false
    // what the rows say together: the depth of subagents, whether agents choose their models and
    // from which, how the web is reached
    property var facts: ({
            "allowed": []
        })
    // Settings' search: the words it holds; "" while it holds none. With words, a setting shows
    // only if its name, its hint or its section's heading has them (as one piece of text, in
    // capitals or not), and a heading only over a setting that shows.
    property string find: ""
    readonly property string sought: find.trim().toLowerCase()
    // something here shows. False while the search has words and no setting here has them (or
    // the settings aren't read): the page then takes no room
    readonly property bool shown: sought === "" || (phase === "ready" && hits.indexOf(true) >= 0)
    // by row: it draws its section's heading; it draws the Web section's line; the search finds it
    property var heads: []
    property var lines: []
    property var hits: []
    // the models the agent offers, as plain values: { provider, model, name }
    property var offered: []
    readonly property AgentSettingWords words: AgentSettingWords {}
    // the settings that only matter while subagents are on
    readonly property var forSubagents: ["maxActiveSubagents", "defaultModel", "enabled", "allowedModels"]
    readonly property string webLine: webWords(facts)

    // `value` is JSON: a number, true or false, null, a model or a list of models
    signal saveRequested(section: string, key: string, value: string)
    signal resetRequested(section: string, key: string)
    // Try again, after the settings couldn't be read
    signal retryRequested
    // the note about a change made elsewhere was closed, or another change was made
    signal conflictSeen

    // A button that goes when it is pressed (Try again, the note's cross) would keep the keyboard
    // while hidden, as Qt has it: the page's first control takes it. (Asked from the page: from a
    // hidden item Qt finds nothing.)
    function passOn(button: Item) {
        if (!button.visible && button.activeFocus)
            page.nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason);
    }

    // the Web section's line, from how pages are fetched and searched
    function webWords(facts: var): string {
        const said = [];
        if (facts.hasFetch)
            said.push(facts.fetch === "http" || facts.fetch === "locallm" ? qsTr("Web pages are fetched directly from this computer.") : facts.fetch ? qsTr("Web pages are fetched through %1.").arg(facts.fetch) : qsTr("The agent can't fetch web pages."));
        if (facts.hasSearch)
            said.push(facts.search === "" || facts.search === "locallm" ? qsTr("Web searches go through LocalLM, to the service set up under General.") : qsTr("Web search uses %1.").arg(facts.search));
        return said.join(" ");
    }

    function parsed(text: string): var {
        if (text === "")
            return undefined;
        try {
            return JSON.parse(text);
        } catch (e) {
            return undefined;
        }
    }

    // a model as one string, "" for none
    function route(v: var): string {
        return v && v.provider !== undefined && v.model !== undefined ? v.provider + "/" + v.model : "";
    }

    function routes(v: var): var {
        return Array.isArray(v) ? v.map(page.route).filter(r => r !== "") : [];
    }

    function same(type: string, a: var, b: var): bool {
        if (type === "whole")
            return page.words.has(a) || page.words.has(b) ? Number(a) === Number(b) : true;
        if (type === "flag")
            return (a === true) === (b === true);
        if (type === "model")
            return page.route(a) === page.route(b);
        if (type === "models")
            return page.routes(a).sort().join("\n") === page.routes(b).sort().join("\n");
        return (a || "") === (b || "");
    }

    // what a model is called: its name if the agent offers it, else the engine's name for it
    function nameOf(v: var): string {
        const named = page.offered.find(o => o.provider === v.provider && o.model === v.model);
        return named ? named.name : v.model;
    }

    // a value as it is written after "default"
    function written(type: string, v: var, unit: string): string {
        if (type === "whole")
            return page.words.shown(v, unit);
        if (type === "flag")
            return v === true ? qsTr("on") : qsTr("off");
        if (type === "model")
            return page.route(v) === "" ? qsTr("same as the agent") : page.nameOf(v);
        const list = Array.isArray(v) ? v.filter(r => page.route(r) !== "") : [];
        return list.length === 0 ? qsTr("none") : list.length === 1 ? page.nameOf(list[0]) : qsTr("%1 models").arg(list.length);
    }

    function gather() {
        const facts = {
            "allowed": []
        };
        const rows = [];
        for (let i = 0; i < scan.count; i++) {
            const f = scan.objectAt(i) as Fact;
            if (!f)
                continue;
            rows.push(f);
            const v = page.parsed(f.value);
            if (f.key === "maxDepth" && page.words.has(v))
                facts.depth = Number(v);
            else if (f.key === "enabled")
                facts.choosing = v === true;
            else if (f.key === "allowedModels")
                facts.allowed = Array.isArray(v) ? v.filter(r => page.route(r) !== "") : [];
            else if (f.key === "fetchProvider") {
                facts.hasFetch = true;
                facts.fetch = v || "";
            } else if (f.key === "searchProvider") {
                facts.hasSearch = true;
                facts.search = v || "";
            }
        }
        const web = page.webWords(facts);
        const has = texts => page.sought === "" || texts.some(t => t.toLowerCase().indexOf(page.sought) >= 0);
        const heads = [];
        const lines = [];
        const hits = [];
        let section = null;
        let headed = false;
        let lined = false;
        for (const f of rows) {
            if (f.section !== section) {
                section = f.section;
                headed = false;
                lined = false;
            }
            const isWeb = f.kind.toLowerCase().startsWith("provider");
            // the Web section's rows draw one line between them: the first has it
            const line = isWeb && !lined;
            lined = lined || isWeb;
            const hit = isWeb ? line && has([f.title, web]) : has([f.title, f.label, f.hint]);
            heads.push(hit && !headed);
            headed = headed || hit;
            lines.push(line);
            hits.push(hit);
        }
        page.facts = facts;
        page.heads = heads;
        page.lines = lines;
        page.hits = hits;
    }

    function offer() {
        const offered = [];
        for (let i = 0; i < catalog.count; i++) {
            const c = catalog.objectAt(i) as Choice;
            if (c)
                offered.push({
                    "provider": c.provider,
                    "model": c.model,
                    "name": c.name
                });
        }
        page.offered = offered;
    }

    implicitWidth: Math.round(704 * Theme.zoom)
    implicitHeight: body.height
    onSoughtChanged: gather()

    // what the page reads of a row to know the rows together
    component Fact: QtObject {
        required property string section
        required property string title
        required property string key
        required property string label
        required property string hint
        required property string kind
        required property string value
    }
    component Choice: QtObject {
        required property string provider
        required property string model
        required property string name
    }
    // a section's heading, with the line under it
    component Head: Item {
        id: head

        property string text: ""
        // nothing stands above it but the tabs
        property bool first: false
        readonly property real gap: Math.round((first ? 18 : 22) * Theme.zoom)

        width: parent ? parent.width : 0
        height: gap + Math.round(20 * Theme.zoom) + Theme.space8 + 1

        Text {
            y: head.gap
            height: Math.round(20 * Theme.zoom)
            verticalAlignment: Text.AlignVCenter
            text: head.text
            color: Theme.text
            textFormat: Text.PlainText
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeTitle
            font.weight: Theme.weightStrong
        }

        Rectangle {
            y: parent.height - 1
            width: parent.width
            height: 1
            color: Theme.lineStrong
        }
    }
    // a note in the column; its child stands at its right end (a button)
    component Note: Item {
        id: note

        // "warn" | "info" | "bad"
        property string tone: "warn"
        property string iconName: "circle-alert"
        property string text: ""
        // small mono text under it: what went wrong, in the agent's words
        property string detail: ""
        // the room above it
        property real gap: Theme.space12
        default property alias end: endSlot.data
        readonly property color ink: tone === "info" ? Theme.textDim : tone === "bad" ? Theme.bad : Theme.warn
        readonly property real pad: Math.round(7 * Theme.zoom)

        width: parent ? parent.width : 0
        height: gap + box.height

        Rectangle {
            id: box

            y: note.gap
            width: parent.width
            height: said.height + 2 * note.pad + 2
            radius: Theme.radius
            color: note.tone === "info" ? Theme.bg2 : note.tone === "bad" ? Theme.badWash : Theme.warnWash
            border.color: Theme.line

            Icon {
                x: Theme.space12 + 1
                y: note.pad + 1 + Math.round(2 * Theme.zoom)
                name: note.iconName
                size: Math.round(13 * Theme.zoom)
                color: note.tone === "info" ? Theme.accent : note.ink
            }

            Column {
                id: said

                x: Theme.space12 + 1 + Math.round(13 * Theme.zoom) + Theme.space8
                y: note.pad + 1
                width: (endSlot.width > 0 ? endSlot.x - Theme.space12 : parent.width - Theme.space10 - 1) - x

                Text {
                    width: parent.width
                    text: note.text
                    color: note.ink
                    wrapMode: Text.WordWrap
                    textFormat: Text.PlainText
                    lineHeightMode: Text.FixedHeight
                    lineHeight: Math.round(17 * Theme.zoom)
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }

                Item {
                    visible: note.detail !== ""
                    width: 1
                    height: Math.round(2 * Theme.zoom)
                }

                Text {
                    objectName: "detail"
                    width: parent.width
                    visible: note.detail !== ""
                    text: note.detail
                    color: Theme.textMuted
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    lineHeightMode: Text.FixedHeight
                    lineHeight: Math.round(16 * Theme.zoom)
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }

            Item {
                id: endSlot

                x: parent.width - width - Math.round(6 * Theme.zoom)
                y: Math.round(5 * Theme.zoom)
                width: childrenRect.width
                height: childrenRect.height
            }
        }
    }

    // the rows, kept so they can be read together
    Instantiator {
        id: scan

        model: page.settings
        onObjectAdded: page.gather()
        onObjectRemoved: page.gather()

        delegate: Fact {
            onSectionChanged: page.gather()
            onTitleChanged: page.gather()
            onLabelChanged: page.gather()
            onHintChanged: page.gather()
            onKindChanged: page.gather()
            onValueChanged: page.gather()
        }
    }

    Instantiator {
        id: catalog

        model: page.choices
        onObjectAdded: page.offer()
        onObjectRemoved: page.offer()

        delegate: Choice {
            onProviderChanged: page.offer()
            onModelChanged: page.offer()
            onNameChanged: page.offer()
        }
    }

    Column {
        id: body

        width: page.width

        // reading
        Item {
            visible: page.phase === "reading" && page.shown
            width: parent.width
            height: Math.round(26 * Theme.zoom) + Math.round(17 * Theme.zoom)

            Row {
                y: Math.round(26 * Theme.zoom)
                height: Math.round(17 * Theme.zoom)
                spacing: Theme.space10

                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                    size: Theme.space12
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Reading the agent's settings…")
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }
        }

        // couldn't be read
        Note {
            objectName: "failed"
            visible: page.phase === "failed" && page.shown
            tone: "bad"
            text: qsTr("The agent's settings couldn't be read.")
            detail: page.failure

            PushButton {
                objectName: "retry"
                size: "sm"
                text: qsTr("Try again")
                onClicked: page.retryRequested()
                onVisibleChanged: page.passOn(this)
            }
        }

        Note {
            objectName: "conflict"
            visible: page.phase === "ready" && page.conflict && page.shown
            text: qsTr("These settings changed elsewhere, so they were read again. Your last change wasn't saved: make it again if you still want it.")

            IconButton {
                objectName: "conflictClose"
                x: Math.round(5 * Theme.zoom)
                y: -1
                size: "sm"
                iconName: "x"
                text: qsTr("Close")
                onClicked: page.conflictSeen()
                onVisibleChanged: page.passOn(this)
            }
        }

        Note {
            objectName: "readOnly"
            visible: page.phase === "ready" && !page.writable && page.shown
            tone: "info"
            iconName: "info"
            text: qsTr("The agent's profile is read-only, so these can't be changed here.")
        }

        Repeater {
            model: page.phase === "ready" ? page.settings : null

            delegate: Column {
                id: e

                required property int index
                required property string section
                required property string title
                required property string key
                required property string label
                required property string hint
                required property string kind
                required property string unit
                required property string value
                required property string standard
                required property var min
                required property var max
                required property bool served
                required property bool busy
                required property string problem
                // "whole" | "flag" | "model" | "models" | "provider…"
                readonly property string type: kind.toLowerCase()
                readonly property bool isWeb: type.startsWith("provider")
                readonly property var now: page.parsed(value)
                readonly property var base: page.parsed(standard)
                // what was asked for, until the agent has answered
                property var asked: undefined
                readonly property var showing: asked !== undefined ? asked : now
                readonly property bool off: !page.writable || !served
                readonly property bool starts: page.heads[index] === true
                // agents can't be let choose while there is nothing to choose from
                readonly property bool lacksModels: key === "enabled" && showing !== true && page.facts.allowed.length === 0
                // the models: the agent's, then those that are on and no longer offered
                readonly property var modelLines: {
                    if (type !== "models")
                        return [];
                    const on = page.routes(showing);
                    const last = page.facts.choosing === true && on.length === 1;
                    const lines = page.offered.map(o => {
                        const isOn = on.indexOf(page.route(o)) >= 0;
                        return {
                            "name": o.name,
                            "meta": o.model,
                            "on": isOn,
                            "state": isOn && last ? "locked" : "",
                            "route": {
                                "provider": o.provider,
                                "model": o.model
                            }
                        };
                    });
                    const known = page.offered.map(page.route);
                    for (const r of Array.isArray(showing) ? showing : []) {
                        if (page.route(r) !== "" && known.indexOf(page.route(r)) < 0)
                            lines.push({
                                "name": r.model,
                                "meta": r.provider,
                                "on": true,
                                "state": last ? "locked" : "gone",
                                "route": r
                            });
                    }
                    return lines;
                }
                // the dropdown's: "Same as the agent", the agent's models, then the chosen one if
                // it is no longer offered
                readonly property var modelOptions: {
                    if (type !== "model")
                        return [];
                    const options = [
                        {
                            "text": qsTr("Same as the agent")
                        }
                    ].concat(page.offered.map(o => ({
                                "text": o.name,
                                "meta": o.model,
                                "route": {
                                    "provider": o.provider,
                                    "model": o.model
                                }
                            })));
                    if (page.route(showing) !== "" && page.offered.map(page.route).indexOf(page.route(showing)) < 0)
                        options.push({
                            "text": showing.model,
                            "note": qsTr("not offered now"),
                            "route": showing
                        });
                    return options;
                }

                // asks the agent for `v`: nothing when it has it, Reset when `v` is the default
                function ask(v: var) {
                    if (e.busy || e.off || page.same(e.type, v, e.now))
                        return;
                    if (page.conflict)
                        page.conflictSeen();
                    e.asked = v;
                    if (page.same(e.type, v, e.base))
                        page.resetRequested(e.section, e.key);
                    else
                        page.saveRequested(e.section, e.key, JSON.stringify(v));
                }

                function reset() {
                    if (e.busy || e.off)
                        return;
                    if (page.conflict)
                        page.conflictSeen();
                    e.asked = e.base === undefined ? null : e.base;
                    page.resetRequested(e.section, e.key);
                }

                // a setting the search doesn't find takes no room
                visible: page.hits[index] !== false
                width: parent ? parent.width : 0
                onBusyChanged: {
                    if (!busy)
                        asked = undefined;
                }
                onValueChanged: asked = undefined
                onProblemChanged: asked = undefined

                // the settings were read again: every row shows what the agent has
                Connections {
                    function onConflictChanged() {
                        if (page.conflict)
                            e.asked = undefined;
                    }

                    target: page
                }

                Head {
                    visible: e.starts
                    // under a search the page follows other sections, so every heading keeps its room
                    first: e.index === 0 && !page.conflict && page.writable && page.sought === ""
                    text: e.title
                }

                Note {
                    visible: e.starts && !e.served
                    tone: "info"
                    iconName: "info"
                    gap: Theme.space10
                    text: qsTr("The agent isn't running this part, so these can't be changed.")
                }

                // the Web section: no control, one plain line
                Item {
                    visible: e.isWeb && page.lines[e.index] === true
                    width: parent.width
                    height: Math.round(11 * Theme.zoom) + webWords.height

                    Text {
                        id: webWords

                        objectName: "web"
                        y: Math.round(11 * Theme.zoom)
                        width: parent.width
                        text: page.webLine
                        color: Theme.textDim
                        wrapMode: Text.WordWrap
                        lineHeightMode: Text.FixedHeight
                        lineHeight: Math.round(17 * Theme.zoom)
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }
                }

                AgentSettingRow {
                    id: row

                    objectName: e.key
                    visible: !e.isWeb
                    width: parent.width
                    label: e.label
                    hint: e.hint
                    limit: e.type === "whole" ? page.words.ceiling(e.unit, e.max) : ""
                    need: e.lacksModels && !e.off ? qsTr("Choose at least one model below first.") : ""
                    problem: number.item && (number.item as AgentSettingNumber).refusal !== "" ? (number.item as AgentSettingNumber).refusal : e.problem
                    standard: page.written(e.type, e.base, e.unit)
                    changed: !e.isWeb && !page.same(e.type, e.showing, e.base)
                    // the list can't go back to none while agents choose from it
                    resettable: !(e.type === "models" && page.facts.choosing === true && page.routes(e.base).length === 0)
                    busy: e.busy
                    idle: page.facts.depth === 0 && page.forSubagents.indexOf(e.key) >= 0
                    off: e.off
                    aside: e.key === "maxDepth" && page.words.has(e.showing) && Number(e.showing) === 0 ? qsTr("subagents off") : ""
                    stacked: e.type === "models"
                    onResetRequested: e.reset()

                    Loader {
                        id: number

                        active: e.type === "whole"

                        sourceComponent: AgentSettingNumber {
                            value: e.showing
                            unit: e.unit
                            min: e.min
                            max: e.max
                            enabled: !e.off
                            readOnly: e.busy
                            Accessible.name: e.label
                            onPicked: stored => e.ask(stored)
                        }
                    }

                    Loader {
                        active: e.type === "flag"

                        sourceComponent: Toggle {
                            enabled: !e.off && !e.lacksModels
                            checked: e.showing === true
                            Accessible.name: e.label
                            // the switch shows what the row says, not what was pressed
                            onClicked: {
                                const want = e.showing !== true;
                                checked = Qt.binding(() => e.showing === true);
                                e.ask(want);
                            }
                        }
                    }

                    Loader {
                        active: e.type === "model"

                        sourceComponent: AgentSettingChoice {
                            enabled: !e.off
                            options: e.modelOptions
                            current: {
                                const at = e.modelOptions.findIndex(o => page.route(o.route) === page.route(e.showing));
                                return at < 0 ? 0 : at;
                            }
                            Accessible.name: e.label
                            onPicked: index => e.ask(index === 0 ? null : e.modelOptions[index].route)
                        }
                    }

                    Loader {
                        active: e.type === "models"
                        width: active ? row.width : 0

                        sourceComponent: AgentSettingModels {
                            lines: e.modelLines
                            off: e.off
                            onFlipped: (index, on) => {
                                const line = e.modelLines[index];
                                const kept = (Array.isArray(e.showing) ? e.showing : []).filter(r => page.route(r) !== "" && page.route(r) !== page.route(line.route));
                                e.ask(on ? kept.concat([line.route]) : kept);
                            }
                        }
                    }
                }
            }
        }
    }
}
