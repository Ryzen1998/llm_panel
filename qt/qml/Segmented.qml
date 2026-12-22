pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Two to four choices side by side, one of them current: Preview | Code, the text size. Left and
// Right move the choice while it has the keyboard. A pick is only told (`picked`): whoever holds the
// choice changes it, and `current`, bound to that, shows it. Setting `current` here would end the
// binding, and what's lit would no longer be what is.
Rectangle {
    id: s

    property var options: []
    property int current: 0
    // "md" 22 px | "lg" 24 px
    property string size: "md"

    signal picked(int index)

    function pick(index: int) {
        if (index < 0 || index >= options.length || index === current)
            return;
        picked(index);
    }

    implicitHeight: size === "lg" ? Theme.control : Theme.controlSm
    implicitWidth: row.implicitWidth + 2
    radius: Theme.radiusSm
    color: "transparent"
    border.color: activeFocus ? Theme.accent : Theme.lineStrong
    activeFocusOnTab: true
    opacity: enabled ? 1 : 0.45
    Keys.onLeftPressed: pick(current - 1)
    Keys.onRightPressed: pick(current + 1)

    FocusRing {
        visible: s.activeFocus
    }

    Row {
        id: row

        x: 1
        y: 1
        height: s.height - 2

        Repeater {
            model: s.options

            delegate: AbstractButton {
                id: seg

                required property int index
                required property string modelData
                readonly property bool on: index === s.current
                readonly property real end: s.radius - 1

                objectName: "choice-" + modelData.replace(/ /g, "-")
                height: row.height
                implicitWidth: label.implicitWidth + 2 * Math.round(9 * Theme.zoom)
                hoverEnabled: true
                focusPolicy: Qt.NoFocus
                onClicked: s.pick(index)

                background: Rectangle {
                    color: seg.on ? Theme.bg4 : seg.hovered ? Theme.hoverTint : "transparent"
                    topLeftRadius: seg.index === 0 ? seg.end : 0
                    bottomLeftRadius: seg.index === 0 ? seg.end : 0
                    topRightRadius: seg.index === s.options.length - 1 ? seg.end : 0
                    bottomRightRadius: seg.index === s.options.length - 1 ? seg.end : 0

                    Rectangle {
                        visible: seg.index > 0
                        width: 1
                        height: parent.height
                        color: Theme.lineStrong
                    }
                }

                contentItem: Text {
                    id: label

                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                    text: seg.modelData
                    color: seg.on ? Theme.text : seg.hovered ? Theme.textDim : Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeSmall
                }
            }
        }
    }
}
