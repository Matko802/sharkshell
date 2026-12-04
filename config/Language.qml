import QtQuick
import Quickshell

Text {
  id: langLabel
  color: Theme.fg
  font.pixelSize: 12

  readonly property var layouts: NiriState.keyboardLayouts
  readonly property var layoutNames: layouts && layouts.names ? layouts.names : []
  readonly property int currentIndex: layouts && layouts.current_idx !== undefined ? layouts.current_idx : 0

  text: {
    const names = langLabel.layoutNames
    const current = String(names[langLabel.currentIndex] || "").toLowerCase()
    if (current.startsWith("slovak"))
      return "sk"
    if (current.startsWith("english"))
      return "us"
    if (current !== "")
      return current.split(/[\s(]/)[0] || "?"
    return "?"
  }
}
