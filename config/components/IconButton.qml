import QtQuick

ButtonBase {
  id: root

  property string icon
  property int iconSize: M3.iconMedium

  font: M3.fontTitleSmall
  padding: type === IconButton.Text ? M3.paddingExtraSmall / 2 : M3.paddingSmall

  activeColour: type === IconButton.Filled ? M3.primary : M3.secondary
  inactiveColour: {
    if (!isToggle && type === IconButton.Filled)
      return M3.primary
    return type === IconButton.Filled ? M3.surfaceContainer : M3.secondaryContainer
  }
  activeOnColour: type === IconButton.Filled ? M3.primaryOn : type === IconButton.Tonal ? M3.secondaryOn : M3.primary
  inactiveOnColour: {
    if (!isToggle && type === IconButton.Filled)
      return M3.primaryOn
    return type === IconButton.Tonal ? M3.secondaryContainerOn : M3.surfaceVariantOn
  }

  implicitWidth: implicitHeight
  implicitHeight: iconSize + padding * 2

  QIcon {
    x: (parent.width - width) / 2
    y: (parent.height - height) / 2
    name: root.icon
    size: root.iconSize
    color: root.onColour
  }
}
