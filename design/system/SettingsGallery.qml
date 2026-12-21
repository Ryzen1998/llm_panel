pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The coding agent's settings (the Limits tab of Settings › Code agent) in one window, drawn by Qt
// itself: design/src/qt_settings.py takes its pictures and presses its controls. Not part of the
// app. Both columns read AgentSettingsStandIn, as the app will read the engine. The left one is the
// tab as the screen's picture has it (design/screens/settings-code-limits.png), at the page's full
// width; the right one is narrower, and the script gives it one state after another.
Window {
    id: win

    // for qt_settings.py
    readonly property QtObject tokens: Theme
    readonly property AgentSettingWords words: AgentSettingWords {}
    // how a stored value is written
    readonly property var written: [[60000, "ms"], [120000, "ms"], [1500, "ms"], [64000, "bytes"], [500000, "bytes"], [2000000, "bytes"], [1500000, "bytes"], [1234567, "bytes"], [999999, "bytes"], [10, ""], [null, "ms"]].map(v => words.shown(v[0], v[1]))
    // what is typed, as the number the engine stores ("no": not one)
    readonly property var reads: [["2 mb", "bytes", 64000], ["128", "bytes", 64000], ["0.5 MB", "bytes", 64000], ["3", "bytes", 2000000], ["640k", "bytes", 64000], ["1,5 MB", "bytes", 64000], ["64 kb", "bytes", 2000000], ["512 b", "bytes", 64000], ["lots", "bytes", 64000], ["90s", "ms", 60000], ["90", "ms", 60000], [" 45 s ", "ms", 60000], ["1.5", "ms", 60000], ["2 min", "ms", 60000], ["7", "", 1], ["-1", "", 1], ["7.5", "", 1], ["seven", "", 1], ["", "", 1]].map(v => {
        const n = words.read(v[0], v[1], v[2]);
        return isNaN(n) ? "no" : n;
    })
    // why a number isn't taken ("": it is)
    readonly property var refusals: [[900000, "ms", "1", "600000"], [NaN, "ms", "1", "600000"], [0, "ms", "1", "600000"], [600000, "ms", "1", "600000"], [1000, "ms", "1", "600000"], [5000, "ms", "1500", "600500"], [1000, "ms", "1500", "600500"], [601000, "ms", "1500", "600500"], [0, "", "1", ""], [1, "", "1", ""], [-1, "", "0", ""], [0, "", "0", ""], [40, "", "1", "32"], [NaN, "", "", ""], [99, "", "", "32"], [NaN, "bytes", "1", ""], [0, "bytes", "1", ""], [1, "bytes", "1", ""], [2000000, "bytes", "1", "1000000"]].map(v => words.refusal(v[0], v[1], v[2], v[3]))
    // the sentence after a hint for a limit nobody could guess
    readonly property var ceilings: [["ms", "600000"], ["ms", "600500"], ["", "32"], ["bytes", "1000000"], ["", ""], ["ms", ""]].map(v => words.ceiling(v[0], v[1]))

    width: 1420
    height: 1080
    visible: true
    color: Theme.bg0
    title: "LLM Panel: the agent's settings"

    component Caps: Text {
        color: Theme.textFaint
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    AgentSettingsStandIn {
        id: left

        objectName: "standInA"
        scene: "page"
    }

    AgentSettingsStandIn {
        id: right

        objectName: "standInB"
        scene: "choosing"
    }

    Caps {
        x: 28
        y: 18
        text: "The Limits tab, as the screen has it · 704"
    }

    Rectangle {
        objectName: "stageA"
        x: 28
        y: 40
        width: 760
        height: pageA.height + 24
        color: Theme.bg1
        border.color: Theme.line

        AgentSettings {
            id: pageA

            objectName: "pageA"
            x: 28
            width: parent.width - 56
            settings: left.rows
            choices: left.choices
            phase: left.phase
            failure: left.failure
            writable: left.writable
            conflict: left.conflict
            onSaveRequested: (section, key, value) => left.save(section, key, value)
            onResetRequested: (section, key) => left.reset(section, key)
            onRetryRequested: left.retry()
            onConflictSeen: left.seen()
        }
    }

    Caps {
        x: 816
        y: 18
        text: "Narrow · 520 · three models offered, agents choose from two"
    }

    Rectangle {
        objectName: "stageB"
        x: 816
        y: 40
        width: 576
        height: pageB.height + 24
        color: Theme.bg1
        border.color: Theme.line

        AgentSettings {
            id: pageB

            objectName: "pageB"
            x: 28
            width: parent.width - 56
            settings: right.rows
            choices: right.choices
            phase: right.phase
            failure: right.failure
            writable: right.writable
            conflict: right.conflict
            onSaveRequested: (section, key, value) => right.save(section, key, value)
            onResetRequested: (section, key) => right.reset(section, key)
            onRetryRequested: right.retry()
            onConflictSeen: right.seen()
        }
    }
}
