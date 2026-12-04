import QtQuick
import Quickshell

Item {
  id: root
  anchors.fill: parent
  visible: root.shown

  property var targetScreen: null
  signal choose(string action)

  readonly property bool clockOpen: ClockState.open && (!ClockState.screen || ClockState.screen === root.targetScreen)
  readonly property bool settingsOpen: SettingsState.open && (!SettingsState.screen || SettingsState.screen === root.targetScreen)
  readonly property bool open: root.clockOpen || root.settingsOpen
  readonly property Item blurItem: card

  property bool shown: false
  property bool handingOver: false
  property int mode: 0

  function syncOpen() {
    if (root.open) {
      slideOut.stop()
      if (!root.shown) {
        if (root.clockOpen) {
          root.mode = 1
          clockContent.x = 0
        } else if (root.settingsOpen) {
          root.mode = 2
          settingsContent.x = 0
        }
        root.shown = true
      } else {
        slideIn.restart()
      }
    } else if (root.shown && !root.handingOver) {
      slideIn.stop()
      slideOut.restart()
    }
  }

  function syncContent() {
    if (root.handingOver)
      return
    if (root.settingsOpen && root.clockOpen) {
      if (SettingsState.enterFromRight)
        root.startHandover()
      else {
        root.mode = 2
        settingsContent.x = 0
      }
    } else if (root.settingsOpen) {
      root.mode = 2
      settingsContent.x = 0
    } else if (root.clockOpen) {
      root.mode = 1
      clockContent.x = 0
    }
  }

  function startHandover() {
    if (root.handingOver)
      return
    SettingsState.enterFromRight = false
    root.handingOver = true
    root.mode = 1
    settingsContent.prepareOpen()
    settingsContent.x = card.width + 8
    clockContent.x = 0
    handoverIn.restart()
    handoverOut.restart()
  }

  Connections {
    target: ClockState
    function onOpenChanged() {
      root.syncOpen()
      root.syncContent()
    }
    function onScreenChanged() { root.syncOpen() }
  }
  Connections {
    target: SettingsState
    function onOpenChanged() {
      if (root.settingsOpen)
        settingsContent.prepareOpen()
      root.syncOpen()
      root.syncContent()
    }
    function onScreenChanged() { root.syncOpen() }
  }

  onShownChanged: {
    if (shown) {
      card.y = -card.height - 8
      slideIn.restart()
    }
  }

  NumberAnimation { id: slideIn; target: card; property: "y"; to: 0; duration: 250; easing.type: Easing.OutCubic }
  NumberAnimation {
    id: slideOut
    target: card
    property: "y"
    to: -card.height - 12
    duration: 250
    easing.type: Easing.InCubic
    onFinished: {
      if (!root.open)
        root.shown = false
    }
  }
  NumberAnimation { id: handoverIn; target: settingsContent; property: "x"; to: 0; duration: 130; easing.type: Easing.OutCubic }
  NumberAnimation {
    id: handoverOut
    target: clockContent
    property: "x"
    to: -card.width
    duration: 130
    easing.type: Easing.OutCubic
    onFinished: {
      ClockState.open = false
      root.handingOver = false
      root.mode = 2
      clockContent.x = 0
      settingsContent.x = 0
      settingsContent.grabFocus()
    }
  }

  MouseArea {
    anchors.fill: parent
    onClicked: mouse => {
      if (mouse.x >= card.x && mouse.x < card.x + card.width && mouse.y >= card.y && mouse.y < card.y + card.height)
        return
      ClockState.close()
      SettingsState.close()
    }
  }

  Rectangle {
    id: card
    width: 700
    height: 424
    y: -height - 8
    anchors.horizontalCenter: parent.horizontalCenter
    color: Theme.bg
    border.color: Theme.outline
    border.width: 1
    clip: true
    visible: root.shown

    ClockMenu {
      id: clockContent
      width: card.width
      height: card.height
      targetScreen: root.targetScreen
      visible: root.shown && (root.mode === 1 || root.handingOver)
      shown: root.shown && (root.mode === 1 || root.handingOver)
    }
    SettingsMenu {
      id: settingsContent
      width: card.width
      height: card.height
      visible: root.shown && (root.mode === 2 || root.handingOver)
      shown: root.shown && (root.mode === 2 || root.handingOver)
      onChoose: action => root.choose(action)
    }
  }
}
