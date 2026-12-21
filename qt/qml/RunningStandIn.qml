pragma ComponentBehavior: Bound
import QtQuick

// A stand-in for the engine's list of processes: plain rows with the roles RunningWatch.qml names,
// and what the engine does when asked (Stop: "stopping", then the row goes). The galleries use it;
// the port step gives RunningWatch the engine's own model instead and wires the pieces' signals to
// the engine.
QtObject {
    id: demo

    // which rows: "code" (the Code screen's picture) | "two" | "one" | "failed" (one running, one
    // failed) | "onlyfailed" | "unknown" (one that ended with no exit code known) | "crash" (the
    // morning after one) | "many" | "empty"
    property string scene: "code"
    // the moment the rows' ages are counted back from
    property real t0: Date.now()
    // how long a stopped process takes to go, in ms
    property int stopTakes: 1200
    readonly property ListModel rows: ListModel {}
    readonly property Timer reaper: Timer {
        interval: 100
        repeat: true
        onTriggered: demo.reap()
    }
    property int made: 0

    function add(kind: string, label: string, project: string, status: string, age: int, addresses: string, exitCode: int, ran: int) {
        demo.made++;
        demo.rows.append({
            "key": "p" + demo.made,
            "kind": kind,
            "label": label,
            "project": project === "" ? "" : "/home/you/code/" + project,
            "status": status,
            "exitCode": exitCode,
            "startedMs": demo.t0 - age * 1000,
            "endedMs": ran >= 0 ? demo.t0 - age * 1000 + ran * 1000 : 0,
            "addresses": addresses,
            "goneAt": 0
        });
    }

    function fill() {
        demo.rows.clear();
        const site = "npm run dev --prefix site";
        const tests = "cargo watch -x \"test --test bucket\"";
        if (demo.scene === "code") {
            demo.add("background", "npm run dev", "fieldnotes", "running", 7398, "localhost:3000", 0, -1);
            demo.add("terminal", "zsh", "tollbooth", "running", 2472, "", 0, -1);
            demo.add("process", "uvx mcp-server-fetch", "tollbooth", "running", 2470, "", 0, -1);
            demo.add("background", "cargo doc --no-deps", "tollbooth", "exited", 1790, "", 0, 38);
            demo.add("background", "python3 -m http.server 8000 --bind 127.0.0.1 --directory target/doc", "tollbooth", "stopping", 1600, "localhost:8000", 0, -1);
            demo.add("background", site, "tollbooth", "running", 724, "localhost:5173", 0, -1);
            demo.add("background", tests, "tollbooth", "running", 721, "", 0, -1);
        } else if (demo.scene === "two") {
            demo.add("background", site, "tollbooth", "running", 2832, "localhost:5173", 0, -1);
            demo.add("background", tests, "tollbooth", "running", 2829, "", 0, -1);
        } else if (demo.scene === "one") {
            demo.add("background", site, "tollbooth", "running", 724, "localhost:5173", 0, -1);
        } else if (demo.scene === "failed") {
            demo.add("background", site, "tollbooth", "running", 2832, "localhost:5173", 0, -1);
            demo.add("background", "npm run build --prefix site", "tollbooth", "exited", 300, "", 1, 8);
        } else if (demo.scene === "onlyfailed") {
            demo.add("background", "npm run build --prefix site", "tollbooth", "exited", 300, "", 1, 8);
        } else if (demo.scene === "unknown") {
            demo.add("process", "python3 -m http.server 8003", "tollbooth", "exited", 1600, "", -1, 700);
        } else if (demo.scene === "crash") {
            demo.add("leftover", site, "tollbooth", "running", 5190, "localhost:5173", 0, -1);
            demo.add("leftover", tests, "tollbooth", "running", 5187, "", 0, -1);
            demo.add("background", "npm run build --prefix site -- --outDir ../target/site", "tollbooth", "exited", 300, "", 1, 8);
            demo.add("terminal", "zsh", "tollbooth", "running", 130, "", 0, -1);
        } else if (demo.scene === "many") {
            demo.add("background", "npm run dev", "fieldnotes", "running", 7398, "localhost:3000", 0, -1);
            demo.add("terminal", "zsh", "tollbooth", "running", 2472, "", 0, -1);
            demo.add("process", "uvx mcp-server-fetch", "tollbooth", "running", 2470, "", 0, -1);
            demo.add("background", site, "tollbooth", "running", 724, "localhost:5173", 0, -1);
            demo.add("background", tests, "tollbooth", "running", 721, "", 0, -1);
            demo.add("background", "docker compose up", "tollbooth", "running", 600, "localhost:8080 localhost:5432", 0, -1);
            demo.add("background", "npm run storybook --prefix site", "tollbooth", "running", 8, "localhost:6006 localhost:6007 localhost:6008 localhost:6009", 0, -1);
        }
    }

    function find(key: string): int {
        for (let i = 0; i < demo.rows.count; i++) {
            if (demo.rows.get(i).key === key)
                return i;
        }
        return -1;
    }

    function stopAt(i: int) {
        if (i < 0 || demo.rows.get(i).status !== "running")
            return;
        demo.rows.setProperty(i, "status", "stopping");
        demo.rows.setProperty(i, "goneAt", Date.now() + demo.stopTakes);
        demo.reaper.start();
    }

    function stop(key: string) {
        demo.stopAt(demo.find(key));
    }

    function stopAll() {
        for (let i = 0; i < demo.rows.count; i++)
            demo.stopAt(i);
    }

    function stopLeftover() {
        for (let i = 0; i < demo.rows.count; i++) {
            if (demo.rows.get(i).kind === "leftover")
                demo.stopAt(i);
        }
    }

    function dismiss(key: string) {
        const i = demo.find(key);
        if (i >= 0 && demo.rows.get(i).status !== "running" && demo.rows.get(i).status !== "stopping")
            demo.rows.remove(i);
    }

    function clearEnded() {
        for (let i = demo.rows.count - 1; i >= 0; i--) {
            const s = demo.rows.get(i).status;
            if (s !== "running" && s !== "stopping")
                demo.rows.remove(i);
        }
    }

    // a process the user stopped leaves the list by itself
    function reap() {
        let waiting = false;
        for (let i = demo.rows.count - 1; i >= 0; i--) {
            const at = demo.rows.get(i).goneAt;
            if (at <= 0)
                continue;
            if (at <= Date.now())
                demo.rows.remove(i);
            else
                waiting = true;
        }
        if (!waiting)
            demo.reaper.stop();
    }

    onSceneChanged: fill()
    Component.onCompleted: fill()
}
