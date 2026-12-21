pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The Running tab of the Code screen's pane: every process the coding agent started, in this project
// or another. A tool row counts them, with Stop all and Clear ended; a note after a crash; then the
// rows. With nothing listed it says what will be.
Item {
    id: pane

    required property RunningWatch watch
    readonly property bool listed: watch.listed > 0

    signal stopRequested(key: string)
    // every one that runs
    signal stopAllRequested
    // those still running from last time
    signal stopLeftoverRequested
    signal dismissRequested(key: string)
    // every ended row leaves the list
    signal clearEndedRequested
    signal openRequested(url: string)

    component Sum: Text {
        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
    }

    implicitWidth: Theme.dockWidth
    implicitHeight: Math.round(420 * Theme.zoom)

    Column {
        id: head

        width: parent.width
        visible: pane.listed

        Item {
            width: parent.width
            height: Theme.barHeight

            Row {
                x: Theme.space10
                height: parent.height - 1
                spacing: Theme.space8

                Sum {
                    text: pane.watch.alive > 0 ? qsTr("%1 running").arg(pane.watch.alive) : qsTr("nothing running")
                    color: pane.watch.alive > 0 ? Theme.text : Theme.textMuted
                }

                Sum {
                    visible: pane.watch.ended > 0
                    text: qsTr("%1 ended").arg(pane.watch.ended)
                }
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                height: parent.height - 1
                spacing: Theme.space6

                PushButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: pane.watch.ended > 0
                    kind: "ghost"
                    size: "sm"
                    text: qsTr("Clear ended")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: pane.clearEndedRequested()
                }

                RunningStop {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: pane.watch.running > 1
                    text: qsTr("Stop all")
                    onClicked: pane.stopAllRequested()
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        // after a crash: what is still running from last time, and one button for all of it
        Rectangle {
            width: parent.width
            height: said.height + 2 * Math.round(7 * Theme.zoom) + 1
            visible: pane.watch.leftover > 0
            color: Theme.tint(Theme.warn, 0.05)

            Icon {
                x: Theme.space12
                y: Math.round(9 * Theme.zoom)
                name: "history"
                size: Math.round(13 * Theme.zoom)
                color: Theme.warn
            }

            Text {
                id: said

                x: Theme.space12 + Math.round(13 * Theme.zoom) + Theme.space8
                y: Math.round(7 * Theme.zoom)
                width: stopThem.x - x - Theme.space8
                text: pane.watch.leftover === 1 ? qsTr("LLM Panel didn't shut down cleanly last time, so 1 process it had started is still running.") : qsTr("LLM Panel didn't shut down cleanly last time, so %1 processes it had started are still running.").arg(pane.watch.leftover)
                wrapMode: Text.WordWrap
                lineHeight: Math.round(17 * Theme.zoom)
                lineHeightMode: Text.FixedHeight
                color: Theme.warn
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            PushButton {
                id: stopThem

                anchors.right: parent.right
                anchors.rightMargin: Theme.space10
                y: Math.round(4 * Theme.zoom)
                size: "sm"
                text: pane.watch.leftover === 1 ? qsTr("Stop it") : qsTr("Stop them")
                Keys.onReturnPressed: click()
                Keys.onEnterPressed: click()
                onClicked: pane.stopLeftoverRequested()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }
    }

    RunningList {
        id: list

        y: head.height
        width: parent.width
        height: parent.height - y
        visible: pane.listed
        watch: pane.watch
        onStopRequested: key => pane.stopRequested(key)
        onDismissRequested: key => pane.dismissRequested(key)
        onOpenRequested: url => pane.openRequested(url)

        // what the list is, under its last row
        footer: Item {
            width: list.width
            height: about.height + Theme.space10 + Theme.space12

            Text {
                id: about

                x: Theme.space12
                y: Theme.space10
                width: parent.width - 2 * Theme.space12
                text: qsTr("Started by the coding agent, in this project or another. They keep running while you're in Chat; quitting LLM Panel stops them, but not what's opened on your desktop.")
                wrapMode: Text.WordWrap
                lineHeight: Math.round(17 * Theme.zoom)
                lineHeightMode: Text.FixedHeight
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }
        }
    }

    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.max(Theme.space16, Math.round((parent.height - Math.round(80 * Theme.zoom) - height) / 2))
        width: Math.min(parent.width - 2 * Theme.space24, Math.round(330 * Theme.zoom))
        visible: !pane.listed

        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.round(36 * Theme.zoom)
            height: width
            radius: Theme.radiusLg
            color: Theme.bg3
            border.color: Theme.lineStrong

            Icon {
                anchors.centerIn: parent
                name: "activity"
                size: Math.round(18 * Theme.zoom)
                color: Theme.textDim
            }
        }

        Item {
            width: 1
            height: Theme.space12
        }

        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: qsTr("Nothing is running")
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }

        Item {
            width: 1
            height: Theme.space4
        }

        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: qsTr("Servers and commands the agent starts in the background are listed here, with their address, how long they have run and a Stop button.")
            wrapMode: Text.WordWrap
            lineHeight: Math.round(17 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
