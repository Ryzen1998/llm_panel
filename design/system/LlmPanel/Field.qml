pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One line to type into, on the inset surface. Focus always shows (the accent outline and the ring),
// however it arrived. `error` says what is wrong, in words; it hangs under the field, so leave
// 22 px below a field that can have one.
TextField {
    id: f

    // "md" 24 px | "lg" 28 px
    property string size: "md"
    // numbers, paths, commands
    property bool mono: false
    property string iconName: ""
    property string error: ""

    implicitHeight: size === "lg" ? Theme.controlLg : Theme.control
    implicitWidth: Math.round(200 * Theme.zoom)
    leftPadding: iconName !== "" ? Theme.space8 + Theme.iconSm + Theme.space6 + 1 : Theme.space8
    rightPadding: Theme.space8
    topPadding: 0
    bottomPadding: 0
    verticalAlignment: TextInput.AlignVCenter
    hoverEnabled: true
    color: enabled ? Theme.text : Theme.textFaint
    placeholderTextColor: enabled ? Theme.textMuted : Theme.textFaint
    selectionColor: Theme.selection
    selectedTextColor: Theme.text
    font.family: mono ? Theme.monoFamily : Theme.fontFamily
    font.pixelSize: size === "lg" && !mono ? Theme.fontSize : Theme.fontSizeSmall

    cursorDelegate: Rectangle {
        width: 1
        color: Theme.accent
        visible: f.cursorVisible

        SequentialAnimation on opacity {
            running: f.cursorVisible
            loops: Animation.Infinite

            PropertyAction {
                value: 1
            }

            PauseAnimation {
                duration: Theme.durBlink
            }

            PropertyAction {
                value: 0
            }

            PauseAnimation {
                duration: Theme.durBlink
            }
        }
    }

    background: Rectangle {
        radius: Theme.radiusSm
        color: f.enabled ? Theme.inset : Theme.bg1
        border.color: !f.enabled ? Theme.line : f.error !== "" ? Theme.bad : f.activeFocus ? Theme.accent : f.hovered ? Theme.bg5 : Theme.lineStrong

        FocusRing {
            visible: f.activeFocus
            tone: f.error !== "" ? Theme.tint(Theme.bad, 0.4) : Theme.focusRing
        }

        Icon {
            x: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            visible: f.iconName !== ""
            name: f.iconName
            size: Theme.iconSm
            color: f.enabled ? Theme.textMuted : Theme.textFaint
        }
    }

    Row {
        y: f.height + Math.round(5 * Theme.zoom)
        visible: f.error !== ""
        spacing: Theme.space6

        Icon {
            anchors.verticalCenter: parent.verticalCenter
            name: "info"
            size: Theme.iconSm
            color: Theme.bad
        }

        Text {
            text: f.error
            color: Theme.bad
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
