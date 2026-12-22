import QtQuick

// Keeps Tab inside a page that lies over or beside other things: one of these is the page's first
// child, one (`last`) its last. Tab off the page's end goes to its start, Shift+Tab off its start
// to its end, so what is behind the page never gets the keyboard.
Item {
    id: fence

    required property Item other
    property bool last: false

    // the keyboard goes to what comes after this one, or before it
    function step(on: bool) {
        const to = nextItemInFocusChain(on);
        if (to && to !== other && to !== fence)
            to.forceActiveFocus(on ? Qt.TabFocusReason : Qt.BacktabFocusReason);
    }

    activeFocusOnTab: true
    onActiveFocusChanged: if (activeFocus)
        other.step(last)
}
