pragma Singleton
import QtQuick

// A stand-in for the app's Backend singleton (qt/src/app.rs), for the design galleries only: the few
// values the kit's wired pieces read (a composer, a reply's frame), fixed so a picture comes out the
// same each time. design/src/qt_gallery.py adds it to the gallery's LlmPanel module.
QtObject {
    readonly property bool testing: true
    readonly property string modelShort: "Qwen4 35B"
    readonly property string modelName: "Qwen4 35B Unbound"
    readonly property real thinkSecs: 0
    readonly property string thinkLevel: "high"
    readonly property bool canSend: true
    readonly property string serverState: "running"
    readonly property bool memory: true
    readonly property bool artifacts: true
    readonly property bool remote: false
    readonly property bool webengine: false
    readonly property bool glimmer: false
    readonly property string preset: ""
    readonly property string presetNow: ""
    readonly property string serverDetail: ""

    function openLink(url: string) {
    }
    function setThink(level: string) {
    }
}
