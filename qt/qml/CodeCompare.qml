pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// What changed between two texts, in a diff's look (CodeDiff), for texts of any length: only the
// lines in view exist. Long lines scroll sideways under their numbers; the arrows, Page Up and Down,
// Home and End move it. `diff` is `Backend.compare`'s: {lines, added, removed, wide}.
Item {
    id: view

    property var diff: null
    readonly property real letter: metrics.advanceWidth / 10

    // (the list never has the keyboard itself: a line would take it along as it leaves the view)
    activeFocusOnTab: true
    Keys.onPressed: event => {
        const line = Math.round(19 * Theme.zoom), page = Math.max(line, list.height - 2 * line);
        const by = ({
                [Qt.Key_Down]: line,
                [Qt.Key_Up]: -line,
                [Qt.Key_PageDown]: page,
                [Qt.Key_PageUp]: -page,
                [Qt.Key_Home]: -Infinity,
                [Qt.Key_End]: Infinity
            })[event.key];
        const side = ({
                [Qt.Key_Right]: 8 * letter,
                [Qt.Key_Left]: -8 * letter
            })[event.key];
        if (event.modifiers !== Qt.NoModifier && event.modifiers !== Qt.KeypadModifier)
            return;
        if (by !== undefined) {
            if (by === Infinity)
                list.positionViewAtEnd();
            else if (by === -Infinity)
                list.positionViewAtBeginning();
            else
                list.contentY = Math.max(list.originY, Math.min(list.originY + Math.max(0, list.contentHeight - list.height), list.contentY + by));
        } else if (side !== undefined) {
            list.contentX = Math.max(0, Math.min(list.contentWidth - list.width, list.contentX + side));
        } else {
            return;
        }
        event.accepted = true;
    }

    // a click gives it the keyboard
    TapHandler {
        onPressedChanged: if (pressed)
            view.forceActiveFocus()
    }

    TextMetrics {
        id: metrics

        text: "0000000000"
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
    }

    ListView {
        id: list

        anchors.fill: parent
        clip: true
        model: view.diff !== null ? view.diff.lines : []
        boundsBehavior: Flickable.StopAtBounds
        flickableDirection: Flickable.HorizontalAndVerticalFlick
        contentWidth: Math.max(width, Math.ceil(2 * Math.round(34 * Theme.zoom) + Theme.space6 + ((view.diff !== null ? view.diff.wide : 0) + 3) * view.letter) + Theme.space16)
        // the wheel, a touchpad and the bars scroll it
        acceptedButtons: Qt.NoButton

        delegate: DiffLine {
            width: list.contentWidth
            shift: list.contentX
            pinned: true
        }

        ScrollBar.vertical: Scroller {
            atEdge: true
        }
        ScrollBar.horizontal: Scroller {}
    }

    FocusRing {
        visible: view.activeFocus
        gap: -2
    }
}
