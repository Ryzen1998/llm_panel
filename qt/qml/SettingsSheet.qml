import QtQuick
import LlmPanel

// One of Settings' pages (General, Chat, Model…): its sections, one under the other. It shows when
// it is the page picked, or, while the search has words, when one of its sections still shows.
Column {
    id: sheet

    property string key
    property string current
    readonly property var s: JSON.parse(Backend.settings !== "" ? Backend.settings : "{}")
    readonly property bool found: {
        for (const c of children)
            if (c.shown === true)
                return true;
        return false;
    }

    function set(name: string, value) {
        Backend.setSetting(name, JSON.stringify(value));
    }

    visible: SettingsSearch.active ? found : current === key
    width: parent ? parent.width : 0
}
