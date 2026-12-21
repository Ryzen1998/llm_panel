pragma ComponentBehavior: Bound
import QtQuick

// What the coding agent started and is running now: the list's counts, the clock its rows read, and
// how a length of time is written. One per window. The Running tab, the status bar's item, its
// popover and the quit prompt each take it, and need nothing else.
//
// `model` is the engine's list of the processes it started, oldest first; a row leaves it when its
// process ends. Its roles, with the engine's own values (`Row` in src/dsh/procs.rs):
//   key        string  the row's id: names it to Stop
//   kind       string  "background" (a command the agent runs) | "terminal" (one the agent opened)
//                      | "other" (anything else it started)
//   label      string  what it is: the command's first line, or the terminal's name
//   project    string  the project's folder; a row shows the folder's name
//   status     string  "running" | "stopping" (Stop was pressed) | "fromLastTime" (found running,
//                      left from LLM Panel's last run)
//   startedMs  real    when it started, in ms since 1970
//   addresses  list    what it listens on, "localhost:5173"; one string with spaces between works
//                      too
// Kind and status are read without regard to case: the engine's `Background` and `FromLastTime`
// are fine as they are.
QtObject {
    id: watch

    property var model: null
    // false: `now` stands still, for pictures and tests
    property bool ticking: true
    // the moment the rows' times are counted to, in ms since 1970
    property real now: Date.now()
    // every row: the "N running" of the tab, the status bar and the quit prompt
    property int count: 0
    property int stopping: 0
    // found running from last time, and not being stopped
    property int fromLastTime: 0
    // not being stopped yet: Stop all is there for two or more
    readonly property int stoppable: count - stopping
    // the first `named` rows, as plain values: the quit prompt names them
    property var first: []
    property int named: 4

    // one row of the model
    component Proc: QtObject {
        required property string key
        required property string kind
        required property string label
        required property string project
        required property string status
        required property real startedMs
        required property var addresses
    }

    // the model's rows, kept so they can be counted
    readonly property Instantiator rows: Instantiator {
        model: watch.model

        onObjectAdded: watch.recount()
        onObjectRemoved: watch.recount()

        delegate: Proc {
            onStatusChanged: watch.recount()
            onKindChanged: watch.recount()
            // `first` holds copies: a server's address often comes a moment after it starts
            onAddressesChanged: watch.recount()
            onLabelChanged: watch.recount()
            onProjectChanged: watch.recount()
            onStartedMsChanged: watch.recount()
        }
    }

    // one tick a second, and none while nothing is listed
    readonly property Timer clock: Timer {
        interval: 1000
        repeat: true
        running: watch.ticking && watch.count > 0
        triggeredOnStart: true
        onTriggered: watch.now = Date.now()
    }

    // A row's status as the pieces read it: "running" | "stopping" | "last" (from last time). One
    // they don't know counts as running.
    function phase(status: string): string {
        const s = status.toLowerCase();
        return s === "stopping" ? "stopping" : s === "fromlasttime" ? "last" : "running";
    }

    // counts once, however many rows changed in this turn of the event loop
    function recount() {
        Qt.callLater(watch.tally);
    }

    function tally() {
        let all = 0;
        let stop = 0;
        let last = 0;
        const first = [];
        for (let i = 0; i < watch.rows.count; i++) {
            const p = watch.rows.objectAt(i) as Proc;
            if (!p)
                continue;
            all++;
            const phase = watch.phase(p.status);
            if (phase === "stopping")
                stop++;
            else if (phase === "last")
                last++;
            if (first.length < watch.named)
                first.push({
                    "key": p.key,
                    "kind": p.kind,
                    "label": p.label,
                    "project": p.project,
                    "status": p.status,
                    "startedMs": p.startedMs,
                    "addresses": p.addresses
                });
        }
        watch.count = all;
        watch.stopping = stop;
        watch.fromLastTime = last;
        watch.first = first;
    }

    // A length of time as a running clock writes it, and as the engine does (`elapsed_text`): "8s",
    // "12m 04s", "2h 03m", "3d 4h". Two units at most; seconds and minutes always have two digits
    // behind a larger unit, so the width holds while it counts.
    function span(ms: real): string {
        const s = Math.max(0, Math.floor(ms / 1000));
        const two = n => (n < 10 ? "0" : "") + n;
        if (s < 60)
            return qsTr("%1s").arg(s);
        if (s < 3600)
            return qsTr("%1m %2s").arg(Math.floor(s / 60)).arg(two(s % 60));
        if (s < 86400)
            return qsTr("%1h %2m").arg(Math.floor(s / 3600)).arg(two(Math.floor(s % 3600 / 60)));
        return qsTr("%1d %2h").arg(Math.floor(s / 86400)).arg(Math.floor(s % 86400 / 3600));
    }

    // When something started: "15:34", with the day when that wasn't today: "20 Dec, 15:34".
    function startedAt(ms: real): string {
        const then = new Date(ms);
        const today = new Date(watch.now);
        const same = then.getFullYear() === today.getFullYear() && then.getMonth() === today.getMonth() && then.getDate() === today.getDate();
        return Qt.formatDateTime(then, same ? "HH:mm" : "d MMM, HH:mm");
    }
}
