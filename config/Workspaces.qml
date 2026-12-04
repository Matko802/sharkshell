import QtQuick
import Quickshell

Row {
  id: root
  spacing: 4

  readonly property var items: {
    const source = NiriState.workspaces || []
    const list = []
    for (let i = 0; i < source.length; i++) {
      const workspace = source[i]
      if (!workspace)
        continue
      const occupied = workspace.active_window_id !== null && workspace.active_window_id !== undefined
      if (!workspace.is_focused && !occupied && !workspace.is_urgent)
        continue
      list.push({
        index: workspace.idx,
        id: workspace.id,
        active: !!workspace.is_focused,
        occupied: occupied,
        urgent: !!workspace.is_urgent
      })
    }
    list.sort((a, b) => a.index - b.index)
    return list
  }

  Repeater {
    model: root.items
    delegate: Rectangle {
      required property var modelData
      property bool hovered: workspaceMa.containsMouse
      width: 20
      height: 20
      color: modelData.urgent ? Theme.error : (modelData.active ? Theme.outline : (hovered ? Theme.borderStrong : "transparent"))

      Text {
        anchors.centerIn: parent
        text: modelData.index
        color: modelData.urgent || modelData.active ? Theme.bg : (hovered ? Theme.fg : Theme.muted2)
        font.pixelSize: 11
      }

      MouseArea {
        id: workspaceMa
        anchors.fill: parent
        anchors.margins: -4
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onPressed: mouse => {
          if (NiriState.available)
            Quickshell.execDetached(["niri", "msg", "action", "focus-workspace", String(modelData.index)])
        }
      }
    }
  }
}
