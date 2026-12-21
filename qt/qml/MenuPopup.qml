import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A menu that opens from a button: a bg2 card with 4 px of padding and the popup shadow; its
// children are MenuRows (`width: parent.width`) and MenuPopup.Line between groups, the destructive
// row last. Whoever handles a row's click closes it. (No `ComponentBehavior: Bound` here: other
// files use MenuPopup.Line.)
Popup {
    id: m

    component Line: Item {
        width: parent ? parent.width : 0
        height: Theme.space8 + 1

        Rectangle {
            x: -Theme.space4
            y: Theme.space4
            width: parent.width + 2 * Theme.space4
            height: 1
            color: Theme.line
        }
    }

    default property alias rows: column.data

    width: Math.round(232 * Theme.zoom)
    padding: 0
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    background: null

    enter: Transition {
        NumberAnimation {
            property: "opacity"
            from: 0
            to: 1
            duration: Theme.dur
            easing.type: Theme.easeOut
        }
    }

    contentItem: Floating {
        level: "popup"

        Column {
            id: column

            width: m.width - 2 * Theme.space4
        }
    }
}
