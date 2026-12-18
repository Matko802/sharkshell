import QtQuick

ButtonBase {
  id: root

  property alias icon: iconItem.name
  property alias text: labelItem.text
  property alias spacing: row.spacing

  readonly property alias iconLabel: iconItem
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

  implicitWidth: row.implicitWidth + horizontalPadding * 2
  implicitHeight: row.implicitHeight + verticalPadding * 2

  Row {
    id: row

    anchors.centerIn: parent
    spacing: M3.spacingSmall

    QIcon {
      id: iconItem

      anchors.verticalCenter: parent.verticalCenter
      size: root.font.pixelSize + 2
      color: root.onColour
    }

    StyledText {
      id: labelItem

      anchors.verticalCenter: parent.verticalCenter
      color: root.onColour
      font: root.font
    }
  }
}
