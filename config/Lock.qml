import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Fusion
import Qt5Compat.GraphicalEffects
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Services.Pam

Scope {
  id: root

  property string displayUser: Quickshell.env("USER") || ""
  property bool blurEnabled: true

  IpcHandler {
    target: "lock"
    function lock() { LockState.locked = true }
    function toggleBlur() { root.blurEnabled = !root.blurEnabled }
    function setBlur(v: bool) { root.blurEnabled = v }
  }

  LockContext {
    id: lockContext

    onUnlocked: {
      LockState.locked = false;
    }
  }

  WlSessionLock {
    id: lock
    locked: LockState.locked

      surface: Component {
      WlSessionLockSurface {
        id: surf
        color: Theme.lockBg

        property bool graceActive: false
        property bool uiVisible: true
        property string lockWallpaper: WallpaperState.effectiveLockPath
        property bool menuOpen: false
        readonly property bool contentShown: surf.uiVisible && !surf.graceActive

        function layoutLockImage(img) {
          if (lockBg.width <= 0 || lockBg.height <= 0)
            return
          if (!img || img.status !== Image.Ready) {
            if (img) {
              img.x = 0
              img.y = 0
              img.width = lockBg.width
              img.height = lockBg.height
            }
            return
          }
          var iw = img.implicitWidth
          var ih = img.implicitHeight
          if (iw <= 0 || ih <= 0)
            return
          var scale = Math.max(lockBg.width / iw, lockBg.height / ih)
          var dw = iw * scale
          var dh = ih * scale
          var px = Util.clamp01(WallpaperState.lockPositionX)
          var py = Util.clamp01(WallpaperState.lockPositionY)
          img.width = dw
          img.height = dh
          img.x = (lockBg.width - dw) * px
          img.y = (lockBg.height - dh) * py
        }

        function layoutAllLock() {
          surf.layoutLockImage(lockImgA)
          surf.layoutLockImage(lockImgB)
        }

        function showLock(path) {
          if (!path || path === "")
            return
          const back = lockBg.frontIsA ? lockImgB : lockImgA
          const front = lockBg.frontIsA ? lockImgA : lockImgB
          if (String(front.source) === Util.fileUrl(path))
            return
          back.source = Util.fileUrl(path)
          lockBg.pending = back
          if (back.status === Image.Ready) {
            surf.layoutLockImage(back)
            lockBg.pending = null
            lockBg.frontIsA = back === lockImgA
            lockImgA.opacity = back === lockImgA ? 1 : 0
            lockImgB.opacity = back === lockImgB ? 1 : 0
          }
        }

        function wake() {
          if (surf.graceActive)
            return
          surf.uiVisible = true
          idleTimer.restart()
          passwordBox.forceActiveFocus()
        }

        function goIdle() {
          if (surf.graceActive)
            return
          surf.uiVisible = false
          surf.menuOpen = false
          PowerState.forceClose()
        }

        function openMenu(section) {
          if (surf.graceActive)
            return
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

        Connections {
          target: WallpaperState
          function onEffectiveLockPathChanged() {
            surf.showLock(WallpaperState.effectiveLockPath)
          }
          function onLockPositionXChanged() { surf.layoutAllLock() }
          function onLockPositionYChanged() { surf.layoutAllLock() }
          function onPathChanged() {
            if (WallpaperState.lockPath === "")
              surf.showLock(WallpaperState.path)
          }
        }

        Item {
          id: lockBg
          anchors.fill: parent
          clip: true

          property bool frontIsA: true
          property var pending: null

          layer.enabled: root.blurEnabled && surf.contentShown
          layer.smooth: true
          layer.textureSize: Qt.size(Math.max(1, Math.round(lockBg.width / 2)), Math.max(1, Math.round(lockBg.height / 2)))
          layer.effect: GaussianBlur {
            radius: surf.contentShown ? BlurState.radius : 0
            transparentBorder: true
            cached: true
            Behavior on radius { NumberAnimation { duration: 400; easing.type: Easing.OutCubic } }
          }

          onWidthChanged: surf.layoutAllLock()
          onHeightChanged: surf.layoutAllLock()
          Component.onCompleted: surf.showLock(WallpaperState.effectiveLockPath)

          Image {
            id: lockImgA
            fillMode: Image.Stretch
            asynchronous: true
            cache: false
            sourceSize: Qt.size(Math.max(1, Math.round(lockBg.width || 1920)), Math.max(1, Math.round(lockBg.height || 1080)))
            opacity: 0
            Behavior on opacity { NumberAnimation { duration: 500; easing.type: Easing.OutCubic } }
            onStatusChanged: {
              if (status === Image.Ready) {
                surf.layoutLockImage(lockImgA)
                if (lockBg.pending === lockImgA) {
                  lockBg.pending = null
                  lockBg.frontIsA = true
                  lockImgA.opacity = 1
                  lockImgB.opacity = 0
                }
              } else if (status === Image.Error && lockBg.pending === lockImgA) {
                lockBg.pending = null
              }
            }
          }

          Image {
            id: lockImgB
            fillMode: Image.Stretch
            asynchronous: true
            cache: false
            sourceSize: Qt.size(Math.max(1, Math.round(lockBg.width || 1920)), Math.max(1, Math.round(lockBg.height || 1080)))
            opacity: 0
            Behavior on opacity { NumberAnimation { duration: 500; easing.type: Easing.OutCubic } }
            onStatusChanged: {
              if (status === Image.Ready) {
                surf.layoutLockImage(lockImgB)
                if (lockBg.pending === lockImgB) {
                  lockBg.pending = null
                  lockBg.frontIsA = false
                  lockImgB.opacity = 1
                  lockImgA.opacity = 0
                }
              } else if (status === Image.Error && lockBg.pending === lockImgB) {
                lockBg.pending = null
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

        ShaderEffect {
          anchors.fill: parent
          opacity: 0.09
          visible: LockState.locked && surf.contentShown
          fragmentShader: "varying highp vec2 qt_TexCoord0; float hash(highp vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); } void main() { float g = hash(qt_TexCoord0 * vec2(1920.0, 1080.0)); gl_FragColor = vec4(vec3(g), 1.0); }"
        }

        MouseArea {
          anchors.fill: parent
          hoverEnabled: true
          cursorShape: surf.contentShown ? Qt.ArrowCursor : Qt.BlankCursor
          onPositionChanged: {
            if (graceActive)
              LockState.locked = false
            else
              surf.wake()
          }
        }

        Rectangle {
          id: loginCard
          anchors.centerIn: parent
          width: 340
          height: content.height + 48
          color: root.blurEnabled ? "transparent" : Theme.bg
          opacity: surf.contentShown ? 1 : 0
          visible: opacity > 0.01
          Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.OutCubic } }
        }

        ColumnLayout {
          id: content
          anchors.centerIn: parent
          spacing: 8

          ColumnLayout {
            id: topBlock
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
              color: Theme.bgAlt
              border.color: Theme.outline
              border.width: 2
              Image {
                anchors.fill: parent
                source: AvatarState.path !== "" ? Util.fileUrl(AvatarState.path) : ""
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
              color: Theme.muted
              font.pixelSize: 14
              font.family: Theme.fontFamily
            }
          }

          Text {
            id: clock
            property var date: new Date()
            Layout.alignment: Qt.AlignHCenter

            color: Theme.fg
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
            id: bottomBlock
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 280
            Layout.preferredHeight: surf.contentShown ? implicitHeight : 0
            spacing: 8
            clip: true
            opacity: surf.contentShown ? 1 : 0
            Behavior on Layout.preferredHeight { NumberAnimation { duration: 400; easing.type: Easing.OutCubic } }
            Behavior on opacity { NumberAnimation { duration: 250; easing.type: Easing.OutCubic } }

            TextField {
              id: passwordBox
              Layout.alignment: Qt.AlignHCenter

              implicitWidth: 260
              padding: 10

              color: Theme.fg
              font.pixelSize: 14
              font.family: Theme.fontFamily
              selectedTextColor: Theme.bg
              selectionColor: Theme.fg

              background: Rectangle {
                color: Theme.bg
                border.color: lockContext.showFailure ? Theme.error : Theme.outline
                border.width: 1
              }

              focus: true
              enabled: !lockContext.unlockInProgress
              echoMode: TextInput.Password
              inputMethodHints: Qt.ImhSensitiveData

              onTextChanged: {
                lockContext.currentText = passwordBox.text
                surf.wake()
              }

              Keys.onPressed: surf.wake()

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

            Text {
              Layout.alignment: Qt.AlignHCenter
              Layout.fillWidth: true
              visible: lockContext.showFailure
              horizontalAlignment: Text.AlignHCenter

              text: "This Password is Incorrect"
              color: Theme.error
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

          Bar {
            id: lockBar
            rightOnly: true
            menuOpen: surf.menuOpen
            onMenuRequested: section => surf.openMenu(section)
          }
        }

        MouseArea {
          anchors.fill: parent
          hoverEnabled: false
          onPressed: function(mouse) {
            if (graceActive) {
              LockState.locked = false
            } else {
              if (PowerState.open) {
                const onPower = mouse.x >= lockPowerTiles.x && mouse.x < lockPowerTiles.x + lockPowerTiles.width
                  && mouse.y >= lockPowerTiles.y && mouse.y < lockPowerTiles.y + lockPowerTiles.height
                if (!onPower)
                  PowerState.requestClose()
              }
              if (surf.menuOpen) {
                const onBtn = mouse.y <= 30 && mouse.x >= surf.width - lockBar.qsBtnWidth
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
        }

        Item {
          id: powerClip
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
            anchors.topMargin: 6
            anchors.rightMargin: 8
            width: 356
            height: Math.min(lockMenu.contentHeight + 28, 500)
            visible: lockMenu.slideProg > 0
            active: surf.menuOpen && surf.contentShown
            open: surf.menuOpen && surf.contentShown
            onActivity: surf.wake()
            Behavior on height { NumberAnimation { duration: 120; easing.type: Easing.OutCubic } }
          }
        }

        Text {
          visible: graceActive
          anchors.horizontalCenter: parent.horizontalCenter
          anchors.verticalCenter: parent.verticalCenter
          text: "Move your mouse or press any key to unlock"
          color: Theme.muted
          font.pixelSize: 13
          font.family: Theme.fontFamily
        }

        Timer {
          id: graceTimer
          interval: 5000
          onTriggered: {
            graceActive = false
            idleTimer.restart()
            passwordBox.forceActiveFocus()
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
              graceActive = true
              surf.uiVisible = true
              surf.menuOpen = false
              PowerState.forceClose()
              passwordBox.text = ""
              lockContext.currentText = ""
              graceTimer.restart()
              idleTimer.stop()
            } else {
              graceActive = false
              passwordBox.text = ""
              lockContext.currentText = ""
              graceTimer.stop()
              idleTimer.stop()
              PowerState.forceClose()
            }
          }
        }

        Keys.onPressed: function(event) {
          if (event.key === Qt.Key_Escape && (surf.menuOpen || PowerState.open) && !graceActive) {
            event.accepted = true
            if (PowerState.open)
              PowerState.requestClose()
            if (surf.menuOpen)
              surf.menuOpen = false
          } else if (graceActive) {
            LockState.locked = false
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

        Rectangle {
          anchors.fill: parent
          color: "black"
          opacity: IdleManager.dimmed ? (1 - IdleManager.dimRatio) : 0
          visible: opacity > 0.001
          Behavior on opacity { NumberAnimation { duration: 350 } }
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
