import QtQuick
import Quickshell
import QtQuick.Shapes
import QtQuick.Window
import "Pixel.js" as Pixel

Item {
  id: root

  property bool checked: false
  signal toggled(bool checked)

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
  readonly property point scenePos: root.mapToItem(null, 0, 0)
  readonly property real snapX: Pixel.snap(scenePos.x, root.dpr) - scenePos.x
  readonly property real snapY: Pixel.snap(scenePos.y, root.dpr) - scenePos.y

  implicitWidth: track.implicitWidth
  implicitHeight: track.implicitHeight

  Rectangle {
    id: track

    x: root.snapX
    y: root.snapY
    implicitWidth: Pixel.even(implicitHeight * 1.7, root.dpr)
    implicitHeight: Pixel.even(M3.bodyMedium + M3.paddingSmall * 2, root.dpr)
    radius: M3.shapeFull
    color: {
      if (!root.enabled)
        return root.checked ? M3.alpha(M3.surfaceOn, 0.12) : M3.alpha(M3.surfaceContainerHighest, 0.38)
      return root.checked ? M3.primary : M3.surfaceContainerHighest
    }

    Behavior on color {
      CAnim {}
    }

    Rectangle {
      id: handle

      readonly property real baseSize: Pixel.even(parent.implicitHeight - M3.paddingExtraSmall, root.dpr)
      readonly property real inset: Pixel.even(M3.paddingExtraSmall / 2, root.dpr)
      readonly property real nonAnimWidth: Pixel.even(mouse.pressed ? baseSize * 1.2 : baseSize, root.dpr)

      radius: M3.shapeFull
      color: {
        if (!root.enabled)
          return root.checked ? M3.surface : M3.alpha(M3.surfaceOn, 0.12)
        return root.checked ? M3.primaryOn : M3.outline
      }

      x: root.checked ? parent.implicitWidth - nonAnimWidth - inset : inset
      implicitWidth: nonAnimWidth
      implicitHeight: baseSize
      anchors.verticalCenter: parent.verticalCenter

      Behavior on color {
        CAnim {}
      }

      Rectangle {
        anchors.fill: parent
        radius: parent.radius
        color: root.checked ? M3.primary : M3.surfaceOn
        opacity: mouse.pressed ? 0.1 : mouse.containsMouse ? 0.08 : 0

        Behavior on opacity {
          Anim {
            type: Anim.DefaultEffects
          }
        }
      }

      Shape {
        id: icon

        property point start1: {
          if (mouse.pressed)
            return Qt.point(width * 0.2, height / 2)
          if (root.checked)
            return Qt.point(width * 0.15, height / 2)
          return Qt.point(width * 0.15, height * 0.15)
        }
        property point end1: {
          if (mouse.pressed) {
            if (root.checked)
              return Qt.point(width * 0.4, height / 2)
            return Qt.point(width * 0.8, height / 2)
          }
          if (root.checked)
            return Qt.point(width * 0.4, height * 0.7)
          return Qt.point(width * 0.85, height * 0.85)
        }
        property point start2: {
          if (mouse.pressed) {
            if (root.checked)
              return Qt.point(width * 0.4, height / 2)
            return Qt.point(width * 0.2, height / 2)
          }
          if (root.checked)
            return Qt.point(width * 0.4, height * 0.7)
          return Qt.point(width * 0.15, height * 0.85)
        }
        property point end2: {
          if (mouse.pressed)
            return Qt.point(width * 0.8, height / 2)
          if (root.checked)
            return Qt.point(width * 0.85, height * 0.2)
          return Qt.point(width * 0.85, height * 0.15)
        }

        anchors.centerIn: parent
        width: height
        height: Pixel.even(parent.implicitHeight - M3.paddingMedium, root.dpr)
        preferredRendererType: Shape.CurveRenderer
        asynchronous: true

        ShapePath {
          strokeWidth: M3.bodyLarge * 0.15
          strokeColor: {
            if (!root.enabled)
              return root.checked ? M3.outline : M3.surfaceContainer
            return root.checked ? M3.primary : M3.surfaceContainerHighest
          }
          fillColor: "transparent"
          capStyle: ShapePath.RoundCap

          startX: icon.start1.x
          startY: icon.start1.y

          PathLine {
            x: icon.end1.x
            y: icon.end1.y
          }
          PathMove {
            x: icon.start2.x
            y: icon.start2.y
          }
          PathLine {
            x: icon.end2.x
            y: icon.end2.y
          }

          Behavior on strokeColor {
            CAnim {}
          }
        }

        Behavior on start1 {
          PropAnim {}
        }
        Behavior on end1 {
          PropAnim {}
        }
        Behavior on start2 {
          PropAnim {}
        }
        Behavior on end2 {
          PropAnim {}
        }
      }

      Behavior on x {
        Anim {
          type: Anim.FastSpatial
        }
      }

      Behavior on implicitWidth {
        Anim {
          type: Anim.FastSpatial
        }
      }
    }
  }

  MouseArea {
    id: mouse

    anchors.fill: parent
    hoverEnabled: true
    cursorShape: Qt.PointingHandCursor
    onClicked: root.toggled(!root.checked)
  }

  component PropAnim: PropertyAnimation {
    duration: M3.motionExpressiveFastSpatial
    easing.type: Easing.BezierSpline
    easing.bezierCurve: M3.expressiveFastSpatial
  }
}
