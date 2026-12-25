import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import QtMultimedia
import Qt5Compat.GraphicalEffects
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Services.Pam
import qs.components
import qs.daemons
import qs.services
import qs.utils

Scope {
  id: root

  property string displayUser: Quickshell.env("USER") || ""
  property bool blurEnabled: true

  LockContext {
    id: lockContext

    onUnlocked: {
      LockState.locked = false;
    }
  }

  WlSessionLock {
    locked: LockState.locked

    surface: Component {
      WlSessionLockSurface {
        id: surf
        color: Theme.lockBg

        property bool uiVisible: true
        property string lockWallpaper: WallpaperState.effectiveLockPath
        property bool menuOpen: false
        readonly property bool contentShown: surf.uiVisible
        readonly property bool liquidCover: VisualizerState.followMusic && DynamicTheme.coverPath !== "" && WallpaperState.lockPath === ""
        readonly property bool liquidReady: lockLiquidLoader.item ? lockLiquidLoader.item.ready : false

        Component.onCompleted: {
          if (LockState.locked) {
            surf.uiVisible = true
            surf.menuOpen = false
            PowerState.forceClose()
            passwordBox.text = ""
            lockContext.currentText = ""
            idleTimer.restart()
            passwordBox.forceActiveFocus()
          }
        }

        function wake() {
          surf.uiVisible = true
          idleTimer.restart()
          if (!IdleManager.wakeGuard)
            passwordBox.forceActiveFocus()
        }

        function goIdle() {
          surf.uiVisible = false
          surf.menuOpen = false
          PowerState.forceClose()
        }

        function openMenu(section) {
          if (surf.menuOpen) {
            surf.menuOpen = false
          } else {
            surf.menuOpen = true
            surf.uiVisible = true
            idleTimer.restart()
            Network.expanded = true
            Network.scan()
          }
        }

        function handleKey(event) {
          if (event.key === Qt.Key_Escape && (surf.menuOpen || PowerState.open)) {
            event.accepted = true
            if (PowerState.open)
              PowerState.requestClose()
            if (surf.menuOpen)
              surf.menuOpen = false
          } else if (PowerState.open) {
            if (event.key === Qt.Key_Up || event.key === Qt.Key_Left) {
              lockPowerTiles.move(-1)
              event.accepted = true
            } else if (event.key === Qt.Key_Down || event.key === Qt.Key_Right) {
              lockPowerTiles.move(1)
              event.accepted = true
            } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
              lockPowerTiles.activate(lockPowerTiles.selIdx)
              event.accepted = true
            } else if (event.key === Qt.Key_Tab) {
              lockPowerTiles.move(1)
              event.accepted = true
            } else {
              surf.wake()
            }
          } else {
            surf.wake()
          }
        }

        Item {
          id: lockBg
          anchors.fill: parent
          clip: true

          layer.enabled: root.blurEnabled && surf.contentShown
          layer.smooth: true
          layer.textureSize: Qt.size(Math.max(1, Math.round(lockBg.width / 2)), Math.max(1, Math.round(lockBg.height / 2)))
          layer.effect: GaussianBlur {
            radius: surf.contentShown ? BlurState.radius : 0
            transparentBorder: true
            cached: true
            Behavior on radius { NumberAnimation { duration: 400; easing.type: Easing.OutCubic } }
          }

          LockWallpaper {
            anchors.fill: parent
            filePath: WallpaperState.effectiveLockPath
            positionX: WallpaperState.lockPositionX
            positionY: WallpaperState.lockPositionY
            visible: !(surf.liquidCover && surf.liquidReady)
            paused: surf.liquidCover && surf.liquidReady
          }

          Loader {
            id: lockLiquidLoader

            anchors.fill: parent
            active: surf.liquidCover
            visible: surf.liquidCover
            sourceComponent: Component {
              LiquidBackground {
                anchors.fill: parent
                filePath: surf.liquidCover ? DynamicTheme.coverPath : ""
                sourceRatio: DynamicTheme.coverRatio
                backgroundColor: M3.surface
                paused: surf.contentShown
                playing: MediaState.playing
              }
            }
          }
        }

        Rectangle {
          anchors.fill: parent
          color: "black"
          opacity: surf.lockWallpaper !== "" ? 0.25 : 0
          visible: opacity > 0.01
        }

        MouseArea {
          anchors.fill: parent
          hoverEnabled: true
          cursorShape: surf.contentShown ? Qt.ArrowCursor : Qt.BlankCursor
          onPositionChanged: surf.wake()
        }

        Rectangle {
          anchors.centerIn: parent
          width: 340
          height: content.height + 48
          radius: M3.shapeExtraLarge
          color: root.blurEnabled ? "transparent" : M3.overlay(M3.surfaceContainer, Theme.surfaceAlpha)
          opacity: surf.contentShown ? 1 : 0
          visible: opacity > 0.01
          Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.OutCubic } }
        }

        ColumnLayout {
          id: content
          anchors.centerIn: parent
          spacing: 8

          ColumnLayout {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 280
            Layout.preferredHeight: surf.contentShown ? implicitHeight : 0
            spacing: 8
            clip: true
            opacity: surf.contentShown ? 1 : 0
            Behavior on Layout.preferredHeight { NumberAnimation { duration: 400; easing.type: Easing.OutCubic } }
            Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.OutCubic } }

            Rectangle {
              Layout.alignment: Qt.AlignHCenter
              visible: AvatarState.path !== ""
              Layout.preferredWidth: 96
              Layout.preferredHeight: 96
              radius: 48
              clip: true
              color: M3.surfaceContainerHighest
              border.color: M3.outlineVariant
              border.width: 2 / (Window.window ? Window.window.devicePixelRatio : 1)
              Image {
                anchors.fill: parent
                source: AvatarState.path !== "" ? Util.fileUrl(AvatarState.path) : ""
                sourceSize.width: 96
                sourceSize.height: 96
                fillMode: Image.PreserveAspectCrop
                asynchronous: true
                cache: true
                smooth: true
              }
            }

            Text {
              Layout.alignment: Qt.AlignHCenter
              Layout.fillWidth: true
              visible: root.displayUser !== ""
              horizontalAlignment: Text.AlignHCenter
              elide: Text.ElideRight
              text: root.displayUser
              color: M3.surfaceVariantOn
              font.pixelSize: 14
              font.family: Theme.fontFamily
            }
          }

          Text {
            id: clock
            property var date: new Date()
            Layout.alignment: Qt.AlignHCenter

            color: M3.surfaceOn
            renderType: Text.NativeRendering
            font.pointSize: 72
            font.family: Theme.fontFamily

            Timer {
              running: LockState.locked
              repeat: true
              interval: 1000
              triggeredOnStart: true

              onTriggered: clock.date = new Date();
            }

            text: {
              const hours = clock.date.getHours().toString().padStart(2, '0');
              const minutes = clock.date.getMinutes().toString().padStart(2, '0');
              return hours + ":" + minutes;
            }
          }

          ColumnLayout {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 280
            Layout.preferredHeight: surf.contentShown ? implicitHeight : 0
            spacing: 8
            clip: true
            opacity: surf.contentShown ? 1 : 0
            Behavior on Layout.preferredHeight { NumberAnimation { duration: 400; easing.type: Easing.OutCubic } }
            Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.OutCubic } }

            Rectangle {
              Layout.alignment: Qt.AlignHCenter
              Layout.preferredWidth: 260
              Layout.preferredHeight: passwordBox.implicitHeight + 20
              color: M3.surfaceContainerHighest
              border.color: lockContext.showFailure ? M3.error : (passwordBox.activeFocus ? M3.primary : M3.outline)
              radius: M3.shapeSmall
              border.width: (passwordBox.activeFocus ? 2 : 1) / (Window.window ? Window.window.devicePixelRatio : 1)

              TextInput {
                id: passwordBox
                anchors.fill: parent
                anchors.margins: 10
                verticalAlignment: TextInput.AlignVCenter
                color: M3.surfaceOn
                font.pixelSize: 14
                font.family: Theme.fontFamily
                selectedTextColor: M3.primaryOn
                selectionColor: M3.alpha(M3.primary, 0.4)
                clip: true
                focus: true
                enabled: !lockContext.unlockInProgress
                echoMode: TextInput.Password
                inputMethodHints: Qt.ImhSensitiveData

                onTextChanged: {
                  lockContext.currentText = passwordBox.text
                  surf.wake()
                }

                Keys.priority: Keys.BeforeItem
                Keys.onPressed: event => surf.handleKey(event)

                onAccepted: {
                  if (passwordBox.text !== "")
                    lockContext.tryUnlock()
                }

                Connections {
                  target: lockContext

                  function onCurrentTextChanged() {
                    passwordBox.text = lockContext.currentText;
                  }
                }
              }
            }

            Text {
              Layout.alignment: Qt.AlignHCenter
              Layout.fillWidth: true
              visible: lockContext.showFailure
              horizontalAlignment: Text.AlignHCenter

              text: "This Password is Incorrect"
              color: M3.error
              font.pixelSize: 12
              font.family: Theme.fontFamily
            }
          }
        }

        Item {
          anchors.top: parent.top
          anchors.left: parent.left
          anchors.right: parent.right
          height: 30
          opacity: surf.contentShown ? 1 : 0
          visible: opacity > 0.01
          Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.OutCubic } }

          LockControls {
            id: lockControls
            anchors.fill: parent
            menuOpen: surf.menuOpen
            onMenuRequested: section => surf.openMenu(section)
          }
        }

        MouseArea {
          anchors.fill: parent
          hoverEnabled: false
          onPressed: function(mouse) {
            if (PowerState.open) {
              const onPower = mouse.x >= lockPowerTiles.x && mouse.x < lockPowerTiles.x + lockPowerTiles.width
                && mouse.y >= lockPowerTiles.y && mouse.y < lockPowerTiles.y + lockPowerTiles.height
              if (!onPower)
                PowerState.requestClose()
            }
            if (surf.menuOpen) {
              const onBtn = mouse.y <= 30 && mouse.x >= surf.width - lockControls.qsBtnWidth
              if (!onBtn) {
                const my = menuClip.y + lockMenu.y
                if (mouse.x < lockMenu.x || mouse.y < my || mouse.y > my + lockMenu.height)
                  surf.menuOpen = false
              }
            }
            surf.wake()
            mouse.accepted = false
          }
        }

        Item {
          anchors.fill: parent
          visible: (PowerState.open || PowerState.closePending) && LockState.locked && surf.contentShown

          PowerMenuTiles {
            id: lockPowerTiles
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            anchors.topMargin: PowerState.open ? 36 : -(height + 250)
            opacity: PowerState.open ? 1 : 0
            Behavior on anchors.topMargin { NumberAnimation { duration: 170; easing.type: Easing.OutExpo } }
            Behavior on opacity { NumberAnimation { duration: 170; easing.type: Easing.OutCubic } }
            open: PowerState.open && LockState.locked
          }
        }

        Connections {
          target: PowerState
          function onOpenChanged() {
            if (PowerState.open) {
              surf.menuOpen = false
              surf.wake()
            }
          }
        }

        VolumeCard {
          id: lockVolume
          anchors.horizontalCenter: parent.horizontalCenter
          anchors.bottom: parent.bottom

          Connections {
            target: Audio
            function onVolChanged() {
              if (LockState.locked && surf.contentShown) {
                lockVolume.show()
                if (ControlState.sliderDrags === 0)
                  Audio.playVolumeSound()
              }
            }
            function onMutedChanged() {
              if (LockState.locked && surf.contentShown) {
                lockVolume.show()
                if (ControlState.sliderDrags === 0)
                  Audio.playVolumeSound()
              }
            }
          }

          Connections {
            target: LockState
            function onLockedChanged() {
              if (!LockState.locked)
                lockVolume.shown = false
            }
          }
        }

        Item {
          id: menuClip
          anchors.fill: parent
          anchors.topMargin: 30
          clip: true

          QsCard {
            id: lockMenu
            anchors.top: parent.top
            anchors.right: parent.right
            anchors.topMargin: Pixel.snap(6, Window.window ? Window.window.devicePixelRatio : 1)
            anchors.rightMargin: Pixel.snap(8, Window.window ? Window.window.devicePixelRatio : 1)
            width: Pixel.snap(356, Window.window ? Window.window.devicePixelRatio : 1)
            height: Pixel.snap(Math.min(lockMenu.contentHeight + 32, 500), Window.window ? Window.window.devicePixelRatio : 1)
            visible: lockMenu.shown
            active: surf.menuOpen && surf.contentShown
            open: surf.menuOpen && surf.contentShown
            onActivity: surf.wake()
            Behavior on height { NumberAnimation { duration: 120; easing.type: Easing.OutCubic } }
          }
        }

        Timer {
          id: idleTimer
          interval: 10000
          onTriggered: surf.goIdle()
        }

        Connections {
          target: LockState
          function onLockedChanged() {
            if (LockState.locked) {
              surf.uiVisible = true
              surf.menuOpen = false
              PowerState.forceClose()
              passwordBox.text = ""
              lockContext.currentText = ""
              idleTimer.restart()
            } else {
              passwordBox.text = ""
              lockContext.currentText = ""
              idleTimer.stop()
              PowerState.forceClose()
            }
          }
        }

        Rectangle {
          anchors.fill: parent
          color: "black"
          opacity: IdleManager.dimmed ? (1 - IdleManager.dimRatio) : 0
          visible: opacity > 0.001
          Behavior on opacity { NumberAnimation { duration: 350 } }
        }

        Item {
          id: wakeGuard
          anchors.fill: parent
          visible: IdleManager.wakeGuard
          focus: IdleManager.wakeGuard

          onVisibleChanged: {
            if (visible) {
              forceActiveFocus()
            } else if (LockState.locked) {
              if (surf.contentShown && !PowerState.open)
                passwordBox.forceActiveFocus()
            }
          }

          Keys.onPressed: function(event) {
            event.accepted = true
            IdleManager.wake()
            if (LockState.locked)
              surf.wake()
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
              if (LockState.locked)
                surf.wake()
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

  component LockWallpaper: Item {
    id: wallpaper

    clip: true

    property string filePath: ""
    property real positionX: 0.5
    property real positionY: 0.5
    property bool paused: false
    property real sourceWidth: 0
    property real sourceHeight: 0

    readonly property string kind: probe.kind
    readonly property real coverScale: sourceWidth > 0 && sourceHeight > 0 && width > 0 && height > 0
      ? Math.max(width / sourceWidth, height / sourceHeight)
      : 1
    readonly property real contentWidth: sourceWidth * coverScale
    readonly property real contentHeight: sourceHeight * coverScale
    readonly property real contentX: (width - contentWidth) * clamp01(positionX)
    readonly property real contentY: (height - contentHeight) * clamp01(positionY)

    function clamp01(value) {
      return Math.min(1, Math.max(0, value))
    }

    function syncVideo() {
      if (videoLoader.item)
        videoLoader.item.syncPlayback()
    }

    onFilePathChanged: {
      sourceWidth = 0
      sourceHeight = 0
    }
    onPausedChanged: syncVideo()
    onVisibleChanged: syncVideo()

    MediaKindProbe {
      id: probe
      path: wallpaper.filePath
    }

    Image {
      id: still
      x: wallpaper.contentX
      y: wallpaper.contentY
      width: wallpaper.contentWidth
      height: wallpaper.contentHeight
      visible: wallpaper.kind === "image"
      asynchronous: true
      cache: false
      fillMode: Image.Stretch
      source: wallpaper.kind === "image" ? Util.fileUrl(wallpaper.filePath) : ""
      sourceSize: {
        const w = Math.max(1, wallpaper.width || 1920)
        const h = Math.max(1, wallpaper.height || 1080)
        const scale = Math.min(1, 1920 / w, 1080 / h)
        return Qt.size(Math.max(1, Math.round(w * scale)), Math.max(1, Math.round(h * scale)))
      }
      onStatusChanged: {
        if (status === Image.Ready) {
          wallpaper.sourceWidth = implicitWidth
          wallpaper.sourceHeight = implicitHeight
        }
      }
    }

    AnimatedImage {
      id: animated
      x: wallpaper.contentX
      y: wallpaper.contentY
      width: wallpaper.contentWidth
      height: wallpaper.contentHeight
      visible: wallpaper.kind === "animated"
      asynchronous: true
      cache: false
      fillMode: Image.Stretch
      playing: !wallpaper.paused
      source: wallpaper.kind === "animated" ? Util.fileUrl(wallpaper.filePath) : ""
      onStatusChanged: {
        if (status === Image.Ready) {
          wallpaper.sourceWidth = implicitWidth
          wallpaper.sourceHeight = implicitHeight
        }
      }
    }

    Loader {
      id: videoLoader
      anchors.fill: parent
      active: wallpaper.kind === "video"
      visible: wallpaper.kind === "video"
      onLoaded: wallpaper.syncVideo()
      sourceComponent: Component {
        Item {
          id: videoItem
          anchors.fill: parent

          function syncPlayback() {
            if (!wallpaper.paused && wallpaper.visible && wallpaper.kind === "video")
              player.play()
            else
              player.pause()
          }

          MediaPlayer {
            id: player
            source: wallpaper.filePath !== "" ? Util.fileUrl(wallpaper.filePath) : ""
            loops: MediaPlayer.Infinite
            videoOutput: videoOut
            audioOutput: AudioOutput {
              muted: true
              volume: 0
            }
            onSourceChanged: videoItem.syncPlayback()
          }

          VideoOutput {
            id: videoOut
            x: wallpaper.contentX
            y: wallpaper.contentY
            width: wallpaper.contentWidth
            height: wallpaper.contentHeight
            fillMode: VideoOutput.Stretch
            onSourceRectChanged: {
              if (sourceRect.width > 0 && sourceRect.height > 0) {
                wallpaper.sourceWidth = sourceRect.width
                wallpaper.sourceHeight = sourceRect.height
              }
            }
          }
        }
      }
    }
  }

  component LockContext: Scope {
    id: root
    signal unlocked()
    signal failed()

    property string currentText: ""
    property bool unlockInProgress: false
    property bool showFailure: false

    onCurrentTextChanged: showFailure = false;

    function tryUnlock() {
      if (currentText === "") return;

      root.unlockInProgress = true;
      pam.start();
    }

    PamContext {
      id: pam

      config: "login"

      onPamMessage: {
        if (this.responseRequired) {
          this.respond(root.currentText);
        }
      }

      onCompleted: result => {
        if (result == PamResult.Success) {
          root.unlocked();
        } else {
          root.currentText = "";
          root.showFailure = true;
          root.failed();
        }

        root.unlockInProgress = false;
      }
    }
  }
}
