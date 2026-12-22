import QtQuick
import LlmPanel

// In the artifact pane's tool row: Install as app; or, once the artifact is an app, Open app, and
// Update app while the pane shows a later version than the app runs.
PushButton {
    id: b

    property bool installed: false
    property int appVersion: 0
    property int shownVersion: 0
    readonly property bool behind: installed && shownVersion > appVersion

    property bool tight: false
    readonly property string words: !installed ? qsTr("Install as app") : behind ? qsTr("Update app") : qsTr("Open app")

    kind: "ghost"
    size: "sm"
    iconName: !installed ? "package" : behind ? "arrow-up" : "app-window"
    text: tight ? "" : words
    Accessible.name: words

    Tip {
        visible: b.tight && b.hovered
        text: b.words
    }
}
