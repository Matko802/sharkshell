import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Quickshell.Services.Polkit
import qs.components
import qs.modules
import qs.services
import qs.utils

ShellRoot {
  id: root
  property bool barEnabled: true
  property bool lockBlurEnabled: true
  property bool lockLoaded: false
  readonly property var activeTop: ToplevelManager.activeToplevel
  readonly property bool fsActive: root.activeTop != null && root.activeTop.fullscreen
  readonly property bool barShown: barEnabled && (!root.fsActive
    || launcher.open || Daemon.controlOpen || Daemon.clockOpen || Daemon.settingsOpen
    || emojiPicker.open || clipboard.open)

  function screenName(s) {
    if (!s)
      return ""
    if (typeof s === "string")
      return s
    return s.name !== undefined ? String(s.name) : ""
  }

  function sendBarUi() {
    Daemon.send({
      op: "ui.bar",
      bar_enabled: root.barEnabled,
      bar_shown: root.barShown
    })
  }

  onBarEnabledChanged: root.sendBarUi()
  onBarShownChanged: root.sendBarUi()

  Connections {
    target: root
    function onFsActiveChanged() {
      Daemon.setIdleFullscreenActive(root.fsActive)
    }
  }

  Connections {
    target: Daemon
    function onLockedChanged() {
      Daemon.notifSetDnd(Daemon.locked)
    }
    function onMessage(msg) {
      if (!msg || msg.type !== "ipc")
        return
      const target = String(msg.target || "")
      const action = String(msg.action || "")
      const args = Array.isArray(msg.args) ? msg.args : []
      if (target === "bar") {
        if (action === "toggle")
          root.barEnabled = !root.barEnabled
        else if (action === "show")
          root.barEnabled = true
        else if (action === "hide")
          root.barEnabled = false
      } else if (target === "lock") {
        if (action === "toggleBlur")
          root.lockBlurEnabled = !root.lockBlurEnabled
        else if (action === "setBlur")
          root.lockBlurEnabled = !!args[0]
      } else if (target === "launcher") {
        if (action === "toggle")
          launcher.toggle()
        else if (action === "close")
          launcher.forceClose()
      } else if (target === "emoji") {
        if (action === "toggle")
          emojiPicker.toggle()
        else if (action === "close")
          emojiPicker.forceClose()
        else if (action === "update")
          emojiPicker.updateData()
      } else if (target === "clipboard") {
        if (action === "toggle")
          clipboard.toggle()
        else if (action === "close")
          clipboard.forceClose()
      } else if (target === "wallpaper") {
        if (action === "toggle")
          wallpaperPicker.toggle()
        else if (action === "close")
          wallpaperPicker.forceClose()
        else if (action === "openDesktop") {
          if (wallpaperPicker.opened)
            wallpaperPicker.switchTab(0)
          else
            wallpaperPicker.openPickerWithTab(0)
        } else if (action === "openLock") {
          if (wallpaperPicker.opened)
            wallpaperPicker.switchTab(1)
          else
            wallpaperPicker.openPickerWithTab(1)
        }
      } else if (target === "avatar") {
        if (action === "toggle")
          avatarPicker.toggle()
        else if (action === "open")
          avatarPicker.open()
        else if (action === "close")
          avatarPicker.forceClose()
      } else if (target === "colorpicker") {
        if (action === "toggle")
          colorPicker.toggle()
        else if (action === "close")
          colorPicker.cancel()
      }
    }
  }

  Connections {
    target: launcher
    function onOpenChanged() { root.sendBarUi() }
  }

  Connections {
    target: emojiPicker
    function onOpenChanged() { root.sendBarUi() }
  }

  Connections {
    target: clipboard
    function onOpenChanged() { root.sendBarUi() }
  }

  Variants {
    model: Quickshell.screens
    delegate: Component {
      Wallpaper {
        required property var modelData
        screen: modelData
      }
    }
  }
  Variants {
    model: Quickshell.screens
    delegate: Component {
      Loader {
        id: backdropLoader
        required property var modelData
        active: (launcher.open || launcher.closePending)
          || (emojiPicker.open || emojiPicker.closePending)
          || (clipboard.open || clipboard.closePending)
          || (wallpaperPicker.opened || wallpaperPicker.closePending)
          || (avatarPicker.opened || avatarPicker.closePending)

        sourceComponent: Component {
          PanelWindow {
            screen: backdropLoader.modelData
            anchors.top: true
            anchors.bottom: true
            anchors.left: true
            anchors.right: true
            exclusionMode: ExclusionMode.Ignore
            color: "transparent"
            WlrLayershell.namespace: "quickshell-backdrop"
            WlrLayershell.layer: WlrLayer.Top
            WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
            visible: backdropLoader.active

            MouseArea {
              anchors.fill: parent
              onClicked: {
                launcher.requestClose()
                emojiPicker.requestClose()
                clipboard.requestClose()
                Daemon.requestClosePower()
                wallpaperPicker.requestClose()
                avatarPicker.requestClose()
                Daemon.closeControl()
                Daemon.closeClock()
                Daemon.closeSettings()
              }
            }
          }
        }
      }
    }
  }
  Launcher {
    id: launcher
    onOpenChanged: if (open) { emojiPicker.requestClose(); clipboard.requestClose() }
  }
  EmojiPicker {
    id: emojiPicker
    onOpenChanged: if (open) { launcher.requestClose(); clipboard.requestClose() }
  }
  Clipboard {
    id: clipboard
    onOpenChanged: if (open) { launcher.requestClose(); emojiPicker.requestClose() }
  }
  WallpaperPicker {
    id: wallpaperPicker
  }
  AvatarPicker {
    id: avatarPicker
  }
  ColorPicker {
    id: colorPicker
    onPreparing: {
      launcher.forceClose()
      emojiPicker.forceClose()
      clipboard.forceClose()
      Daemon.forceClosePower()
      wallpaperPicker.forceClose()
      avatarPicker.forceClose()
      Daemon.closeControl()
      Daemon.closeClock()
      Daemon.closeSettings()
    }
  }
  PowerMenu {
  }
  Polkit {}
  Variants {
    model: Quickshell.screens
    delegate: Component {
      Loader {
        id: wakeGuardLoader
        required property var modelData
        active: Daemon.idleWakeGuard && !Daemon.locked

        sourceComponent: Component {
          PanelWindow {
            id: wakeGuard
            screen: wakeGuardLoader.modelData
            anchors.top: true
            anchors.bottom: true
            anchors.left: true
            anchors.right: true
            exclusionMode: ExclusionMode.Ignore
            color: "transparent"
            WlrLayershell.namespace: "quickshell-wake-guard"
            WlrLayershell.layer: WlrLayer.Overlay
            WlrLayershell.keyboardFocus: wakeGuard.visible ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
            visible: wakeGuardLoader.active
            mask: Region { item: wakeInput }

            Component.onCompleted: if (visible) wakeFocus.restart()
            onVisibleChanged: if (visible) wakeFocus.restart()

            Timer {
              id: wakeFocus
              interval: 20
              onTriggered: if (wakeGuard.visible) wakeInput.forceActiveFocus()
            }

            Item {
              id: wakeInput
              anchors.fill: parent
              focus: true

              Keys.onPressed: function(event) {
                event.accepted = true
                Daemon.wake()
              }

              Keys.onReleased: function(event) {
                event.accepted = true
                Daemon.wakeRelease()
              }

              MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.AllButtons
                hoverEnabled: false
                onPressed: function(mouse) {
                  mouse.accepted = true
                  Daemon.wake()
                }
                onReleased: function(mouse) {
                  mouse.accepted = true
                  Daemon.wakeRelease()
                }
                onWheel: function(wheel) {
                  wheel.accepted = true
                  Daemon.wake()
                }
              }
            }
          }
        }
      }
    }
  }
  function syncLockLoaded() {
    if (Daemon.locked) {
      lockUnloadTimer.stop()
      root.lockLoaded = true
    } else if (root.lockLoaded) {
      lockUnloadTimer.restart()
    }
  }

  Timer {
    id: lockUnloadTimer
    interval: 1500
    onTriggered: {
      if (!Daemon.locked)
        root.lockLoaded = false
    }
  }

  Connections {
    target: Daemon
    function onLockedChanged() { root.syncLockLoaded() }
  }

  Component.onCompleted: {
    root.syncLockLoaded()
    root.sendBarUi()
    Daemon.notifSetDnd(Daemon.locked)
  }

  Loader {
    id: lockLoader
    active: root.lockLoaded
    sourceComponent: Component {
      Lock {
        blurEnabled: root.lockBlurEnabled
      }
    }
  }

  component PowerMenu: Scope {
    id: root

    property bool keepLoaded: false

    Connections {
      target: Daemon
      function onPowerOpenChanged() {
        if (Daemon.powerOpen)
          root.keepLoaded = true
      }
      function onPowerClosePendingChanged() {
        if (!Daemon.powerClosePending && !Daemon.powerOpen && powerLoader.item)
          powerLoader.item.releaseIfClosed()
      }
    }

    Component.onCompleted: {
      if (Daemon.powerOpen)
        root.keepLoaded = true
    }

    Loader {
      id: powerLoader
      active: root.keepLoaded
      onLoaded: if (item && Daemon.powerOpen) item.focusPower()
      sourceComponent: Component {
        PanelWindow {
          id: powerWindow
          property bool appearReady: false
          function focusPower() { if (Daemon.powerOpen) panel.forceActiveFocus() }
          function releaseIfClosed() {
            if (!Daemon.powerOpen && !Daemon.powerClosePending && panel.offsetScale >= 0.999)
              root.keepLoaded = false
          }
          Component.onCompleted: {
            if (visible && Daemon.powerOpen)
              panel.forceActiveFocus()
            Qt.callLater(function() {
              powerWindow.appearReady = true
              Qt.callLater(powerWindow.releaseIfClosed)
            })
          }
          anchors.top: true
          anchors.bottom: true
          anchors.left: true
          anchors.right: true
          exclusionMode: ExclusionMode.Ignore
          color: "transparent"
          WlrLayershell.namespace: "quickshell-modal"
          BackgroundEffect.blurRegion: Region {
            item: Daemon.transparent ? powerBlur : null
            radius: powerBlur.radius
          }
          WlrLayershell.layer: WlrLayer.Overlay
          WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
          visible: (Daemon.powerOpen || Daemon.powerClosePending || panel.offsetScale < 0.999) && !Daemon.locked

          onVisibleChanged: {
            if (visible && Daemon.powerOpen)
              panel.forceActiveFocus()
          }

      MouseArea {
        anchors.fill: parent
        onClicked: Daemon.requestClosePower()
      }

      Rectangle {
        id: powerBlur
        x: panel.x + 1
        y: panel.y + 1
        width: Math.max(0, panel.width - 2)
        height: Math.max(0, panel.height - 2)
        radius: Math.max(0, tiles.radius - 1)
        color: "transparent"
      }

      Item {
        id: panel
        readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
        property real offsetScale: Daemon.powerOpen && powerWindow.appearReady ? 0 : 1
        width: tiles.width
        height: tiles.height
        x: Pixel.snap((parent.width - width) / 2, panel.dpr)
        y: Pixel.snap(Theme.barHeight + 10, panel.dpr) - (height + Theme.barHeight + 22) * offsetScale
        opacity: Daemon.transparent ? 1 : 1 - offsetScale
        focus: true
        Behavior on offsetScale { Anim {} }

        onOffsetScaleChanged: {
          if (offsetScale >= 0.999 && !Daemon.powerOpen && !Daemon.powerClosePending) {
            Qt.callLater(function() {
              if (panel.offsetScale >= 0.999)
                powerWindow.releaseIfClosed()
            })
          }
        }

        Keys.priority: Keys.BeforeItem
        Keys.onPressed: function(event) {
          if (event.key === Qt.Key_Escape) {
            Daemon.requestClosePower()
            event.accepted = true
          } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            tiles.activate(tiles.selIdx)
            event.accepted = true
          } else if (event.key === Qt.Key_Up || event.key === Qt.Key_Left) {
            tiles.move(-1)
            event.accepted = true
          } else if (event.key === Qt.Key_Down || event.key === Qt.Key_Right) {
            tiles.move(1)
            event.accepted = true
          } else if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_N) {
            tiles.move(1)
            event.accepted = true
          } else if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_P) {
            tiles.move(-1)
            event.accepted = true
          }
        }

        MouseArea { anchors.fill: parent }

        PowerMenuTiles {
          id: tiles
          anchors.centerIn: parent
          open: Daemon.powerOpen
        }
      }
    }
      }
    }
  }

  component Wallpaper: PanelWindow {
    id: window

    readonly property bool wallpaperPaused: {
      if (Daemon.idleGaming || Daemon.locked || Daemon.overviewOpen)
        return true
      const mode = Daemon.wallpaperPauseMode
      if (mode === "fullscreen")
        return root.fsActive
      if (mode === "window")
        return root.activeTop !== null
      return false
    }
    readonly property bool liquidCover: Daemon.visualizerFollowMusic && Daemon.themeCoverPath !== ""
    readonly property bool liquidReady: liquidLoader.item ? liquidLoader.item.ready : false

    anchors.top: true
    anchors.bottom: true
    anchors.left: true
    anchors.right: true
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.namespace: "quickshell-wallpaper"
    WlrLayershell.layer: WlrLayer.Bottom

    Item {
      id: bg

      anchors.fill: parent
      clip: true

      Loader {
        id: liquidLoader

        anchors.fill: parent
        active: window.liquidCover
        visible: window.liquidCover
        sourceComponent: Component {
          LiquidBackground {
            anchors.fill: parent
            filePath: window.liquidCover ? Daemon.themeCoverPath : ""
            sourceRatio: Daemon.themeCoverRatio
            backgroundColor: M3.surface
            paused: window.wallpaperPaused
            playing: Daemon.mediaPlaying
          }
        }
      }
    }

    Desktop {
      anchors.fill: parent
    }
  }

  component Polkit: Scope {
    id: root

    readonly property var flow: agent.flow

    PolkitAgent {
      id: agent
    }

    function focusPassword() {
      if (dialogLoader.item)
        dialogLoader.item.focusPassword()
    }

    Connections {
      target: agent
      function onFlowChanged() {
        root.focusPassword()
      }
    }

    Connections {
      target: root.flow
      function onIsResponseRequiredChanged() {
        if (root.flow && root.flow.isResponseRequired)
          root.focusPassword()
      }
      function onSelectedIdentityChanged() {
        root.focusPassword()
      }
      function onAuthenticationFailed() {
        root.focusPassword()
      }
    }

    Loader {
      id: dialogLoader
      active: root.flow !== null && !Daemon.locked
      onLoaded: if (item && item.visible) item.focusPassword()
      sourceComponent: Component {
        PanelWindow {
          id: dialogWindow

          function submit() {
            if (!root.flow || !root.flow.isResponseRequired)
              return
            root.flow.submit(password.text)
            password.text = ""
          }

          function cancel() {
            if (root.flow)
              root.flow.cancelAuthenticationRequest()
          }

          function focusPassword() {
            password.text = ""
            if (!root.flow || !root.flow.isResponseRequired)
              return
            Qt.callLater(function() {
              if (dialogWindow.visible && root.flow && root.flow.isResponseRequired)
                password.forceActiveFocus()
            })
          }

          anchors.top: true
          anchors.bottom: true
          anchors.left: true
          anchors.right: true
          exclusionMode: ExclusionMode.Ignore
          color: "transparent"
          WlrLayershell.namespace: "quickshell-polkit"
          BackgroundEffect.blurRegion: Region {
            item: Daemon.transparent && dialogWindow.visible ? polkitBlur : null
            radius: polkitBlur.radius
          }
          WlrLayershell.layer: WlrLayer.Overlay
          WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
          visible: root.flow !== null && !Daemon.locked

          onVisibleChanged: {
            if (visible)
              focusPassword()
          }

          MouseArea {
            anchors.fill: parent
          }

          Rectangle {
            id: card

            readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

            x: Pixel.snap((parent.width - width) / 2, card.dpr)
            y: Pixel.snap((parent.height - height) / 2, card.dpr)
            width: Pixel.snap(380, card.dpr)
            height: Pixel.snap(column.implicitHeight + 32, card.dpr)
            color: M3.overlay(M3.surfaceContainer, Theme.surfaceAlpha)
            border.color: M3.borderActive
            border.width: Pixel.hairline(card.dpr)
            radius: M3.shapeExtraLarge
            focus: true

            Rectangle {
              id: polkitBlur
              anchors.fill: parent
              anchors.margins: 1
              color: "transparent"
              radius: Math.max(0, card.radius - 1)
            }

            Keys.onEscapePressed: dialogWindow.cancel()

            MouseArea {
              anchors.fill: parent
            }

            ColumnLayout {
              id: column

              anchors.left: parent.left
              anchors.right: parent.right
              anchors.top: parent.top
              anchors.leftMargin: 16
              anchors.rightMargin: 16
              anchors.topMargin: 16
              spacing: 10

              RowLayout {
                Layout.fillWidth: true
                spacing: 10

                Item {
                  Layout.preferredWidth: 22
                  Layout.preferredHeight: 22
                  Layout.alignment: Qt.AlignVCenter

                  QIcon {
                    x: (parent.width - width) / 2
                    y: (parent.height - height) / 2
                    name: "lock"
                    size: 22
                    color: M3.surfaceOn
                  }
                }

                Text {
                  Layout.fillWidth: true
                  text: "Authentication Required"
                  color: M3.surfaceOn
                  font.family: Theme.fontFamily
                  font.pixelSize: 13
                  font.letterSpacing: 1
                }
              }

              Text {
                Layout.fillWidth: true
                text: root.flow?.message ?? ""
                color: M3.surfaceOn
                font.family: Theme.fontFamily
                font.pixelSize: 12
                wrapMode: Text.Wrap
              }

              Text {
                Layout.fillWidth: true
                visible: text.length > 0
                text: root.flow?.supplementaryMessage ?? ""
                color: (root.flow?.supplementaryIsError ?? false) ? M3.error : M3.surfaceVariantOn
                font.family: Theme.fontFamily
                font.pixelSize: 11
                wrapMode: Text.Wrap
              }

              RowLayout {
                Layout.fillWidth: true
                visible: (root.flow?.identities.length ?? 0) > 1
                spacing: 6

                Repeater {
                  model: root.flow ? root.flow.identities : []

                  delegate: TextButton {
                    required property var modelData

                    text: modelData.displayName
                    type: root.flow && root.flow.selectedIdentity === modelData ? TextButton.Filled : TextButton.Text
                    onClicked: {
                      if (root.flow)
                        root.flow.selectedIdentity = modelData
                    }
                  }
                }
              }

              Rectangle {

                Layout.fillWidth: true
                Layout.preferredHeight: 32
                visible: root.flow?.isResponseRequired ?? false
                color: M3.surfaceContainerHighest
                border.color: password.activeFocus ? M3.primary : M3.outline
                border.width: Pixel.snap(password.activeFocus ? 2 : 1, Window.window ? Window.window.devicePixelRatio : 1)
                radius: M3.shapeSmall

                TextInput {
                  id: password

                  anchors.fill: parent
                  anchors.leftMargin: 8
                  anchors.rightMargin: 8
                  verticalAlignment: TextInput.AlignVCenter
                  color: M3.surfaceOn
                  font.family: Theme.fontFamily
                  font.pixelSize: 13
                  echoMode: (root.flow?.responseVisible ?? false) ? TextInput.Normal : TextInput.Password
                  selectionColor: M3.alpha(M3.primary, 0.4)
                  selectedTextColor: M3.primaryOn
                  clip: true

                  onAccepted: dialogWindow.submit()

                  Keys.onEscapePressed: dialogWindow.cancel()
                }

                Text {
                  anchors.left: parent.left
                  anchors.leftMargin: 8
                  anchors.verticalCenter: parent.verticalCenter
                  visible: password.text.length === 0
                  text: root.flow?.inputPrompt ?? ""
                  color: M3.surfaceVariantOn
                  font.family: Theme.fontFamily
                  font.pixelSize: 12
                }
              }

              RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Item { Layout.fillWidth: true }

                TextButton {
                  text: "Cancel"
                  type: TextButton.Text
                  onClicked: dialogWindow.cancel()
                }

                TextButton {
                  text: "Authenticate"
                  type: TextButton.Filled
                  disabled: !(root.flow?.isResponseRequired ?? false)
                  onClicked: dialogWindow.submit()
                }
              }
            }
          }
        }
      }
    }
  }
}
