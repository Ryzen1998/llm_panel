import QtQuick
import QtQuick.Shapes
import LlmPanel

// One icon from Icons.qml, stroked in any colour at any size. The icon is drawn in its own 24-unit
// box and the whole box is scaled, so its stroke scales with it, as in an SVG.
Item {
    id: root

    property string name
    property color color: Theme.textMuted
    property real size: Theme.icon
    // the stroke in the icon's own 24-unit box, as in an SVG
    property real stroke: Theme.iconStroke

    implicitWidth: size
    implicitHeight: size

    Shape {
        width: 24
        height: 24
        scale: root.size / 24
        transformOrigin: Item.TopLeft
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeColor: root.color
            strokeWidth: root.stroke
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin

            PathSvg {
                path: Icons.path(root.name)
            }
        }
    }
}
