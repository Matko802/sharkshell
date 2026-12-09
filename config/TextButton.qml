import QtQuick

ButtonBase {
  id: root

  property alias text: labelItem.text
  readonly property alias label: labelItem

  font: M3.fontLabelLarge
  horizontalPadding: M3.paddingMedium
  verticalPadding: M3.paddingSmall

  activeColour: type === TextButton.Filled ? M3.primary : M3.secondary
  inactiveColour: {
    if (!isToggle && type === TextButton.Filled)
      return M3.primary
    return type === TextButton.Filled ? M3.surfaceContainer : M3.secondaryContainer
  }
  activeOnColour: {
    if (type === TextButton.Text)
      return M3.primary
    return type === TextButton.Filled ? M3.primaryOn : M3.secondaryOn
  }
  inactiveOnColour: {
    if (!isToggle && type === TextButton.Filled)
      return M3.primaryOn
    if (type === TextButton.Text)
      return M3.primary
    return type === TextButton.Filled ? M3.surfaceOn : M3.secondaryContainerOn
  }

  implicitWidth: labelItem.implicitWidth + horizontalPadding * 2
  implicitHeight: labelItem.implicitHeight + verticalPadding * 2

  StyledText {
    id: labelItem

    anchors.centerIn: parent
    color: root.onColour
    font: root.font
  }
}
