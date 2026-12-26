pragma ComponentBehavior: Bound
import QtQuick

// What the coding agent left running: the list's counts, the clock its rows read, and how a length
// of time is written. One per window. The Running tab, the status bar's item, its popover and the
// quit prompt each take it, and need nothing else.
//
// `model` is the engine's list of the processes it started, oldest first, with the roles
//   key        string  names the row to Stop and to "take off the list"
//   kind       string  "background" (a command left running) | "terminal" | "process" (anything else
//                      the engine started) | "leftover" (still running from last time) | "desktop" (an app the
//                      agent opened on the desktop: only its own Stop ends it)
//                      | "helper" (a subagent at work: no process of its own; "exited" when it finished)
//   label      string  what it is: usually the command, a subagent's task
//   project    string  the project's folder; a row shows the folder's name
//   status     string  "running" | "stopping" | "exited" | "failed" | "stopped" (ended by Stop)
//   exitCode   int     of an exited one; -1, or nothing at all, when it isn't known (a process the
//                      engine didn't start itself, a terminal closed without one)
//   startedMs  real    when it started, in ms since 1970
//   endedMs    real    when it ended; 0 while it runs
//   addresses  string  what it listens on, several separated by a space: "localhost:5173". A list
//                      of strings works too.
// These are the engine's `Row` (src/dsh/procs.rs), with its own words for kind and status.
QtObject {
    id: watch

    property var model: null
    // false: `now` stands still, for pictures and tests
    property bool ticking: true
    // the moment the rows' times are counted to, in ms since 1970
    property real now: Date.now()
    property int running: 0
    property int stopping: 0
    property int ended: 0
    // ended badly: never started, or a known exit code other than 0. The engine's count when the
    // model has one (`ProcessListModel.failed`), so the chip and the engine never differ; a
    // stand-in model without it is counted here, by the same rule.
    property int failed: 0
    // alive, and still running from last time
    property int leftover: 0
    // apps the agent opened on the desktop, still open: listed, and in none of the counts above
    property int apps: 0
    // what quitting would stop
    readonly property int alive: running + stopping
    readonly property int listed: alive + ended + apps
    // the first `named` that are alive, as plain values: the quit prompt names them
    property var firstAlive: []
    property int named: 4

    // one row of the model
    component Proc: QtObject {
        required property string key
        required property string kind
        required property string label
        required property string project
        required property string status
        required property var exitCode
        required property real startedMs
        required property real endedMs
        required property var addresses
    }

    // the model's rows, kept so they can be counted
    readonly property Instantiator rows: Instantiator {
        model: watch.model

        onObjectAdded: watch.recount()
        onObjectRemoved: watch.recount()

        delegate: Proc {
            onStatusChanged: watch.recount()
            onExitCodeChanged: watch.recount()
            onKindChanged: watch.recount()
            // `firstAlive` holds copies: a server's address often comes a moment after it starts
            onAddressesChanged: watch.recount()
            onLabelChanged: watch.recount()
            onProjectChanged: watch.recount()
            onStartedMsChanged: watch.recount()
        }
    }

    // the engine's count can change on its own
    readonly property Connections engineCount: Connections {
        target: watch.model
        ignoreUnknownSignals: true

        function onFailedChanged() {
            watch.recount();
        }
    }

    // one tick a second, and none while nothing runs: an ended row's time stands still
    readonly property Timer clock: Timer {
        interval: 1000
        repeat: true
        running: watch.ticking && (watch.alive > 0 || watch.apps > 0)
        triggeredOnStart: true
        onTriggered: watch.now = Date.now()
    }

    // An exit code that is known: a number, 0 or more.
    function coded(exitCode: var): bool {
        return typeof exitCode === "number" && exitCode >= 0;
    }

    // Ended badly: it never started, or it ended by itself with a code other than 0. One whose
    // code isn't known isn't taken for a failure.
    function endedBadly(status: string, exitCode: var): bool {
        return status === "failed" || (status === "exited" && watch.coded(exitCode) && exitCode !== 0);
    }

    // counts once, however many rows changed in this turn of the event loop
    function recount() {
        Qt.callLater(watch.tally);
    }

    function tally() {
        let run = 0;
        let stop = 0;
        let end = 0;
        let bad = 0;
        let left = 0;
        let opened = 0;
        const first = [];
        for (let i = 0; i < watch.rows.count; i++) {
            const p = watch.rows.objectAt(i) as Proc;
            if (!p)
                continue;
            const alive = p.status === "running" || p.status === "stopping";
            if (alive && p.kind === "desktop") {
                opened++;
                continue;
            }
            if (p.status === "running")
                run++;
            else if (p.status === "stopping")
                stop++;
            else
                end++;
            if (watch.endedBadly(p.status, p.exitCode))
                bad++;
            if (alive && p.kind === "leftover")
                left++;
            if (alive && first.length < watch.named)
                first.push({
                    "key": p.key,
                    "kind": p.kind,
                    "label": p.label,
                    "project": p.project,
                    "status": p.status,
                    "exitCode": p.exitCode,
                    "startedMs": p.startedMs,
                    "endedMs": p.endedMs,
                    "addresses": p.addresses
                });
        }
        watch.running = run;
        watch.stopping = stop;
        watch.ended = end;
        watch.failed = watch.model && typeof watch.model.failed === "number" ? watch.model.failed : bad;
        watch.leftover = left;
        watch.apps = opened;
        watch.firstAlive = first;
    }

    // A length of time as a running clock writes it: "8s", "12m 04s", "2h 03m", "3d 04h". Two units
    // at most, the smaller one always two digits, so the width holds while it counts.
    function span(ms: real): string {
        const s = Math.max(0, Math.floor(ms / 1000));
        const two = n => (n < 10 ? "0" : "") + n;
        if (s < 60)
            return qsTr("%1s").arg(s);
        if (s < 3600)
            return qsTr("%1m %2s").arg(Math.floor(s / 60)).arg(two(s % 60));
        if (s < 86400)
            return qsTr("%1h %2m").arg(Math.floor(s / 3600)).arg(two(Math.floor(s % 3600 / 60)));
        return qsTr("%1d %2h").arg(Math.floor(s / 86400)).arg(two(Math.floor(s % 86400 / 3600)));
    }

    // When something started: "15:34", with the day when that wasn't today: "20 Dec, 15:34".
    function startedAt(ms: real): string {
        const then = new Date(ms);
        const today = new Date(watch.now);
        const same = then.getFullYear() === today.getFullYear() && then.getMonth() === today.getMonth() && then.getDate() === today.getDate();
        return Qt.formatDateTime(then, same ? "HH:mm" : "d MMM, HH:mm");
    }
}
