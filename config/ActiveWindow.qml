import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Widgets

RowLayout {
  id: root
  spacing: Theme.spacingS

  readonly property var window: NiriState.focusedWindow
  readonly property string appId: window && window.app_id ? String(window.app_id) : ""
  readonly property string appTitle: {
    let title = window && window.title ? String(window.title) : ""
    if (title.length > 40)
      title = title.slice(0, 39) + "…"
    return title
  }

  IconImage {
    id: appIcon
    Layout.preferredWidth: 16
    Layout.preferredHeight: 16
    Layout.alignment: Qt.AlignVCenter
    visible: root.appId !== ""
    implicitSize: 16
    source: {
      if (root.appId === "")
        return ""
      const entry = DesktopEntries.heuristicLookup(root.appId)
      if (entry && entry.icon)
        return Quickshell.iconPath(entry.icon, "application-x-executable")
      return Quickshell.iconPath(root.appId, "application-x-executable")
    }
  }

  Text {
    id: windowLabel
    text: root.appTitle
    color: Theme.fg
    font.pixelSize: 12
    font.family: Theme.fontFamily
    elide: Text.ElideRight
    Layout.maximumWidth: 300
  }
}
