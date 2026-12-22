import QtQuick
import QtQuick.Controls.Basic
import QtQml.Models
import LlmPanel

// One chat's messages, a row per block. Only the rows in view (and a screen's worth around them)
// exist; rows of the same kind are reused as the list scrolls. While the end is in view the list
// follows it, so a reply that grows stays visible; scrolling up stops that until the end is
// reached again. What a row does (Copy, Try again, …) comes out as `action`.
ListView {
    id: view

    property bool follow: true
    // the message under the pointer (its reply shows its actions), or -1
    property int hoveredMsg: -1
    // the row of the artifact the pane shows, or -1
    property int openRow: -1
    // Search in this chat: the row found, or -1
    property int findRow: -1
    // a row to show in place of the end once a chat's rows are in (-1: none)
    property int jumpRow: -1
    // the messages whose reasoning was opened or closed by hand (msg → open), and a count that
    // changes with it so the rows look again
    property var thoughts: ({})
    property int thoughtsRev: 0

    signal openArtifact(int row)
    signal openArtifactCode(int row)
    // "copy", "remember", "retry", "branch" (extra: the version), "forget" (extra: the fact), "edit",
    // "reply" (to the last message, unanswered), "file" (extra: which), "summary"
    signal action(string what, int msg, var extra)

    function act(what: string, msg: int, extra) {
        action(what, msg, extra);
    }

    // A reply's reasoning shows while it thinks if Show thinking is on, and once opened by hand.
    function thoughtOpen(msg: int, thinking: bool, rev: int): bool {
        const t = thoughts[msg];
        return t !== undefined ? t : thinking && Backend.showThinking;
    }

    function toggleThought(msg: int, thinking: bool) {
        thoughts[msg] = !thoughtOpen(msg, thinking, thoughtsRev);
        thoughtsRev++;
    }

    // Shows row `row` (Search in this chat).
    function showRow(row: int) {
        if (row < 0 || row >= count)
            return;
        follow = false;
        positionViewAtIndex(row, ListView.Center);
    }

    // Shows row `row` of a chat just opened, in place of its end (a message from the palette).
    function jumpTo(row: int) {
        jumpRow = row;
        follow = false;
        Qt.callLater(settle);
    }

    // Once the rows are in after a chat opens: the row to jump to, else the end.
    function settle() {
        const row = jumpRow;
        jumpRow = -1;
        if (row >= 0 && row < count)
            positionViewAtIndex(row, ListView.Center);
        else
            stick();
    }

    // The end, if the view still follows it when this runs (it is queued: a jump may come first).
    function stick() {
        if (follow && jumpRow < 0)
            Prose.toEnd(view);
    }

    function hover(msg: int, inside: bool) {
        if (inside)
            hoveredMsg = msg;
        else if (hoveredMsg === msg)
            hoveredMsg = -1;
    }

    clip: true
    reuseItems: true
    cacheBuffer: 1600
    boundsBehavior: Flickable.StopAtBounds
    onMovementStarted: follow = false
    onAtYEndChanged: if (atYEnd)
        follow = true
    onContentHeightChanged: if (follow)
        Qt.callLater(stick)
    // (the composer grew: a long message, the held one, files)
    onHeightChanged: if (follow)
        Qt.callLater(stick)

    Connections {
        function onModelReset() {
            view.follow = true;
            view.hoveredMsg = -1;
            view.findRow = -1;
            view.thoughts = {};
            view.thoughtsRev++;
            Qt.callLater(view.settle);
        }

        target: view.model
    }

    footer: CompactingRow {
        width: view.width
        on: view.model ? view.model.compacting === true : false
        words: qsTr("Compacting: the older messages become a short summary")
    }

    delegate: DelegateChooser {
        role: "kind"

        DelegateChoice {
            roleValue: "user"

            UserBlock {
                width: view.width
                hot: view.hoveredMsg === msg
                onHover: inside => view.hover(msg, inside)
            }
        }

        DelegateChoice {
            roleValue: "text"

            TextBlock {
                width: view.width
                hot: view.hoveredMsg === msg
                onHover: inside => view.hover(msg, inside)
            }
        }

        DelegateChoice {
            roleValue: "code"

            CodeBlock {
                width: view.width
                hot: view.hoveredMsg === msg
                shown: view.openRow === index
                onOpen: row => view.openArtifact(row)
                onHover: inside => view.hover(msg, inside)
            }
        }

        DelegateChoice {
            roleValue: "artifact"

            ArtifactCard {
                width: view.width
                hot: view.hoveredMsg === msg
                shown: view.openRow === index
                onHover: inside => view.hover(msg, inside)
                onOpen: row => view.openArtifact(row)
                onOpenCode: row => view.openArtifactCode(row)
            }
        }
    }

    ScrollBar.vertical: Scroller {
        atEdge: true
        // taking the thumb is scrolling too: without this the list would pull back to the end
        onPressedChanged: if (pressed)
            view.follow = false
    }
}
