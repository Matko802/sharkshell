import QtQuick

Item {
  id: root

  property real value: 0
  signal userSet(real v)

  property color activeColor: M3.primary
  property color inactiveColor: M3.secondaryContainer
  property color handleColor: M3.primary
  property color stateLayerColor: M3.primary

  implicitWidth: 180
  implicitHeight: 40

  readonly property real clamped: Math.max(0, Math.min(1, value))
  property bool dragging: false
  property bool hovered: false
  property real dragValue: 0
  readonly property real shown: dragging ? Math.max(0, Math.min(1, dragValue)) : clamped

  readonly property real trackHeight: 16
  readonly property real trackPad: 10
  readonly property real handleWidth: 4
  readonly property real handleRestHeight: 26
  readonly property real handleDragHeight: 34
  readonly property real handleGap: 4
  readonly property real usable: Math.max(1, width - trackPad * 2 - handleWidth)
  readonly property real center: trackPad + handleWidth / 2 + usable * shown
  readonly property real handleHeight: dragging ? handleDragHeight : (hovered ? handleRestHeight + 4 : handleRestHeight)

  Rectangle {
    id: inactiveTrack
    anchors.verticalCenter: parent.verticalCenter
    x: root.trackPad
    width: Math.max(0, root.width - root.trackPad * 2)
    height: root.trackHeight
    radius: height / 2
    color: root.inactiveColor
    Behavior on color { ColorAnimation { duration: M3.motionShort2 } }
  }

  Rectangle {
    id: activeTrack
    anchors.verticalCenter: parent.verticalCenter
    x: root.trackPad
    width: Math.max(0, root.center - root.trackPad - root.handleWidth / 2 - root.handleGap)
    height: root.trackHeight
    radius: height / 2
    color: root.activeColor
    Behavior on color { ColorAnimation { duration: M3.motionShort2 } }
  }

  Rectangle {
    id: stateLayer
    width: 40
    height: 40
    radius: width / 2
    x: root.center - width / 2
    anchors.verticalCenter: parent.verticalCenter
    color: M3.overlay(root.stateLayerColor, root.dragging ? 0.16 : 0.10)
    opacity: root.hovered || root.dragging ? 1 : 0

    Behavior on opacity { NumberAnimation { duration: M3.motionShort2; easing.type: Easing.OutCubic } }
  }

  Rectangle {
    id: handle
    anchors.verticalCenter: parent.verticalCenter
    x: root.center - width / 2
    width: root.handleWidth
    height: root.handleHeight
    radius: width / 2
    color: root.handleColor

    Behavior on height { NumberAnimation { duration: M3.motionShort2; easing.type: Easing.OutCubic } }
    Behavior on color { ColorAnimation { duration: M3.motionShort2 } }
  }

  MouseArea {
    id: mouse
    anchors.fill: parent
    hoverEnabled: true
    cursorShape: Qt.PointingHandCursor
    preventStealing: true

    function apply(mouseX) {
      const v = Math.max(0, Math.min(1, (mouseX - root.trackPad - root.handleWidth / 2) / root.usable))
      root.dragValue = v
      root.userSet(v)
    }

    onEntered: root.hovered = true
    onExited: root.hovered = false
    onPressed: mouse => {
      root.dragging = true
      ControlState.sliderDrags++
      mouse.accepted = true
      apply(mouse.x)
    }
    onPositionChanged: mouse => {
      if (pressed)
        apply(mouse.x)
    }
    onReleased: {
      root.dragging = false
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
    }
    onCanceled: {
      root.dragging = false
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
    }
    onWheel: wheel => {
      const v = Math.max(0, Math.min(1, root.shown + (wheel.angleDelta.y > 0 ? 0.04 : -0.04)))
      root.userSet(v)
    }
  }
}
