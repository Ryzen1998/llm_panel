pragma ComponentBehavior: Bound
import QtQuick

// A stand-in for the engine's list of processes: plain rows with the roles RunningWatch.qml names,
// and what the engine does when asked (Stop: "stopping", then the row leaves). The galleries use
// it; the port step gives RunningWatch the engine's own model instead and wires the pieces' signals
// to the engine.
QtObject {
    id: demo

    // which rows: "code" (the Code screen's picture) | "two" | "one" | "crash" (the morning after
    // one) | "many" | "empty"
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

    function add(kind: string, label: string, project: string, status: string, age: int, addresses: string) {
        demo.made++;
        demo.rows.append({
            "key": "p" + demo.made,
            "kind": kind,
            "label": label,
            "project": "/home/you/code/" + project,
            "status": status,
            "startedMs": demo.t0 - age * 1000,
            "addresses": addresses,
            "goneAt": 0
        });
    }

    function fill() {
        demo.rows.clear();
        demo.made = 0;
        const site = "npm run dev --prefix site";
        const tests = "cargo watch -x \"test --test bucket\"";
        const docs = "python3 -m http.server 8000 --bind 127.0.0.1 --directory target/doc";
        if (demo.scene === "code") {
            demo.add("background", "npm run dev", "fieldnotes", "running", 7398, "localhost:3000");
            demo.add("terminal", "zsh", "tollbooth", "running", 2472, "");
            demo.add("other", docs, "tollbooth", "stopping", 1600, "localhost:8000");
            demo.add("background", site, "tollbooth", "running", 724, "localhost:5173");
            demo.add("background", tests, "tollbooth", "running", 721, "");
        } else if (demo.scene === "two") {
            demo.add("background", site, "tollbooth", "running", 2832, "localhost:5173");
            demo.add("background", tests, "tollbooth", "running", 2829, "");
        } else if (demo.scene === "one") {
            demo.add("background", site, "tollbooth", "running", 724, "localhost:5173");
        } else if (demo.scene === "crash") {
            demo.add("background", site, "tollbooth", "fromLastTime", 5190, "localhost:5173");
            demo.add("background", tests, "tollbooth", "fromLastTime", 5187, "");
            demo.add("terminal", "zsh", "tollbooth", "running", 130, "");
        } else if (demo.scene === "many") {
            demo.add("background", "npm run dev", "fieldnotes", "running", 7398, "localhost:3000");
            demo.add("terminal", "zsh", "tollbooth", "running", 2472, "");
            demo.add("other", docs, "tollbooth", "running", 1600, "localhost:8000");
            demo.add("background", site, "tollbooth", "running", 724, "localhost:5173");
            demo.add("background", tests, "tollbooth", "running", 721, "");
            demo.add("background", "docker compose up", "tollbooth", "running", 600, "localhost:8080 localhost:5432");
            demo.add("background", "npm run storybook --prefix site", "tollbooth", "running", 8, "localhost:6006 localhost:6007 localhost:6008 localhost:6009");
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
        if (i < 0 || demo.rows.get(i).status === "stopping")
            return;
        demo.rows.setProperty(i, "status", "stopping");
        demo.rows.setProperty(i, "goneAt", Date.now() + demo.stopTakes);
        demo.reaper.start();
    }

    // the engine's stop(id)
    function stop(key: string) {
        demo.stopAt(demo.find(key));
    }

    // the engine's stop_all()
    function stopAll() {
        for (let i = 0; i < demo.rows.count; i++)
            demo.stopAt(i);
    }

    // a process that was stopped leaves the list by itself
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
