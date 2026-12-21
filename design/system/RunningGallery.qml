pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The Running list's pieces in one window, drawn by Qt itself (design/src/qt_running.py takes its
// pictures without a screen and presses its buttons). Not part of the app. Every list here reads
// RunningStandIn, as the app will read the engine; the clocks stand still at `t0` so a picture is
// the same each time. The tab strip and the status bar are drawn here only to give the pieces
// their place: the app has its own.
Window {
    id: win

    // 21 Dec 2026, 15:46:04: the site of the "code" rows started at 15:34:00
    readonly property real t0: new Date(2026, 11, 21, 15, 46, 4).getTime()
    // for qt_running.py
    readonly property QtObject tokens: Theme
    property string opened: ""
    property int quits: 0
    readonly property var spans: [0, 8, 42, 59, 60, 185, 724, 3599, 3600, 7380, 7620, 86399, 86400, 273600].map(s => codeWatch.span(s * 1000))
    readonly property string startedToday: codeWatch.startedAt(t0 - 724000)
    readonly property string startedBefore: codeWatch.startedAt(t0 - 86400000)

    component Caps: Text {
        color: Theme.textFaint
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }
    component Dim: Text {
        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
    }
    // one tab of the pane's strip
    component Tab: Rectangle {
        id: tab

        property string iconName
        property string label
        property string count: ""
        property string tone: ""
        property bool on: false

        width: inner.implicitWidth + Theme.space12 + Theme.space10 + 1
        height: Theme.barHeight
        color: on ? Theme.bg1 : "transparent"

        Row {
            id: inner

            x: Theme.space12
            height: parent.height
            spacing: Theme.space8

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: tab.iconName
                size: Math.round(13 * Theme.zoom)
                color: tab.on ? Theme.text : Theme.textMuted
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: tab.label
                color: tab.on ? Theme.text : Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            CountPill {
                anchors.verticalCenter: parent.verticalCenter
                visible: tab.count !== ""
                text: tab.count
                tone: tab.tone
            }
        }

        Rectangle {
            width: parent.width
            height: 2
            visible: tab.on
            color: Theme.accent
        }

        Rectangle {
            anchors.right: parent.right
            width: 1
            height: parent.height
            color: Theme.line
        }
    }
    // the Code screen's pane with its Running tab open
    component Pane: Rectangle {
        id: frame

        required property RunningWatch watch
        required property RunningStandIn rows
        property alias body: body

        color: Theme.bg1
        border.color: Theme.line
        clip: true

        Rectangle {
            id: strip

            x: 1
            y: 1
            width: parent.width - 2
            height: Theme.barHeight
            color: Theme.bg0

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }

            Row {
                Tab {
                    iconName: "git-compare"
                    label: "Changes"
                    count: "4"
                }

                Tab {
                    iconName: "square-terminal"
                    label: "Terminal"
                }

                Tab {
                    iconName: "activity"
                    label: "Running"
                    on: true
                    count: frame.watch.alive > 0 ? frame.watch.alive : frame.watch.failed > 0 ? frame.watch.failed : ""
                    tone: frame.watch.alive > 0 ? "ok" : "bad"
                }
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space6
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space2

                IconButton {
                    iconName: "maximize-2"
                    text: "Use the whole width"
                }

                IconButton {
                    iconName: "panel-right-close"
                    text: "Hide the pane"
                }
            }
        }

        RunningPane {
            id: body

            x: 1
            y: strip.y + strip.height
            width: parent.width - 2
            height: parent.height - y - 1
            watch: frame.watch
            onStopRequested: key => frame.rows.stop(key)
            onStopAllRequested: frame.rows.stopAll()
            onStopLeftoverRequested: frame.rows.stopLeftover()
            onDismissRequested: key => frame.rows.dismiss(key)
            onClearEndedRequested: frame.rows.clearEnded()
            onOpenRequested: url => win.opened = url
        }
    }
    // a status bar that ends in the Running item
    component Bar: Rectangle {
        id: bar

        required property RunningWatch watch
        property alias chip: chip

        height: Theme.statusBarHeight
        color: Theme.bg0

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.line
        }

        Row {
            x: Theme.space12
            y: 1
            height: parent.height - 1
            spacing: Theme.space16

            Row {
                height: parent.height
                spacing: Theme.space6

                StatusDot {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: "ok"
                }

                Dim {
                    text: "qwen4-unbound"
                    color: Theme.textDim
                }
            }
        }

        Row {
            anchors.right: parent.right
            anchors.rightMargin: Theme.space12
            y: 1
            height: parent.height - 1
            spacing: Theme.space16

            Dim {
                text: "think high"
            }

            RunningChip {
                id: chip

                anchors.verticalCenter: parent.verticalCenter
                watch: bar.watch
            }
        }
    }

    width: Math.round(1680 * Theme.zoom)
    height: Math.round(1090 * Theme.zoom)
    color: Theme.bg1
    flags: Qt.Window | Qt.FramelessWindowHint
    visible: true

    RunningStandIn {
        id: codeRows

        scene: "code"
        t0: win.t0
    }

    RunningWatch {
        id: codeWatch

        objectName: "codeWatch"
        model: codeRows.rows
        ticking: false
        now: win.t0
    }

    RunningStandIn {
        id: crashRows

        scene: "crash"
        t0: win.t0
    }

    RunningWatch {
        id: crashWatch

        objectName: "crashWatch"
        model: crashRows.rows
        ticking: false
        now: win.t0
    }

    RunningStandIn {
        id: noRows

        scene: "empty"
        t0: win.t0
    }

    RunningWatch {
        id: noWatch

        model: noRows.rows
        ticking: false
        now: win.t0
    }

    RunningStandIn {
        id: twoRows

        scene: "two"
        t0: win.t0
    }

    RunningWatch {
        id: twoWatch

        objectName: "twoWatch"
        model: twoRows.rows
        ticking: false
        now: win.t0
    }

    RunningStandIn {
        id: failedRows

        scene: "failed"
        t0: win.t0
    }

    RunningWatch {
        id: failedWatch

        model: failedRows.rows
        ticking: false
        now: win.t0
    }

    RunningStandIn {
        id: manyRows

        objectName: "manyRows"
        scene: "many"
        t0: win.t0
    }

    RunningWatch {
        id: manyWatch

        objectName: "manyWatch"
        model: manyRows.rows
        ticking: false
        now: win.t0
    }

    RunningStandIn {
        id: onlyFailedRows

        scene: "onlyfailed"
        t0: win.t0
    }

    RunningWatch {
        id: onlyFailedWatch

        objectName: "onlyFailedWatch"
        model: onlyFailedRows.rows
        ticking: false
        now: win.t0
    }

    // one that ended with no exit code known: it is counted as ended, not as failed
    RunningStandIn {
        id: unknownRows

        scene: "unknown"
        t0: win.t0
    }

    RunningWatch {
        id: unknownWatch

        objectName: "unknownWatch"
        model: unknownRows.rows
        ticking: false
        now: win.t0
    }

    // one that ticks, as in the app: its rows are as old as they say, counted to this moment
    RunningStandIn {
        id: liveRows

        scene: "one"
    }

    RunningWatch {
        id: liveWatch

        objectName: "liveWatch"
        model: liveRows.rows
    }

    TitleBar {
        id: titleBar

        width: win.width
        window: win
    }

    Column {
        id: first

        x: Theme.space24
        y: titleBar.height + Theme.space20
        spacing: Theme.space8

        Caps {
            text: "The Running tab · 620"
        }

        Pane {
            objectName: "codePane"
            width: Math.round(620 * Theme.zoom)
            height: Math.round(470 * Theme.zoom)
            watch: codeWatch
            rows: codeRows
        }

        Item {
            width: 1
            height: Theme.space8
        }

        Caps {
            text: "Rows · 620, 478, 440, 380"
        }

        Repeater {
            model: [620, 478, 440, 380]

            delegate: Rectangle {
                id: wide

                required property int modelData

                width: Math.round(modelData * Theme.zoom)
                height: sample.height + 2
                color: Theme.bg1
                border.color: Theme.line

                RunningRow {
                    id: sample

                    x: 1
                    y: 1
                    width: parent.width - 2
                    watch: codeWatch
                    last: true
                    key: "w" + wide.modelData
                    kind: "background"
                    label: "python3 -m http.server 8000 --bind 127.0.0.1 --directory target/doc"
                    project: "tollbooth"
                    status: "running"
                    exitCode: 0
                    startedMs: win.t0 - 1600000
                    endedMs: 0
                    addresses: "localhost:8000"
                }
            }
        }
    }

    Column {
        id: second

        x: first.x + first.width + Theme.space24
        y: first.y
        spacing: Theme.space8

        Caps {
            text: "After a crash, in a narrow window · 478"
        }

        Pane {
            objectName: "crashPane"
            width: Math.round(478 * Theme.zoom)
            height: Math.round(360 * Theme.zoom)
            watch: crashWatch
            rows: crashRows
        }

        Item {
            width: 1
            height: Theme.space8
        }

        Caps {
            text: "Nothing running"
        }

        Pane {
            width: Math.round(478 * Theme.zoom)
            height: Math.round(280 * Theme.zoom)
            watch: noWatch
            rows: noRows
        }

        Item {
            width: 1
            height: Theme.space8
        }

        Caps {
            text: "Status: stopped, failed, no exit code, two addresses, no web page, four"
        }

        Rectangle {
            width: Math.round(478 * Theme.zoom)
            height: statusRows.height + 2
            color: Theme.bg1
            border.color: Theme.line

            Column {
                id: statusRows

                x: 1
                y: 1
                width: parent.width - 2

                RunningRow {
                    width: parent.width
                    watch: codeWatch
                    key: "s1"
                    kind: "background"
                    label: "npm run dev --prefix site"
                    project: "/home/you/code/tollbooth/"
                    status: "stopped"
                    exitCode: 0
                    startedMs: win.t0 - 1600000
                    endedMs: win.t0 - 60000
                    addresses: "localhost:5173"
                }

                RunningRow {
                    width: parent.width
                    watch: codeWatch
                    key: "s2"
                    kind: "background"
                    label: "npm run preview --prefix site"
                    project: "C:\\Users\\you\\code\\tollbooth"
                    status: "failed"
                    exitCode: 0
                    startedMs: win.t0 - 60000
                    endedMs: win.t0 - 60000
                    addresses: ""
                }

                // it ended by itself and nobody has its exit code: a process the engine found,
                // not one it started
                RunningRow {
                    width: parent.width
                    watch: codeWatch
                    key: "s6"
                    kind: "process"
                    label: "python3 -m http.server 8003"
                    project: "/home/you/code/tollbooth"
                    status: "exited"
                    exitCode: -1
                    startedMs: win.t0 - 1600000
                    endedMs: win.t0 - 900000
                    addresses: ""
                }

                RunningRow {
                    width: parent.width
                    watch: codeWatch
                    key: "s3"
                    kind: "background"
                    label: "docker compose up"
                    project: "tollbooth"
                    status: "running"
                    exitCode: 0
                    startedMs: win.t0 - 7398000
                    endedMs: 0
                    addresses: ["localhost:8080", "localhost:5432"]
                }

                RunningRow {
                    width: parent.width
                    watch: codeWatch
                    key: "s5"
                    kind: "background"
                    label: "npx y-websocket"
                    project: "tollbooth"
                    status: "running"
                    exitCode: 0
                    startedMs: win.t0 - 724000
                    endedMs: 0
                    addresses: "ws://localhost:1234"
                    onOpenRequested: url => win.opened = url
                }

                RunningRow {
                    width: parent.width
                    watch: codeWatch
                    last: true
                    key: "s4"
                    kind: "background"
                    label: "npm run storybook --prefix site"
                    project: "tollbooth"
                    status: "running"
                    exitCode: 0
                    startedMs: win.t0 - 8000
                    endedMs: 0
                    addresses: "0.0.0.0:6006 http://localhost:6007/ localhost:6008 localhost:6009"
                }
            }
        }
    }

    Column {
        id: third

        x: second.x + second.width + Theme.space24
        y: first.y
        spacing: Theme.space8

        Caps {
            text: "The status bar's item and its popover"
        }

        Rectangle {
            width: Math.round(456 * Theme.zoom)
            height: Math.round(210 * Theme.zoom)
            color: Theme.bg1
            border.color: Theme.line

            Bar {
                id: twoBar

                objectName: "twoBar"
                x: 1
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 1
                width: parent.width - 2
                watch: twoWatch
                chip.open: twoPop.visible
                chip.onClicked: twoPop.visible ? twoPop.close() : twoPop.open()
            }
        }

        Item {
            width: 1
            height: Theme.space8
        }

        Caps {
            text: "One running, one failed"
        }

        Rectangle {
            width: Math.round(456 * Theme.zoom)
            height: Math.round(210 * Theme.zoom)
            color: Theme.bg1
            border.color: Theme.line

            Bar {
                id: failedBar

                x: 1
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 1
                width: parent.width - 2
                watch: failedWatch
                chip.open: failedPop.visible
                chip.onClicked: failedPop.visible ? failedPop.close() : failedPop.open()
            }
        }

        Item {
            width: 1
            height: Theme.space8
        }

        Caps {
            text: "Seven running: six rows, then it scrolls"
        }

        Rectangle {
            width: Math.round(456 * Theme.zoom)
            height: Math.round(392 * Theme.zoom)
            color: Theme.bg1
            border.color: Theme.line

            Bar {
                id: manyBar

                objectName: "manyBar"
                x: 1
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 1
                width: parent.width - 2
                watch: manyWatch
                chip.open: manyPop.visible
                chip.onClicked: manyPop.visible ? manyPop.close() : manyPop.open()
            }
        }

        Item {
            width: 1
            height: Theme.space8
        }

        Caps {
            text: "Nothing runs: no item. Nothing runs, one failed"
        }

        Bar {
            width: Math.round(456 * Theme.zoom)
            watch: noWatch
        }

        Bar {
            width: Math.round(456 * Theme.zoom)
            watch: onlyFailedWatch
        }
    }

    RunningPopover {
        id: twoPop

        objectName: "twoPop"
        parent: twoBar.chip
        watch: twoWatch
        closePolicy: Popup.NoAutoClose
        visible: true
        onStopRequested: key => twoRows.stop(key)
        onStopAllRequested: twoRows.stopAll()
        onDismissRequested: key => twoRows.dismiss(key)
        onOpenRequested: url => win.opened = url
    }

    RunningPopover {
        id: failedPop

        parent: failedBar.chip
        watch: failedWatch
        closePolicy: Popup.NoAutoClose
        visible: true
        onStopRequested: key => failedRows.stop(key)
        onStopAllRequested: failedRows.stopAll()
        onDismissRequested: key => failedRows.dismiss(key)
        onOpenRequested: url => win.opened = url
    }

    RunningPopover {
        id: manyPop

        objectName: "manyPop"
        parent: manyBar.chip
        watch: manyWatch
        closePolicy: Popup.NoAutoClose
        visible: true
        onStopRequested: key => manyRows.stop(key)
        onStopAllRequested: manyRows.stopAll()
        onDismissRequested: key => manyRows.dismiss(key)
        onOpenRequested: url => win.opened = url
    }

    RunningQuitPrompt {
        id: quit

        objectName: "quit"
        watch: twoWatch
        onQuitRequested: win.quits++
    }

    RunningQuitPrompt {
        id: quitMany

        objectName: "quitMany"
        watch: manyWatch
        reasons: ["The agent is in the middle of a task; quitting stops it."]
        onQuitRequested: win.quits++
    }
}
