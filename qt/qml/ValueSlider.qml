import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A slider (design/system/SPEC.md, "Inputs"): a 2 px track, the part before the handle in the
// accent, a 4 × 12 white handle that grows to 14 under the pointer and turns accent while dragged;
// the arrow keys step it. Always beside a number field with the exact value. It shows `setting`, the
// saved value, except while it is dragged; `moved` says the user changed it.
Slider {
    id: s

    property real setting: 0

    Binding {
        target: s
        property: "value"
        value: s.setting
        when: !s.pressed
        restoreMode: Binding.RestoreNone
    }

    implicitWidth: Math.round(168 * Theme.zoom)
    implicitHeight: Math.round(20 * Theme.zoom)
    padding: 0
    leftPadding: Math.round(2 * Theme.zoom)
    rightPadding: Math.round(2 * Theme.zoom)
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    opacity: enabled ? 1 : 0.6

    background: Item {
        x: s.leftPadding
        y: s.topPadding + Math.round(s.availableHeight / 2) - 1
        width: s.availableWidth
        height: 2

        Rectangle {
            width: parent.width
            height: 2
            radius: 1
            color: Theme.bg5
        }

        Rectangle {
            width: s.visualPosition * parent.width
            height: 2
            radius: 1
            color: s.enabled ? Theme.accent : Theme.textFaint
        }
    }

    handle: Rectangle {
        x: s.leftPadding + Math.round(s.visualPosition * s.availableWidth - width / 2)
        y: s.topPadding + Math.round((s.availableHeight - height) / 2)
        width: Math.round(4 * Theme.zoom)
        height: Math.round((s.hovered || s.pressed ? 14 : 12) * Theme.zoom)
        radius: 1
        color: !s.enabled ? Theme.textFaint : s.pressed ? Theme.accent : Theme.handle

        FocusRing {
            visible: s.visualFocus
        }
    }
}
