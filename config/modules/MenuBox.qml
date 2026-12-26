import QtQuick
import QtQuick.Window
import qs.components
import qs.services
import qs.utils

Item {
  id: root
  anchors.fill: parent
  visible: root.shown

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  property var targetScreen: null

  readonly property bool clockOpen: Daemon.clockOpen && (!Daemon.clockScreen || Daemon.clockScreen === Daemon.screenKey(root.targetScreen))
  readonly property bool open: root.clockOpen
  readonly property Item blurItem: cardBlur

  property bool shown: false
  property bool closing: false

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
      if (!root.shown)
        root.shown = true
    } else if (root.shown) {
      root.closing = true
    }
  }

  Connections {
    target: Daemon
    function onClockOpenChanged() { root.syncOpen() }
    function onClockScreenChanged() { root.syncOpen() }
  }

  onShownChanged: {
    if (!shown)
      clockContent.loading = false
  }

  MouseArea {
    anchors.fill: parent
    onClicked: mouse => {
      if (mouse.x >= card.x && mouse.x < card.x + card.width && mouse.y >= card.y && mouse.y < card.y + card.height)
        return
      Daemon.closeClock()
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
    height: Pixel.snap(424, root.dpr)
    x: Pixel.snap((root.width - width) / 2, root.dpr)
    y: 10 - (height + 22) * root.offsetScale
    opacity: Daemon.transparent ? 1 : 1 - root.offsetScale
    color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
    border.color: M3.borderActive
    border.width: Pixel.hairline(root.dpr)
    radius: M3.shapeExtraLarge
    clip: true
    visible: root.shown

    Item {
      id: clockContent
      width: card.width
      height: card.height
      property bool loading: false
      property var targetScreen: root.targetScreen
      readonly property bool shown: root.shown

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
  }
}
