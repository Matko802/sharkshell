import QtQuick
import QtQuick.Window

Rectangle {
  id: root

  property bool checked: false
  signal toggled(bool checked)

  readonly property real dpr: {
    const w = Window.window
    if (w && w.devicePixelRatio > 0) return w.devicePixelRatio
    return Screen.devicePixelRatio > 0 ? Screen.devicePixelRatio : 1
  }
  readonly property int insetPx: Math.max(1, Math.round(2 * dpr))
  readonly property int knobPx: Math.max(2, Math.round(root.height * dpr) - 2 * insetPx)

  implicitWidth: 32
  implicitHeight: 16
  color: checked ? Theme.fg : Theme.bg

  Behavior on color {
    ColorAnimation {
      duration: 120
    }
  }

  Rectangle {
    width: root.knobPx / root.dpr
    height: root.knobPx / root.dpr
    x: (root.checked ? Math.round(root.width * root.dpr) - root.knobPx - root.insetPx : root.insetPx) / root.dpr
    y: root.insetPx / root.dpr
    color: root.checked ? Theme.bg : Theme.fg

    Behavior on x {
      NumberAnimation {
        duration: 120
      }
    }
  }

  MouseArea {
    anchors.fill: parent
    cursorShape: Qt.PointingHandCursor
    onClicked: root.toggled(!root.checked)
  }
}
