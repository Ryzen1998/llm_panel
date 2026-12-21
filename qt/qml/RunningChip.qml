import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The status bar's last item, on every screen: how many processes the coding agent left running,
// and the way to their list. There while something runs or a failure is listed; a click opens
// RunningPopover over it. Its tint reaches 6 px past its own box on each side, so in the bar's row
// its words keep the bar's spacing.
AbstractButton {
    id: chip

    required property RunningWatch watch
    // its popover is open
    property bool open: false
    readonly property bool lit: hovered || down || open || visualFocus

    visible: watch.alive > 0 || watch.failed > 0 || watch.apps > 0 || open
    implicitWidth: said.implicitWidth
    implicitHeight: Math.round(18 * Theme.zoom)
    padding: 0
    leftInset: -Theme.space6
    rightInset: -Theme.space6
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    Accessible.name: watch.alive === 0 && watch.apps > 0 ? qsTr("Opened on your desktop: %1").arg(watch.apps) : qsTr("Running: %1").arg(watch.alive)
    Keys.onReturnPressed: click()
    Keys.onEnterPressed: click()

    background: Rectangle {
        radius: Math.round(4 * Theme.zoom)
        color: chip.down ? Theme.pressTint : chip.open ? Theme.selectTint : chip.hovered ? Theme.hoverTint : "transparent"

        FocusRing {
            visible: chip.visualFocus
            corner: parent.radius
        }
    }

    contentItem: Item {
        Row {
            id: said

            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space6

            StatusDot {
                anchors.verticalCenter: parent.verticalCenter
                tone: chip.watch.alive > 0 ? "ok" : chip.watch.failed > 0 ? "bad" : ""
            }

            Row {
                anchors.verticalCenter: parent.verticalCenter
                visible: chip.watch.alive > 0 || (chip.watch.failed === 0 && chip.watch.apps === 0)

                Text {
                    text: chip.watch.alive
                    color: chip.lit ? Theme.text : Theme.textDim
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }

                Text {
                    text: " " + qsTr("running")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }

            // only apps the agent opened on the desktop: not running for it, but listed
            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: chip.watch.apps > 0 && chip.watch.alive === 0 && chip.watch.failed === 0
                text: qsTr("%1 opened").arg(chip.watch.apps)
                color: chip.lit ? Theme.text : Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: chip.watch.failed > 0
                text: (chip.watch.alive > 0 ? "· " : "") + qsTr("%1 failed").arg(chip.watch.failed)
                color: Theme.bad
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }
    }
}
