import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The model, at the foot of the sidebar: its state and name with Start or Stop beside them, the
// context size, and RAM and video memory as meters.
Item {
    id: card

    property string name
    // "ready" | "loading" | "stopped" | "failed"
    property string server: "stopped"
    property string context
    property real ramUsed: 0
    property real ramTotal: 1
    property real vramUsed: 0
    property real vramTotal: 1
    readonly property bool running: server === "ready" || server === "loading"
    readonly property real ram: ramTotal > 0 ? ramUsed / ramTotal : 0
    readonly property real vram: vramTotal > 0 ? vramUsed / vramTotal : 0

    signal powerClicked
    signal nameClicked
    signal contextClicked

    implicitWidth: Theme.sidebarWidth
    implicitHeight: body.y + body.height + Theme.space10

    component Caps: Text {
        color: Theme.textFaint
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
            width: Math.min(implicitWidth, power.x - x - Theme.space20)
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
            implicitHeight: Theme.controlSm
            implicitWidth: card.running ? Theme.controlSm : startRow.implicitWidth + Math.round(12 * Theme.zoom)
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
                    color: power.hovered ? Theme.bad : Theme.textDim
                }

                Row {
                    id: startRow

                    visible: !card.running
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

            Caps {
                anchors.verticalCenter: parent.verticalCenter
                // (the context is known once the server says it)
                text: card.server === "ready" ? (card.context !== "" ? qsTr("Ready · %1 context").arg(card.context) : qsTr("Ready")) : card.server === "loading" ? qsTr("Loading") : card.server === "stopping" ? qsTr("Stopping") : card.server === "failed" ? qsTr("Didn't start · see log") : card.context !== "" ? qsTr("Stopped · %1 context").arg(card.context) : qsTr("Stopped")
                color: card.server === "loading" || card.server === "stopping" ? Theme.warn : card.server === "failed" ? Theme.bad : Theme.textMuted

                TapHandler {
                    onTapped: card.contextClicked()
                }
            }

            Icon {
                visible: card.server === "ready" || card.server === "stopped"
                anchors.verticalCenter: parent.verticalCenter
                name: "chevrons-up-down"
                size: Math.round(10 * Theme.zoom)
                color: Theme.textFaint
            }
        }

        Row {
            id: meters

            y: sub.y + sub.height + Theme.space10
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
