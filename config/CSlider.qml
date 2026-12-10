import QtQuick

Item {
  id: root

  property real value: 0
  property real wheelStep: 0.04
  signal userSet(real v)

  implicitWidth: 120
  implicitHeight: 28

  readonly property real clamped: Math.max(0, Math.min(1, value))
  property bool dragging: false
  property real dragValue: 0
  readonly property real shown: dragging ? Math.max(0, Math.min(1, dragValue)) : clamped

  readonly property real handleMargin: M3.spacingExtraSmall
  readonly property real handleWidth: 4
  readonly property real fill: Math.max(0, (width - handleWidth - handleMargin) * shown)
  readonly property real handleHeight: {
    const t = Math.max(0, Math.min(1, (height - 12) / 16))
    const lerp = (a, b) => a + (b - a) * t
    return height * (dragging ? lerp(3.5, 1.5) : lerp(3, 1.2))
  }
  readonly property real remainingX: root.fill + root.handleMargin * 3
  readonly property real remainingOpacity: Math.min(Math.max(0, width - remainingX), 12) / 12

  property real pressStartX
  property real pressStartPos
  property real dragMovement

  function clamp01(v) {
    return Math.max(0, Math.min(1, v))
  }

  Rectangle {
    id: activeTrack

    anchors.verticalCenter: parent.verticalCenter
    x: 0
    width: root.fill
    height: root.height
    topLeftRadius: M3.shapeMedium
    bottomLeftRadius: M3.shapeMedium
    topRightRadius: M3.shapeExtraSmall / 2
    bottomRightRadius: M3.shapeExtraSmall / 2
    color: M3.primary

    Behavior on width {
      enabled: !root.dragging
      NumberAnimation {
        duration: M3.motionExpressiveDefaultSpatial
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveDefaultSpatial
      }
    }

    Behavior on color {
      CAnim {}
    }
  }

  Rectangle {
    id: inactiveTrack

    anchors.verticalCenter: parent.verticalCenter
    x: root.remainingX
    width: Math.max(0, root.width - x)
    height: root.height
    topLeftRadius: M3.shapeExtraSmall / 2
    bottomLeftRadius: M3.shapeExtraSmall / 2
    topRightRadius: M3.shapeMedium
    bottomRightRadius: M3.shapeMedium
    color: M3.secondaryContainer
    opacity: root.remainingOpacity

    Behavior on color {
      CAnim {}
    }
  }

  Rectangle {
    anchors.right: parent.right
    anchors.verticalCenter: parent.verticalCenter
    anchors.rightMargin: M3.spacingExtraSmall * root.remainingOpacity
    width: M3.spacingExtraSmall * root.remainingOpacity
    height: M3.spacingExtraSmall * root.remainingOpacity
    radius: M3.shapeFull
    color: M3.primary
    opacity: root.remainingOpacity

    Behavior on width {
      NumberAnimation {
        duration: M3.motionExpressiveDefaultEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveDefaultEffects
      }
    }
    Behavior on height {
      NumberAnimation {
        duration: M3.motionExpressiveDefaultEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveDefaultEffects
      }
    }
  }

  Rectangle {
    id: handle

    anchors.verticalCenter: parent.verticalCenter
    x: root.fill + root.handleMargin
    width: root.handleWidth
    height: root.handleHeight
    radius: M3.shapeFull
    color: M3.primary

    Behavior on height {
      NumberAnimation {
        duration: M3.motionExpressiveFastSpatial
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveFastSpatial
      }
    }

    Behavior on color {
      CAnim {}
    }
  }

  MouseArea {
    id: mouse

    anchors.fill: parent
    cursorShape: Qt.PointingHandCursor
    preventStealing: true

    onPressed: e => {
      root.dragging = true
      ControlState.sliderDrags++
      root.pressStartX = e.x
      root.pressStartPos = root.clamped
      root.dragMovement = 0
      root.dragValue = root.clamped
    }
    onPositionChanged: e => {
      if (!pressed)
        return
      root.dragMovement = (e.x - root.pressStartX) / root.width
      root.dragValue = root.clamp01(root.pressStartPos + root.dragMovement)
      root.userSet(root.dragValue)
    }
    onReleased: e => {
      const finalPos = root.dragMovement !== 0 ? root.clamp01(root.pressStartPos + root.dragMovement) : root.clamp01(e.x / root.width)
      root.dragging = false
      root.dragMovement = 0
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
      root.userSet(finalPos)
    }
    onCanceled: {
      root.dragging = false
      root.dragMovement = 0
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
    }
    onWheel: wheel => {
      const delta = wheel.angleDelta.y > 0 ? root.wheelStep : -root.wheelStep
      root.userSet(root.clamp01(root.shown + delta))
    }
  }
}
