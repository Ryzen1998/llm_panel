import QtQuick
import LlmPanel

// A section of a Settings page: its heading (SettingHead, with `tools` at its right) and its rows.
// While Settings' search has words, it shows only if one of its rows does (a heading with the words
// shows all its rows).
Column {
    id: sec

    property string title
    property string caption
    property bool first: false
    property alias tools: head.controls
    default property alias rows: body.data
    // what the search finds the whole section by (SettingsSearch.shows)
    readonly property string sectionWords: title + " " + caption
    readonly property bool shown: !SettingsSearch.active || SettingsSearch.anyHit(body)

    visible: shown
    width: parent ? parent.width : 0

    SettingHead {
        id: head

        title: sec.title
        caption: sec.caption
        first: sec.first
    }

    Column {
        id: body

        width: parent.width
    }
}
