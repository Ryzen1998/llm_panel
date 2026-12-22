import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A menu (design/system/SPEC.md, "Menus and overlays"): a bg2 panel with the popup shadow and 4 px
// of padding, holding MenuRows and MenuRules. The rows take the width of the widest, `maxWidth` at
// most (a longer name ends in "…"), and scroll when they are taller than the window. Arrows move
// between the rows, Enter picks one, Esc or a click outside closes it. A row closes the menu itself
// when it is picked (`menu.close()`), so a row can also change what the menu shows.
Popup {
    id: menu

    default property alias rows: col.data
    property int minWidth: Math.round(190 * Theme.zoom)
    property int maxWidth: Math.round(440 * Theme.zoom)
    // opens with the current choice (the ticked row) lit, as the arrow keys would leave it
    property bool startAtTicked: false

    // Opens it at (px, py) of `item`, kept inside the window.
    // (open first: the rows show, so the width is the widest row's; bound, as rows that come with
    // it are laid out a moment later)
    function openAt(item, px, py) {
        open();
        const p = item.mapToItem(null, px, py);
        x = Qt.binding(() => Math.round(Math.max(Theme.space4, Math.min(p.x, parent.width - implicitWidth - Theme.space4))));
        y = Qt.binding(() => Math.round(Math.max(Theme.space4, Math.min(p.y, parent.height - implicitHeight - Theme.space4))));
    }

    // Opens it under `item`, its left edge (or its right edge, `right`) lined up with the item's.
    function openUnder(item, right = false) {
        open();
        const p = item.mapToItem(null, right ? item.width : 0, item.height + Theme.space4);
        const top = p.y - item.height - 2 * Theme.space4;
        x = Qt.binding(() => Math.round(Math.max(Theme.space4, Math.min(right ? p.x - implicitWidth : p.x, parent.width - implicitWidth - Theme.space4))));
        // over the item when there is no room under it
        y = Qt.binding(() => Math.round(p.y + implicitHeight <= parent.height - Theme.space4 ? p.y : Math.max(Theme.space4, top - implicitHeight)));
    }

    // Opens it over `item` (a button at the window's foot), its left edge lined up with the item's
    // and its foot just over the item, kept there as its height changes (rows that come with it,
    // a page turn).
    function openOver(item) {
        open();
        const p = item.mapToItem(null, 0, -Theme.space4);
        x = Math.round(Math.max(Theme.space4, Math.min(p.x, parent.width - implicitWidth - Theme.space4)));
        const foot = p.y;
        y = Qt.binding(() => Math.round(Math.max(Theme.space4, foot - implicitHeight)));
    }

    function rowList() {
        const out = [];
        for (const c of col.children)
            if (c.visible && c.enabled && c.ticked !== undefined)
                out.push(c);
        return out;
    }

    function move(by) {
        const rs = rowList();
        if (rs.length === 0)
            return;
        const at = rs.findIndex(r => r.activeFocus);
        const next = at < 0 ? (by > 0 ? 0 : rs.length - 1) : (at + by + rs.length) % rs.length;
        rs[next].forceActiveFocus(Qt.TabFocusReason);
        reveal(rs[next]);
    }

    // The row with the keyboard, inside what shows
    function reveal(row) {
        if (row.y < view.contentY)
            view.contentY = row.y;
        else if (row.y + row.height > view.contentY + view.height)
            view.contentY = row.y + row.height - view.height;
    }

    parent: Overlay.overlay
    padding: Theme.space4
    // the widest row's, as it is once open (the column's own implicit width lags: a row with a
    // note or keys got cut)
    implicitWidth: col.widest + leftPadding + rightPadding
    implicitHeight: Math.min(col.implicitHeight + topPadding + bottomPadding, parent ? parent.height - 2 * Theme.space4 : 10000)
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onOpened: {
        // (the column first: a row that kept the focus from the last time would get it back
        // without the keyboard's reason, and not light up)
        col.forceActiveFocus();
        const at = startAtTicked ? rowList().find(r => r.ticked) : undefined;
        if (at) {
            at.forceActiveFocus(Qt.TabFocusReason);
            reveal(at);
        }
    }

    background: Floating {
        level: "popup"
    }

    contentItem: Flickable {
        id: view

        clip: contentHeight > height
        interactive: contentHeight > height
        contentHeight: col.implicitHeight
        boundsBehavior: Flickable.StopAtBounds

        ScrollBar.vertical: Scroller {
            visible: view.interactive
        }

        Column {
            id: col

            readonly property real widest: {
                let w = menu.minWidth;
                for (const c of children)
                    if (c.visible)
                        w = Math.max(w, c.implicitWidth);
                return Math.min(w, Math.max(menu.minWidth, menu.maxWidth));
            }

            function fit() {
                for (const c of children)
                    c.width = Qt.binding(() => col.width);
            }

            width: widest
            onChildrenChanged: fit()
            Component.onCompleted: fit()
            Keys.onUpPressed: menu.move(-1)
            Keys.onDownPressed: menu.move(1)
            Keys.onReturnPressed: {
                const r = menu.rowList().find(r => r.activeFocus);
                if (r)
                    r.clicked();
            }
            Keys.onEnterPressed: {
                const r = menu.rowList().find(r => r.activeFocus);
                if (r)
                    r.clicked();
            }
        }
    }
}
