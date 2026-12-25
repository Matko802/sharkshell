import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import QtQuick.Effects
import Quickshell.Services.Polkit
import qs.components
import qs.daemons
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
    || launcher.open || ControlState.open || ClockState.open || SettingsState.open
    || emojiPicker.open || clipboard.open)
  readonly property bool nativeBar: Quickshell.env("SHARKSHELL_NATIVE_BAR") === "1"

  function screenName(s) {
    return s && s.name !== undefined ? String(s.name) : ""
  }

  function sendBarUi() {
    Daemon.send({
      op: "ui.bar",
      bar_enabled: root.barEnabled,
      bar_shown: root.barShown,
      overview: OverviewState.open,
      clock_open: ClockState.open,
      clock_tab: ClockState.tab,
      clock_screen: root.screenName(ClockState.screen),
      control_open: ControlState.open,
      control_screen: root.screenName(ControlState.screen),
      settings_open: SettingsState.open,
      settings_screen: root.screenName(SettingsState.screen),
      menu_open: ClockState.open || SettingsState.open
    })
  }

  onBarEnabledChanged: root.sendBarUi()
  onBarShownChanged: root.sendBarUi()

  IpcHandler {
    target: "bar"
    function toggle(): void { root.barEnabled = !root.barEnabled }
    function show(): void { root.barEnabled = true }
    function hide(): void { root.barEnabled = false }
    function menu(section: string, screenName: string, tab: int): void {
      let s = null
      const screens = Quickshell.screens || []
      for (let i = 0; i < screens.length; i++) {
        if (screens[i] && String(screens[i].name) === screenName) {
          s = screens[i]
          break
        }
      }
      if (!s && screens.length > 0)
        s = screens[0]
      const win = s ? ({ screen: s }) : null
      if (section === "clock")
        ClockState.toggle(win)
      else if (section === "control" || section === "quick")
        ControlState.toggle(win)
      else if (section === "settings")
        SettingsState.openTab(Number(tab) || 0, win)
    }
  }

  IpcHandler {
    target: "apps"
    function calculator(): void {
      Quickshell.execDetached(["gnome-calculator"])
    }
  }

  IpcHandler {
    target: "lock"
    function lock(): void { LockState.locked = true }
    function toggleBlur(): void { root.lockBlurEnabled = !root.lockBlurEnabled }
    function setBlur(v: bool): void { root.lockBlurEnabled = v }
  }

  Binding {
    target: IdleManager
    property: "fullscreenActive"
    value: root.fsActive
  }

  Connections {
    target: LockState
    function onLockedChanged() {
      NotificationServer.setDnd(LockState.locked)
      Daemon.send({ op: "ui.lock", locked: LockState.locked })
    }
  }

  Connections {
    target: NotificationServer
    function onMeaningfulCountChanged() {
      Daemon.send({ op: "ui.notif", meaningful_count: NotificationServer.meaningfulCount })
    }
  }

  Connections {
    target: OverviewState
    function onOpenChanged() { root.sendBarUi() }
  }

  Connections {
    target: ClockState
    function onOpenChanged() { root.sendBarUi() }
    function onTabChanged() { root.sendBarUi() }
    function onScreenChanged() { root.sendBarUi() }
  }

  Connections {
    target: ControlState
    function onOpenChanged() { root.sendBarUi() }
    function onScreenChanged() { root.sendBarUi() }
  }

  Connections {
    target: SettingsState
    function onOpenChanged() { root.sendBarUi() }
    function onScreenChanged() { root.sendBarUi() }
  }

  Process {
    id: nativeBarProc
    running: root.nativeBar
    command: ["sharkshell-bar"]
    onExited: {
      if (root.nativeBar)
        nativeBarRestart.restart()
    }
  }

  Timer {
    id: nativeBarRestart
    interval: 1000
    repeat: false
    onTriggered: {
      if (root.nativeBar)
        nativeBarProc.running = true
    }
  }

  Variants {
    model: Quickshell.screens
    delegate: Component {
      PanelWindow {
        id: barWindow
        required property var modelData
        screen: modelData
        anchors.top: true
        anchors.left: true
        anchors.right: true
        implicitHeight: barWindow.menuOpen ? modelData.height : Theme.barHeight
        color: "transparent"
        exclusionMode: ExclusionMode.Auto
        exclusiveZone: root.nativeBar ? 0 : (root.barShown && !OverviewState.open ? 31 : 0)
        WlrLayershell.namespace: "quickshell"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: (ClockState.open || SettingsState.open) ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
        readonly property bool blurWanted: !root.nativeBar && root.barShown && TransparencyState.transparent && !IdleManager.gaming
        readonly property bool barVisible: root.barShown || menuBox.shown
        readonly property bool menuOpen: menuBox.shown
        visible: root.nativeBar ? menuBox.shown : barVisible
        mask: Region { item: barWindow.menuOpen ? (root.nativeBar ? inputMenu : inputFull) : (root.nativeBar ? null : (root.barShown ? barLoader : null)) }
        BackgroundEffect.blurRegion: Region {
          Region { item: blurTracker }
          Region {
            item: TransparencyState.transparent && menuBox.shown ? menuBox.blurItem : null
            radius: menuBox.blurItem ? menuBox.blurItem.radius : 0
          }
        }
        Item {
          id: inputFull
          anchors.fill: parent
        }
        Item {
          id: inputMenu
          anchors.top: parent.top
          anchors.topMargin: Theme.barHeight
          anchors.left: parent.left
          anchors.right: parent.right
          anchors.bottom: parent.bottom
        }
        Item {
          anchors.top: parent.top
          anchors.topMargin: Theme.barHeight
          anchors.left: parent.left
          anchors.right: parent.right
          anchors.bottom: parent.bottom
          clip: true
          MenuBox {
            id: menuBox
            targetScreen: modelData
            onChoose: action => {
              if (action === "wallpaper")
                wallpaperPicker.toggle()
              else if (action === "avatar")
                avatarPicker.toggle()
            }
          }
        }
        Loader {
          id: barLoader
          anchors.top: parent.top
          anchors.left: parent.left
          anchors.right: parent.right
          height: Theme.barHeight
          active: !root.nativeBar
          sourceComponent: Component {
            Rectangle {
              anchors.fill: parent
              color: Theme.bg
              opacity: root.barShown ? 1 : 0
              visible: opacity > 0.01
              Bar { anchors.fill: parent }
            }
          }
        }
        Rectangle {
          id: blurTracker
          anchors.top: parent.top
          anchors.left: parent.left
          width: barWindow.blurWanted ? Math.ceil(parent.width) : 0
          height: barWindow.blurWanted ? Math.ceil(Theme.barHeight) : 0
          color: "transparent"
        }
      }
    }
  }

  Variants {
    model: Quickshell.screens
    delegate: Component {
      PanelWindow {
        id: qsWindow
        required property var modelData
        screen: modelData
        anchors.top: true
        anchors.right: true
        margins.top: Theme.barHeight
        implicitWidth: Math.ceil(controlCard.cardWidth + Pixel.snap(8, controlCard.dpr) + 2)
        implicitHeight: Math.ceil(controlCard.maxCardHeight + 12)
        color: "transparent"
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "quickshell"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: ControlState.open && (!ControlState.screen || ControlState.screen === qsWindow.modelData) ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
        visible: ControlState.open || controlCard.shown
        mask: Region { item: controlCard.visible ? controlCard.cardItem : null }
        BackgroundEffect.blurRegion: Region {
          item: TransparencyState.transparent && controlCard.shown && (!ControlState.screen || ControlState.screen === qsWindow.modelData) ? controlCard.blurItem : null
          radius: controlCard.blurItem ? controlCard.blurItem.radius : 0
        }

        ControlCenterCard {
          id: controlCard
          anchors.fill: parent
          targetScreen: qsWindow.modelData
        }
      }
    }
  }

  ToastStack {}
  Variants {
    model: Quickshell.screens
    delegate: Component {
      VolumeOSD {
        required property var modelData
        screen: modelData
      }
    }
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
          || ControlState.open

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
                PowerState.requestClose()
                wallpaperPicker.requestClose()
                avatarPicker.requestClose()
                ControlState.close()
                ClockState.close()
                SettingsState.close()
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
    onPreparing: {
      launcher.forceClose()
      emojiPicker.forceClose()
      clipboard.forceClose()
      PowerState.forceClose()
      wallpaperPicker.forceClose()
      avatarPicker.forceClose()
      ControlState.close()
      ClockState.close()
      SettingsState.close()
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
        active: IdleManager.wakeGuard && !LockState.locked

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
                IdleManager.wake()
              }

              Keys.onReleased: function(event) {
                event.accepted = true
                IdleManager.wakeRelease()
              }

              MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.AllButtons
                hoverEnabled: false
                onPressed: function(mouse) {
                  mouse.accepted = true
                  IdleManager.wake()
                }
                onReleased: function(mouse) {
                  mouse.accepted = true
                  IdleManager.wakeRelease()
                }
                onWheel: function(wheel) {
                  wheel.accepted = true
                  IdleManager.wake()
                }
              }
            }
          }
        }
      }
    }
  }
  function syncLockLoaded() {
    if (LockState.locked) {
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
      if (!LockState.locked)
        root.lockLoaded = false
    }
  }

  Connections {
    target: LockState
    function onLockedChanged() { root.syncLockLoaded() }
  }

  Component.onCompleted: {
    root.syncLockLoaded()
    root.sendBarUi()
    Daemon.send({ op: "ui.lock", locked: LockState.locked })
    Daemon.send({ op: "ui.notif", meaningful_count: NotificationServer.meaningfulCount })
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

  component VolumeOSD: Scope {
    id: osd

    property var screen
    property bool armed: false
    property bool loaded: false
    property bool pendingShow: false

    function showCard() {
      unloadTimer.stop()
      loaded = true
      if (windowLoader.item) {
        pendingShow = false
        windowLoader.item.showCard()
      } else {
        pendingShow = true
      }
    }

    function releaseCard() {
      pendingShow = false
      unloadTimer.restart()
    }

    function trigger() {
      if (!osd.armed || ControlState.open || LockState.locked)
        return
      osd.showCard()
      if (ControlState.sliderDrags === 0)
        Audio.playVolumeSound()
    }

    Timer {
      interval: 1500
      running: true
      onTriggered: osd.armed = true
    }

    Timer {
      id: unloadTimer
      interval: 520
      onTriggered: {
        osd.loaded = false
        osd.pendingShow = false
      }
    }

    Connections {
      target: Audio
      function onVolChanged() { osd.trigger() }
      function onMutedChanged() { osd.trigger() }
    }

    Loader {
      id: windowLoader
      active: osd.loaded
      onLoaded: {
        if (osd.pendingShow) {
          osd.pendingShow = false
          item.showCard()
        }
      }
      sourceComponent: Component {
        PanelWindow {
          id: osdWindow
          screen: osd.screen
          anchors.bottom: true
          margins.bottom: 0
          exclusionMode: ExclusionMode.Ignore
          color: "transparent"
          WlrLayershell.namespace: "quickshell-modal"
          BackgroundEffect.blurRegion: Region {
            item: TransparencyState.transparent && bar.visible ? osdBlur : null
            radius: osdBlur.radius
          }
          WlrLayershell.layer: WlrLayer.Overlay
          implicitWidth: 380
          implicitHeight: 200
          mask: Region { item: bar; radius: bar.radius }

          function showCard() {
            bar.show()
          }

          VolumeCard {
            id: bar
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            onShownChanged: if (!bar.shown) osd.releaseCard()
          }

          Rectangle {
            id: osdBlur
            anchors.fill: bar
            anchors.margins: 1
            color: "transparent"
            radius: Math.max(0, bar.radius - 1)
          }
        }
      }
    }
  }

  component ControlCenterCard: Item {
    id: ccCard
    anchors.fill: parent

    property var targetScreen
    property bool keepLoaded: false
    property bool cardOpen: false
    readonly property bool targetOpen: ControlState.open && (!ControlState.screen || ControlState.screen === ccCard.targetScreen)
    readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
    readonly property real cardWidth: Pixel.snap(356, ccCard.dpr)
    readonly property bool shown: cardLoader.item ? cardLoader.item.shown : false
    property int maxCardHeight: Math.max(320, Math.min(640, (ccCard.targetScreen?.height ?? 900) - 80))
    readonly property real cardHeight: Pixel.snap(Math.min((cardLoader.item ? cardLoader.item.contentHeight : 0) + 32, maxCardHeight), ccCard.dpr)
    readonly property Item blurItem: controlBlur
    readonly property Item cardItem: cardLoader.item ? cardLoader.item : null

    visible: ccCard.shown && (!ControlState.screen || ControlState.screen === ccCard.targetScreen)

    function startOpen() {
      if (!ccCard.targetOpen || !ccCard.keepLoaded || !cardLoader.item)
        return
      if (!cardLoader.item.ready || cardLoader.item.contentHeight <= 0) {
        Qt.callLater(ccCard.startOpen)
        return
      }
      if (ccCard.targetOpen)
        ccCard.cardOpen = true
    }

    function scheduleUnload() {
      if (ccCard.targetOpen || ccCard.cardOpen)
        return
      if (!cardLoader.item || cardLoader.item.offsetScale >= 0.999) {
        Qt.callLater(function() {
          if (!ccCard.targetOpen && !ccCard.cardOpen && (!cardLoader.item || cardLoader.item.offsetScale >= 0.999))
            ccCard.keepLoaded = false
        })
      }
    }

    function syncOpen() {
      if (ccCard.targetOpen) {
        ccCard.keepLoaded = true
        if (!ccCard.cardOpen)
          Qt.callLater(ccCard.startOpen)
      } else {
        ccCard.cardOpen = false
        ccCard.scheduleUnload()
      }
    }

    onTargetOpenChanged: ccCard.syncOpen()
    Component.onCompleted: {
      if (ccCard.targetOpen)
        ccCard.syncOpen()
    }

    Item {
      anchors.top: parent.top
      anchors.right: parent.right
      anchors.rightMargin: Pixel.snap(8, ccCard.dpr)
      width: ccCard.cardWidth
      height: ccCard.cardHeight

      Loader {
        id: cardLoader
        anchors.fill: parent
        active: ccCard.keepLoaded
        sourceComponent: Component {
          QsCard {
            id: card
            width: ccCard.cardWidth
            height: ccCard.cardHeight
            active: ccCard.shown
            swallowClicks: true
            restY: 10
            open: ccCard.cardOpen
            onOffsetScaleChanged: {
              if (offsetScale >= 0.999 && !ccCard.cardOpen && !ccCard.targetOpen) {
                Qt.callLater(function() {
                  if (!ccCard.cardOpen && !ccCard.targetOpen && cardLoader.item && cardLoader.item.offsetScale >= 0.999)
                    ccCard.keepLoaded = false
                })
              }
            }
          }
        }
      }

      Rectangle {
        id: controlBlur
        x: (cardLoader.item ? cardLoader.item.x : 0) + 1
        y: (cardLoader.item ? cardLoader.item.y : 0) + 1
        width: Math.max(0, (cardLoader.item ? cardLoader.item.width : ccCard.cardWidth) - 2)
        height: Math.max(0, (cardLoader.item ? cardLoader.item.height : ccCard.cardHeight) - 2)
        radius: Math.max(0, (cardLoader.item ? cardLoader.item.radius : M3.shapeExtraLarge) - 1)
        color: "transparent"
        visible: ccCard.shown
      }
    }
  }

  component PowerMenu: Scope {
    id: root

    property bool keepLoaded: false

    Connections {
      target: PowerState
      function onOpenChanged() {
        if (PowerState.open)
          root.keepLoaded = true
      }
      function onClosePendingChanged() {
        if (!PowerState.closePending && !PowerState.open && powerLoader.item)
          powerLoader.item.releaseIfClosed()
      }
    }

    Component.onCompleted: {
      if (PowerState.open)
        root.keepLoaded = true
    }

    IpcHandler {
      target: "power"
      function toggle() {
        PowerState.toggle()
      }
      function close() {
        PowerState.forceClose()
      }
    }

    Loader {
      id: powerLoader
      active: root.keepLoaded
      onLoaded: if (item && PowerState.open) item.focusPower()
      sourceComponent: Component {
        PanelWindow {
          id: powerWindow
          property bool appearReady: false
          function focusPower() { if (PowerState.open) panel.forceActiveFocus() }
          function releaseIfClosed() {
            if (!PowerState.open && !PowerState.closePending && panel.offsetScale >= 0.999)
              root.keepLoaded = false
          }
          Component.onCompleted: {
            if (visible && PowerState.open)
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
            item: TransparencyState.transparent ? powerBlur : null
            radius: powerBlur.radius
          }
          WlrLayershell.layer: WlrLayer.Overlay
          WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
          visible: (PowerState.open || PowerState.closePending || panel.offsetScale < 0.999) && !LockState.locked

          onVisibleChanged: {
            if (visible && PowerState.open)
              panel.forceActiveFocus()
          }

      MouseArea {
        anchors.fill: parent
        onClicked: PowerState.requestClose()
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
        property real offsetScale: PowerState.open && powerWindow.appearReady ? 0 : 1
        width: tiles.width
        height: tiles.height
        x: Pixel.snap((parent.width - width) / 2, panel.dpr)
        y: Pixel.snap(Theme.barHeight + 10, panel.dpr) - (height + Theme.barHeight + 22) * offsetScale
        opacity: TransparencyState.transparent ? 1 : 1 - offsetScale
        focus: true
        Behavior on offsetScale { Anim {} }

        onOffsetScaleChanged: {
          if (offsetScale >= 0.999 && !PowerState.open && !PowerState.closePending) {
            Qt.callLater(function() {
              if (panel.offsetScale >= 0.999)
                powerWindow.releaseIfClosed()
            })
          }
        }

        Keys.priority: Keys.BeforeItem
        Keys.onPressed: function(event) {
          if (event.key === Qt.Key_Escape) {
            PowerState.requestClose()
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
          open: PowerState.open
        }
      }
    }
      }
    }
  }

  component Wallpaper: PanelWindow {
    id: window

    readonly property bool wallpaperPaused: {
      if (IdleManager.gaming || LockState.locked || OverviewState.open)
        return true
      const mode = WallpaperState.pauseMode
      if (mode === "fullscreen")
        return root.fsActive
      if (mode === "window")
        return root.activeTop !== null
      return false
    }
    readonly property bool liquidCover: VisualizerState.followMusic && DynamicTheme.coverPath !== ""
    readonly property bool liquidReady: liquidLoader.item ? liquidLoader.item.ready : false

    anchors.top: true
    anchors.bottom: true
    anchors.left: true
    anchors.right: true
    exclusionMode: ExclusionMode.Ignore
    color: M3.surface
    WlrLayershell.namespace: "quickshell-wallpaper"
    WlrLayershell.layer: WlrLayer.Background

    Item {
      id: bg

      anchors.fill: parent
      clip: true
      layer.enabled: OverviewState.open
      layer.smooth: true
      layer.textureSize: Qt.size(Math.max(1, Math.round(bg.width * 0.5)), Math.max(1, Math.round(bg.height * 0.5)))
      layer.effect: MultiEffect {
        blurEnabled: true
        blurMax: 50
        blurMultiplier: 1.2
        brightness: -0.1
        blur: 0.8
      }

      WallpaperBackground {
        anchors.fill: parent
        filePath: WallpaperState.path
        positionX: WallpaperState.positionX
        positionY: WallpaperState.positionY
        visible: !(window.liquidCover && window.liquidReady)
        paused: window.wallpaperPaused || (window.liquidCover && window.liquidReady)
      }

      Loader {
        id: liquidLoader

        anchors.fill: parent
        active: window.liquidCover
        visible: window.liquidCover
        sourceComponent: Component {
          LiquidBackground {
            anchors.fill: parent
            filePath: window.liquidCover ? DynamicTheme.coverPath : ""
            sourceRatio: DynamicTheme.coverRatio
            backgroundColor: M3.surface
            paused: window.wallpaperPaused
            playing: MediaState.playing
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
      active: root.flow !== null && !LockState.locked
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
            item: TransparencyState.transparent && dialogWindow.visible ? polkitBlur : null
            radius: polkitBlur.radius
          }
          WlrLayershell.layer: WlrLayer.Overlay
          WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
          visible: root.flow !== null && !LockState.locked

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
                border.width: (password.activeFocus ? 2 : 1) / (Window.window ? Window.window.devicePixelRatio : 1)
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
