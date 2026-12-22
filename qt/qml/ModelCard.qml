import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The model, at the foot of the sidebar: its state and name with Start or Stop beside them, the
// context size, and RAM and video memory as meters. The name opens the model menu, the context the
// context menu; a model that didn't start points at its log. A remote profile has nothing here to
// start or stop. When the name needs the room, Start shrinks to its icon.
Item {
    id: card

    property string name
    // "ready" | "loading" | "stopping" | "stopped" | "failed"
    property string server: "stopped"
    property bool remote: false
    // the model on this computer that the Code screen works with while this one is elsewhere
    property string sideName: ""
    property string sideState: ""
    readonly property bool sideRunning: sideState === "ready" || sideState === "loading" || sideState === "stopping"
    property string context
    property real ramUsed: 0
    property real ramTotal: 1
    property real vramUsed: 0
    property real vramTotal: 1
    readonly property bool running: server === "ready" || server === "loading" || server === "stopping"
    readonly property real ram: ramTotal > 0 ? ramUsed / ramTotal : 0
    readonly property real vram: vramTotal > 0 ? vramUsed / vramTotal : 0
    // what it waits for while it loads, or why it didn't start
    property string detail: ""
    // Glimmer's preset it runs with
    property string preset: ""
    // seconds the model has been loading
    property int loadSecs: 0
    // the name and Start with its word fit beside each other
    readonly property bool roomy: led.width + Math.round(7 * Theme.zoom) + nameText.implicitWidth + Math.round(3 * Theme.zoom) + Theme.iconSm + Theme.space20 + startRow.implicitWidth + Math.round(12 * Theme.zoom) <= body.width
    readonly property alias nameItem: nameText
    readonly property alias contextItem: sub

    signal sidePowerClicked
    signal powerClicked
    signal nameClicked
    signal contextClicked
    signal logClicked

    onServerChanged: if (server === "loading")
        loadSecs = 0

    Timer {
        interval: 1000
        repeat: true
        running: card.server === "loading"
        onTriggered: card.loadSecs++
    }

    implicitWidth: Theme.sidebarWidth
    implicitHeight: body.y + body.height + Theme.space10

    component Caps: Text {
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }

    component Gauge: Item {
        id: gauge

        property string label
        property real used
        property real share
        property string tone

        height: Math.round(24 * Theme.zoom)

        Caps {
            text: gauge.label
        }

        Text {
            anchors.right: parent.right
            text: qsTr("%1 GB").arg(gauge.used.toFixed(1))
            color: Theme.textDim
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        Meter {
            anchors.bottom: parent.bottom
            width: parent.width
            cells: 12
            value: gauge.share
            tone: gauge.tone
        }
    }

    Rectangle {
        width: parent.width
        height: 1
        color: Theme.line
    }

    Item {
        id: body

        x: Theme.space12
        y: 1 + Theme.space10
        width: card.width - Theme.space12 - Theme.space10
        height: meters.y + meters.height

        StatusDot {
            id: led

            y: Math.round((Theme.controlSm - height) / 2)
            tone: card.server === "ready" ? "ok" : card.server === "loading" || card.server === "stopping" ? "busy" : card.server === "failed" ? "bad" : ""
        }

        Text {
            id: nameText

            anchors.left: led.right
            anchors.leftMargin: Math.round(7 * Theme.zoom)
            height: Theme.controlSm
            width: Math.min(implicitWidth, (power.visible ? power.x : body.width) - x - Theme.space20)
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
            text: card.name
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong

            TapHandler {
                onTapped: card.nameClicked()
            }

            HoverHandler {
                cursorShape: Qt.PointingHandCursor
            }
        }

        Icon {
            anchors.left: nameText.right
            anchors.leftMargin: Math.round(3 * Theme.zoom)
            y: Math.round((Theme.controlSm - height) / 2)
            name: "chevron-down"
            size: Theme.iconSm
            color: Theme.textFaint
        }

        // Stop is a quiet square; Start is the accent, with its word when there is room
        AbstractButton {
            id: power

            anchors.right: parent.right
            visible: !card.remote
            enabled: card.server !== "stopping"
            implicitHeight: Theme.controlSm
            implicitWidth: card.running || !card.roomy ? Theme.controlSm : startRow.implicitWidth + Math.round(12 * Theme.zoom)
            hoverEnabled: true
            focusPolicy: Qt.TabFocus
            Accessible.name: card.running ? qsTr("Stop the model") : qsTr("Start the model")
            onClicked: card.powerClicked()

            background: Rectangle {
                radius: Theme.radiusSm
                color: card.running ? (power.down ? Theme.bg5 : power.hovered ? Theme.bg4 : Theme.bg3) : power.down ? Theme.accentPressed : power.hovered ? Theme.accentHover : Theme.accent
                border.color: card.running ? Theme.lineStrong : color

                FocusRing {
                    visible: power.visualFocus
                    gap: card.running ? 0 : 1
                }
            }

            contentItem: Item {
                Rectangle {
                    visible: card.running
                    anchors.centerIn: parent
                    width: Math.round(7 * Theme.zoom)
                    height: width
                    radius: 1.5
                    color: !power.enabled ? Theme.textFaint : power.hovered ? Theme.bad : Theme.textDim
                }

                Icon {
                    visible: !card.running && !card.roomy
                    anchors.centerIn: parent
                    name: "play"
                    size: Math.round(10 * Theme.zoom)
                    stroke: 2.5
                    color: Theme.textOnAccent
                }

                Row {
                    id: startRow

                    visible: !card.running && card.roomy
                    anchors.centerIn: parent
                    spacing: Theme.space4

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "play"
                        size: Math.round(10 * Theme.zoom)
                        stroke: 2.5
                        color: Theme.textOnAccent
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Start")
                        color: Theme.textOnAccent
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                        font.weight: Theme.weightStrong
                    }
                }
            }

            Loader {
                anchors.fill: parent
                active: power.hovered

                sourceComponent: Tip {
                    text: power.Accessible.name
                    visible: !power.down
                }
            }
        }

        Row {
            id: sub

            x: Math.round(15 * Theme.zoom)
            y: Theme.controlSm + Math.round(5 * Theme.zoom)
            spacing: Theme.space4

            // the context menu (a local model's), or the log of one that didn't start
            readonly property bool opens: card.server === "failed" || (!card.remote && (card.server === "ready" || card.server === "stopped"))

            Caps {
                anchors.verticalCenter: parent.verticalCenter
                // (the context is known once the server says it)
                text: card.server === "ready" ? (card.context === "" ? qsTr("Ready") : card.preset !== "" ? qsTr("Ready · %1 · %2").arg(card.context).arg(card.preset) : qsTr("Ready · %1 context").arg(card.context)) : card.server === "loading" ? qsTr("Loading · %1 s").arg(card.loadSecs) : card.server === "stopping" ? qsTr("Stopping") : card.server === "failed" ? qsTr("Didn't start · see log") : card.context !== "" ? qsTr("Stopped · %1 context").arg(card.context) : qsTr("Stopped")
                color: card.server === "loading" || card.server === "stopping" ? Theme.warn : card.server === "failed" ? Theme.bad : Theme.textMuted
            }

            Icon {
                visible: !card.remote && (card.server === "ready" || card.server === "stopped")
                anchors.verticalCenter: parent.verticalCenter
                name: "chevrons-up-down"
                size: Math.round(10 * Theme.zoom)
                color: Theme.textFaint
            }

            TapHandler {
                enabled: sub.opens
                onTapped: card.server === "failed" ? card.logClicked() : card.contextClicked()
            }

            HoverHandler {
                id: subHover

                cursorShape: sub.opens ? Qt.PointingHandCursor : Qt.ArrowCursor
            }
        }

        // (the reason in full, where the card has room for a word only)
        Loader {
            anchors.fill: sub
            active: subHover.hovered && card.detail !== "" && (card.server === "failed" || card.server === "loading")

            sourceComponent: Tip {
                text: card.detail
                visible: true
            }
        }

        // "Code: Qwen4 · ready", with its own Start or Stop
        Item {
            id: beside

            visible: card.remote && card.sideName !== ""
            y: sub.y + sub.height + Theme.space6
            width: body.width
            height: visible ? Theme.controlSm : 0

            StatusDot {
                id: sideLed

                anchors.verticalCenter: parent.verticalCenter
                tone: card.sideState === "ready" ? "ok" : card.sideState === "loading" || card.sideState === "stopping" ? "busy" : card.sideState === "failed" ? "bad" : ""
            }

            Text {
                anchors.left: sideLed.right
                anchors.leftMargin: Math.round(7 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, sidePower.x - x - Theme.space6)
                elide: Text.ElideRight
                text: qsTr("Code: %1 · %2").arg(card.sideName).arg(card.sideState === "failed" ? qsTr("didn't start") : card.sideState)
                color: card.sideState === "failed" ? Theme.bad : Theme.textDim
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            IconButton {
                id: sidePower

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                size: "sm"
                iconName: card.sideRunning ? "x" : "play"
                enabled: card.sideState !== "stopping"
                text: card.sideRunning ? qsTr("Stop the Code screen's model") : qsTr("Start the Code screen's model")
                onClicked: card.sidePowerClicked()
            }
        }

        Row {
            id: meters

            y: (beside.visible ? beside.y + beside.height : sub.y + sub.height) + Theme.space10
            spacing: Math.round(14 * Theme.zoom)

            Gauge {
                width: (body.width - meters.spacing) / 2
                label: qsTr("RAM")
                used: card.ramUsed
                share: card.ram
                tone: card.ram >= 0.95 ? "bad" : card.ram >= 0.85 ? "warn" : ""
            }

            Gauge {
                width: (body.width - meters.spacing) / 2
                label: qsTr("VRAM")
                used: card.vramUsed
                share: card.vram
                tone: card.vram >= 0.96 ? "bad" : ""
            }
        }
    }
}
