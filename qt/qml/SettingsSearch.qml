pragma Singleton
import QtQuick

// Settings' search field: what it holds, and what it shows. While it holds words, a row shows only
// if it has them, or its section's heading does (SettingSection's `sectionWords`), and every page
// shows the sections it still has, one under the other.
QtObject {
    property string query: ""
    readonly property string words: query.trim().toLowerCase()
    readonly property bool active: words !== ""

    function matches(texts): bool {
        if (words === "")
            return true;
        for (const t of texts)
            if (t && String(t).toLowerCase().indexOf(words) >= 0)
                return true;
        return false;
    }

    // a row (`item`, with its words) shows: the search has its words, or its section's heading's
    function shows(item, texts): bool {
        if (words === "" || matches(texts))
            return true;
        for (let p = item ? item.parent : null; p; p = p.parent)
            if (p.sectionWords !== undefined)
                return matches([p.sectionWords]);
        return false;
    }

    // something under `item` shows (a row's `hit`), two levels of nesting down at most
    function anyHit(item, depth = 3): bool {
        if (!item)
            return false;
        for (const c of item.children) {
            if (c.hit === true)
                return true;
            if (c.hit === undefined && depth > 0 && anyHit(c, depth - 1))
                return true;
        }
        return false;
    }
}
