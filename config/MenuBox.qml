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
    } else {
      clockContent.loading = false
      settingsContent.loading = false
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
    border.width: 0
    clip: true
    visible: root.shown

    Rectangle {
      anchors.fill: parent
      anchors.topMargin: -1
      color: "transparent"
      border.color: Theme.outline
      border.width: 1
      z: 1000
    }

    Item {
      id: clockContent
      width: card.width
      height: card.height
      property bool loading: false
      property var targetScreen: root.targetScreen
      readonly property bool shown: root.shown && (root.mode === 1 || root.handingOver)
      visible: root.shown && (root.mode === 1 || root.handingOver)

      function prepareOpen() {
        loading = true
        if (clockLoader.item && clockLoader.item.prepareOpen)
          clockLoader.item.prepareOpen()
      }

      function grabFocus() {
        loading = true
        if (clockLoader.item)
          clockLoader.item.grabFocus()
      }

      function grabFocusFirst() {
        loading = true
        if (clockLoader.item && clockLoader.item.grabFocusFirst)
          clockLoader.item.grabFocusFirst()
      }

      Loader {
        id: clockLoader
        anchors.fill: parent
        active: clockContent.loading || clockContent.visible
        sourceComponent: Component {
          ClockMenu {
            anchors.fill: parent
            visible: true
            shown: clockContent.shown
            targetScreen: clockContent.targetScreen
          }
        }
        onLoaded: {
          if (item && clockContent.shown)
            item.grabFocus()
        }
      }
    }
    Item {
      id: settingsContent
      width: card.width
      height: card.height
      property bool loading: false
      property bool pendingPrepare: false
      property var targetScreen: root.targetScreen
      readonly property bool shown: root.shown && (root.mode === 2 || root.handingOver)
      visible: root.shown && (root.mode === 2 || root.handingOver)
      signal choose(string action)

      function prepareOpen() {
        loading = true
        pendingPrepare = true
        if (settingsLoader.item) {
          settingsLoader.item.prepareOpen()
          pendingPrepare = false
        }
      }

      function grabFocus() {
        loading = true
        if (settingsLoader.item)
          settingsLoader.item.grabFocus()
      }

      Loader {
        id: settingsLoader
        anchors.fill: parent
        active: settingsContent.loading || settingsContent.visible
        sourceComponent: Component {
          SettingsMenu {
            anchors.fill: parent
            visible: true
            shown: settingsContent.shown
            onChoose: action => root.choose(action)
          }
        }
        onLoaded: {
          if (item && settingsContent.pendingPrepare) {
            item.prepareOpen()
            settingsContent.pendingPrepare = false
          }
          if (item && settingsContent.shown)
            item.grabFocus()
        }
      }
    }
  }
}
