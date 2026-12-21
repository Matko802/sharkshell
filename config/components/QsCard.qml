import QtQuick
import QtQuick.Window
import Quickshell
import Quickshell.Io
import QtQuick.Layouts
import Quickshell.Bluetooth
import qs.daemons
import qs.services
import qs.utils

Rectangle {
  id: card

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
  readonly property color qsTile: M3.surfaceContainerHighest
  readonly property color qsAccent: M3.primary
  readonly property color qsAccentForeground: M3.primaryOn
  readonly property color qsOn: M3.surfaceOn
  readonly property color qsMuted: M3.surfaceVariantOn
  readonly property color qsError: M3.error
  readonly property color qsTrack: M3.secondaryContainer
  readonly property string qsFont: Theme.fontFamily
  readonly property var optionalTileIds: [
    "bluetooth",
    "performance",
    "dnd",
    "darkMode",
    "staticRgb",
    "transparency",
    "pauseWallpaper",
    "visualizer",
    "stayAwake"
  ]
  readonly property string tilesPath: Quickshell.env("HOME") + "/.cache/sharkshell/qs-tiles.json"
  readonly property real tileSlotSize: Math.max(0, (flick.width - 24) / 4)
  readonly property bool hasAvailableTiles: card.optionalTileIds.some(id => !card.isTileAdded(id))

  property bool active: true
  property bool swallowClicks: false
  property bool open: false
  property bool surfaceBlur: true
  property bool editing: false
  property var tiles: [{ id: "wifi", span: 2 }, { id: "bluetooth", span: 1 }]
  property real restY: 0
  property string dragTileId: ""
  property int dragFromIndex: -1
  property int dragTargetIndex: -1
  property real dragStartY: 0
  property real dragDeltaY: 0
  readonly property real editRowStep: 38
  readonly property real contentHeight: qs.implicitHeight
  readonly property bool shown: card.offsetScale < 1
  property real offsetScale: card.open ? 0 : 1
  Behavior on offsetScale {
    Anim {}
  }
  onEditingChanged: {
    if (!card.editing)
      card.cancelTileDrag()
  }

  signal activity()

  function anyEthernetConnected() {
    for (let i = 0; i < Network.ethDevices.length; i++) {
      if (Network.ethChecked(Network.ethDevices[i].name))
        return true
    }
    return false
  }

  function networkIcon() {
    if (!Network.wifiPresent)
      return "network-wired"
    if (Network.kind === "eth")
      return "network-wired"
    if (Network.wifiToggleChecked)
      return Network.sigIcon(Network.sig)
    return "wifi-off"
  }

  function networkChecked() {
    if (Network.wifiPresent)
      return Network.wifiToggleChecked
    return card.anyEthernetConnected()
  }

  function networkCircleClicked() {
    card.activity()
    if (Network.wifiPresent)
      Network.toggleWifi()
    else
      Network.expanded = !Network.expanded
  }

  function networkBodyClicked() {
    card.activity()
    if (Network.wifiPresent && !Network.wifiToggleChecked)
      Network.toggleWifi()
    Network.expanded = !Network.expanded
  }

  function tileLabel(id) {
    if (id === "wifi")
      return Network.wifiPresent ? "Wi-Fi" : "Ethernet"
    if (id === "bluetooth")
      return "Bluetooth"
    if (id === "performance")
      return "Performance"
    if (id === "dnd")
      return "Do Not Disturb"
    if (id === "darkMode")
      return "Dark Mode"
    if (id === "staticRgb")
      return "Static Colors"
    if (id === "transparency")
      return "Transparency"
    if (id === "pauseWallpaper")
      return "Pause Wallpaper"
    if (id === "visualizer")
      return "Visualizer"
    if (id === "stayAwake")
      return "Stay Awake"
    return id
  }

  function tileIcon(id) {
    if (id === "wifi")
      return card.networkIcon()
    if (id === "bluetooth")
      return qs.bluetoothOn ? "bluetooth" : "bluetooth-off"
    if (id === "performance")
      return PerfMode.mode === "performance" ? "cpu" : (PerfMode.mode === "power-saver" ? "hibernate" : "tune")
    if (id === "dnd")
      return "do-not-disturb-on"
    if (id === "darkMode")
      return DynamicTheme.darkMode ? "dark-mode" : "light-mode"
    if (id === "staticRgb")
      return "brightness"
    if (id === "transparency")
      return "opacity"
    if (id === "pauseWallpaper")
      return WallpaperState.pauseMode === "off" ? "player-play" : "player-pause"
    if (id === "visualizer")
      return "equalizer"
    if (id === "stayAwake")
      return IdleManager.stayAwake ? "coffee" : "coffee-off"
    return "settings"
  }

  function tileChecked(id) {
    if (id === "wifi")
      return card.networkChecked()
    if (id === "bluetooth")
      return qs.bluetoothOn
    if (id === "performance")
      return PerfMode.mode === "performance"
    if (id === "dnd")
      return NotificationServer.dnd
    if (id === "darkMode")
      return DynamicTheme.darkMode
    if (id === "staticRgb")
      return StaticRgbState.enabled
    if (id === "transparency")
      return TransparencyState.transparent
    if (id === "pauseWallpaper")
      return WallpaperState.pauseMode !== "off"
    if (id === "visualizer")
      return VisualizerState.topbar
    if (id === "stayAwake")
      return IdleManager.stayAwake
    return false
  }

  function tileInteractive(id) {
    if (id === "wifi")
      return true
    if (id === "bluetooth")
      return qs.bluetoothAvailable
    if (id === "staticRgb")
      return StaticRgbState.available
    if (id === "visualizer")
      return VisualizerState.visualizerAvailable
    return true
  }

  function toggleTile(id) {
    if (!card.tileInteractive(id))
      return
    if (id === "wifi")
      return
    if (id === "bluetooth")
      qs.toggleBluetooth()
    else if (id === "performance")
      PerfMode.cycle()
    else if (id === "dnd")
      NotificationServer.toggleDnd()
    else if (id === "darkMode")
      DynamicTheme.toggleDarkMode()
    else if (id === "staticRgb")
      StaticRgbState.setEnabled(!StaticRgbState.enabled)
    else if (id === "transparency")
      TransparencyState.toggle()
    else if (id === "pauseWallpaper")
      WallpaperState.setPauseMode(WallpaperState.pauseMode === "off" ? "fullscreen" : "off")
    else if (id === "visualizer")
      VisualizerState.toggleTopbar()
    else if (id === "stayAwake")
      IdleManager.stayAwake = !IdleManager.stayAwake
  }

  function sanitizeTiles(arr) {
    const out = []
    const valid = ["wifi", ...card.optionalTileIds]
    if (Array.isArray(arr)) {
      for (let i = 0; i < arr.length; i++) {
        const item = arr[i]
        if (!item || typeof item !== "object")
          continue
        const id = String(item.id || "")
        if (valid.indexOf(id) < 0 || out.some(t => t.id === id))
          continue
        out.push({ id: id, span: id === "wifi" || parseInt(item.span, 10) === 2 ? 2 : 1 })
      }
    }
    if (!out.some(t => t.id === "wifi"))
      out.unshift({ id: "wifi", span: 2 })
    return out
  }

  function saveTiles() {
    tilesFile.setText(JSON.stringify(card.tiles))
  }

  function addTile(id) {
    if (card.optionalTileIds.indexOf(id) < 0 || card.isTileAdded(id))
      return
    card.tiles = [...card.tiles, { id: id, span: 1 }]
    card.saveTiles()
  }

  function removeTile(id) {
    if (id === "wifi")
      return
    card.tiles = card.tiles.filter(t => t.id !== id)
    card.saveTiles()
  }

  function setTileSpan(id, span) {
    if (id === "wifi")
      return
    const value = span === 2 ? 2 : 1
    card.tiles = card.tiles.map(t => t.id === id ? { id: t.id, span: value } : t)
    card.saveTiles()
  }

  function canMoveTile(id, delta) {
    const i = card.tileIndex(id)
    if (i < 0)
      return false
    const target = i + delta
    return target >= 0 && target < card.tiles.length
  }

  function moveTileTo(id, target) {
    const i = card.tileIndex(id)
    if (i < 0 || target < 0 || target >= card.tiles.length || i === target)
      return
    const next = [...card.tiles]
    const item = next.splice(i, 1)[0]
    next.splice(target, 0, item)
    card.tiles = next
    card.saveTiles()
  }

  function moveTile(id, delta) {
    const i = card.tileIndex(id)
    if (i < 0)
      return
    card.moveTileTo(id, i + delta)
  }

  function beginTileDrag(id, y) {
    const i = card.tileIndex(id)
    if (i < 0)
      return
    card.dragTileId = id
    card.dragFromIndex = i
    card.dragTargetIndex = i
    card.dragStartY = y
    card.dragDeltaY = 0
  }

  function updateTileDrag(y) {
    if (card.dragTileId === "")
      return
    card.dragDeltaY = y - card.dragStartY
    const steps = Math.round(card.dragDeltaY / card.editRowStep)
    card.dragTargetIndex = Math.max(0, Math.min(card.tiles.length - 1, card.dragFromIndex + steps))
  }

  function cancelTileDrag() {
    card.dragTileId = ""
    card.dragFromIndex = -1
    card.dragTargetIndex = -1
    card.dragStartY = 0
    card.dragDeltaY = 0
  }

  function endTileDrag() {
    if (card.dragTileId === "")
      return
    const id = card.dragTileId
    const target = card.dragTargetIndex
    card.cancelTileDrag()
    card.moveTileTo(id, target)
  }

  function tileIndex(id) {
    for (let i = 0; i < card.tiles.length; i++) {
      if (card.tiles[i].id === id)
        return i
    }
    return -1
  }

  function isTileAdded(id) {
    return card.tileIndex(id) >= 0
  }

  function tileSpan(id) {
    if (id === "wifi")
      return 2
    const i = card.tileIndex(id)
    if (i >= 0 && card.tiles[i].span === 2)
      return 2
    return 1
  }

  FileView {
    id: tilesFile
    path: card.tilesPath
    watchChanges: false
    printErrors: false
    onLoaded: {
      const raw = text().trim()
      if (raw === "")
        return
      try {
        card.tiles = card.sanitizeTiles(JSON.parse(raw))
      } catch (e) {}
    }
  }

  Process {
    running: true
    command: ["mkdir", "-p", Quickshell.env("HOME") + "/.cache/sharkshell"]
  }

  color: M3.overlay(M3.surfaceContainerLow, card.surfaceBlur ? Theme.surfaceAlpha : 1)
  border.color: M3.borderActive
  border.width: Pixel.hairline(card.dpr)
  radius: M3.shapeExtraLarge
  antialiasing: true
  clip: true

  y: card.restY - (card.height + card.restY + 8) * card.offsetScale
  opacity: TransparencyState.transparent ? 1 : 1 - card.offsetScale

  MouseArea {
    anchors.fill: parent
    enabled: card.swallowClicks
  }

  Flickable {
    id: flick
    anchors.fill: parent
    anchors.margins: Pixel.snap(16, card.dpr)
    contentWidth: flick.width
    contentHeight: qs.height
    clip: true
    interactive: card.dragTileId === ""
    boundsBehavior: Flickable.StopAtBounds
    flickableDirection: Flickable.VerticalFlick

    ColumnLayout {
      id: qs
      width: flick.width
      spacing: 10

      property bool active: card.active
      property string pwFor: ""
      readonly property bool bluetoothAvailable: !!Bluetooth.defaultAdapter
      readonly property bool bluetoothOn: qs.bluetoothAvailable && Bluetooth.defaultAdapter.enabled

      onActiveChanged: {
        if (active) {
          Network.expanded = false
          qs.pwFor = ""
          card.editing = false
          card.cancelTileDrag()
        }
      }

      function toggleBluetooth() {
        const adapter = Bluetooth.defaultAdapter
        if (adapter)
          adapter.enabled = !adapter.enabled
      }

      function submitPw() {
        if (qs.pwFor === "")
          return
        Network.connectTo(qs.pwFor, pwInput.text)
        qs.pwFor = ""
      }

      Timer {
        running: Network.wifiPresent && Network.wifiToggleChecked && qs.active
        interval: 15000
        repeat: true
        triggeredOnStart: true
        onTriggered: Network.scan()
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 30
        spacing: 4

        RoundIconButton {
          diameter: 30
          iconSize: 19
          icon: "settings"
          fgColor: card.qsOn
          onClicked: {
            card.activity()
            SettingsState.openTab(0, Window.window)
          }
        }

        RoundIconButton {
          diameter: 30
          iconSize: 18
          icon: card.editing ? "check" : "edit"
          bgColor: card.editing ? card.qsAccent : "transparent"
          fgColor: card.editing ? card.qsAccentForeground : card.qsOn
          onClicked: {
            card.activity()
            card.editing = !card.editing
            if (card.editing)
              Network.expanded = false
          }
        }

        Item {
          Layout.fillWidth: true
          Layout.preferredHeight: 1
        }

        RoundIconButton {
          diameter: 30
          iconSize: 20
          icon: "more-vert"
          bgColor: card.qsAccent
          fgColor: card.qsAccentForeground
          onClicked: {
            card.activity()
            SettingsState.openTab(1, Window.window)
          }
        }

        RoundIconButton {
          diameter: 30
          iconSize: 19
          icon: "shutdown"
          fgColor: card.qsOn
          onClicked: {
            card.activity()
            ControlState.close()
            Quickshell.execDetached(["sharkshell", "ipc", "call", "power", "toggle"])
          }
        }

        RoundIconButton {
          diameter: 30
          iconSize: 20
          icon: "expand-more"
          fgColor: card.qsOn
          onClicked: {
            card.activity()
            ControlState.close()
          }
        }
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 36
        spacing: 10

        RoundIconButton {
          diameter: 36
          iconSize: 20
          icon: Audio.icon
          bgColor: (Audio.muted || Audio.vol <= 0) ? M3.errorContainer : M3.secondaryContainer
          fgColor: (Audio.muted || Audio.vol <= 0) ? M3.errorContainerOn : M3.secondaryContainerOn
          onClicked: {
            card.activity()
            Audio.toggleMute()
          }
        }

        CSlider {
          id: volSlider
          Layout.fillWidth: true
          Layout.preferredHeight: 36
          Layout.alignment: Qt.AlignVCenter
          wavy: true
          value: Audio.vol < 0 ? 0 : Audio.vol / 100
          onUserSet: v => {
            card.activity()
            Audio.setVol(v * 100)
          }
        }

        Text {
          text: Math.max(0, Math.round(volSlider.shown * 100)) + "%"
          color: (Audio.muted || Audio.vol <= 0) ? card.qsMuted : card.qsAccent
          font.family: card.qsFont
          font.pixelSize: M3.labelLarge
          font.weight: Font.Medium
          font.features: ({ "tnum": 1 })
          Layout.preferredWidth: 40
          Layout.minimumWidth: 40
          Layout.maximumWidth: 40
          horizontalAlignment: Text.AlignRight
          verticalAlignment: Text.AlignVCenter
        }
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 36
        spacing: 10

        RoundIconButton {
          diameter: 36
          iconSize: 20
          icon: Audio.micIcon
          bgColor: Audio.micMuted ? M3.errorContainer : M3.secondaryContainer
          fgColor: Audio.micMuted ? M3.errorContainerOn : M3.secondaryContainerOn
          onClicked: {
            card.activity()
            Audio.toggleMicMute()
          }
        }

        CSlider {
          id: micSlider
          Layout.fillWidth: true
          Layout.preferredHeight: 36
          Layout.alignment: Qt.AlignVCenter
          wavy: true
          value: Audio.micVol < 0 ? 0 : Audio.micVol / 100
          onUserSet: v => {
            card.activity()
            Audio.setMicVol(v * 100)
          }
        }

        Text {
          text: Math.max(0, Math.round(micSlider.shown * 100)) + "%"
          color: Audio.micMuted ? card.qsMuted : card.qsAccent
          font.family: card.qsFont
          font.pixelSize: M3.labelLarge
          font.weight: Font.Medium
          font.features: ({ "tnum": 1 })
          Layout.preferredWidth: 40
          Layout.minimumWidth: 40
          Layout.maximumWidth: 40
          horizontalAlignment: Text.AlignRight
          verticalAlignment: Text.AlignVCenter
        }
      }

      RowLayout {
        visible: BrightnessState.available
        Layout.fillWidth: true
        Layout.preferredHeight: 36
        spacing: 10

        Rectangle {
          Layout.preferredWidth: 36
          Layout.preferredHeight: 36
          radius: Math.min(width / 2, M3.shapeFull)
          color: M3.secondaryContainer

          QIcon {
            anchors.centerIn: parent
            name: BrightnessState.bright < 0.25 ? "brightness-low" : "brightness-high"
            size: 20
            color: M3.secondaryContainerOn
          }
        }

        CSlider {
          id: brightSlider
          Layout.fillWidth: true
          Layout.preferredHeight: 36
          Layout.alignment: Qt.AlignVCenter
          value: BrightnessState.bright < 0 ? 0 : BrightnessState.bright
          onUserSet: v => {
            card.activity()
            BrightnessState.set(v)
          }
        }

        Text {
          text: Math.max(0, Math.round(brightSlider.shown * 100)) + "%"
          color: card.qsAccent
          font.family: card.qsFont
          font.pixelSize: M3.labelLarge
          font.weight: Font.Medium
          font.features: ({ "tnum": 1 })
          Layout.preferredWidth: 40
          Layout.minimumWidth: 40
          Layout.maximumWidth: 40
          horizontalAlignment: Text.AlignRight
          verticalAlignment: Text.AlignVCenter
        }
      }

      GridLayout {
        id: tileGrid
        visible: card.editing || Network.wifiPresent || Network.ethDevices.length > 0 || card.tiles.length > 0
        Layout.fillWidth: true
        columns: 4
        columnSpacing: 8
        rowSpacing: 8

        Repeater {
          model: card.tiles
          delegate: TileButton {
            required property var modelData
            readonly property bool networkTile: modelData.id === "wifi"

            visible: !networkTile || Network.wifiPresent || Network.ethDevices.length > 0
            wide: networkTile || modelData.span === 2
            slotSize: card.tileSlotSize
            Layout.fillWidth: true
            Layout.columnSpan: wide ? 2 : 1
            Layout.preferredHeight: card.tileSlotSize
            Layout.minimumHeight: card.tileSlotSize
            Layout.maximumHeight: card.tileSlotSize
            icon: card.tileIcon(modelData.id)
            label: card.tileLabel(modelData.id)
            checked: card.tileChecked(modelData.id)
            interactive: networkTile ? true : card.tileInteractive(modelData.id)
            accent: card.qsAccent
            accentForeground: card.qsAccentForeground
            tileColor: card.qsTile
            tileForeground: card.qsOn
            onCircleClicked: {
              if (networkTile) {
                card.networkCircleClicked()
                return
              }
              card.activity()
              card.toggleTile(modelData.id)
            }
            onBodyClicked: {
              if (networkTile) {
                card.networkBodyClicked()
                return
              }
              card.activity()
              card.toggleTile(modelData.id)
            }
          }
        }
      }

      Rectangle {
        visible: card.editing
        Layout.fillWidth: true
        implicitHeight: editInner.implicitHeight + 20
        radius: M3.shapeExtraLarge
        color: card.qsTile

        ColumnLayout {
          id: editInner
          anchors.left: parent.left
          anchors.right: parent.right
          anchors.top: parent.top
          anchors.margins: 10
          spacing: 2

          RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 26
            spacing: 6

            Label {
              text: "Edit Quick Settings"
              color: card.qsOn
              font.pixelSize: 12
              font.weight: Font.DemiBold
              Layout.alignment: Qt.AlignVCenter
            }

            Label {
              text: "Drag to reorder, resize, add, or remove tiles"
              color: card.qsMuted
              font.pixelSize: 10
              Layout.fillWidth: true
              elide: Text.ElideRight
              Layout.alignment: Qt.AlignVCenter
            }
          }

          Repeater {
            model: card.tiles
            delegate: Rectangle {
              id: activeRow

              required property var modelData
              readonly property string tileId: modelData.id
              readonly property bool fixed: tileId === "wifi"
              readonly property bool canMoveUp: card.canMoveTile(tileId, -1)
              readonly property bool canMoveDown: card.canMoveTile(tileId, 1)
              readonly property int rowIndex: card.tileIndex(tileId)
              readonly property bool dragging: card.dragTileId === tileId
              readonly property real dragShift: {
                if (card.dragTileId === "" || dragging)
                  return 0
                const from = card.dragFromIndex
                const to = card.dragTargetIndex
                if (from < to && rowIndex > from && rowIndex <= to)
                  return -card.editRowStep
                if (from > to && rowIndex >= to && rowIndex < from)
                  return card.editRowStep
                return 0
              }

              Layout.fillWidth: true
              implicitHeight: 36
              radius: Math.min(implicitHeight / 2, M3.shapeFull)
              color: dragging
                ? Qt.rgba(card.qsAccent.r, card.qsAccent.g, card.qsAccent.b, 0.16)
                : (activeHover.containsMouse ? Qt.rgba(card.qsOn.r, card.qsOn.g, card.qsOn.b, 0.06) : "transparent")
              z: dragging ? 10 : 0
              opacity: dragging ? 0.92 : 1

              Behavior on color {
                ColorAnimation {
                  duration: M3.motionExpressiveFastEffects
                }
              }

              transform: Translate {
                y: activeRow.dragging ? card.dragDeltaY : activeRow.dragShift
              }

              MouseArea {
                id: activeHover
                anchors.fill: parent
                hoverEnabled: true
                acceptedButtons: Qt.LeftButton
                preventStealing: true
                cursorShape: activeRow.dragging ? Qt.ClosedHandCursor : Qt.OpenHandCursor

                property real pressY: 0
                property bool dragging: false

                onPressed: mouse => {
                  pressY = activeRow.mapToItem(editInner, mouse.x, mouse.y).y
                  dragging = false
                }
                onPositionChanged: mouse => {
                  if (!pressed)
                    return
                  const y = activeRow.mapToItem(editInner, mouse.x, mouse.y).y
                  if (!dragging) {
                    if (Math.abs(y - pressY) < 6)
                      return
                    dragging = true
                    card.activity()
                    card.beginTileDrag(activeRow.tileId, pressY)
                  }
                  card.updateTileDrag(y)
                }
                onReleased: {
                  if (dragging)
                    card.endTileDrag()
                  dragging = false
                }
                onCanceled: {
                  if (dragging)
                    card.cancelTileDrag()
                  dragging = false
                }
              }

              RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 4
                anchors.rightMargin: 3
                spacing: 5

                Item {
                  Layout.preferredWidth: 14
                  Layout.preferredHeight: 24
                  Layout.alignment: Qt.AlignVCenter

                  QIcon {
                    anchors.centerIn: parent
                    name: "drag-indicator"
                    size: 14
                    color: activeRow.dragging ? card.qsAccent : card.qsMuted
                  }
                }

                Item {
                  Layout.preferredWidth: 24
                  Layout.preferredHeight: 24
                  Layout.alignment: Qt.AlignVCenter

                  QIcon {
                    anchors.centerIn: parent
                    name: card.tileIcon(activeRow.tileId)
                    size: 15
                    color: card.tileChecked(activeRow.tileId) ? card.qsAccent : card.qsMuted
                  }
                }

                Label {
                  text: card.tileLabel(activeRow.tileId)
                  color: card.qsOn
                  font.pixelSize: 12
                  font.weight: Font.Medium
                  Layout.fillWidth: true
                  elide: Text.ElideRight
                  Layout.alignment: Qt.AlignVCenter
                }

                RoundIconButton {
                  diameter: 22
                  iconSize: 13
                  icon: "pan-up"
                  fgColor: card.qsMuted
                  enabled: activeRow.canMoveUp
                  opacity: activeRow.canMoveUp ? 1 : 0.35
                  Layout.alignment: Qt.AlignVCenter
                  onClicked: {
                    card.activity()
                    card.moveTile(activeRow.tileId, -1)
                  }
                }

                RoundIconButton {
                  diameter: 22
                  iconSize: 13
                  icon: "pan-down"
                  fgColor: card.qsMuted
                  enabled: activeRow.canMoveDown
                  opacity: activeRow.canMoveDown ? 1 : 0.35
                  Layout.alignment: Qt.AlignVCenter
                  onClicked: {
                    card.activity()
                    card.moveTile(activeRow.tileId, 1)
                  }
                }

                Rectangle {
                  visible: !activeRow.fixed
                  Layout.preferredWidth: 46
                  Layout.preferredHeight: 22
                  Layout.alignment: Qt.AlignVCenter
                  radius: Math.min(height / 2, M3.shapeFull)
                  color: card.qsTrack

                  Row {
                    anchors.centerIn: parent
                    spacing: 1

                    Rectangle {
                      width: 21
                      height: 18
                      radius: Math.min(height / 2, M3.shapeFull)
                      color: card.tileSpan(activeRow.tileId) === 1 ? card.qsAccent : "transparent"

                      Label {
                        anchors.centerIn: parent
                        text: "1"
                        color: card.tileSpan(activeRow.tileId) === 1 ? card.qsAccentForeground : card.qsMuted
                        font.pixelSize: 10
                        font.weight: Font.Medium
                      }

                      MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                          card.activity()
                          card.setTileSpan(activeRow.tileId, 1)
                        }
                      }
                    }

                    Rectangle {
                      width: 21
                      height: 18
                      radius: Math.min(height / 2, M3.shapeFull)
                      color: card.tileSpan(activeRow.tileId) === 2 ? card.qsAccent : "transparent"

                      Label {
                        anchors.centerIn: parent
                        text: "2"
                        color: card.tileSpan(activeRow.tileId) === 2 ? card.qsAccentForeground : card.qsMuted
                        font.pixelSize: 10
                        font.weight: Font.Medium
                      }

                      MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                          card.activity()
                          card.setTileSpan(activeRow.tileId, 2)
                        }
                      }
                    }
                  }
                }

                RoundIconButton {
                  visible: !activeRow.fixed
                  diameter: 24
                  iconSize: 14
                  icon: "trash"
                  fgColor: card.qsMuted
                  Layout.alignment: Qt.AlignVCenter
                  onClicked: {
                    card.activity()
                    card.removeTile(activeRow.tileId)
                  }
                }
              }
            }
          }

          Label {
            visible: card.hasAvailableTiles
            text: "Add tiles"
            color: card.qsMuted
            font.pixelSize: 10
            font.weight: Font.DemiBold
            Layout.fillWidth: true
            Layout.topMargin: 4
          }

          Repeater {
            model: card.optionalTileIds
            delegate: Rectangle {
              id: availableRow

              required property string modelData
              readonly property bool added: card.isTileAdded(modelData)

              visible: !added
              Layout.fillWidth: true
              implicitHeight: 34
              radius: Math.min(implicitHeight / 2, M3.shapeFull)
              color: availableHover.containsMouse ? Qt.rgba(card.qsOn.r, card.qsOn.g, card.qsOn.b, 0.06) : "transparent"

              MouseArea {
                id: availableHover
                anchors.fill: parent
                hoverEnabled: true
                acceptedButtons: Qt.NoButton
              }

              RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 4
                anchors.rightMargin: 2
                spacing: 8

                Item {
                  Layout.preferredWidth: 24
                  Layout.preferredHeight: 24
                  Layout.alignment: Qt.AlignVCenter

                  QIcon {
                    anchors.centerIn: parent
                    name: card.tileIcon(availableRow.modelData)
                    size: 15
                    color: card.qsMuted
                  }
                }

                Label {
                  text: card.tileLabel(availableRow.modelData)
                  color: card.qsOn
                  font.pixelSize: 12
                  font.weight: Font.Medium
                  Layout.fillWidth: true
                  elide: Text.ElideRight
                  Layout.alignment: Qt.AlignVCenter
                }

                RoundIconButton {
                  diameter: 24
                  iconSize: 14
                  icon: "plus"
                  fgColor: card.qsAccent
                  Layout.alignment: Qt.AlignVCenter
                  onClicked: {
                    card.activity()
                    card.addTile(availableRow.modelData)
                  }
                }
              }
            }
          }
        }
      }

      Item {
        readonly property bool shown: Network.expanded && !card.editing && (Network.ethDevices.length > 0 || (Network.wifiPresent && Network.wifiToggleChecked))
        Layout.fillWidth: true
        Layout.preferredHeight: shown ? wifiCard.implicitHeight : 0
        visible: shown || height > 0.5
        clip: true

        Behavior on Layout.preferredHeight {
          NumberAnimation {
            duration: 200
            easing.type: Easing.OutCubic
          }
        }

        Rectangle {
          id: wifiCard
          anchors.top: parent.top
          anchors.left: parent.left
          anchors.right: parent.right
          implicitHeight: wifiInner.implicitHeight + 20
          height: implicitHeight
          radius: M3.shapeExtraLarge
          color: card.qsTile
          clip: true

          ColumnLayout {
            id: wifiInner
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 10
            spacing: 6

            RowLayout {
              Layout.fillWidth: true
              spacing: 6

              Label {
                text: "Network"
                color: card.qsOn
                font.pixelSize: 12
                font.weight: Font.DemiBold
                Layout.alignment: Qt.AlignVCenter
              }

              Label {
                text: Network.connecting !== "" ? "connecting to " + Network.connecting : (Network.scanning ? "scanning" : "")
                color: card.qsMuted
                font.pixelSize: 11
                visible: text !== ""
                Layout.fillWidth: text !== ""
                Layout.maximumWidth: 130
                elide: Text.ElideRight
                Layout.alignment: Qt.AlignVCenter
              }

              Item {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
              }

              Label {
                text: Network.lastError
                color: card.qsError
                font.pixelSize: 10
                visible: text !== ""
                Layout.maximumWidth: 100
                elide: Text.ElideRight
                Layout.alignment: Qt.AlignVCenter
              }

              RoundIconButton {
                visible: Network.wifiPresent
                diameter: 26
                iconSize: 16
                icon: "refresh"
                fgColor: card.qsOn
                onClicked: {
                  card.activity()
                  Network.scan()
                }
              }

              RoundIconButton {
                diameter: 26
                iconSize: 16
                icon: "pan-up"
                fgColor: card.qsOn
                onClicked: {
                  card.activity()
                  Network.expanded = false
                }
              }
            }

            Label {
              visible: Network.ethDevices.length > 0
              text: "Ethernet"
              color: card.qsMuted
              font.pixelSize: 11
              font.weight: Font.DemiBold
              Layout.fillWidth: true
            }

            Repeater {
              model: Network.ethDevices
              delegate: Rectangle {
                required property var modelData
                readonly property bool active: Network.ethChecked(modelData.name)
                readonly property bool usable: modelData.state !== "unavailable" && modelData.state !== "unmanaged"
                readonly property string stateLabel: {
                  if (active)
                    return "Connected"
                  if (modelData.state === "unavailable")
                    return "Unavailable"
                  if (modelData.state === "unmanaged")
                    return "Unmanaged"
                  return "Disconnected"
                }

                Layout.fillWidth: true
                implicitHeight: 34
                radius: Math.min(implicitHeight / 2, M3.shapeFull)
                color: Qt.rgba(card.qsOn.r, card.qsOn.g, card.qsOn.b, 0.04)

                RowLayout {
                  anchors.fill: parent
                  anchors.leftMargin: 10
                  anchors.rightMargin: 4
                  spacing: 8

                  QIcon {
                    name: "network-wired"
                    size: 15
                    color: active ? card.qsAccent : card.qsMuted
                    Layout.alignment: Qt.AlignVCenter
                  }

                  ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 0

                    Label {
                      text: modelData.name
                      color: card.qsOn
                      font.pixelSize: 12
                      font.weight: active ? Font.Medium : Font.Normal
                      Layout.fillWidth: true
                      elide: Text.ElideRight
                    }

                    Label {
                      text: stateLabel
                      color: card.qsMuted
                      font.pixelSize: 10
                      Layout.fillWidth: true
                      elide: Text.ElideRight
                    }
                  }

                  CToggle {
                    id: ethToggle
                    checked: active
                    enabled: usable
                    Layout.alignment: Qt.AlignVCenter
                    onToggled: {
                      card.activity()
                      Network.setEthernet(modelData.name, ethToggle.checked)
                    }
                  }
                }
              }
            }

            Label {
              visible: Network.wifiPresent
              text: "Wi-Fi"
              color: card.qsMuted
              font.pixelSize: 11
              font.weight: Font.DemiBold
              Layout.fillWidth: true
            }

            ColumnLayout {
              visible: qs.pwFor !== "" && Network.wifiPresent
              Layout.fillWidth: true
              spacing: 6
              onVisibleChanged: {
                if (visible)
                  pwInput.forceActiveFocus()
              }

              Label {
                text: "Password for " + qs.pwFor
                color: card.qsOn
                font.pixelSize: 11
                font.weight: Font.Medium
                elide: Text.ElideRight
                Layout.fillWidth: true
              }

              Rectangle {
                Layout.fillWidth: true
                implicitHeight: 30
                radius: Math.min(implicitHeight / 2, M3.shapeFull)
                color: card.qsTrack
                border.color: pwInput.activeFocus ? card.qsAccent : "transparent"
                border.width: pwInput.activeFocus ? 1.5 : 0

                TextInput {
                  id: pwInput
                  anchors.fill: parent
                  anchors.leftMargin: 12
                  anchors.rightMargin: 12
                  renderType: TextInput.QtRendering
                  echoMode: TextInput.Password
                  color: card.qsOn
                  selectionColor: card.qsAccent
                  selectedTextColor: card.qsAccentForeground
                  font.family: card.qsFont
                  font.pixelSize: 12
                  verticalAlignment: TextInput.AlignVCenter
                  clip: true
                  onVisibleChanged: {
                    if (visible)
                      forceActiveFocus()
                  }
                  onTextChanged: if (qs.pwFor !== "") card.activity()
                  Keys.onPressed: card.activity()
                  Keys.onReturnPressed: qs.submitPw()
                  Keys.onEnterPressed: qs.submitPw()
                  Keys.onEscapePressed: {
                    qs.pwFor = ""
                    text = ""
                  }
                }
              }

              RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Item {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 1
                }

                Rectangle {
                  implicitWidth: 64
                  implicitHeight: 28
                  radius: Math.min(implicitHeight / 2, M3.shapeFull)
                  color: cancelMa.pressed ? card.qsTrack : "transparent"

                  Label {
                    anchors.centerIn: parent
                    text: "Cancel"
                    color: card.qsAccent
                    font.pixelSize: 12
                    font.weight: Font.Medium
                  }

                  MouseArea {
                    id: cancelMa
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                      card.activity()
                      qs.pwFor = ""
                      pwInput.text = ""
                    }
                  }
                }

                Rectangle {
                  implicitWidth: 76
                  implicitHeight: 28
                  radius: Math.min(implicitHeight / 2, M3.shapeFull)
                  color: connectMa.pressed ? Qt.darker(card.qsAccent, 1.15) : card.qsAccent

                  Label {
                    anchors.centerIn: parent
                    text: "Connect"
                    color: card.qsAccentForeground
                    font.pixelSize: 12
                    font.weight: Font.Medium
                  }

                  MouseArea {
                    id: connectMa
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                      card.activity()
                      qs.submitPw()
                    }
                  }
                }
              }
            }

            Flickable {
              id: netFlick
              Layout.fillWidth: true
              Layout.preferredHeight: Math.min(netCol.implicitHeight, 150)
              visible: Network.wifiPresent && Network.networks.length > 0
              clip: true
              contentWidth: netFlick.width
              contentHeight: netCol.implicitHeight
              boundsBehavior: Flickable.StopAtBounds
              flickableDirection: Flickable.VerticalFlick

              ColumnLayout {
                id: netCol
                width: netFlick.width
                spacing: 2

                Repeater {
                  model: Network.networks
                  delegate: Rectangle {
                    required property var modelData
                    readonly property bool isActive: modelData.active || modelData.ssid === Network.activeSsid
                    readonly property bool isConnecting: Network.connecting === modelData.ssid
                    readonly property bool needsPw: modelData.secure && (Network.knownSsids.indexOf(modelData.ssid) < 0 || modelData.ssid === Network.failedSsid)

                    Layout.fillWidth: true
                    implicitHeight: 28
                    radius: Math.min(implicitHeight / 2, M3.shapeFull)
                    color: netMa.containsMouse ? card.qsTrack : "transparent"

                    MouseArea {
                      id: netMa
                      anchors.fill: parent
                      hoverEnabled: true
                      cursorShape: Qt.PointingHandCursor
                      onClicked: {
                        card.activity()
                        if (Network.connecting !== "" || isActive)
                          return
                        if (needsPw) {
                          qs.pwFor = modelData.ssid
                          pwInput.text = ""
                        } else {
                          Network.connectTo(modelData.ssid, "")
                        }
                      }
                    }

                    RowLayout {
                      anchors.fill: parent
                      anchors.leftMargin: 8
                      anchors.rightMargin: 6
                      spacing: 8

                      Item {
                        Layout.preferredWidth: 16
                        Layout.preferredHeight: 16
                        Layout.alignment: Qt.AlignVCenter

                        QIcon {
                          anchors.centerIn: parent
                          name: isConnecting ? Network.sigIcon(connAnim.step * 25) : Network.sigIcon(modelData.sig)
                          size: 14
                          color: (isActive || isConnecting) ? card.qsAccent : card.qsMuted
                        }
                      }

                      Label {
                        text: modelData.ssid
                        color: (isActive || isConnecting) ? card.qsOn : card.qsMuted
                        font.pixelSize: 12
                        font.weight: (isActive || isConnecting) ? Font.Medium : Font.Normal
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                      }

                      Item {
                        Layout.preferredWidth: 14
                        Layout.preferredHeight: 14
                        Layout.alignment: Qt.AlignVCenter
                        visible: isActive || needsPw

                        QIcon {
                          anchors.centerIn: parent
                          name: isActive ? "check" : "wifi-lock"
                          size: 13
                          color: isActive ? card.qsAccent : card.qsMuted
                        }
                      }

                      RoundIconButton {
                        diameter: 22
                        iconSize: 13
                        icon: "trash"
                        fgColor: card.qsMuted
                        visible: Network.knownSsids.indexOf(modelData.ssid) >= 0
                        onClicked: {
                          card.activity()
                          Network.forget(modelData.ssid)
                        }
                      }
                    }
                  }
                }
              }
            }

            Label {
              visible: Network.wifiPresent && Network.networks.length === 0
              Layout.fillWidth: true
              horizontalAlignment: Text.AlignHCenter
              text: Network.scanning ? "Scanning..." : "No networks found"
              color: card.qsMuted
              font.pixelSize: 11
            }
          }
        }
      }

      Timer {
        id: connAnim
        running: Network.connecting !== ""
        interval: 250
        repeat: true
        property int step: 0
        onRunningChanged: if (running) step = 0
        onTriggered: step = (step + 1) % 5
      }
    }
  }

  component Label: Text {
    renderType: Text.NativeRendering
    textFormat: Text.PlainText
    font.family: Theme.fontFamily
    color: M3.surfaceOn
    verticalAlignment: Text.AlignVCenter

    Behavior on color {
      ColorAnimation {
        duration: M3.motionExpressiveFastEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveFastEffects
      }
    }
  }

  component TileIcon: Item {
    id: ti

    property string icon
    property int size: 20
    property bool checked: false
    property color activeColor: M3.primaryOn
    property color inactiveColor: M3.surfaceOn

    implicitWidth: size
    implicitHeight: size

    QIcon {
      anchors.centerIn: parent
      name: ti.icon
      size: ti.size
      color: ti.inactiveColor
      opacity: ti.checked ? 0 : 1

      Behavior on opacity {
        NumberAnimation {
          duration: M3.motionExpressiveFastEffects
          easing.type: Easing.OutCubic
        }
      }
    }

    QIcon {
      anchors.centerIn: parent
      name: ti.icon
      size: ti.size
      color: ti.activeColor
      opacity: ti.checked ? 1 : 0

      Behavior on opacity {
        NumberAnimation {
          duration: M3.motionExpressiveFastEffects
          easing.type: Easing.OutCubic
        }
      }
    }
  }

  component RoundIconButton: Rectangle {
    id: rb

    property string icon
    property int iconSize: 20
    property int diameter: 30
    property color bgColor: "transparent"
    property color fgColor: M3.surfaceOn

    signal clicked()

    implicitWidth: diameter
    implicitHeight: diameter
    radius: Math.min(width / 2, M3.shapeFull)
    color: bgColor
    scale: stateLayer.pressed ? 0.93 : 1

    Behavior on scale {
      Anim {
        type: Anim.FastSpatial
      }
    }

    Behavior on color {
      ColorAnimation {
        duration: M3.motionExpressiveFastEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveFastEffects
      }
    }

    StateLayer {
      id: stateLayer
      anchors.fill: parent
      color: rb.fgColor
      disabled: !rb.enabled
      onClicked: rb.clicked()
    }

    QIcon {
      anchors.centerIn: parent
      name: rb.icon
      size: rb.iconSize
      color: rb.fgColor
    }
  }

  component TileButton: Rectangle {
    id: tb

    property string icon
    property string label: ""
    property bool checked: false
    property bool interactive: true
    property bool wide: false
    property real slotSize: 72
    property color accent: M3.primary
    property color accentForeground: M3.primaryOn
    property color tileColor: M3.surfaceContainerHighest
    property color tileForeground: M3.surfaceOn

    signal circleClicked()
    signal bodyClicked()

    implicitHeight: slotSize
    implicitWidth: wide ? slotSize * 2 + 8 : slotSize
    radius: Math.min(M3.shapeExtraLarge, Math.min(width, height) / 2)
    color: checked ? accent : tileColor
    opacity: interactive ? 1 : 0.5
    scale: (bodyLayer.pressed || circleLayer.pressed) ? 0.97 : 1

    Behavior on color {
      ColorAnimation {
        duration: M3.motionExpressiveDefaultEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveDefaultEffects
      }
    }

    Behavior on scale {
      Anim {
        type: Anim.FastSpatial
      }
    }

    StateLayer {
      id: bodyLayer
      anchors.fill: parent
      disabled: !tb.interactive
      color: tb.checked ? tb.accentForeground : tb.tileForeground
      onClicked: tb.bodyClicked()
    }

    Rectangle {
      id: iconCircle

      readonly property real circleSize: tb.wide ? Math.min(32, tb.height - 24) : Math.min(36, tb.width * 0.48)

      x: tb.wide ? 8 : (tb.width - width) / 2
      y: tb.wide ? (tb.height - height) / 2 : Math.max(8, tb.height * 0.16)
      width: circleSize
      height: circleSize
      radius: Math.min(width / 2, M3.shapeFull)
      color: tb.checked
        ? Qt.rgba(tb.accentForeground.r, tb.accentForeground.g, tb.accentForeground.b, 0.18)
        : Qt.rgba(tb.tileForeground.r, tb.tileForeground.g, tb.tileForeground.b, 0.08)

      Behavior on color {
        ColorAnimation {
          duration: M3.motionExpressiveDefaultEffects
          easing.type: Easing.BezierSpline
          easing.bezierCurve: M3.expressiveDefaultEffects
        }
      }

      StateLayer {
        id: circleLayer
        anchors.fill: parent
        disabled: !tb.interactive
        color: tb.checked ? tb.accentForeground : tb.tileForeground
        onClicked: tb.circleClicked()
      }

      TileIcon {
        anchors.centerIn: parent
        icon: tb.icon
        size: tb.wide ? 19 : 21
        checked: tb.checked
        activeColor: tb.accentForeground
        inactiveColor: tb.tileForeground
      }
    }

    Label {
      x: tb.wide ? iconCircle.x + iconCircle.width + 8 : 4
      y: tb.wide ? (tb.height - Math.min(20, tb.height)) / 2 : iconCircle.y + iconCircle.height + 2
      width: tb.wide ? tb.width - x - 8 : tb.width - 8
      height: tb.wide ? Math.min(20, tb.height) : Math.max(0, Math.min(16, tb.height - y - 5))
      text: tb.label
      color: tb.checked ? tb.accentForeground : tb.tileForeground
      font.pixelSize: tb.wide ? 12 : 10
      font.weight: Font.Medium
      horizontalAlignment: tb.wide ? Text.AlignLeft : Text.AlignHCenter
      verticalAlignment: Text.AlignVCenter
      elide: Text.ElideRight
      maximumLineCount: 1
    }
  }
}
