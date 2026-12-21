import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The status bar's last item, on every screen: how many processes the coding agent started are
// running, and the way to their list. There while something runs; a click opens RunningPopover over
// it. Its tint reaches 6 px past its own box on each side, so in the bar's row its words keep the
// bar's spacing.
AbstractButton {
    id: chip

    required property RunningWatch watch
    // its popover is open
    property bool open: false
    readonly property bool lit: hovered || down || open || visualFocus

    visible: watch.count > 0 || open
    implicitWidth: said.implicitWidth
    implicitHeight: Math.round(18 * Theme.zoom)
    padding: 0
    leftInset: -Theme.space6
    rightInset: -Theme.space6
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    Accessible.name: qsTr("Running: %1").arg(watch.count)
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
                tone: chip.watch.count > 0 ? "ok" : ""
            }

            Row {
                anchors.verticalCenter: parent.verticalCenter

                Text {
                    text: chip.watch.count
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
        }
    }
}
