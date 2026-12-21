pragma ComponentBehavior: Bound
import QtQuick

// A stand-in for the engine's settings of the coding agent: the ten rows with the roles
// AgentSettings.qml names, the models the agent offers, and what the engine does when asked (it
// checks a value as the agent would, takes it, or says why not). The galleries use it; the port
// step gives AgentSettings the engine's own models and wires its four signals to the engine
// (design/system/SPEC.md, section 9).
QtObject {
    id: demo

    // which values: "page" (the screen's picture: two changed) | "defaults" | "choosing" (three
    // models offered, agents choose from two) | "last" (agents choose, one model left) | "gone" (a
    // model that is on is no longer offered) | "nosubagents" (depth 0) | "nomodels" (the agent
    // offers none) | "unserved" (the agent doesn't run the Commands part)
    property string scene: "page"
    // how long a change takes to reach the agent, in ms; 0: it answers at once
    property int takes: 0
    property string phase: "ready"
    property string failure: ""
    property bool writable: true
    property bool conflict: false
    // the next change meets one made elsewhere: it isn't saved, and the settings are read again
    property bool stale: false
    // the agent can't be reached
    property bool down: false
    // a setting the agent refuses to change, by its key
    property string refuses: ""
    // what was asked for, oldest first: "save maxDepth 2", "reset timeoutMs"
    property var asked: []
    // the changes on their way: { row, due, land }
    property var flying: []
    readonly property ListModel rows: ListModel {}
    readonly property ListModel choices: ListModel {}
    readonly property Timer clock: Timer {
        interval: 20
        repeat: true
        onTriggered: demo.settle()
    }
    readonly property var qwen: ({
            "provider": "llamacpp",
            "model": "qwen4-unbound"
        })
    readonly property var coder: ({
            "provider": "llamacpp",
            "model": "qwen4-9b-coder"
        })
    readonly property var old: ({
            "provider": "llamacpp",
            "model": "qwen3-coder"
        })

    function add(section: string, title: string, key: string, label: string, hint: string, kind: string, unit: string, value: var, standard: var, min: string, max: string) {
        demo.rows.append({
            "section": section,
            "title": title,
            "key": key,
            "label": label,
            "hint": hint,
            "kind": kind,
            "unit": unit,
            "value": JSON.stringify(value),
            "standard": JSON.stringify(standard),
            "min": min,
            "max": max,
            "served": true,
            "busy": false,
            "problem": ""
        });
    }

    function fill() {
        demo.rows.clear();
        demo.choices.clear();
        demo.flying = [];
        demo.asked = [];
        const s = demo.scene;
        const several = s === "choosing" || s === "last" || s === "gone";
        if (s !== "nomodels")
            demo.choices.append({
                "provider": "llamacpp",
                "model": "qwen4-unbound",
                "name": "Qwen4 35B Unbound"
            });
        if (several) {
            demo.choices.append({
                "provider": "llamacpp",
                "model": "qwen4-9b-coder",
                "name": "Qwen4 9B Coder"
            });
            demo.choices.append({
                "provider": "llamacpp",
                "model": "devstral-24b",
                "name": "Devstral 24B"
            });
        }
        const allowed = s === "choosing" ? [demo.qwen, demo.coder] : s === "last" ? [demo.qwen] : s === "gone" ? [demo.qwen, demo.old] : [];
        demo.add("AgentLoop", "Agent loop", "maxParallelToolCalls", "Tool calls at once", "How many of one step's tool calls may run at the same time, among those that are safe to run together (reading, searching, fetching).", "Whole", "", 10, 10, "1", "");
        demo.add("Subagents", "Subagents", "maxDepth", "Subagent depth", "How many levels of subagents an agent may start. 0 turns subagents off; 1 lets only the main agent start them.", "Whole", "", s === "page" ? 2 : s === "nosubagents" ? 0 : 1, 1, "0", "");
        demo.add("Subagents", "Subagents", "maxActiveSubagents", "Subagents at once", "How many subagents may run at the same time under one main agent, all levels together. Starting one more is refused until one ends.", "Whole", "", 8, 8, "1", "");
        demo.add("SubagentModels", "Subagent models", "defaultModel", "Subagents' model", "The model a subagent gets when the agent doesn't choose one.", "Model", "", s === "choosing" ? demo.coder : s === "gone" ? demo.old : null, null, "", "");
        demo.add("SubagentModels", "Subagent models", "enabled", "Agents choose subagents' models", "Lets an agent choose a model for each subagent it starts, from the models below.", "Flag", "", s === "choosing" || s === "last", false, "", "");
        demo.add("SubagentModels", "Subagent models", "allowedModels", "Models agents may choose", "The models an agent may give a subagent while the switch above is on. At least one.", "Models", "", allowed, [], "", "");
        demo.add("Shell", "Commands", "timeoutMs", "Command time limit", "How long a command may run before the agent stops waiting for it. The command isn't stopped: it moves to the background, where it shows in the Running list.", "Whole", "ms", s === "page" ? 120000 : 60000, 60000, "1", "600000");
        demo.add("Shell", "Commands", "maxOutputBytes", "Output kept per stream", "How much of a command's output, and of its errors, is kept in memory. The rest goes to a temporary file, not lost.", "Whole", "bytes", 64000, 64000, "1", "");
        demo.add("Web", "Web", "fetchProvider", "Fetch provider", "What fetches a web page for the agent.", "Provider(Fetch)", "", "http", "http", "", "");
        demo.add("Web", "Web", "searchProvider", "Search provider", "What searches the web for the agent.", "Provider(Search)", "", null, null, "", "");
        if (s === "unserved") {
            for (const key of ["timeoutMs", "maxOutputBytes"]) {
                const i = demo.at(key);
                demo.rows.setProperty(i, "served", false);
                demo.rows.setProperty(i, "value", "null");
                demo.rows.setProperty(i, "standard", "null");
                demo.rows.setProperty(i, "min", "");
                demo.rows.setProperty(i, "max", "");
            }
        }
    }

    function at(key: string): int {
        for (let i = 0; i < demo.rows.count; i++) {
            if (demo.rows.get(i).key === key)
                return i;
        }
        return -1;
    }

    function now(key: string): var {
        return JSON.parse(demo.rows.get(demo.at(key)).value);
    }

    // The engine's check of a value (`settings::check` and `save`): "" when it is taken.
    function wrong(i: int, v: var): string {
        const r = demo.rows.get(i);
        if (r.kind === "Whole") {
            const lo = r.min === "" ? NaN : Number(r.min);
            const hi = r.max === "" ? NaN : Number(r.max);
            const range = !isNaN(lo) && !isNaN(hi) ? " from " + lo + " to " + hi : !isNaN(lo) ? " of " + lo + " or more" : !isNaN(hi) ? " up to " + hi : "";
            if (typeof v !== "number" || !Number.isInteger(v) || (!isNaN(lo) && v < lo) || (!isNaN(hi) && v > hi))
                return r.label + (r.unit !== "" ? " (" + r.unit + ")" : "") + " must be a whole number" + range + ".";
        }
        if (r.key === "enabled" && v === true && demo.now("allowedModels").length === 0)
            return "Choose at least one model agents may choose first.";
        return "";
    }

    // One change, as the engine makes it: checked, then on its way for `takes` ms, then landed or
    // refused. `v` undefined: back to the default.
    function change(key: string, v: var) {
        const i = demo.at(key);
        if (i < 0)
            return;
        demo.rows.setProperty(i, "problem", "");
        const land = () => {
            const no = v === undefined ? "" : demo.wrong(i, v);
            if (demo.down)
                demo.rows.setProperty(i, "problem", "Not saved: the agent couldn't be reached (connection refused).");
            else if (demo.stale) {
                demo.stale = false;
                demo.conflict = true;
            } else if (demo.refuses === key)
                demo.rows.setProperty(i, "problem", "The agent refused this: Config field \u201c" + key + "\u201d is not volatile.");
            else if (no !== "")
                demo.rows.setProperty(i, "problem", no);
            else
                demo.rows.setProperty(i, "value", v === undefined ? demo.rows.get(i).standard : JSON.stringify(v));
        };
        if (demo.takes <= 0) {
            land();
            return;
        }
        demo.rows.setProperty(i, "busy", true);
        demo.flying = demo.flying.concat([
            {
                "row": i,
                "due": Date.now() + demo.takes,
                "land": land
            }
        ]);
        demo.clock.start();
    }

    function settle() {
        const t = Date.now();
        const left = [];
        for (const f of demo.flying) {
            if (f.due > t) {
                left.push(f);
                continue;
            }
            f.land();
            demo.rows.setProperty(f.row, "busy", false);
        }
        demo.flying = left;
        if (left.length === 0)
            demo.clock.stop();
    }

    // the page's four signals go here
    function save(section: string, key: string, value: string) {
        demo.asked = demo.asked.concat(["save " + key + " " + value]);
        demo.change(key, JSON.parse(value));
    }

    function reset(section: string, key: string) {
        demo.asked = demo.asked.concat(["reset " + key]);
        demo.change(key, undefined);
    }

    function retry() {
        demo.asked = demo.asked.concat(["retry"]);
        demo.failure = "";
        demo.phase = "ready";
    }

    function seen() {
        demo.conflict = false;
    }

    Component.onCompleted: fill()
    onSceneChanged: fill()
}
