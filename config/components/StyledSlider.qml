pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates
import qs.services

Slider {
  id: root

  property int radius: M3.shapeMedium
  readonly property bool dragging: mouse.pressed

  property color fgColour: M3.primary
  property color bgColour: M3.secondaryContainer

  property real pos: visualPosition
  property real filledWidth

  signal interaction(v: real)

  implicitWidth: 200
  implicitHeight: 12

  contentItem: Item {
    anchors.fill: parent

    Rectangle {
      id: remaining
      anchors.left: handle.right
      anchors.right: parent.right
      anchors.verticalCenter: parent.verticalCenter
      anchors.leftMargin: M3.spacingExtraSmall

      implicitHeight: parent.height * (parent.height <= 12 ? opacity : Math.min(opacity * 2, 1))
      opacity: Math.min(width, 12) / 12

      radius: root.radius
      topLeftRadius: M3.shapeExtraSmall / 2
      bottomLeftRadius: M3.shapeExtraSmall / 2
      color: root.bgColour
    }

    Rectangle {
      anchors.right: parent.right
      anchors.verticalCenter: parent.verticalCenter
      anchors.rightMargin: 4 * remaining.opacity

      implicitWidth: implicitHeight
      implicitHeight: 4 * remaining.opacity
      opacity: remaining.opacity

      radius: M3.shapeFull
      color: root.fgColour
    }

    Rectangle {
      id: handle
      anchors.left: filled.right
      anchors.verticalCenter: parent.verticalCenter
      anchors.leftMargin: M3.spacingExtraSmall

      implicitWidth: 4
      implicitHeight: {
        const t = Math.max(0, Math.min(1, (parent.height - 12) / 16));
        const lerp = (a, b) => a + (b - a) * t;
        return parent.height * (mouse.pressed ? lerp(3.5, 1.5) : lerp(3, 1.2));
      }

      radius: M3.shapeFull
      color: root.fgColour

      Behavior on implicitHeight {
        NumberAnimation {
          duration: M3.motionExpressiveFastSpatial
          easing.type: Easing.BezierSpline
          easing.bezierCurve: M3.expressiveFastSpatial
        }
      }
    }

    Loader {
      id: filled
      anchors.left: parent.left
      anchors.verticalCenter: parent.verticalCenter
      asynchronous: true

      sourceComponent: lineComp
    }

    Component {
      id: lineComp

      Rectangle {
        implicitWidth: root.filledWidth
        implicitHeight: root.height

        radius: root.radius
        topRightRadius: M3.shapeExtraSmall / 2
        bottomRightRadius: M3.shapeExtraSmall / 2
        color: root.fgColour
      }
    }
  }

  Binding {
    id: posBinding
    target: root
    property: "pos"
    value: Math.max(0, Math.min(1, mouse.pressStartPos + mouse.dragMovement))
    when: mouse.pressed
  }

  MouseArea {
    id: mouse

    property real pressStartX
    property real pressStartPos
    property real dragMovement

    anchors.left: parent.left
    anchors.right: parent.right
    anchors.verticalCenter: parent.verticalCenter

    preventStealing: true
    implicitHeight: handle.implicitHeight

    onPressed: e => {
      ControlState.sliderDrags++
      widthBehavior.enabled = false
      pressStartX = e.x
      pressStartPos = root.visualPosition
    }
    onPositionChanged: e => {
      dragMovement = (e.x - pressStartX) / width
      if (root.interactionOnMove)
        root.interaction(posBinding.value)
    }
    onReleased: e => {
      const clickPos = e.x / width
      const finalPos = mouse.dragMovement !== 0 ? posBinding.value : Math.max(0, Math.min(1, clickPos))
      root.interaction(finalPos)
      widthBehavior.enabled = true
      dragMovement = 0
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
    }
    onCanceled: {
      dragMovement = 0
      widthBehavior.enabled = true
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
    }
    onWheel: wheel => {
      const delta = wheel.angleDelta.y > 0 ? 0.05 : -0.05
      root.interaction(Math.max(0, Math.min(1, root.pos + delta)))
    }
  }

  property bool interactionOnMove: true

  Behavior on filledWidth {
    id: widthBehavior
    NumberAnimation {
      duration: M3.motionExpressiveDefaultSpatial
      easing.type: Easing.BezierSpline
      easing.bezierCurve: M3.expressiveDefaultSpatial
    }
  }

  Component.onCompleted: filledWidth = Qt.binding(() => (width - handle.implicitWidth - handle.anchors.leftMargin) * pos)
}
