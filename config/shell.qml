//@ pragma UseQApplication
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import QtQuick.Layouts
import QtQuick.Effects
import Quickshell.Services.Polkit

ShellRoot {
  id: root
  property bool barEnabled: true
  readonly property var activeTop: ToplevelManager.activeToplevel
  readonly property bool fsActive: root.activeTop != null && root.activeTop.fullscreen
  readonly property bool barShown: barEnabled && (!root.fsActive
    || launcher.open || ControlState.open || ClockState.open || SettingsState.open
    || emojiPicker.open || clipboard.open)

  IpcHandler {
    target: "bar"
    function toggle(): void { root.barEnabled = !root.barEnabled }
    function show(): void { root.barEnabled = true }
    function hide(): void { root.barEnabled = false }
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
    }
  }

  Variants {
    model: Quickshell.screens
    delegate: Component {
      PanelWindow {
        id: barExclusion
        required property var modelData
        screen: modelData
        anchors.top: true
        anchors.left: true
        anchors.right: true
        implicitHeight: 31
        color: "transparent"
        exclusionMode: ExclusionMode.Auto
        exclusiveZone: root.barShown && !OverviewState.open ? 31 : 0
        WlrLayershell.namespace: "quickshell-exclusion"
        WlrLayershell.layer: WlrLayer.Overlay
        mask: Region {}
      }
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
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "quickshell"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: (ClockState.open || SettingsState.open) ? WlrKeyboardFocus.Exclusive
          : (ControlState.open ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None)
        readonly property bool blurWanted: root.barShown && TransparencyState.transparent && !IdleManager.gaming
        property bool blurActive: false
        property real blurProg: 0
        Timer {
          id: blurSettle
          interval: 200
          onTriggered: {
            if (barWindow.blurActive !== barWindow.blurWanted) {
              barWindow.blurActive = barWindow.blurWanted
              barWindow.blurProg = 0
            }
          }
        }
        Timer {
          id: blurSlice
          interval: 16
          repeat: true
          running: barWindow.visible && barWindow.blurActive && barWindow.blurProg < 1
          onTriggered: barWindow.blurProg = Math.min(1, barWindow.blurProg + 0.1)
        }
        onBlurWantedChanged: blurSettle.restart()
        Component.onCompleted: blurSettle.restart()
        onVisibleChanged: {
          if (visible) {
            blurSettle.restart()
            barWindow.blurProg = 0
          } else {
            blurSettle.stop()
            barWindow.blurActive = false
            barWindow.blurProg = 0
          }
        }
        readonly property bool barVisible: root.barShown || menuBox.shown || controlCard.shown
        readonly property bool menuOpen: menuBox.shown || controlCard.shown
        visible: barVisible
        mask: Region { item: barWindow.menuOpen ? inputFull : (root.barShown ? barBg : null) }
        BackgroundEffect.blurRegion: Region {
          Region { item: blurTracker }
          Region { item: TransparencyState.transparent && controlCard.shown ? controlCard.blurItem : null }
          Region { item: TransparencyState.transparent && menuBox.shown ? menuBox.blurItem : null }
        }
        Item {
          id: inputFull
          anchors.fill: parent
        }
        Item {
          id: cardArea
          anchors.top: parent.top
          anchors.topMargin: Theme.barHeight
          anchors.left: parent.left
          anchors.right: parent.right
          anchors.bottom: parent.bottom
          clip: true
          ControlCenterCard {
            id: controlCard
            targetScreen: modelData
          }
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
        Rectangle {
          id: barBg
          anchors.top: parent.top
          anchors.left: parent.left
          anchors.right: parent.right
          height: Theme.barHeight
          color: Theme.bg
          opacity: root.barShown ? 1 : 0
          visible: opacity > 0.01
          Bar { anchors.fill: parent }
        }
        Rectangle {
          id: blurTracker
          anchors.top: parent.top
          anchors.left: parent.left
          width: root.barShown ? Math.ceil(parent.width * barWindow.blurProg) : 0
          height: root.barShown ? Math.ceil(barBg.height * barWindow.blurProg) : 0
          color: "transparent"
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
      Desktop {
        required property var modelData
        screen: modelData
      }
    }
  }
  Variants {
    model: Quickshell.screens
    delegate: Component {
      PanelWindow {
        id: popupBackdrop
        required property var modelData
        screen: modelData
        anchors.top: true
        anchors.bottom: true
        anchors.left: true
        anchors.right: true
        exclusionMode: ExclusionMode.Ignore
        color: "transparent"
        WlrLayershell.namespace: "quickshell-backdrop"
        WlrLayershell.layer: WlrLayer.Top
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        visible: (launcher.open || launcher.closePending)
          || (emojiPicker.open || emojiPicker.closePending)
          || (clipboard.open || clipboard.closePending)
          || ((wallpaperPicker.opened || wallpaperPicker.closePending) && wallpaperPicker.imagesLoaded)
          || (avatarPicker.opened || avatarPicker.closePending)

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
  PowerMenu {
    id: powerMenu
  }
  Polkit {}
  Lock {}

  Timer {
    id: wallpaperPrewarmTimer
    interval: 4000
    repeat: false
    running: true
    onTriggered: wallpaperPicker.prewarm()
  }

  Timer {
    id: avatarPrewarmTimer
    interval: 7000
    repeat: false
    running: true
    onTriggered: avatarPicker.prewarm()
  }

  Variants {
    model: Quickshell.screens
    delegate: Component {
      PanelWindow {
        id: dimOverlay
        required property var modelData
        screen: modelData
        anchors.top: true
        anchors.bottom: true
        anchors.left: true
        anchors.right: true
        color: "transparent"
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "quickshell-dim"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        mask: Region {}
        readonly property bool overlayActive: IdleManager.dimmed && !BrightnessState.available && !LockState.locked
        property real dimAlpha: overlayActive ? (1 - IdleManager.dimRatio) : 0
        visible: overlayActive || dimAlpha > 0.001
        Behavior on dimAlpha { NumberAnimation { duration: 350 } }
        Rectangle {
          anchors.fill: parent
          color: "black"
          opacity: dimOverlay.dimAlpha
        }
      }
    }
  }

  component VolumeOSD: PanelWindow {
    id: osd

    property bool armed: false

    anchors.bottom: true
    margins.bottom: 0
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.namespace: "quickshell-modal"
    BackgroundEffect.blurRegion: Region { item: TransparencyState.transparent && bar.shown ? bar : null }
    WlrLayershell.layer: WlrLayer.Overlay
    implicitWidth: 380
    implicitHeight: 200
    visible: bar.shown || bar.anchors.bottomMargin > -(bar.height + 20)
    mask: Region { item: bar }

    Timer {
      id: armTimer
      interval: 1500
      running: true
      onTriggered: osd.armed = true
    }

    Connections {
      target: Audio
      function onVolChanged() {
        if (!osd.armed || ControlState.open || LockState.locked)
          return
        bar.show()
        if (ControlState.sliderDrags === 0)
          Audio.playVolumeSound()
      }
      function onMutedChanged() {
        if (!osd.armed || ControlState.open || LockState.locked)
          return
        bar.show()
        if (ControlState.sliderDrags === 0)
          Audio.playVolumeSound()
      }
    }

    VolumeCard {
      id: bar
      anchors.horizontalCenter: parent.horizontalCenter
      anchors.bottom: parent.bottom
    }
  }

  component ControlCenterCard: Item {
    id: ccCard
    anchors.fill: parent

    property var targetScreen
    readonly property int cardWidth: 356
    readonly property bool shown: card.slideProg > 0
    property int maxCardHeight: Math.max(320, Math.min(640, (ccCard.targetScreen?.height ?? 900) - 80))
    readonly property int cardHeight: Math.min(card.contentHeight + 32, maxCardHeight)
    readonly property Item blurItem: card

    visible: ccCard.shown && (!ControlState.screen || ControlState.screen === ccCard.targetScreen)

    MouseArea {
      anchors.fill: parent
      onClicked: ControlState.close()
    }

    Item {
      id: cardHolder
      anchors.top: parent.top
      anchors.right: parent.right
      anchors.rightMargin: 8
      width: ccCard.cardWidth
      height: ccCard.cardHeight

      QsCard {
        id: card
        width: parent.width
        height: parent.height
        active: ccCard.shown
        swallowClicks: true
        open: ControlState.open && (!ControlState.screen || ControlState.screen === ccCard.targetScreen)
      }
    }
  }

  component PowerMenu: Scope {
    id: root

    IpcHandler {
      target: "power"
      function toggle() {
        PowerState.toggle()
      }
      function close() {
        PowerState.forceClose()
      }
    }

    PanelWindow {
      id: menuWindow
      anchors.top: true
      anchors.bottom: true
      anchors.left: true
      anchors.right: true
      exclusionMode: ExclusionMode.Ignore
      color: "transparent"
      WlrLayershell.namespace: "quickshell-modal"
      BackgroundEffect.blurRegion: Region { item: TransparencyState.transparent ? panel : null }
      WlrLayershell.layer: WlrLayer.Overlay
      WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
      visible: (PowerState.open || PowerState.closePending) && !LockState.locked

      onVisibleChanged: {
        if (visible && PowerState.open)
          panel.forceActiveFocus()
      }

      MouseArea {
        anchors.fill: parent
        onClicked: PowerState.requestClose()
      }

      Item {
        id: panel
        anchors.centerIn: parent
        width: tiles.width
        height: tiles.height
        opacity: PowerState.open ? 1 : 0
        scale: PowerState.open ? 1 : 0.94
        focus: true
        Behavior on opacity { NumberAnimation { duration: 170; easing.type: Easing.OutCubic } }
        Behavior on scale { NumberAnimation { duration: 170; easing.type: Easing.OutCubic } }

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

  component Wallpaper: PanelWindow {
    id: window

    anchors.top: true
    anchors.bottom: true
    anchors.left: true
    anchors.right: true
    exclusionMode: ExclusionMode.Ignore
    color: Theme.bg
    WlrLayershell.namespace: "quickshell-wallpaper"
    WlrLayershell.layer: WlrLayer.Background

    Item {
      id: bg

      anchors.fill: parent
      clip: true
      property real effectBlur: OverviewState.open ? 0.8 : 0.0
      property real effectBrightness: OverviewState.open ? -0.1 : 0.0
      Behavior on effectBlur { NumberAnimation { duration: 350; easing.type: Easing.OutCubic } }
      Behavior on effectBrightness { NumberAnimation { duration: 350; easing.type: Easing.OutCubic } }
      layer.enabled: OverviewState.open || bg.effectBlur > 0.001
      layer.effect: MultiEffect {
        blurEnabled: true
        blurMax: 50
        blurMultiplier: 1.2
        brightness: bg.effectBrightness
        blur: bg.effectBlur
      }

      property bool frontIsA: true
      property var pending: null
      property int retryCount: 0
      readonly property int maxRetries: 4

      function checkReady(img) {
        if (bg.pending !== img || img.status !== Image.Ready)
          return
        bg.pending = null
        bg.retryCount = 0
        bg.frontIsA = img === imgA
        imgA.opacity = img === imgA ? 1 : 0
        imgB.opacity = img === imgB ? 1 : 0
      }

      function checkError(img) {
        if (bg.pending !== img)
          return
        bg.pending = null
        if (bg.retryCount >= bg.maxRetries)
          return
        bg.retryCount += 1
        retryTimer.img = img
        retryTimer.url = String(img.source)
        retryTimer.interval = Math.min(15000, 1500 * Math.pow(2, bg.retryCount - 1))
        retryTimer.restart()
      }

      function onImageStatus(img) {
        if (img.status === Image.Ready) {
          bg.layoutImage(img)
          bg.checkReady(img)
        } else if (img.status === Image.Error) {
          bg.checkError(img)
        }
      }

      function layoutImage(img) {
        if (bg.width <= 0 || bg.height <= 0)
          return
        if (!img || img.status !== Image.Ready) {
          if (img) {
            img.x = 0
            img.y = 0
            img.width = bg.width
            img.height = bg.height
          }
          return
        }
        var iw = img.implicitWidth
        var ih = img.implicitHeight
        if (iw <= 0 || ih <= 0)
          return
        var scale = Math.max(bg.width / iw, bg.height / ih)
        var dw = iw * scale
        var dh = ih * scale
        var px = Util.clamp01(WallpaperState.positionX)
        var py = Util.clamp01(WallpaperState.positionY)
        img.width = dw
        img.height = dh
        img.x = (bg.width - dw) * px
        img.y = (bg.height - dh) * py
      }

      function layoutAll() {
        bg.layoutImage(imgA)
        bg.layoutImage(imgB)
      }

      onWidthChanged: bg.layoutAll()
      onHeightChanged: bg.layoutAll()

      Timer {
        id: retryTimer

        interval: 1500
        property var img: null
        property string url: ""

        onTriggered: {
          if (bg.pending !== null)
            return
          const target = retryTimer.img
          if (!target || String(target.source) !== retryTimer.url)
            return
          target.source = ""
          target.source = retryTimer.url
          bg.pending = target
          bg.checkReady(target)
        }
      }

      function show(path) {
        if (path === "")
          return
        const back = bg.frontIsA ? imgB : imgA
        const front = bg.frontIsA ? imgA : imgB
        if (front.source === Util.fileUrl(path))
          return
        back.source = Util.fileUrl(path)
        bg.pending = back
        bg.checkReady(back)
      }

      Connections {
        target: WallpaperState
        function onPathChanged() {
          bg.show(WallpaperState.path)
        }
        function onPositionXChanged() {
          bg.layoutAll()
        }
        function onPositionYChanged() {
          bg.layoutAll()
        }
      }

      Component.onCompleted: {
        bg.show(WallpaperState.path)
        bg.layoutAll()
      }

      Image {
        id: imgA
        fillMode: Image.Stretch
        asynchronous: true
        cache: false
        sourceSize: Qt.size(Math.max(1, Math.round(bg.width || window.screen?.width || 1920)), Math.max(1, Math.round(bg.height || window.screen?.height || 1080)))
        opacity: 0
        Behavior on opacity { NumberAnimation { duration: 500; easing.type: Easing.OutCubic } }
        onStatusChanged: bg.onImageStatus(imgA)
        onOpacityChanged: if (opacity === 0 && source !== "" && bg.pending !== imgA) source = ""
      }

      Image {
        id: imgB
        fillMode: Image.Stretch
        asynchronous: true
        cache: false
        sourceSize: Qt.size(Math.max(1, Math.round(bg.width || window.screen?.width || 1920)), Math.max(1, Math.round(bg.height || window.screen?.height || 1080)))
        opacity: 0
        Behavior on opacity { NumberAnimation { duration: 500; easing.type: Easing.OutCubic } }
        onStatusChanged: bg.onImageStatus(imgB)
        onOpacityChanged: if (opacity === 0 && source !== "" && bg.pending !== imgB) source = ""
      }
    }
  }

  component Polkit: Scope {
    id: root

    readonly property var flow: agent.flow

    PolkitAgent {
      id: agent
    }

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

    PanelWindow {
      id: dialogWindow

      anchors.top: true
      anchors.bottom: true
      anchors.left: true
      anchors.right: true
      exclusionMode: ExclusionMode.Ignore
      color: "transparent"
      WlrLayershell.namespace: "quickshell-polkit"
      BackgroundEffect.blurRegion: Region { item: TransparencyState.transparent && dialogWindow.visible ? card : null }
      WlrLayershell.layer: WlrLayer.Overlay
      WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
      visible: root.flow !== null && !LockState.locked

      onVisibleChanged: {
        if (visible)
          root.focusPassword()
      }

      MouseArea {
        anchors.fill: parent
      }

      Rectangle {
        id: card

        anchors.centerIn: parent
        width: 380
        height: column.implicitHeight + 32
        color: Theme.bg
        border.color: Theme.outline
        border.width: 1
        focus: true

        Keys.onEscapePressed: root.cancel()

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
                anchors.centerIn: parent
                name: "lock"
                size: 22
                color: Theme.fg
              }
            }

            Text {
              Layout.fillWidth: true
              text: "Authentication Required"
              color: Theme.fg
              font.family: Theme.fontFamily
              font.pixelSize: 13
              font.letterSpacing: 1
            }
          }

          Text {
            Layout.fillWidth: true
            text: root.flow?.message ?? ""
            color: Theme.fg
            font.family: Theme.fontFamily
            font.pixelSize: 12
            wrapMode: Text.Wrap
          }

          Text {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.flow?.supplementaryMessage ?? ""
            color: (root.flow?.supplementaryIsError ?? false) ? Theme.error : Theme.muted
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

              delegate: Rectangle {
                id: identityButton

                required property var modelData

                implicitWidth: identityLabel.implicitWidth + 16
                implicitHeight: 24
                color: root.flow && root.flow.selectedIdentity === identityButton.modelData ? Theme.outline : "transparent"
                border.color: Theme.outline
                border.width: 1

                Text {
                  id: identityLabel
                  anchors.centerIn: parent
                  text: identityButton.modelData.displayName
                  color: root.flow && root.flow.selectedIdentity === identityButton.modelData ? Theme.bg : Theme.fg
                  font.family: Theme.fontFamily
                  font.pixelSize: 11
                }

                MouseArea {
                  anchors.fill: parent
                  cursorShape: Qt.PointingHandCursor
                  onClicked: {
                    if (root.flow)
                      root.flow.selectedIdentity = identityButton.modelData
                  }
                }
              }
            }
          }

          Rectangle {
            id: passwordBox

            Layout.fillWidth: true
            Layout.preferredHeight: 32
            visible: root.flow?.isResponseRequired ?? false
            color: "transparent"
            border.color: password.activeFocus ? Theme.fg : Theme.outline
            border.width: 1

            TextInput {
              id: password

              anchors.fill: parent
              anchors.leftMargin: 8
              anchors.rightMargin: 8
              verticalAlignment: TextInput.AlignVCenter
              color: Theme.fg
              font.family: Theme.fontFamily
              font.pixelSize: 13
              echoMode: (root.flow?.responseVisible ?? false) ? TextInput.Normal : TextInput.Password
              selectionColor: Theme.outline
              selectedTextColor: Theme.bg
              clip: true

              onAccepted: root.submit()

              Keys.onEscapePressed: root.cancel()
            }

            Text {
              anchors.left: parent.left
              anchors.leftMargin: 8
              anchors.verticalCenter: parent.verticalCenter
              visible: password.text.length === 0
              text: root.flow?.inputPrompt ?? ""
              color: Theme.muted
              font.family: Theme.fontFamily
              font.pixelSize: 12
            }
          }

          RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Item { Layout.fillWidth: true }

            Rectangle {
              implicitWidth: 82
              implicitHeight: 30
              color: cancelArea.containsMouse ? Theme.fg : "transparent"
              border.color: Theme.outline
              border.width: 1

              Text {
                anchors.centerIn: parent
                text: "Cancel"
                color: cancelArea.containsMouse ? Theme.bg : Theme.fg
                font.family: Theme.fontFamily
                font.pixelSize: 11
              }

              MouseArea {
                id: cancelArea
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.cancel()
              }
            }

            Rectangle {
              implicitWidth: 102
              implicitHeight: 30
              enabled: root.flow?.isResponseRequired ?? false
              color: submitArea.containsMouse && enabled ? Theme.fg : "transparent"
              border.color: Theme.outline
              border.width: 1
              opacity: enabled ? 1 : 0.4

              Text {
                anchors.centerIn: parent
                text: "Authenticate"
                color: submitArea.containsMouse && parent.enabled ? Theme.bg : Theme.fg
                font.family: Theme.fontFamily
                font.pixelSize: 11
              }

              MouseArea {
                id: submitArea
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.submit()
              }
            }
          }
        }
      }
    }
  }
}
