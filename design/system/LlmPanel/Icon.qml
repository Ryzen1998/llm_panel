import QtQuick
import QtQuick.Shapes
import LlmPanel

// One icon from Icons.qml, stroked in any colour at any size.
Shape {
    id: root

    property string name
    property color color: Theme.textMuted
    property real size: Theme.icon
    // the stroke in the icon's own 24-unit box, as in an SVG
    property real stroke: Theme.iconStroke

    implicitWidth: size
    implicitHeight: size
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
        strokeColor: root.color
        strokeWidth: root.stroke
        fillColor: "transparent"
        capStyle: ShapePath.RoundCap
        joinStyle: ShapePath.RoundJoin
        scale: Qt.size(root.size / 24, root.size / 24)

        PathSvg {
            path: Icons.path(root.name)
        }
    }
}
