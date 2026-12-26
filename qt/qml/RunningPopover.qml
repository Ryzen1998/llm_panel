pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The Running list as a popover: it opens upward from the status bar's item (its `parent`), its
// right edge on the item's. A title row with the count and Stop all, the same rows as the pane, six
// at most before it scrolls, then one line that says what happens to them.
Popup {
    id: pop

    required property RunningWatch watch
    // how many rows show before the list scrolls
    property int rows: 6
    readonly property real rowHeight: Math.round(44 * Theme.zoom)

    signal stopRequested(key: string)
    signal stopAllRequested
    signal dismissRequested(key: string)
    signal openRequested(url: string)

    x: parent ? parent.width + Theme.space6 - width : 0
    y: -height - Theme.space8 // 4 px above the status bar: its item sits 4 px inside it
    width: Math.round(440 * Theme.zoom)
    padding: 0
    margins: Theme.space6
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent

    background: Floating {
        inset: 0
    }

    contentItem: Column {
        Item {
            width: parent.width
            height: Math.round(32 * Theme.zoom)

            Row {
                x: Theme.space12
                height: parent.height
                spacing: Theme.space8

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    name: "activity"
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Running")
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }

                CountPill {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: pop.watch.alive > 0
                    tone: "ok"
                    text: pop.watch.alive
                }
            }

            RunningStop {
                anchors.right: parent.right
                anchors.rightMargin: Math.round(5 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                visible: pop.watch.running > 1
                text: qsTr("Stop all")
                onClicked: pop.stopAllRequested()
            }
        }

        Rectangle {
            width: parent.width
            height: 1
            visible: pop.watch.listed > 0
            color: Theme.line
        }

        RunningList {
            width: parent.width
            height: Math.min(contentHeight, pop.rows * pop.rowHeight)
            visible: pop.watch.listed > 0
            watch: pop.watch
            edgeRight: Math.round(5 * Theme.zoom)
            closed: false
            onStopRequested: key => pop.stopRequested(key)
            onDismissRequested: key => pop.dismissRequested(key)
            onOpenRequested: url => pop.openRequested(url)
        }

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.line
        }

        Item {
            width: parent.width
            height: foot.height + Theme.space8 + Math.round(9 * Theme.zoom)

            Text {
                id: foot

                x: Theme.space12
                y: Theme.space8
                width: parent.width - 2 * Theme.space12
                text: pop.watch.apps > 0 && pop.watch.alive === 0 ? qsTr("Opened on your desktop by the agent. Quitting LocalLM leaves it open.") : pop.watch.apps > 0 ? qsTr("They keep running while you're in Chat. Quitting LocalLM stops them, but not what's opened on your desktop.") : pop.watch.listed > 0 ? qsTr("They keep running while you're in Chat. Quitting LocalLM stops them.") : qsTr("Nothing is running. Servers and commands the agent starts in the background, and its subagents, are listed here.")
                wrapMode: Text.WordWrap
                lineHeight: Math.round(17 * Theme.zoom)
                lineHeightMode: Text.FixedHeight
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }
        }
    }

    enter: Transition {
        NumberAnimation {
            property: "opacity"
            from: 0
            to: 1
            duration: Theme.dur
        }
    }
}
