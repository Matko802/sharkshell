import QtQuick
import Quickshell
import QtQuick.Window
import "Pixel.js" as Pixel

IconButton {
  id: root

  property bool bordered: false

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  type: IconButton.Text
  isRound: !bordered
  radiusMorph: false
  padding: 0
  iconSize: Math.max(8, Math.min(width, height) - (bordered ? 6 : 4))
  radius: bordered ? M3.shapeSmall : M3.shapeFull
  defaultRadius: radius
  inactiveOnColour: M3.surfaceOn
  activeOnColour: M3.primaryOn

  border.width: bordered ? Pixel.hairline(root.dpr) : 0
  border.color: M3.outline

  implicitWidth: Pixel.even(18, root.dpr)
  implicitHeight: Pixel.even(18, root.dpr)
}
