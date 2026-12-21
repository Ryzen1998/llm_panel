pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The Running tab of the Code screen's pane: every process the coding agent started that runs now,
// in this project or another. A tool row counts them, with Stop all; a note after LLM Panel didn't
// shut down cleanly; then the rows. With nothing listed it says what will be.
Item {
    id: pane

    required property RunningWatch watch
    readonly property bool listed: watch.count > 0

    signal stopRequested(key: string)
    // every one that isn't being stopped yet
    signal stopAllRequested
    signal openRequested(url: string)

    component Sum: Text {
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

            Sum {
                x: Theme.space10
                height: parent.height - 1
                verticalAlignment: Text.AlignVCenter
                text: qsTr("%1 running").arg(pane.watch.count)
                color: Theme.text
            }

            RunningStop {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                y: Math.round((parent.height - 1 - height) / 2)
                visible: pane.watch.stoppable > 1
                text: qsTr("Stop all")
                onClicked: pane.stopAllRequested()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        // why rows from last time are here
        Rectangle {
            width: parent.width
            height: said.height + 2 * Math.round(7 * Theme.zoom) + 1
            visible: pane.watch.fromLastTime > 0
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
                width: parent.width - x - Theme.space12
                text: pane.watch.fromLastTime === 1 ? qsTr("LLM Panel didn't shut down cleanly last time, so 1 process it had started is still running.") : qsTr("LLM Panel didn't shut down cleanly last time, so %1 processes it had started are still running.").arg(pane.watch.fromLastTime)
                wrapMode: Text.WordWrap
                lineHeight: Math.round(17 * Theme.zoom)
                lineHeightMode: Text.FixedHeight
                color: Theme.warn
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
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
                text: qsTr("Started by the coding agent, in this project or another. They keep running while you're in Chat; quitting LLM Panel stops them.")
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
            text: qsTr("Servers and commands the agent starts are listed here while they run, with their address, how long they have run and a Stop button.")
            wrapMode: Text.WordWrap
            lineHeight: Math.round(17 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
