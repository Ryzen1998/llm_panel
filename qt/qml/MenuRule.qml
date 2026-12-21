import QtQuick
import LlmPanel

// The 1 px line between a menu's groups, with 4 px over and under it.
Item {
    implicitWidth: 1
    implicitHeight: 2 * Theme.space4 + 1

    Rectangle {
        y: Theme.space4
        width: parent.width
        height: 1
        color: Theme.line
    }
}
