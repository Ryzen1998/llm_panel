import QtQuick
import QtQuick.Effects
import LlmPanel

// The surface of whatever floats over the window, with its shadow. Its children stack in a column.
// level: "popup" (a menu, popover or toast) | "dialog" (a dialog, the command palette) | "dock" (the approval).
Item {
    id: f

    default property alias content: slot.data
    property string level: "popup"
    property color fill: Theme.bg2
    property color edge: Theme.lineStrong
    property real corner: Theme.radiusLg
    property real inset: Theme.space4

    implicitWidth: slot.childrenRect.width + 2 * inset
    implicitHeight: slot.childrenRect.height + 2 * inset

    RectangularShadow {
        anchors.fill: parent
        radius: f.corner
        offset.y: (f.level === "dialog" ? Theme.shadowDialogY : f.level === "dock" ? Theme.shadowDockY : Theme.shadowPopupY) * Theme.zoom
        blur: (f.level === "dialog" ? Theme.shadowDialogBlur : f.level === "dock" ? Theme.shadowDockBlur : Theme.shadowPopupBlur) * Theme.zoom
        color: f.level === "dialog" ? Theme.shadowDialogColor : f.level === "dock" ? Theme.shadowDockColor : Theme.shadowPopupColor
    }

    Rectangle {
        anchors.fill: parent
        radius: f.corner
        color: f.fill
        border.color: f.edge
    }

    Column {
        id: slot

        x: f.inset
        y: f.inset
    }
}
