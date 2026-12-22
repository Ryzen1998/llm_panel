import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A row of a menu. A menu is a bg2 panel with radius Theme.radiusLg, 4 px of padding, the popup
// shadow and these rows; a 1 px Theme.line separates groups; a destructive row comes last.
AbstractButton {
    id: r

    property string iconName: ""
    // the icon turned (a chevron pointing back is chevron-right turned 180)
    property real iconTurn: 0
    property string hint: ""
    // a word or two at the right, in mono ("local", "max")
    property string note: ""
    // the current choice of a group gets a tick; its siblings set `tickSpace` so the labels line up
    property bool ticked: false
    property bool tickSpace: false
    property bool danger: false
    // the room at the right end for what a menu puts there itself (Think's bars)
    property real trailing: 0
    readonly property bool lit: enabled && (hovered || visualFocus || down)
    readonly property color ink: !enabled ? Theme.textFaint : danger ? Theme.bad : lit ? Theme.text : Theme.textDim

    implicitHeight: Math.round(26 * Theme.zoom)
    readonly property real lead: (ticked || tickSpace ? Math.round(13 * Theme.zoom) + Theme.space8 : 0) + (iconName !== "" ? Math.round(13 * Theme.zoom) + Theme.space8 : 0)
    // what stands at the right: the note, the keys, the menu's own
    readonly property real tail: trailing + (hint !== "" ? key.implicitWidth + Theme.space16 : 0) + (note !== "" ? noteText.implicitWidth + Theme.space20 : 0)

    implicitWidth: Math.ceil(lead + label.implicitWidth) + 2 * Theme.space8 + tail
    hoverEnabled: true

    background: Rectangle {
        radius: Theme.radiusSm
        color: !r.lit ? "transparent" : r.danger ? Theme.badSoft : Theme.selectTint
    }

    contentItem: Item {
        Row {
            id: row

            x: Theme.space8
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space8

            Item {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.ticked || r.tickSpace
                implicitWidth: Math.round(13 * Theme.zoom)
                implicitHeight: implicitWidth

                Icon {
                    visible: r.ticked
                    name: "check"
                    size: parent.implicitWidth
                    color: Theme.accent
                }
            }

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.iconName !== ""
                name: r.iconName
                rotation: r.iconTurn
                size: Math.round(13 * Theme.zoom)
                color: !r.enabled ? Theme.bg5 : r.danger ? Theme.bad : r.lit ? Theme.textDim : Theme.textMuted
            }

            Text {
                id: label

                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(0, Math.min(Math.ceil(implicitWidth), r.width - r.lead - r.tail - 2 * Theme.space8))
                elide: Text.ElideRight
                text: r.text
                color: r.ink
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }
        }

        Text {
            id: noteText

            anchors.right: key.visible ? key.left : parent.right
            anchors.rightMargin: Theme.space8 + (key.visible ? 0 : r.trailing)
            anchors.verticalCenter: parent.verticalCenter
            visible: r.note !== ""
            text: r.note
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        Kbd {
            id: key

            anchors.right: parent.right
            anchors.rightMargin: Theme.space8 + r.trailing
            anchors.verticalCenter: parent.verticalCenter
            visible: r.hint !== ""
            text: r.hint
        }
    }
}
