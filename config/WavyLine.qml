import QtQuick
import QtQuick.Shapes

Item {
  id: root

  property real lineWidth: 6
  property real amplitude: 2
  property real frequency: 5
  property real phase: 0
  property real fullLength: Math.max(1, width)
  property color color: "white"
  property bool roundCaps: true

  readonly property var points: {
    const pts = []
    const pad = root.lineWidth / 2
    const end = root.width - pad
    const cy = root.height / 2
    const span = Math.max(1, root.fullLength)
    if (end <= pad) {
      pts.push(Qt.point(pad, cy))
      return pts
    }
    const step = Math.max(2, Math.min(4, (end - pad) / 40))
    for (let x = pad; x < end; x += step) {
      const a = root.frequency * 2 * Math.PI * x / span + root.phase * 2 * Math.PI
      pts.push(Qt.point(x, cy + root.amplitude * Math.sin(a)))
    }
    const aEnd = root.frequency * 2 * Math.PI * end / span + root.phase * 2 * Math.PI
    pts.push(Qt.point(end, cy + root.amplitude * Math.sin(aEnd)))
    return pts
  }

  Shape {
    anchors.fill: parent
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
      strokeColor: root.color
      strokeWidth: root.lineWidth
      fillColor: "transparent"
      capStyle: root.roundCaps ? ShapePath.RoundCap : ShapePath.SquareCap
      joinStyle: ShapePath.RoundJoin
      PathPolyline {
        path: root.points
      }
    }
  }
}
