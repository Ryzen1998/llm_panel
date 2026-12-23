import QtQuick
import LlmPanel

// The Code screen without its agent: the install right there, or the Node.js it needs (`Setup`, the
// setup page's own; an install begun there shows here too).
Column {
    id: part

    readonly property var v: JSON.parse(Setup.view !== "" ? Setup.view : "{}")
    readonly property var agent: v.agent || ({})
    readonly property bool busy: v.phase === "running"
    readonly property bool mine: busy && (agent.state === "running" || agent.state === "waiting")

    signal ready

    function look() {
        if (visible && !busy)
            Setup.look();
    }

    spacing: Theme.space12
    onVisibleChanged: look()
    Component.onCompleted: look()
    // (once: what's here is `already` from then on)
    onAgentChanged: if (visible && agent.state === "done" && !told) {
        told = true;
        ready();
    }

    property bool told: false

    Connections {
        function onActiveChanged() {
            if (part.Window.window.active && part.agent.node)
                part.look();
        }

        target: part.Window.window
    }

    SetupNeeds {
        width: parent.width
        visible: !part.busy && !!part.agent.node
        needs: part.agent.node ? [part.agent.node] : []
        command: part.agent.node ? part.agent.node.fix : ""
        onLookAsked: part.look()
    }

    // how far it is, or why it stopped
    Text {
        objectName: "agent-words"
        width: parent.width
        visible: text !== ""
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        maximumLineCount: 6
        elide: Text.ElideRight
        textFormat: Text.PlainText
        text: part.mine ? (part.agent.detail || qsTr("Starting…")) : part.busy ? qsTr("Setup is at work on something else.") : part.agent.refused ? part.agent.refused : part.agent.state === "failed" ? part.agent.detail : ""
        color: !part.busy && text !== "" ? Theme.bad : Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    ProgressLine {
        width: parent.width
        visible: part.mine
        frac: part.agent.frac || 0
    }

    Row {
        anchors.horizontalCenter: parent.horizontalCenter
        spacing: Theme.space8

        PushButton {
            objectName: "agent-install"
            visible: !part.busy && !part.agent.here && !part.agent.refused
            enabled: part.v.phase !== undefined && part.v.phase !== "looking" && !part.agent.node
            kind: "primary"
            iconName: "download"
            text: part.agent.state === "failed" ? qsTr("Try again") : qsTr("Install")
            onClicked: {
                part.told = false;
                Setup.installAgent();
            }
        }

        PushButton {
            objectName: "agent-cancel"
            visible: part.mine
            text: qsTr("Cancel")
            onClicked: Setup.cancel()
        }

        PushButton {
            objectName: "agent-retry"
            visible: !part.busy && (!!part.agent.here || !!part.agent.refused)
            kind: "primary"
            iconName: "refresh-cw"
            text: qsTr("Try again")
            onClicked: part.ready()
        }
    }
}
