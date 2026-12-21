import QtQuick
import QtQuick.Shapes
import LlmPanel

// "Working": a quarter ring that turns once every Theme.durSpin.
Item {
    id: root

    property real size: Theme.iconSm
    property color color: Theme.textDim
    property color track: Theme.bg5
    property bool running: visible

    implicitWidth: size
    implicitHeight: size

    Shape {
        id: ring

        readonly property real w: 1.5 * Theme.zoom
        readonly property real r: (root.size - w) / 2

        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeColor: root.track
            strokeWidth: ring.w
            fillColor: "transparent"

            PathAngleArc {
                centerX: root.size / 2
                centerY: root.size / 2
                radiusX: ring.r
                radiusY: ring.r
                sweepAngle: 360
            }
        }

        ShapePath {
            strokeColor: root.color
            strokeWidth: ring.w
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap

            PathAngleArc {
                centerX: root.size / 2
                centerY: root.size / 2
                radiusX: ring.r
                radiusY: ring.r
                startAngle: -90
                sweepAngle: 90
            }
        }

        RotationAnimator on rotation {
            from: 0
            to: 360
            duration: Theme.durSpin
            loops: Animation.Infinite
            running: root.running
        }
    }
}
