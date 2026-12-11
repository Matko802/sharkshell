import QtQuick

Item {
  id: root

  property real value: 0
  property real wheelStep: 0.04
  property bool wavy: false
  signal userSet(real v)

  implicitWidth: 120
  implicitHeight: 28

  readonly property real clamped: Math.max(0, Math.min(1, value))
  property bool dragging: false
  property real dragValue: 0
  readonly property real shown: dragging ? Math.max(0, Math.min(1, dragValue)) : clamped

  onShownChanged: if (!root.dragging) root.pulse()

  readonly property real trackHeight: 6
  readonly property real handleMargin: 2
  readonly property real handleWidth: 4
  readonly property real fill: Math.max(0, (width - handleWidth - handleMargin) * shown)
  property real handleHeight: dragging ? 20 : 14
  readonly property real remainingX: root.fill + root.handleMargin + root.handleWidth
  readonly property real remainingOpacity: Math.min(Math.max(0, width - remainingX), 16) / 16

  property real waveAmount: waving ? 1 : 0
  property real wavePhase: 0
  property bool waving: false

  property real pressStartX
  property real pressStartPos
  property real dragMovement

  function clamp01(v) {
    return Math.max(0, Math.min(1, v))
  }

  function pulse() {
    if (!root.wavy)
      return
    root.waving = true
    waveTimer.restart()
  }

  Behavior on waveAmount {
    NumberAnimation {
      duration: 180
      easing.type: Easing.OutCubic
    }
  }

  Behavior on handleHeight {
    NumberAnimation {
      duration: M3.motionExpressiveFastSpatial
      easing.type: Easing.BezierSpline
      easing.bezierCurve: M3.expressiveFastSpatial
    }
  }

  NumberAnimation {
    target: root
    property: "wavePhase"
    running: root.waveAmount > 0.005
    loops: Animation.Infinite
    from: 0
    to: 1
    duration: 1400
    easing.type: Easing.Linear
    onRunningChanged: if (!running) root.wavePhase = 0
  }

  Timer {
    id: waveTimer
    interval: 420
    onTriggered: root.waving = false
  }

  WavyLine {
    id: activeTrack

    anchors.verticalCenter: parent.verticalCenter
    width: root.fill
    height: root.trackHeight + root.waveAmount * 8
    lineWidth: root.trackHeight
    amplitude: root.wavy ? root.waveAmount * 2.2 : 0
    frequency: 5
    phase: root.wavePhase
    fullLength: root.width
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
    width: Math.max(0, root.width - x - 2)
    height: root.trackHeight
    radius: M3.shapeFull
    color: M3.secondaryContainer
    opacity: root.remainingOpacity

    Behavior on x {
      enabled: !root.dragging
      Anim {
        type: Anim.DefaultSpatial
      }
    }

    Behavior on width {
      enabled: !root.dragging
      Anim {
        type: Anim.DefaultSpatial
      }
    }

    Behavior on color {
      CAnim {}
    }
  }

  Rectangle {
    anchors.right: parent.right
    anchors.verticalCenter: parent.verticalCenter
    anchors.rightMargin: 2
    width: 4
    height: 4
    radius: M3.shapeFull
    color: M3.primary
    opacity: root.remainingOpacity
  }

  Rectangle {
    id: handle

    anchors.verticalCenter: parent.verticalCenter
    x: root.fill + root.handleMargin
    width: root.handleWidth
    height: root.handleHeight
    radius: M3.shapeFull
    color: M3.primary

    Behavior on x {
      enabled: !root.dragging
      Anim {
        type: Anim.DefaultSpatial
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
      if (root.wavy) {
        waveTimer.stop()
        root.waving = true
      }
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
      root.pulse()
    }
    onCanceled: {
      root.dragging = false
      root.dragMovement = 0
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
      root.pulse()
    }
    onWheel: wheel => {
      const delta = wheel.angleDelta.y > 0 ? root.wheelStep : -root.wheelStep
      root.userSet(root.clamp01(root.shown + delta))
      root.pulse()
    }
  }
}
