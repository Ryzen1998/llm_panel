import QtQuick
import LlmPanel

// Resizing from the window's edges and corners, through the compositor (startSystemResize).
// Not when maximised.
Item {
    id: edges

    component Edge: MouseArea {
        required property int sides

        hoverEnabled: true
        acceptedButtons: Qt.LeftButton
        onPressed: edges.window.startSystemResize(sides)
    }

    required property Window window
    readonly property int b: Theme.resizeBorder

    visible: window.visibility === Window.Windowed

    Edge {
        sides: Qt.LeftEdge
        x: 0
        y: edges.b * 2
        width: edges.b
        height: edges.height - edges.b * 4
        cursorShape: Qt.SizeHorCursor
    }

    Edge {
        sides: Qt.RightEdge
        x: edges.width - edges.b
        y: edges.b * 2
        width: edges.b
        height: edges.height - edges.b * 4
        cursorShape: Qt.SizeHorCursor
    }

    Edge {
        sides: Qt.TopEdge
        x: edges.b * 2
        y: 0
        width: edges.width - edges.b * 4
        height: edges.b
        cursorShape: Qt.SizeVerCursor
    }

    Edge {
        sides: Qt.BottomEdge
        x: edges.b * 2
        y: edges.height - edges.b
        width: edges.width - edges.b * 4
        height: edges.b
        cursorShape: Qt.SizeVerCursor
    }

    Edge {
        sides: Qt.TopEdge | Qt.LeftEdge
        x: 0
        y: 0
        width: edges.b * 2
        height: edges.b * 2
        cursorShape: Qt.SizeFDiagCursor
    }

    Edge {
        sides: Qt.TopEdge | Qt.RightEdge
        x: edges.width - edges.b * 2
        y: 0
        width: edges.b * 2
        height: edges.b * 2
        cursorShape: Qt.SizeBDiagCursor
    }

    Edge {
        sides: Qt.BottomEdge | Qt.LeftEdge
        x: 0
        y: edges.height - edges.b * 2
        width: edges.b * 2
        height: edges.b * 2
        cursorShape: Qt.SizeBDiagCursor
    }

    Edge {
        sides: Qt.BottomEdge | Qt.RightEdge
        x: edges.width - edges.b * 2
        y: edges.height - edges.b * 2
        width: edges.b * 2
        height: edges.b * 2
        cursorShape: Qt.SizeFDiagCursor
    }
}
