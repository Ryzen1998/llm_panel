import QtQuick
import LlmPanel

// A Settings page that comes with a later step of the Qt app (Code agent, MCP servers): its
// heading, and what to use until then.
SettingsSheet {
    id: pg

    property string title
    property string caption
    property string what

    SettingSection {
        title: pg.title
        caption: pg.caption
        first: true

        SettingRow {
            label: qsTr("Not in this build yet")
            desc: pg.what
            rule: false
        }
    }
}
