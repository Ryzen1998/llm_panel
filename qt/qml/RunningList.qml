pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The rows of the Running list, in the order the engine gives them: the order they started, so a
// new one comes last and nothing above it moves.
ListView {
    id: list

    required property RunningWatch watch
    // the room right of Stop
    property real edgeRight: Theme.space8
    // a hairline under the last row too: the pane's list, which more follows
    property bool closed: true

    signal stopRequested(key: string)
    signal openRequested(url: string)

    implicitWidth: Theme.dockMinWidth
    implicitHeight: contentHeight
    model: watch.model
    clip: true
    boundsBehavior: Flickable.StopAtBounds

    delegate: RunningRow {
        required property int index

        width: ListView.view.width
        watch: list.watch
        edgeRight: list.edgeRight
        last: !list.closed && index === list.count - 1
        onStopRequested: key => list.stopRequested(key)
        onOpenRequested: url => list.openRequested(url)
    }

    ScrollBar.vertical: Scroller {}
}
