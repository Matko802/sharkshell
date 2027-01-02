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
  readonly property var allTileIds: ["wifi", ...card.optionalTileIds]
  readonly property int tileColumns: 4
  readonly property real tileGap: 10
  readonly property real tileSlotSize: Math.max(0, (flick.width - (card.tileColumns - 1) * card.tileGap) / card.tileColumns)
  readonly property real tileStep: card.tileSlotSize + card.tileGap
  readonly property var unusedTileIds: {
    const added = card.tiles.map(t => t.id)
    return card.allTileIds.filter(id => added.indexOf(id) < 0)
  }
  readonly property bool hasAudioStreams: Audio.streams.length > 0
  readonly property bool hasConnectedEth: {
    for (let i = 0; i < Network.ethDevices.length; i++) {
      if (Network.ethChecked(Network.ethDevices[i].name))
        return true
    }
    return false
  }

  property bool active: true
  property bool swallowClicks: false
  property bool open: false
  property bool ready: false
  property bool volumeExpanded: false
  property bool editing: false
  property var tiles: [{ id: "wifi", span: 2, slot: 0 }, { id: "bluetooth", span: 1, slot: 2 }]
  property real restY: 0
  property string dragTileId: ""
  property int dragTargetSlot: -1
  property real dragStartX: 0
  property real dragStartY: 0
  property real dragPointerX: 0
  property real dragPointerY: 0
  readonly property int gridRows: {
    let maxRow = -1
    for (let i = 0; i < card.tiles.length; i++) {
      const slots = card.tileSlots(card.tiles[i])
      for (let j = 0; j < slots.length; j++) {
        const row = Math.floor(slots[j] / card.tileColumns)
        if (row > maxRow)
          maxRow = row
      }
    }
    let rows = maxRow + 1
    if (card.editing)
      rows += 1
    if (card.dragTileId !== "" && card.dragTargetSlot >= 0) {
      const targetRow = Math.floor(card.dragTargetSlot / card.tileColumns) + 1
      if (targetRow > rows)
        rows = targetRow
    }
    return Math.max(1, rows)
  }
  readonly property real gridHeight: card.gridRows * card.tileSlotSize + (card.gridRows - 1) * card.tileGap
  readonly property var emptySlots: {
    const occupied = {}
    for (let i = 0; i < card.tiles.length; i++) {
      const slots = card.tileSlots(card.tiles[i])
      for (let j = 0; j < slots.length; j++)
        occupied[slots[j]] = true
    }
    const out = []
    const rows = card.gridRows + (card.editing ? 0 : 1)
    const total = rows * card.tileColumns
    for (let slot = 0; slot < total; slot++) {
      if (!occupied[slot])
        out.push(slot)
    }
    return out
  }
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
      return PerfMode.modeName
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
      return true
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

  function tileSlotCol(slot) {
    const n = parseInt(slot, 10)
    if (!(n >= 0))
      return 0
    return n % card.tileColumns
  }

  function tileSlotRow(slot) {
    const n = parseInt(slot, 10)
    if (!(n >= 0))
      return 0
    return Math.floor(n / card.tileColumns)
  }

  function tileSlots(tile) {
    if (!tile)
      return []
    const slot = parseInt(tile.slot, 10)
    if (!(slot >= 0))
      return []
    const span = parseInt(tile.span, 10) === 2 ? 2 : 1
    if (span === 2 && slot % card.tileColumns > card.tileColumns - 2)
      return []
    return span === 2 ? [slot, slot + 1] : [slot]
  }

  function tileTaken(tiles, excludeId) {
    const taken = {}
    if (!Array.isArray(tiles))
      return taken
    for (let i = 0; i < tiles.length; i++) {
      const tile = tiles[i]
      if (!tile || tile.id === excludeId)
        continue
      const slots = card.tileSlots(tile)
      for (let j = 0; j < slots.length; j++)
        taken[slots[j]] = true
    }
    return taken
  }

  function tileFitsAt(tile, slot, taken) {
    if (!tile || !(slot >= 0))
      return false
    const span = parseInt(tile.span, 10) === 2 ? 2 : 1
    if (span === 2 && slot % card.tileColumns > card.tileColumns - 2)
      return false
    if (taken[slot])
      return false
    if (span === 2 && taken[slot + 1])
      return false
    return true
  }

  function findFreeSlot(tile, taken, startSlot) {
    const span = parseInt(tile.span, 10) === 2 ? 2 : 1
    let slot = Math.max(0, parseInt(startSlot, 10) || 0)
    for (;;) {
      if (!(span === 2 && slot % card.tileColumns > card.tileColumns - 2) && card.tileFitsAt(tile, slot, taken))
        return slot
      slot += 1
    }
  }

  function sanitizeTiles(arr) {
    const out = []
    const valid = card.allTileIds
    if (!Array.isArray(arr))
      return out
    for (let i = 0; i < arr.length; i++) {
      const item = arr[i]
      if (!item || typeof item !== "object")
        continue
      const id = String(item.id || "")
      if (valid.indexOf(id) < 0 || out.some(t => t.id === id))
        continue
      out.push({
        id: id,
        span: parseInt(item.span, 10) === 2 ? 2 : 1,
        slot: parseInt(item.slot, 10)
      })
    }
    const placed = []
    const taken = {}
    for (let i = 0; i < out.length; i++) {
      const tile = out[i]
      let slot = tile.slot
      if (!(slot >= 0) || !card.tileFitsAt(tile, slot, taken))
        slot = card.findFreeSlot(tile, taken, 0)
      tile.slot = slot
      const slots = card.tileSlots(tile)
      for (let j = 0; j < slots.length; j++)
        taken[slots[j]] = true
      placed.push(tile)
    }
    return placed
  }

  function loadTiles() {
    const stored = SettingsStore.value("quickSettings", "tiles", null)
    if (!Array.isArray(stored))
      return
    const next = card.sanitizeTiles(stored)
    if (JSON.stringify(next) === JSON.stringify(card.tiles))
      return
    card.tiles = next
  }

  function saveTiles() {
    SettingsStore.set("quickSettings", "tiles", card.tiles)
  }

  function addTile(id) {
    if (card.allTileIds.indexOf(id) < 0 || card.isTileAdded(id))
      return
    const taken = card.tileTaken(card.tiles)
    let start = 0
    for (const key in taken) {
      const n = parseInt(key, 10)
      if (n >= start)
        start = n + 1
    }
    const tile = { id: id, span: 1, slot: 0 }
    tile.slot = card.findFreeSlot(tile, taken, start)
    card.tiles = [...card.tiles, tile]
    card.saveTiles()
  }

  function removeTile(id) {
    const i = card.tileIndex(id)
    if (i < 0)
      return
    card.tiles = card.tiles.filter(t => t.id !== id)
    card.saveTiles()
  }

  function setTileSpan(id, span) {
    const i = card.tileIndex(id)
    if (i < 0)
      return
    const tile = card.tiles[i]
    const value = span === 2 ? 2 : 1
    if ((parseInt(tile.span, 10) === 2 ? 2 : 1) === value)
      return
    const next = { id: tile.id, span: value, slot: tile.slot }
    const taken = card.tileTaken(card.tiles, id)
    let slot = tile.slot
    if (!card.tileFitsAt(next, slot, taken)) {
      if (value === 2 && slot % card.tileColumns > 0)
        slot = slot - 1
      if (!card.tileFitsAt(next, slot, taken))
        slot = card.findFreeSlot(next, taken, 0)
    }
    next.slot = slot
    card.tiles = card.tiles.map(t => t.id === id ? next : t)
    card.saveTiles()
  }

  function moveTileTo(id, targetSlot) {
    const i = card.tileIndex(id)
    if (i < 0 || !(targetSlot >= 0))
      return
    const tiles = card.tiles
    const tile = tiles[i]
    if (parseInt(tile.slot, 10) === targetSlot)
      return
    const taken = card.tileTaken(tiles, id)
    if (card.tileFitsAt(tile, targetSlot, taken)) {
      card.tiles = tiles.map(t => t.id === id ? { id: t.id, span: t.span, slot: targetSlot } : t)
      card.saveTiles()
      return
    }
    const other = tiles.find(t => t.id !== id && card.tileSlots(t).indexOf(targetSlot) >= 0)
    if (!other)
      return
    const otherTaken = card.tileTaken(tiles.filter(t => t.id !== id && t.id !== other.id))
    const moved = { id: tile.id, span: tile.span, slot: other.slot }
    const swapped = { id: other.id, span: other.span, slot: tile.slot }
    if (!card.tileFitsAt(moved, other.slot, otherTaken) || !card.tileFitsAt(swapped, tile.slot, otherTaken))
      return
    card.tiles = tiles.map(t => {
      if (t.id === id)
        return moved
      if (t.id === other.id)
        return swapped
      return t
    })
    card.saveTiles()
  }

  function beginTileDrag(id, x, y) {
    const i = card.tileIndex(id)
    if (i < 0)
      return
    const slot = parseInt(card.tiles[i].slot, 10)
    card.dragTileId = id
    card.dragTargetSlot = slot >= 0 ? slot : 0
    card.dragStartX = x
    card.dragStartY = y
    card.dragPointerX = x
    card.dragPointerY = y
  }

  function updateTileDrag(x, y) {
    if (card.dragTileId === "")
      return
    const i = card.tileIndex(card.dragTileId)
    if (i < 0)
      return
    card.dragPointerX = x
    card.dragPointerY = y
    card.dragTargetSlot = card.tileDragTargetSlot(card.tiles[i], x - card.dragStartX, y - card.dragStartY)
  }

  function tileDragTargetSlot(tile, dx, dy) {
    if (!tile)
      return -1
    const span = parseInt(tile.span, 10) === 2 ? 2 : 1
    const step = card.tileSlotSize + card.tileGap
    const origin = parseInt(tile.slot, 10)
    if (!(step > 0) || !(origin >= 0))
      return origin >= 0 ? origin : -1
    const originCol = origin % card.tileColumns
    const originRow = Math.floor(origin / card.tileColumns)
    const col = Math.max(0, Math.min(card.tileColumns - span, Math.round((originCol * step + dx) / step)))
    const row = Math.max(0, Math.round((originRow * step + dy) / step))
    return row * card.tileColumns + col
  }

  function cancelTileDrag() {
    card.dragTileId = ""
    card.dragTargetSlot = -1
    card.dragStartX = 0
    card.dragStartY = 0
    card.dragPointerX = 0
    card.dragPointerY = 0
  }

  function endTileDrag() {
    if (card.dragTileId === "")
      return
    const id = card.dragTileId
    const target = card.dragTargetSlot
    if (target >= 0)
      card.moveTileTo(id, target)
    card.cancelTileDrag()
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
    const i = card.tileIndex(id)
    if (i >= 0 && card.tiles[i].span === 2)
      return 2
    return 1
  }

  Connections {
    target: SettingsStore
    function onReloaded() {
      card.loadTiles()
      if (!card.ready)
        readyTimer.restart()
    }
  }

  Connections {
    target: Audio
    function onStreamsChanged() {
      if (Audio.streams.length === 0)
        card.volumeExpanded = false
    }
  }

  Timer {
    id: readyTimer
    interval: 16
    repeat: false
    onTriggered: card.ready = true
  }

  Component.onCompleted: {
    if (SettingsStore.ready) {
      card.loadTiles()
      readyTimer.start()
    }
  }

  color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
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
          card.volumeExpanded = false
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
          iconSize: 19
          icon: "shutdown"
          fgColor: card.qsOn
          onClicked: {
            card.activity()
            ControlState.close()
            Quickshell.execDetached(["sharkshell", "ipc", "call", "power", "toggle"])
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
          text: Math.min(100, Math.max(0, Math.round(volSlider.shown * 100))) + "%"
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

        RoundIconButton {
          visible: card.hasAudioStreams
          enabled: card.hasAudioStreams
          diameter: 30
          iconSize: 20
          icon: "expand_more"
          fgColor: card.qsOn
          rotation: card.volumeExpanded ? 180 : 0
          Layout.alignment: Qt.AlignVCenter
          Behavior on rotation {
            Anim {
              type: Anim.FastEffects
            }
          }
          onClicked: {
            card.activity()
            card.volumeExpanded = !card.volumeExpanded
          }
        }
      }

      Item {
        readonly property bool shown: card.volumeExpanded && card.hasAudioStreams && !card.editing
        Layout.fillWidth: true
        Layout.preferredHeight: shown ? appVolumesCard.implicitHeight : 0
        visible: shown || height > 0.5
        clip: true
        opacity: shown ? 1 : 0

        Behavior on Layout.preferredHeight {
          enabled: card.ready
          NumberAnimation {
            duration: 170
            easing.type: Easing.OutCubic
          }
        }

        Behavior on opacity {
          Anim {
            type: Anim.FastEffects
          }
        }

        Rectangle {
          id: appVolumesCard
          anchors.top: parent.top
          anchors.left: parent.left
          anchors.right: parent.right
          implicitHeight: appVolumesInner.implicitHeight + 20
          height: implicitHeight
          radius: M3.shapeExtraLarge
          color: card.qsTile
          clip: true

          ColumnLayout {
            id: appVolumesInner
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 10
            spacing: 8

            Label {
              text: "Application volume"
              color: card.qsMuted
              font.pixelSize: 11
              font.weight: Font.DemiBold
              Layout.fillWidth: true
            }

            Label {
              visible: Audio.streams.length === 0
              text: "No applications playing audio"
              color: card.qsMuted
              font.pixelSize: 11
              Layout.fillWidth: true
              horizontalAlignment: Text.AlignHCenter
            }

            Repeater {
              model: Audio.streams
              delegate: RowLayout {
                id: appVolumeRow

                required property var modelData
                readonly property bool muted: !!(modelData.audio && modelData.audio.muted)
                readonly property real level: Audio.streamLevel(modelData)

                Layout.fillWidth: true
                Layout.preferredHeight: 42
                spacing: 10

                RoundIconButton {
                  diameter: 34
                  iconSize: 18
                  icon: appVolumeRow.muted
                    ? "audio-volume-muted"
                    : (appVolumeRow.level <= 0.3 ? "audio-volume-low" : (appVolumeRow.level < 0.65 ? "audio-volume-medium" : "audio-volume-high"))
                  bgColor: appVolumeRow.muted ? M3.errorContainer : M3.secondaryContainer
                  fgColor: appVolumeRow.muted ? M3.errorContainerOn : M3.secondaryContainerOn
                  Layout.alignment: Qt.AlignVCenter
                  onClicked: {
                    card.activity()
                    Audio.toggleStreamMute(appVolumeRow.modelData)
                  }
                }

                ColumnLayout {
                  Layout.fillWidth: true
                  Layout.alignment: Qt.AlignVCenter
                  spacing: 0

                  Label {
                    text: Audio.streamName(appVolumeRow.modelData)
                    color: appVolumeRow.muted ? card.qsMuted : card.qsOn
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                  }

                  CSlider {
                    id: appVolSlider
                    Layout.fillWidth: true
                    Layout.preferredHeight: 28
                    Layout.alignment: Qt.AlignVCenter
                    value: appVolumeRow.level
                    onUserSet: v => {
                      card.activity()
                      Audio.setStreamVol(appVolumeRow.modelData, v * 100)
                    }
                  }
                }

                Text {
                  text: Math.min(100, Math.max(0, Math.round(appVolSlider.shown * 100))) + "%"
                  color: appVolumeRow.muted ? card.qsMuted : card.qsAccent
                  font.family: card.qsFont
                  font.pixelSize: M3.labelLarge
                  font.weight: Font.Medium
                  font.features: ({ "tnum": 1 })
                  Layout.preferredWidth: 40
                  Layout.minimumWidth: 40
                  Layout.maximumWidth: 40
                  horizontalAlignment: Text.AlignRight
                  verticalAlignment: Text.AlignVCenter
                  Layout.alignment: Qt.AlignVCenter
                }
              }
            }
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
          text: Math.min(100, Math.max(0, Math.round(micSlider.shown * 100))) + "%"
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

        Item {
          visible: card.hasAudioStreams
          Layout.preferredWidth: 30
          Layout.preferredHeight: 30
          Layout.alignment: Qt.AlignVCenter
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

      Item {
        id: tileGrid
        visible: card.tiles.length > 0 && (card.editing || card.tiles.some(t => t.id !== "wifi" || Network.wifiPresent || card.hasConnectedEth))
        Layout.fillWidth: true
        Layout.preferredHeight: card.gridHeight

        Behavior on Layout.preferredHeight {
          enabled: card.ready
          NumberAnimation {
            duration: 170
            easing.type: Easing.OutCubic
          }
        }

        Repeater {
          model: card.emptySlots
          delegate: Rectangle {
            required property int modelData

            x: card.tileSlotCol(modelData) * card.tileStep
            y: card.tileSlotRow(modelData) * card.tileStep
            width: card.tileSlotSize
            height: card.tileSlotSize
            radius: Math.min(M3.shapeFull, width / 2)
            color: "transparent"
            border.width: 1
            border.color: M3.borderInactive
            opacity: card.editing ? 0.55 : 0
            scale: card.editing ? 1 : 0.85
            visible: opacity > 0.001

            Behavior on x {
              enabled: card.ready
              Anim {
                type: Anim.FastSpatial
              }
            }

            Behavior on y {
              enabled: card.ready
              Anim {
                type: Anim.FastSpatial
              }
            }

            Behavior on width {
              enabled: card.ready
              Anim {
                type: Anim.FastSpatial
              }
            }

            Behavior on height {
              enabled: card.ready
              Anim {
                type: Anim.FastSpatial
              }
            }

            Behavior on opacity {
              enabled: card.ready
              Anim {
                type: Anim.FastEffects
              }
            }

            Behavior on scale {
              enabled: card.ready
              Anim {
                type: Anim.FastSpatial
              }
            }
          }
        }

        Repeater {
          model: card.allTileIds
          delegate: TileButton {
            required property string modelData
            readonly property var tile: {
              const i = card.tileIndex(modelData)
              return i >= 0 ? card.tiles[i] : null
            }
            readonly property bool added: tile !== null
            readonly property bool networkTile: modelData === "wifi"
            readonly property bool shownTile: added && (card.editing || !networkTile || Network.wifiPresent || card.hasConnectedEth)
            property int slot: tile ? parseInt(tile.slot, 10) || 0 : 0
            property bool span2: tile ? tile.span === 2 : false

            onTileChanged: {
              if (tile) {
                slot = parseInt(tile.slot, 10) || 0
                span2 = tile.span === 2
              }
            }

            x: card.tileSlotCol(slot) * card.tileStep
            y: card.tileSlotRow(slot) * card.tileStep
            width: span2 ? card.tileSlotSize * 2 + card.tileGap : card.tileSlotSize
            height: card.tileSlotSize
            visible: shownTile || opacity > 0.001
            enabled: shownTile
            wide: span2
            slotSize: card.tileSlotSize
            tileId: modelData
            present: shownTile
            editing: card.editing
            dragging: card.dragTileId !== "" && card.dragTileId === modelData
            dragOffsetX: dragging ? card.dragPointerX - card.dragStartX : 0
            dragOffsetY: dragging ? card.dragPointerY - card.dragStartY : 0
            icon: card.tileIcon(modelData)
            label: card.tileLabel(modelData)
            checked: card.tileChecked(modelData)
            interactive: networkTile ? true : card.tileInteractive(modelData)
            accent: card.qsAccent
            accentForeground: card.qsAccentForeground
            tileColor: card.qsTile
            tileForeground: card.qsOn
            onCircleClicked: {
              if (card.editing)
                return
              if (networkTile) {
                card.networkCircleClicked()
                return
              }
              card.activity()
              card.toggleTile(modelData)
            }
            onBodyClicked: {
              if (card.editing)
                return
              if (networkTile) {
                card.networkBodyClicked()
                return
              }
              card.activity()
              card.toggleTile(modelData)
            }
            onRemoveClicked: {
              card.activity()
              card.removeTile(modelData)
            }
            onResizeClicked: {
              card.activity()
              card.setTileSpan(modelData, card.tileSpan(modelData) === 2 ? 1 : 2)
            }
          }
        }
      }

      Item {
        id: unusedWrap
        readonly property bool shown: card.editing && card.unusedTileIds.length > 0
        Layout.fillWidth: true
        Layout.preferredHeight: shown ? unusedGrid.implicitHeight : 0
        visible: shown || height > 0.5
        clip: true
        opacity: shown ? 1 : 0

        Behavior on Layout.preferredHeight {
          enabled: card.ready
          NumberAnimation {
            duration: 170
            easing.type: Easing.OutCubic
          }
        }

        Behavior on opacity {
          Anim {
            type: Anim.FastEffects
          }
        }

        GridLayout {
          id: unusedGrid
          width: parent.width
          columns: card.tileColumns
          columnSpacing: card.tileGap
          rowSpacing: card.tileGap

          Repeater {
            model: card.unusedTileIds
            delegate: Item {
              id: unusedSlot
              required property string modelData
              Layout.preferredWidth: card.tileSlotSize
              Layout.minimumWidth: card.tileSlotSize
              Layout.maximumWidth: card.tileSlotSize
              Layout.preferredHeight: card.tileSlotSize + 18
              Layout.minimumHeight: card.tileSlotSize + 18
              Layout.maximumHeight: card.tileSlotSize + 18

              Rectangle {
                id: unusedButton
                width: card.tileSlotSize
                height: card.tileSlotSize
                radius: Math.min(M3.shapeFull, width / 2)
                color: card.qsTile
                scale: unusedLayer.pressed ? 0.95 : 1

                Behavior on scale {
                  Anim {
                    type: Anim.FastSpatial
                  }
                }

                TileIcon {
                  anchors.centerIn: parent
                  icon: card.tileIcon(unusedSlot.modelData)
                  size: 22
                  checked: false
                  activeColor: card.qsAccent
                  inactiveColor: card.qsOn
                }

                StateLayer {
                  id: unusedLayer
                  anchors.fill: parent
                  color: card.qsOn
                  onClicked: {
                    card.activity()
                    card.addTile(unusedSlot.modelData)
                  }
                }
              }

              Label {
                anchors.top: unusedButton.bottom
                anchors.topMargin: 4
                width: parent.width
                text: card.tileLabel(unusedSlot.modelData)
                color: card.qsMuted
                font.pixelSize: 10
                font.weight: Font.Medium
                horizontalAlignment: Text.AlignHCenter
                elide: Text.ElideRight
                maximumLineCount: 1
              }
            }
          }
        }
      }

      Item {
        readonly property bool shown: Network.expanded && !card.editing && (card.hasConnectedEth || (Network.wifiPresent && Network.wifiToggleChecked))
        Layout.fillWidth: true
        Layout.preferredHeight: shown ? wifiCard.implicitHeight : 0
        visible: shown || height > 0.5
        clip: true
        opacity: shown ? 1 : 0

        Behavior on Layout.preferredHeight {
          enabled: card.ready
          NumberAnimation {
            duration: 170
            easing.type: Easing.OutCubic
          }
        }

        Behavior on opacity {
          Anim {
            type: Anim.FastEffects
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
              visible: card.hasConnectedEth
              text: "Ethernet"
              color: card.qsMuted
              font.pixelSize: 11
              font.weight: Font.DemiBold
              Layout.fillWidth: true
            }

            Repeater {
              model: Network.ethDevices.filter(d => Network.ethChecked(d.name))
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
                        icon: "link-off"
                        fgColor: card.qsAccent
                        visible: isActive && Network.connecting === ""
                        onClicked: {
                          card.activity()
                          Network.disconnect(modelData.ssid)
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
    property bool revealed: true
    property color bgColor: "transparent"
    property color fgColor: M3.surfaceOn

    signal clicked()

    implicitWidth: diameter
    implicitHeight: diameter
    radius: Math.min(width / 2, M3.shapeFull)
    color: bgColor
    opacity: revealed ? 1 : 0
    scale: (revealed ? 1 : 0.6) * (stateLayer.pressed ? 0.93 : 1)

    Behavior on opacity {
      Anim {
        type: Anim.FastEffects
      }
    }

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
    property string tileId: ""
    property bool checked: false
    property bool interactive: true
    property bool wide: false
    property bool editing: false
    property bool dragging: false
    property bool entered: false
    property bool present: true
    property real dragOffsetX: 0
    property real dragOffsetY: 0
    property real slotSize: 72
    property color accent: M3.primary
    property color accentForeground: M3.primaryOn
    property color tileColor: M3.surfaceContainerHighest
    property color tileForeground: M3.surfaceOn

    signal circleClicked()
    signal bodyClicked()
    signal removeClicked()
    signal resizeClicked()

    Component.onCompleted: entered = true

    implicitHeight: slotSize
    implicitWidth: wide ? slotSize * 2 + card.tileGap : slotSize
    radius: Math.min(M3.shapeFull, Math.min(width, height) / 2)
    color: checked ? accent : tileColor
    opacity: (present ? 1 : 0) * (dragging ? 0.92 : (interactive ? 1 : 0.5)) * (entered ? 1 : 0)
    scale: (present ? 1 : 0.85) * (dragging ? 1.04 : ((bodyLayer.pressed || (wide && circleLayer.pressed)) ? 0.97 : 1)) * (entered ? 1 : 0.85)
    z: dragging ? 20 : 0

    Behavior on x {
      enabled: card.ready && !tb.dragging
      Anim {
        type: Anim.FastSpatial
      }
    }

    Behavior on y {
      enabled: card.ready && !tb.dragging
      Anim {
        type: Anim.FastSpatial
      }
    }

    Behavior on width {
      enabled: card.ready
      Anim {
        type: Anim.FastSpatial
      }
    }

    Behavior on opacity {
      enabled: card.ready
      Anim {
        type: Anim.FastEffects
      }
    }

    Behavior on color {
      enabled: card.ready
      ColorAnimation {
        duration: M3.motionExpressiveDefaultEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveDefaultEffects
      }
    }

    Behavior on scale {
      enabled: card.ready
      Anim {
        type: Anim.FastSpatial
      }
    }

    transform: Translate {
      x: tb.dragOffsetX
      y: tb.dragOffsetY
    }

    StateLayer {
      id: bodyLayer
      anchors.fill: parent
      disabled: !tb.interactive || tb.editing
      color: tb.checked ? tb.accentForeground : tb.tileForeground
      onClicked: tb.bodyClicked()
    }

    Rectangle {
      id: iconCircle
      visible: tb.wide

      readonly property real circleSize: Math.max(0, Math.min(44, tb.height - 20))

      x: 8
      y: (tb.height - height) / 2
      width: circleSize
      height: circleSize
      radius: Math.min(M3.shapeFull, width / 2)
      color: tb.checked
        ? tb.accentForeground
        : Qt.rgba(tb.tileForeground.r, tb.tileForeground.g, tb.tileForeground.b, 0.12)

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
        disabled: !tb.interactive || tb.editing
        color: tb.checked ? tb.accent : tb.tileForeground
        onClicked: tb.circleClicked()
      }

      TileIcon {
        anchors.centerIn: parent
        icon: tb.icon
        size: 20
        checked: tb.checked
        activeColor: tb.accent
        inactiveColor: tb.tileForeground
      }
    }

    TileIcon {
      visible: !tb.wide
      anchors.centerIn: parent
      icon: tb.icon
      size: 22
      checked: tb.checked
      activeColor: tb.accentForeground
      inactiveColor: tb.tileForeground
    }

    Label {
      visible: tb.wide
      x: iconCircle.x + iconCircle.width + 10
      y: (tb.height - Math.min(18, tb.height)) / 2
      width: tb.width - x - 8
      height: Math.min(18, tb.height)
      text: tb.label
      color: tb.checked ? tb.accentForeground : tb.tileForeground
      font.pixelSize: 11
      font.weight: Font.Medium
      horizontalAlignment: Text.AlignLeft
      verticalAlignment: Text.AlignVCenter
      elide: Text.ElideRight
      maximumLineCount: 1
    }

    MouseArea {
      id: dragArea
      anchors.fill: parent
      visible: tb.editing
      enabled: tb.editing
      acceptedButtons: Qt.LeftButton
      preventStealing: true
      cursorShape: tb.dragging ? Qt.ClosedHandCursor : Qt.OpenHandCursor

      property real pressX: 0
      property real pressY: 0
      property bool dragging: false

      onPressed: mouse => {
        const p = mapToItem(tileGrid, mouse.x, mouse.y)
        pressX = p.x
        pressY = p.y
        dragging = false
      }
      onPositionChanged: mouse => {
        if (!pressed)
          return
        const p = mapToItem(tileGrid, mouse.x, mouse.y)
        if (!dragging) {
          const dx = p.x - pressX
          const dy = p.y - pressY
          if (dx * dx + dy * dy < 36)
            return
          dragging = true
          card.activity()
          card.beginTileDrag(tb.tileId, pressX, pressY)
        }
        card.updateTileDrag(p.x, p.y)
      }
      onReleased: {
        if (dragging) {
          dragging = false
          card.endTileDrag()
        }
      }
      onCanceled: {
        if (dragging) {
          dragging = false
          card.cancelTileDrag()
        }
      }
    }

    RoundIconButton {
      revealed: tb.editing && !tb.dragging
      enabled: revealed
      diameter: 22
      iconSize: 13
      icon: "remove"
      bgColor: M3.secondaryContainer
      fgColor: M3.secondaryContainerOn
      anchors.left: parent.left
      anchors.top: parent.top
      anchors.margins: 0
      z: 30
      onClicked: tb.removeClicked()
    }

    RoundIconButton {
      revealed: tb.editing && !tb.dragging
      enabled: revealed
      diameter: 22
      iconSize: 13
      icon: tb.wide ? "collapse_content" : "expand_content"
      bgColor: M3.secondaryContainer
      fgColor: M3.secondaryContainerOn
      anchors.right: parent.right
      anchors.bottom: parent.bottom
      anchors.margins: 0
      z: 30
      onClicked: tb.resizeClicked()
    }
  }
}
