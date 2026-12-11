import QtQuick
import QtQuick.Shapes

MouseArea {
  id: root

  property bool disabled
  property bool showHoverBackground: true
  property bool manualPressOverride
  property bool manualHoverOverride
  readonly property alias rect: base

  property bool shapeMorph
  property real stateOpacity: showHoverBackground && (containsMouse || manualHoverOverride) ? 0.08 : 0

  property real pressX: width / 2
  property real pressY: height / 2
  property real circleRadius

  property alias color: base.color
  property alias radius: base.radius
  property alias topLeftRadius: base.topLeftRadius
  property alias topRightRadius: base.topRightRadius
  property alias bottomLeftRadius: base.bottomLeftRadius
  property alias bottomRightRadius: base.bottomRightRadius

  readonly property real endRadius: {
    const d1 = distSq(0, 0)
    const d2 = distSq(width, 0)
    const d3 = distSq(0, height)
    const d4 = distSq(width, height)
    return (Math.sqrt(Math.max(d1, d2, d3, d4)) + (shapeMorph ? 24 : 0)) * 1.3
  }
  property real endRadiusAtPress

  function distSq(x, y) {
    return (pressX - x) ** 2 + (pressY - y) ** 2
  }

  function clampRadius(r) {
    return Math.max(0, Math.min(r, width / 2, height / 2))
  }

  function clampValue(v, lo, hi) {
    return Math.max(lo, Math.min(hi, v))
  }

  function press(x, y) {
    pressX = x
    pressY = y
    fadeAnim.complete()
    circleRadius = 0
    circle.opacity = 0.1
    rippleAnim.restart()
    endRadiusAtPress = endRadius
  }

  anchors.fill: parent
  enabled: !disabled
  cursorShape: disabled ? undefined : Qt.PointingHandCursor
  hoverEnabled: true

  onPressed: e => press(e.x, e.y)

  onPressedChanged: {
    if (!(pressed || manualPressOverride) && !rippleAnim.running && circle.opacity > 0)
      fadeAnim.start()
  }

  onManualPressOverrideChanged: {
    if (!(pressed || manualPressOverride) && circleRadius > endRadiusAtPress * 0.99 && !fadeAnim.running)
      fadeAnim.start()
  }

  onCircleRadiusChanged: {
    if (!(pressed || manualPressOverride) && circleRadius > endRadiusAtPress * 0.99 && !fadeAnim.running)
      fadeAnim.start()
  }

  Anim {
    id: rippleAnim

    alwaysRunToEnd: true
    target: root
    property: "circleRadius"
    to: root.endRadius
    type: Anim.Standard
    duration: M3.motionExpressiveSlowEffects * 2
  }

  Anim {
    id: fadeAnim

    target: circle
    property: "opacity"
    to: 0
    type: Anim.SlowEffects
  }

  StyledRect {
    id: base

    anchors.fill: parent
    opacity: root.stateOpacity
    color: M3.surfaceOn
    radius: root.parent?.radius ?? 0
    topLeftRadius: root.parent?.topLeftRadius ?? radius ?? 0
    topRightRadius: root.parent?.topRightRadius ?? radius ?? 0
    bottomLeftRadius: root.parent?.bottomLeftRadius ?? radius ?? 0
    bottomRightRadius: root.parent?.bottomRightRadius ?? radius ?? 0
  }

  Shape {
    id: circle

    anchors.fill: parent
    opacity: 0
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
      strokeWidth: 0
      strokeColor: "transparent"
      fillColor: base.color
      fillGradient: RadialGradient {
        centerX: root.pressX
        centerY: root.pressY
        centerRadius: root.circleRadius
        focalX: centerX
        focalY: centerY

        GradientStop {
          position: 0
          color: M3.alpha(base.color, 1)
        }
        GradientStop {
          position: root.clampValue(1 - 0.2 * root.endRadius / root.circleRadius, 0.01, 0.99)
          color: M3.alpha(base.color, 1)
        }
        GradientStop {
          position: 1
          color: M3.alpha(base.color, root.clampValue((root.circleRadius / root.endRadius - 0.9) / 0.1, 0, 1))
        }
      }

      startX: root.clampRadius(base.topLeftRadius)
      startY: 0

      PathLine {
        x: root.width - root.clampRadius(base.topRightRadius)
        y: 0
      }
      PathArc {
        relativeX: root.clampRadius(base.topRightRadius)
        relativeY: root.clampRadius(base.topRightRadius)
        radiusX: root.clampRadius(base.topRightRadius)
        radiusY: root.clampRadius(base.topRightRadius)
      }
      PathLine {
        x: root.width
        y: root.height - root.clampRadius(base.bottomRightRadius)
      }
      PathArc {
        relativeX: -root.clampRadius(base.bottomRightRadius)
        relativeY: root.clampRadius(base.bottomRightRadius)
        radiusX: root.clampRadius(base.bottomRightRadius)
        radiusY: root.clampRadius(base.bottomRightRadius)
      }
      PathLine {
        x: root.clampRadius(base.bottomLeftRadius)
        y: root.height
      }
      PathArc {
        relativeX: -root.clampRadius(base.bottomLeftRadius)
        relativeY: -root.clampRadius(base.bottomLeftRadius)
        radiusX: root.clampRadius(base.bottomLeftRadius)
        radiusY: root.clampRadius(base.bottomLeftRadius)
      }
      PathLine {
        x: 0
        y: root.clampRadius(base.topLeftRadius)
      }
      PathArc {
        x: root.clampRadius(base.topLeftRadius)
        y: 0
        radiusX: root.clampRadius(base.topLeftRadius)
        radiusY: root.clampRadius(base.topLeftRadius)
      }
    }
  }

  Behavior on stateOpacity {
    Anim {
      type: Anim.DefaultEffects
    }
  }
}
