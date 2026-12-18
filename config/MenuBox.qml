import QtQuick
import QtQuick.Window
import Quickshell

Item {
  id: root
  anchors.fill: parent
  visible: root.shown

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  property var targetScreen: null
  signal choose(string action)

  readonly property bool clockOpen: ClockState.open && (!ClockState.screen || ClockState.screen === root.targetScreen)
  readonly property bool settingsOpen: SettingsState.open && (!SettingsState.screen || SettingsState.screen === root.targetScreen)
  readonly property bool open: root.clockOpen || root.settingsOpen
  readonly property real settingsHeight: settingsLoader.item && settingsLoader.item.desiredHeight
    ? settingsLoader.item.desiredHeight : 424
  readonly property real cardHeight: root.mode === 2 ? root.settingsHeight : 424
  readonly property Item blurItem: cardBlur

  property bool shown: false
  property bool handingOver: false
  property bool closing: false
  property int mode: 0

  property real offsetScale: (root.shown && !root.closing) ? 0 : 1
  Behavior on offsetScale {
    Anim {}
  }
  onOffsetScaleChanged: {
    if (root.closing && root.offsetScale > 0.999) {
      root.closing = false
      root.shown = false
    }
  }

  function syncOpen() {
    if (root.open) {
      root.closing = false
      if (!root.shown) {
        if (root.clockOpen) {
          root.mode = 1
          clockContent.x = 0
        } else if (root.settingsOpen) {
          root.mode = 2
          settingsContent.x = 0
        }
        root.shown = true
      }
    } else if (root.shown && !root.handingOver) {
      root.closing = true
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
    if (!shown) {
      clockContent.loading = false
      settingsContent.loading = false
    }
  }

  Anim { id: handoverIn; target: settingsContent; property: "x"; to: 0; type: Anim.FastSpatial }
  Anim {
    id: handoverOut
    target: clockContent
    property: "x"
    to: -card.width
    type: Anim.FastSpatial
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
    id: cardBlur
    x: card.x + 1
    y: card.y + 1
    width: Math.max(0, card.width - 2)
    height: Math.max(0, card.height - 2)
    radius: Math.max(0, card.radius - 1)
    color: "transparent"
  }

  Rectangle {
    id: card
    width: Pixel.snap(700, root.dpr)
    height: Pixel.snap(root.cardHeight, root.dpr)
    x: Pixel.snap((root.width - width) / 2, root.dpr)
    y: 10 - (height + 22) * root.offsetScale
    opacity: TransparencyState.transparent ? 1 : 1 - root.offsetScale
    color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
    border.color: M3.borderActive
    border.width: Pixel.hairline(root.dpr)
    radius: M3.shapeExtraLarge
    clip: true
    visible: root.shown
    Behavior on height { Anim { type: Anim.FastEffects } }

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
