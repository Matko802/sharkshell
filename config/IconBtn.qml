import QtQuick

IconButton {
  id: root

  property bool bordered: false

  type: IconButton.Text
  isRound: !bordered
  radiusMorph: false
  padding: 0
  iconSize: Math.max(8, Math.min(width, height) - (bordered ? 6 : 4))
  radius: bordered ? M3.shapeSmall : M3.shapeFull
  defaultRadius: radius
  inactiveOnColour: M3.surfaceOn
  activeOnColour: M3.primaryOn

  border.width: bordered ? 1 : 0
  border.color: M3.outline

  implicitWidth: 18
  implicitHeight: 18
}
