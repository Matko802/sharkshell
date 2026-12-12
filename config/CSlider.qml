import QtQuick
import QtQuick.Window

Item {
  id: root

  property real value: 0
  property real wheelStep: 0.04
  property bool wavy: false
  signal userSet(real v)

  implicitWidth: 120
  implicitHeight: 30

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
  readonly property real trackHeight: Pixel.even(6, root.dpr)
  readonly property real handleWidth: Pixel.even(4, root.dpr)
  readonly property real gap: Pixel.even(2, root.dpr)
  readonly property real travel: Math.max(0, width - root.handleWidth)

  readonly property real clamped: Math.max(0, Math.min(1, value))
  property bool dragging: false
  property real dragValue: 0
  readonly property real shown: dragging ? root.clamp01(dragValue) : root.clamped
  readonly property real handleHeight: dragging ? Pixel.even(20, root.dpr) : Pixel.even(14, root.dpr)

  onShownChanged: if (!root.dragging) root.pulse()

  readonly property real handleX: Pixel.snap(root.travel * root.shown, root.dpr)
  readonly property real fill: Math.max(0, root.handleX - root.gap)
  readonly property real remainingX: root.handleX + root.handleWidth + root.gap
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

  Item {
    id: inactiveClip

    anchors.verticalCenter: parent.verticalCenter
    x: root.remainingX
    width: Math.max(0, root.width - x)
    height: root.trackHeight

    clip: true

    Rectangle {
      id: inactiveTrack

      x: 0
      width: Math.max(0, root.width - root.remainingX)
      height: root.trackHeight
      radius: M3.shapeFull
      color: M3.secondaryContainer
      opacity: root.remainingOpacity

      Behavior on color {
        CAnim {}
      }
    }
  }

  Rectangle {
    id: handle

    anchors.verticalCenter: parent.verticalCenter
    x: root.handleX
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

    Behavior on height {
      SpringAnimation {
        spring: 6
        damping: 0.3
        mass: 1
        epsilon: 0.01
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
      root.pressStartPos = root.shown
      root.dragMovement = 0
      root.dragValue = root.shown
      if (root.wavy) {
        waveTimer.stop()
        root.waving = true
      }
    }
    onPositionChanged: e => {
      if (!pressed)
        return
      root.dragMovement = (e.x - root.pressStartX) / Math.max(1, root.travel)
      root.dragValue = root.clamp01(root.pressStartPos + root.dragMovement)
      root.userSet(root.dragValue)
    }
    onReleased: e => {
      const finalPos = root.dragMovement !== 0 ? root.clamp01(root.pressStartPos + root.dragMovement) : root.clamp01((e.x - root.handleWidth / 2) / Math.max(1, root.travel))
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
      wheel.accepted = true
      const delta = wheel.angleDelta.y > 0 ? root.wheelStep : -root.wheelStep
      root.userSet(root.clamp01(root.shown + delta))
      root.pulse()
    }
  }
}
