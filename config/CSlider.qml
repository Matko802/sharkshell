import QtQuick
import QtQuick.Window

Item {
  id: root

  property real value: 0
  property real wheelStep: 0.04
  property bool wavy: false
  property bool wheelEnabled: true
  property color accentColor: M3.primary
  property color trackColor: M3.secondaryContainer
  signal userSet(real v)

  implicitWidth: 120
  implicitHeight: 30

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
  readonly property real sliderHeight: Math.max(1, root.height > 0 ? root.height : root.implicitHeight)
  readonly property real trackHeight: Pixel.even(root.sliderHeight / 6, root.dpr)
  readonly property real handleWidth: Pixel.even(root.sliderHeight / 9, root.dpr)
  readonly property real handleHeight: Pixel.even(root.sliderHeight / 2, root.dpr)
  readonly property real gap: Pixel.snap(root.sliderHeight / 6, root.dpr)

  readonly property real clamped: isNaN(value) ? 0 : Math.max(0, Math.min(1, value))
  property bool dragging: false
  property real dragValue: 0
  property bool held: false
  property real heldValue: 0
  readonly property real shown: root.dragging ? root.clamp01(root.dragValue)
    : (root.held ? root.heldValue : root.clamped)

  property real visual: root.shown

  onShownChanged: if (!root.dragging) root.pulse()

  onValueChanged: {
    if (root.held && Math.abs(root.clamped - root.heldValue) <= 0.01)
      root.held = false
  }

  Timer {
    id: holdTimer
    interval: 2500
    onTriggered: root.held = false
  }

  readonly property real handleX: Pixel.snap(Math.max(0, Math.min(root.width, root.visual * root.width)) - root.handleWidth / 2, root.dpr)
  readonly property real fill: Math.max(0, root.handleX - root.gap)
  readonly property real remainingX: root.handleX + root.handleWidth + root.gap
  readonly property real remainingOpacity: Math.min(Math.max(0, width - remainingX), 16) / 16

  Behavior on visual {
    enabled: !root.dragging
    NumberAnimation {
      duration: M3.motionExpressiveDefaultSpatial
      easing.type: Easing.BezierSpline
      easing.bezierCurve: M3.expressiveDefaultSpatial
    }
  }

  property real waveAmount: waving ? 1 : 0
  property real wavePhase: 0
  property bool waving: false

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

  Item {
    id: activeTrack

    anchors.verticalCenter: parent.verticalCenter
    width: root.fill
    height: root.trackHeight + root.waveAmount * 8

    Rectangle {
      anchors.fill: parent
      radius: M3.shapeFull
      color: root.accentColor
      visible: root.waveAmount < 0.01

      Behavior on color {
        CAnim {}
      }
    }

    WavyLine {
      anchors.fill: parent
      roundCaps: M3.shapeFull > 0
      lineWidth: root.trackHeight
      amplitude: root.wavy ? root.waveAmount * 2.2 : 0
      frequency: 5
      phase: root.wavePhase
      fullLength: root.width
      color: root.accentColor
      visible: root.waveAmount >= 0.01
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
      color: root.trackColor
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
    color: root.accentColor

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
      root.dragValue = root.clamp01(e.x / Math.max(1, root.width))
      root.held = false
      holdTimer.stop()
      root.dragging = true
      ControlState.sliderDrags++
      root.userSet(root.dragValue)
      if (root.wavy) {
        waveTimer.stop()
        root.waving = true
      }
    }
    onPositionChanged: e => {
      if (!pressed)
        return
      root.dragValue = root.clamp01(e.x / Math.max(1, root.width))
      root.userSet(root.dragValue)
    }
    onReleased: {
      if (Math.abs(root.clamped - root.dragValue) > 0.01) {
        root.heldValue = root.clamp01(root.dragValue)
        root.held = true
        holdTimer.restart()
      } else {
        root.held = false
      }
      root.dragging = false
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
      root.pulse()
    }
    onCanceled: {
      root.dragging = false
      root.held = false
      holdTimer.stop()
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
      root.pulse()
    }
    onWheel: wheel => {
      if (!root.wheelEnabled) {
        wheel.accepted = false
        return
      }
      wheel.accepted = true
      const delta = wheel.angleDelta.y > 0 ? root.wheelStep : -root.wheelStep
      const base = root.held ? root.heldValue : (root.dragging ? root.dragValue : root.clamped)
      const next = root.clamp01(base + delta)
      root.heldValue = next
      root.held = true
      holdTimer.restart()
      root.userSet(next)
      root.pulse()
    }
  }
}
