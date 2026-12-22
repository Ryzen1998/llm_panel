import QtQuick
import LlmPanel

// The status bar: only what shows nowhere else on the screen.
//   left   the model and its state while the sidebar is a rail (else its card says it); on the Code
//          screen the project's git branch, and in red that the coding agent stopped, or that
//          it's compacting the session
//   right  how the last reply went and its speed; a switch the narrow composer had no room for;
//          last, on every screen, what the coding agent left running (RunningChip)
Rectangle {
    id: bar

    // the sidebar's model card isn't on screen
    property bool showModel: false
    property string model
    // "ready" | "loading" | "stopping" | "stopped" | "failed"
    property string server: "stopped"
    property bool streaming: false
    // what the reply's end said: "Done in 3.2 s", "Stopped", or what went wrong (`failed`)
    property string status
    property bool failed: false
    property string speed
    // how long the model has been thinking, in seconds (-1 when it isn't)
    property int thinkSecs: -1
    // the composer's switches it has no room to show, as words: "memory on"
    property string switches
    // "chat" | "code"
    property string screen: "chat"
    // the project's git branch
    property string branch
    property bool agentStopped: false
    // the chat's or the session's older messages are being summed up
    property bool compacting: false
    property RunningWatch watch: null
    readonly property alias runningChip: chip

    signal runningClicked(Item chip)

    component Dim: Text {
        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        textFormat: Text.PlainText
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
    }

    component Lit: Dim {
        color: Theme.textDim
    }

    implicitHeight: Theme.statusBarHeight
    color: Theme.bg0

    Rectangle {
        width: parent.width
        height: 1
        color: Theme.line
    }

    Row {
        id: left

        x: Theme.space12
        y: 1
        height: parent.height - 1
        spacing: Theme.space16

        Row {
            visible: bar.showModel
            height: parent.height
            spacing: Theme.space6

            StatusDot {
                anchors.verticalCenter: parent.verticalCenter
                tone: bar.server === "ready" ? "ok" : bar.server === "loading" || bar.server === "stopping" ? "busy" : bar.server === "failed" ? "bad" : ""
            }

            Lit {
                width: Math.min(implicitWidth, Math.round(260 * Theme.zoom))
                elide: Text.ElideRight
                text: bar.model
            }

            Dim {
                text: bar.server === "ready" ? qsTr("ready") : bar.server === "loading" ? qsTr("loading") : bar.server === "stopping" ? qsTr("stopping") : bar.server === "failed" ? qsTr("didn't start") : qsTr("stopped")
                color: bar.server === "loading" || bar.server === "stopping" ? Theme.warn : bar.server === "failed" ? Theme.bad : Theme.textMuted
            }
        }

        Row {
            visible: bar.screen === "code" && bar.branch !== ""
            height: parent.height
            spacing: Theme.space6

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: "git-branch"
                size: Theme.iconSm
                color: Theme.textMuted
            }

            Lit {
                width: Math.min(implicitWidth, Math.round(260 * Theme.zoom))
                elide: Text.ElideMiddle
                text: bar.branch
            }
        }

        Dim {
            visible: bar.screen === "code" && bar.agentStopped
            text: qsTr("agent stopped")
            color: Theme.bad
        }

        Dim {
            visible: bar.compacting && (bar.screen === "chat" || bar.screen === "code" && !bar.agentStopped)
            text: qsTr("compacting")
            color: Theme.warn
        }
    }

    Row {
        id: right

        anchors.right: parent.right
        anchors.rightMargin: Theme.space12
        y: 1
        height: parent.height - 1
        spacing: Theme.space16

        Dim {
            // what went wrong takes the room there is; the reply says it in full
            readonly property real room: bar.width - left.width - 2 * Theme.space12 - Theme.space16 - (speedRow.visible ? speedRow.width + Theme.space16 : 0) - (switchText.visible ? switchText.width + Theme.space16 : 0) - (chip.visible ? chip.width + Theme.space16 : 0)

            visible: bar.screen === "chat" && !bar.streaming && bar.status !== "" && room > Math.round(60 * Theme.zoom)
            width: Math.min(implicitWidth, Math.max(0, room))
            elide: Text.ElideRight
            text: bar.failed ? bar.status : bar.status.charAt(0).toLowerCase() + bar.status.slice(1)
            color: bar.failed ? Theme.bad : Theme.textMuted
        }

        Row {
            id: speedRow

            visible: bar.screen === "chat" && (bar.thinkSecs >= 0 || bar.speed !== "")
            height: parent.height
            spacing: Theme.space6

            Dim {
                text: bar.thinkSecs >= 0 ? qsTr("thinking") : bar.streaming ? qsTr("generating") : qsTr("last reply")
            }

            Lit {
                text: bar.thinkSecs >= 0 ? qsTr("%1 s").arg(bar.thinkSecs) : bar.speed
            }
        }

        Dim {
            id: switchText

            visible: bar.screen === "chat" && bar.switches !== ""
            text: bar.switches
        }

        RunningChip {
            id: chip

            visible: bar.watch !== null && (bar.watch.alive > 0 || bar.watch.failed > 0 || open)
            anchors.verticalCenter: parent.verticalCenter
            watch: bar.watch
            onClicked: bar.runningClicked(chip)
        }
    }
}
