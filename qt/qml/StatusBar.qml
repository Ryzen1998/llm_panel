import QtQuick
import LlmPanel

// The status bar: at the left the model and its server; at the right how the last reply went, the
// Think level and whether memory is on.
Rectangle {
    id: bar

    property string model
    // "ready" | "loading" | "stopped" | "failed"
    property string server: "stopped"
    property string address
    property string engine
    property bool streaming: false
    // what the reply's end said: "Done in 3.2 s", "Stopped", or what went wrong
    property string status
    property string speed
    // how long the model has been thinking, in seconds (-1 when it isn't)
    property int thinkSecs: -1
    property string think
    property bool memory: true
    // the right side's items drop from the left as the bar gets short
    readonly property bool tight: width < Math.round(620 * Theme.zoom)

    component Dim: Text {
        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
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
        x: Theme.space12
        y: 1
        height: parent.height - 1
        spacing: Theme.space16

        Row {
            height: parent.height
            spacing: Theme.space6

            StatusDot {
                anchors.verticalCenter: parent.verticalCenter
                tone: bar.server === "ready" ? "ok" : bar.server === "loading" || bar.server === "stopping" ? "busy" : bar.server === "failed" ? "bad" : ""
            }

            Lit {
                text: bar.model
            }
        }

        Dim {
            visible: bar.server === "ready"
            text: bar.address
        }

        Dim {
            visible: bar.server === "ready" && !bar.tight
            text: bar.engine
        }

        Dim {
            visible: bar.server !== "ready"
            text: bar.server === "loading" ? qsTr("loading") : bar.server === "stopping" ? qsTr("stopping") : bar.server === "failed" ? qsTr("didn't start") : qsTr("stopped")
            color: bar.server === "loading" || bar.server === "stopping" ? Theme.warn : bar.server === "failed" ? Theme.bad : Theme.textMuted
        }
    }

    Row {
        anchors.right: parent.right
        anchors.rightMargin: Theme.space12
        y: 1
        height: parent.height - 1
        spacing: Theme.space16

        Dim {
            visible: !bar.streaming && bar.status !== "" && !bar.tight
            text: bar.status.charAt(0).toLowerCase() + bar.status.slice(1)
        }

        Row {
            visible: bar.thinkSecs >= 0 || bar.speed !== ""
            height: parent.height
            spacing: Theme.space6

            Dim {
                text: bar.thinkSecs >= 0 ? qsTr("thinking") : bar.streaming ? qsTr("generating") : qsTr("last reply")
            }

            Lit {
                text: bar.thinkSecs >= 0 ? qsTr("%1 s").arg(bar.thinkSecs) : bar.speed
            }
        }

        Row {
            height: parent.height
            spacing: Theme.space6

            Dim {
                text: qsTr("think")
            }

            Lit {
                text: bar.think.toLowerCase()
            }
        }

        Row {
            visible: !bar.tight
            height: parent.height
            spacing: Theme.space6

            Dim {
                text: qsTr("memory")
            }

            Lit {
                text: bar.memory ? qsTr("on") : qsTr("off")
            }
        }
    }
}
