import QtQuick
import QtQuick.Shapes
import QtQuick.Templates
import QtQuick.Window
import qs.utils

Switch {
  id: root

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  implicitWidth: implicitIndicatorWidth
  implicitHeight: implicitIndicatorHeight

  indicator: StyledRect {
    radius: M3.shapeFull
    color: {
      if (!root.enabled)
        return root.checked ? M3.alpha(M3.surfaceOn, 0.12) : M3.alpha(M3.surfaceContainerHighest, 0.38)
      return root.checked ? M3.primary : M3.surfaceContainerHighest
    }

    implicitWidth: Pixel.even(implicitHeight * 1.7, root.dpr)
    implicitHeight: Pixel.even(M3.bodyMedium + M3.paddingSmall * 2, root.dpr)

    StyledRect {
      readonly property real nonAnimWidth: root.pressed ? implicitHeight * 1.2 : implicitHeight

      radius: M3.shapeFull
      color: {
        if (!root.enabled)
          return root.checked ? M3.surface : M3.alpha(M3.surfaceOn, 0.12)
        return root.checked ? M3.primaryOn : M3.outline
      }

      x: Pixel.snap(root.checked ? parent.implicitWidth - implicitWidth - M3.paddingExtraSmall / 2 : M3.paddingExtraSmall / 2, root.dpr)
      implicitWidth: Pixel.even(nonAnimWidth, root.dpr)
      implicitHeight: Pixel.even(parent.implicitHeight - M3.paddingExtraSmall, root.dpr)
      y: Pixel.snap((parent.height - implicitHeight) / 2, root.dpr)

      StyledRect {
        anchors.fill: parent
        radius: parent.radius

        color: root.checked ? M3.primary : M3.surfaceOn
        opacity: root.pressed ? 0.1 : root.hovered ? 0.08 : 0

        Behavior on opacity {
          Anim {
            type: Anim.DefaultEffects
          }
        }
      }

      Shape {
        id: icon

        property point start1: {
          if (root.pressed)
            return Qt.point(width * 0.2, height / 2)
          if (root.checked)
            return Qt.point(width * 0.15, height / 2)
          return Qt.point(width * 0.15, height * 0.15)
        }
        property point end1: {
          if (root.pressed) {
            if (root.checked)
              return Qt.point(width * 0.4, height / 2)
            return Qt.point(width * 0.8, height / 2)
          }
          if (root.checked)
            return Qt.point(width * 0.4, height * 0.7)
          return Qt.point(width * 0.85, height * 0.85)
        }
        property point start2: {
          if (root.pressed) {
            if (root.checked)
              return Qt.point(width * 0.4, height / 2)
            return Qt.point(width * 0.2, height / 2)
          }
          if (root.checked)
            return Qt.point(width * 0.4, height * 0.7)
          return Qt.point(width * 0.15, height * 0.85)
        }
        property point end2: {
          if (root.pressed)
            return Qt.point(width * 0.8, height / 2)
          if (root.checked)
            return Qt.point(width * 0.85, height * 0.2)
          return Qt.point(width * 0.85, height * 0.15)
        }

        anchors.centerIn: parent
        width: height
        height: parent.implicitHeight - M3.paddingMedium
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
          capStyle: M3.shapeFull === 0 ? ShapePath.SquareCap : ShapePath.RoundCap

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
    anchors.fill: parent
    cursorShape: Qt.PointingHandCursor
    enabled: false
  }

  component PropAnim: PropertyAnimation {
    duration: M3.motionExpressiveFastSpatial
    easing.type: Easing.BezierSpline
    easing.bezierCurve: M3.expressiveFastSpatial
  }
}
