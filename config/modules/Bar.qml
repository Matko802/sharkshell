import QtQuick
import QtQuick.Layouts
import QtQuick.Shapes
import Quickshell
import Quickshell.Io
import Quickshell.Widgets
import Quickshell.Services.UPower
import qs.components
import qs.daemons
import qs.services
import qs.utils

Item {
  id: root
  anchors.fill: parent

  property bool rightOnly: false
  property bool menuOpen: false
  property bool qsHover: false
  readonly property real qsBtnWidth: quickSettingsBtn.implicitWidth
  signal menuRequested(string section)

  onMenuOpenChanged: root.qsHover = false

  RowLayout {
    visible: !root.rightOnly
    anchors.left: parent.left
    anchors.top: parent.top
    anchors.bottom: parent.bottom
    spacing: Theme.spacingS

    Workspaces {}
    MangoLayout {}
    ActiveWindow {
      Layout.maximumWidth: 280
      Layout.preferredWidth: 220
      Behavior on Layout.preferredWidth { NumberAnimation { duration: Theme.animFast; easing.type: Theme.easingOut } }
    }
  }

  Rectangle {
    id: clockCenterBtn
    visible: !root.rightOnly
    anchors.centerIn: parent
    implicitWidth: clockCenterRow.implicitWidth + 14
    implicitHeight: 22
    radius: M3.shapeFull
    color: clockCenterMa.containsMouse ? Theme.fg : "transparent"
    RowLayout {
      id: clockCenterRow
      anchors.centerIn: parent
      spacing: Theme.spacingS
      Text {
        id: clockCenterLabel
        color: clockCenterMa.containsMouse ? Theme.bg : Theme.fg
        font.family: Theme.fontFamily
        font.pixelSize: 12
        property int notifCount: NotificationServer.meaningfulCount
        Timer {
          interval: 1000
          running: true
          repeat: true
          triggeredOnStart: true
          onTriggered: {
            const d = new Date()
            const pad = n => String(n).padStart(2, "0")
            const t = pad(d.getHours()) + ":" + pad(d.getMinutes()) + ":" + pad(d.getSeconds())
            if (clockCenterLabel.text !== t)
              clockCenterLabel.text = t
          }
        }
      }
      Rectangle {
        Layout.preferredWidth: 6; Layout.preferredHeight: 6
        Layout.alignment: Qt.AlignVCenter
        radius: M3.shapeFull
        visible: clockCenterLabel.notifCount > 0
        color: clockCenterMa.containsMouse ? Theme.bg : Theme.fg
      }
    }
    MouseArea {
      id: clockCenterMa
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onClicked: ClockState.toggle(clockCenterBtn.QsWindow.window)
    }
  }

  RowLayout {
    anchors.right: parent.right
    anchors.top: parent.top
    anchors.bottom: parent.bottom
    spacing: Theme.spacingS

    TopbarVisualizer {
      id: rightVisualizer
      active: !root.rightOnly
      visible: rightVisualizer.active && VisualizerState.topbar && rightVisualizer.hasAudio && !LockState.locked && !rightVisualizer.mediaMenuOpen
    }
    Tray {
      visible: !root.rightOnly
    }
    Item {
      Layout.preferredWidth: langLabel.implicitWidth
      Layout.preferredHeight: 18
      Language {
        id: langLabel
        anchors.fill: parent
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
      }
      MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: Env.switchLayout()
      }
    }

    Rectangle {
      id: quickSettingsBtn
      Layout.fillHeight: true
      Layout.topMargin: 4
      Layout.bottomMargin: 4
      implicitWidth: quickSettingsRow.implicitWidth + 14
      Behavior on implicitWidth { NumberAnimation { duration: Theme.animFast; easing.type: Theme.easingOut } }
      radius: M3.shapeFull
      color: (root.qsHover && !root.menuOpen) ? Theme.fg : "transparent"

      Battery { id: bat }

      RowLayout {
        id: quickSettingsRow
        anchors.centerIn: parent
        spacing: Theme.spacingS

        Item { Layout.preferredWidth: 18; Layout.preferredHeight: 18; QIcon { anchors.centerIn: parent; name: Audio.icon; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : Theme.fg } }
        Item { Layout.preferredWidth: 18; Layout.preferredHeight: 18; QIcon { anchors.centerIn: parent; name: Network.online ? Network.icon : "wifi-off"; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : (Network.online ? Theme.fg : Theme.muted2) } }
        Row {
          Layout.preferredHeight: 18
          Layout.alignment: Qt.AlignVCenter
          spacing: 4
          visible: bat.present
          QIcon {
            anchors.verticalCenter: parent.verticalCenter
            name: bat.batName
            size: 18
            color: (root.qsHover && !root.menuOpen) ? Theme.bg : (bat.charging ? Theme.primary : (bat.low ? Theme.error : Theme.fg))
          }
          Text {
            anchors.verticalCenter: parent.verticalCenter
            text: bat.percent + "%"
            visible: bat.present
            color: (root.qsHover && !root.menuOpen) ? Theme.bg : (bat.charging ? Theme.primary : (bat.low ? Theme.error : Theme.fg))
            font.family: Theme.fontFamily
            font.pixelSize: 12
            font.features: ({ "tnum": 1 })
          }
        }
      }

      MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onEntered: root.qsHover = true
        onExited: root.qsHover = false
        onClicked: {
          if (root.rightOnly)
            root.menuRequested("quick")
          else
            ControlState.toggle(quickSettingsBtn.QsWindow.window)
        }
        onWheel: wheel => {
          Audio.setVol((Audio.vol < 0 ? 50 : Audio.vol) + (wheel.angleDelta.y > 0 ? 5 : -5))
        }
      }
    }
  }

  component Workspaces: Row {
    id: root
    spacing: 4

    readonly property var items: {
      const source = NiriState.workspaces || []
      const list = []
      for (let i = 0; i < source.length; i++) {
        const workspace = source[i]
        if (!workspace)
          continue
        const occupied = workspace.active_window_id !== null && workspace.active_window_id !== undefined
        if (!workspace.is_focused && !occupied && !workspace.is_urgent)
          continue
        list.push({
          index: workspace.idx,
          id: workspace.id,
          active: !!workspace.is_focused,
          occupied: occupied,
          urgent: !!workspace.is_urgent
        })
      }
      list.sort((a, b) => a.index - b.index)
      return list
    }

    Repeater {
      model: root.items
      delegate: Rectangle {
        required property var modelData
        property bool hovered: workspaceMa.containsMouse
        width: 20
        height: 20
        radius: M3.shapeSmall
        color: modelData.urgent ? Theme.error : (modelData.active ? Theme.outline : (hovered ? Theme.borderStrong : "transparent"))

        Text {
          anchors.centerIn: parent
          text: modelData.index
          color: modelData.urgent || modelData.active ? Theme.bg : (hovered ? Theme.fg : Theme.muted2)
          font.pixelSize: 11
        }

        MouseArea {
          id: workspaceMa
          anchors.fill: parent
          anchors.margins: -4
          hoverEnabled: true
          cursorShape: Qt.PointingHandCursor
          acceptedButtons: Qt.LeftButton | Qt.RightButton
          onPressed: mouse => {
            if (NiriState.available)
              Quickshell.execDetached(["niri", "msg", "action", "focus-workspace", String(modelData.index)])
          }
        }
      }
    }
  }

  component MangoLayout: Text {
    id: layoutLabel
    text: Env.compositor === "niri" ? "" : "?"
    color: Theme.fg
    font.pixelSize: 12
    visible: text !== "" && text !== "niri"

    Process {
      id: mangoWatch
      running: Env.compositor === "mango"
      command: Daemon.guarded(["stdbuf", "-oL", "mmsg", "watch", "all-monitors"])
      stdout: SplitParser {
        onRead: data => {
          try {
            const d = JSON.parse(data)
            const m = d.monitors && d.monitors[0]
            if (m && m.layout_symbol)
              layoutLabel.text = m.layout_symbol
          } catch (e) {}
        }
      }
    }
  }

  component ActiveWindow: RowLayout {
    id: root
    spacing: Theme.spacingS

    readonly property var window: NiriState.focusedWindow
    readonly property string appId: window && window.app_id ? String(window.app_id) : ""
    readonly property string appTitle: {
      let title = window && window.title ? String(window.title) : ""
      if (title.length > 40)
        title = title.slice(0, 39) + "…"
      return title
    }

    IconImage {
      Layout.preferredWidth: 16
      Layout.preferredHeight: 16
      Layout.alignment: Qt.AlignVCenter
      visible: root.appId !== ""
      implicitSize: 16
      source: {
        if (root.appId === "")
          return ""
        const entry = DesktopEntries.heuristicLookup(root.appId)
        if (entry && entry.icon)
          return Quickshell.iconPath(entry.icon, "application-x-executable")
        return Quickshell.iconPath(root.appId, "application-x-executable")
      }
    }

    Text {
      text: root.appTitle
      color: Theme.fg
      font.pixelSize: 12
      font.family: Theme.fontFamily
      elide: Text.ElideRight
      Layout.maximumWidth: 300
    }
  }

  component Language: Text {
    id: langLabel
    color: Theme.fg
    font.pixelSize: 12

    readonly property var layouts: NiriState.keyboardLayouts
    readonly property var layoutNames: layouts && layouts.names ? layouts.names : []
    readonly property int currentIndex: layouts && layouts.current_idx !== undefined ? layouts.current_idx : 0

    text: {
      const names = langLabel.layoutNames
      const current = String(names[langLabel.currentIndex] || "").toLowerCase()
      if (current.startsWith("slovak"))
        return "sk"
      if (current.startsWith("english"))
        return "us"
      if (current !== "")
        return current.split(/[\s(]/)[0] || "?"
      return "?"
    }
  }

  component Battery: Item {
    id: battery

    property bool warned: false

    readonly property var dev: {
      try { return UPower.displayDevice } catch (e) { return null }
    }
    readonly property bool present: !!(dev && dev.ready && dev.isLaptopBattery)
    readonly property int percent: {
      if (!present)
        return 0
      return Math.max(0, Math.min(100, Math.round(dev.percentage * 100)))
    }
    readonly property string status: {
      if (!present)
        return ""
      if (dev.state === UPowerDeviceState.Charging)
        return "Charging"
      if (dev.state === UPowerDeviceState.FullyCharged)
        return "Full"
      if (dev.state === UPowerDeviceState.Discharging)
        return "Discharging"
      if (dev.state === UPowerDeviceState.Empty)
        return "Empty"
      if (dev.state === UPowerDeviceState.PendingCharge)
        return "PendingCharge"
      return "Unknown"
    }
    readonly property bool charging: status === "Charging"
    readonly property bool low: present && percent <= 20 && status !== "Full"
    readonly property string batName: {
      if (!present)
        return ""
      const lv = Math.floor(percent / 10) * 10
      if (charging && lv < 100)
        return "bat-" + lv + "-chg"
      if (status === "Full")
        return "bat-charged"
      return "bat-" + lv
    }

    function checkWarning() {
      if (!present) {
        warned = false
        return
      }
      const lowNow = percent <= 20 && status !== "Charging" && status !== "Full"
      if (!lowNow) {
        warned = false
        return
      }
      if (warned)
        return
      warned = true
      NotificationServer.send("SharkShell", "battery-caution", "Battery low", "Plug in your charger. Battery is at " + percent + "%.", 2, 0)
    }

    onPercentChanged: checkWarning()
    onStatusChanged: checkWarning()
    onPresentChanged: checkWarning()

    Timer {
      interval: 1000
      running: battery.present
      repeat: true
      onTriggered: battery.checkWarning()
    }
  }

  component TopbarVisualizer: Item {
    id: root
    readonly property int visHeight: Theme.barHeight
    readonly property int squareSize: visHeight
    readonly property int waveWidth: VisualizerState.visWidth
    readonly property int barWidth: VisualizerState.bars * (VisualizerState.thickness + 1) - 1
    Layout.preferredWidth: VisualizerState.mode === "bars" ? barWidth : (VisualizerState.mode === "oscilloscope" ? squareSize : waveWidth)
    Layout.preferredHeight: visHeight
    Layout.alignment: Qt.AlignVCenter

    property bool active: true
    property var levels: []
    property var waveLevels: []
    property var waveHistory: []
    readonly property int historyCap: 48
    readonly property int topBars: VisualizerState.bars
    readonly property int idleMs: 20000
    readonly property int silenceMs: 1500
    readonly property int hideMs: 400
    readonly property bool visWanted: root.active && VisualizerState.topbar && VisualizerState.visualizerAvailable && Audio.hasStreams && !LockState.locked && !root.mediaMenuOpen && (root.QsWindow?.window?.visible ?? true)
    readonly property bool mediaMenuOpen: ClockState.open && ClockState.tab === 2

    property bool hasAudio: false
    property double lastActive: 0
    property double lastSound: 0
    property double lastFrame: 0
    property double lastRestart: 0
    property double lastDisplay: 0
    readonly property int displayInterval: Math.max(1, Math.round(1000 / VisualizerState.renderFps))

    function noteSignal() {
      root.lastActive = Date.now()
      if (!root.hasAudio)
        root.hasAudio = true
    }

    function clearVisual() {
      root.levels = []
      root.waveLevels = []
      root.waveHistory = []
    }

    function frameSilent(arr) {
      for (let i = 0; i < arr.length; i++) {
        const v = arr[i]
        if (VisualizerState.mode === "bars") {
          if (v > 0) return false
        } else if (VisualizerState.mode === "oscilloscope") {
          if (i % 2 === 1 && Math.abs(v - 50) > 0.5) return false
        } else if (v > 0.5 && Math.abs(v - 50) > 0.5) {
          return false
        }
      }
      return true
    }

    function restartVis() {
      hideTimer.stop()
      root.clearVisual()
      root.lastSound = 0
      root.lastFrame = 0
      root.lastRestart = Date.now()
      if (root.visWanted)
        VisualizerState.refreshStream(true)
    }

    function handleFrame(raw) {
      if (!root.visWanted || !raw)
        return
      const arr = []
      for (let i = 0; i < raw.length; i++) {
        const v = Number(raw[i])
        if (!isNaN(v)) arr.push(Util.clampPct(v))
      }
      if (arr.length === 0) return
      const now = Date.now()
      root.lastFrame = now
      const silent = root.frameSilent(arr)
      if (silent && !root.hasAudio) return
      if (silent) {
        if (root.lastSound > 0 && now - root.lastSound > root.silenceMs && !hideTimer.running)
          hideTimer.restart()
        return
      }
      hideTimer.stop()
      root.lastSound = now
      root.noteSignal()
      if (now - root.lastDisplay < root.displayInterval) return
      root.lastDisplay = now
      if (VisualizerState.mode === "wave") {
        root.waveLevels = VisualizerState.stabilize(root.waveLevels, arr)
        var history = root.waveHistory.concat(root.waveLevels)
        if (history.length > root.historyCap)
          history = history.slice(history.length - root.historyCap)
        root.waveHistory = history
      } else {
        root.levels = arr
      }
    }

    onVisWantedChanged: {
      if (root.visWanted) {
        root.lastFrame = 0
        root.lastRestart = Date.now()
        VisualizerState.acquireVisualizer("bar")
      } else {
        hideTimer.stop()
        root.clearVisual()
        root.hasAudio = false
        root.lastSound = 0
        VisualizerState.releaseVisualizer("bar")
      }
    }

    Component.onCompleted: {
      if (root.visWanted)
        VisualizerState.acquireVisualizer("bar")
    }

    Component.onDestruction: VisualizerState.releaseVisualizer("bar")

    Timer {
      interval: 1000
      repeat: true
      running: root.visWanted
      onTriggered: {
        if (root.hasAudio && Date.now() - root.lastActive > root.idleMs) {
          hideTimer.stop()
          root.hasAudio = false
          root.clearVisual()
        }
      }
    }

    Timer {
      interval: 1000
      repeat: true
      running: root.visWanted
      triggeredOnStart: true
      onTriggered: {
        if (!root.visWanted) return
        const now = Date.now()
        if (root.lastFrame === 0) {
          if (now - root.lastRestart > 3000)
            root.restartVis()
          return
        }
        if (now - root.lastFrame > 5000 && now - root.lastRestart > 5000)
          root.restartVis()
      }
    }

    Timer {
      id: hideTimer
      interval: root.hideMs
      repeat: false
      onTriggered: {
        root.lastSound = 0
        root.hasAudio = false
        root.clearVisual()
      }
    }

    Connections {
      target: VisualizerState
      function onModeChanged() {
        root.restartVis()
      }
      function onBarsChanged() {
        root.restartVis()
      }
      function onFpsChanged() {
        root.restartVis()
      }
      function onFrame(arr) {
        root.handleFrame(arr)
      }
    }

    Row {
      id: barRow
      anchors.fill: parent
      spacing: 1
      visible: VisualizerState.mode === "bars"
      Repeater {
        model: root.topBars
        delegate: Item {
          required property int index
          width: Math.max(1, Math.min(VisualizerState.thickness, Math.round((barRow.width - (root.topBars - 1) * barRow.spacing) / root.topBars)))
          height: barRow.height
          Rectangle {
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            height: Math.min(parent.height, Math.max(2, Math.round(parent.height * ((root.levels[index] || 0) / 100))))
            color: Theme.fg
          }
        }
      }
    }

    Shape {
      id: waveShape
      anchors.fill: parent
      visible: VisualizerState.mode !== "bars"
      property var pts: VisualizerState.mode === "oscilloscope" ? root.levels : root.waveHistory
      property var polyPoints: []
      function rebuild() {
        if (!visible || width <= 0 || height <= 0) {
          polyPoints = []
          return
        }
        var out = []
        var n = pts ? pts.length : 0
        if (VisualizerState.mode === "oscilloscope") {
          var m = Math.floor(n / 2)
          for (var i = 0; i < m; i++)
            out.push(Qt.point(Util.clampPct(pts[2 * i] || 0) / 100 * width, height - Util.clampPct(pts[2 * i + 1] || 0) / 100 * height))
        } else {
          var count = Math.max(2, Math.min(n, 48))
          var start = n - count
          for (var j = 0; j < count; j++)
            out.push(Qt.point((j / (count - 1)) * width, height - Util.clampPct(pts[start + j] || 0) / 100 * height))
        }
        polyPoints = out
      }
      onPtsChanged: rebuild()
      onVisibleChanged: rebuild()
      onWidthChanged: rebuild()
      onHeightChanged: rebuild()
      Component.onCompleted: rebuild()
      ShapePath {
        strokeColor: Theme.fg
        strokeWidth: VisualizerState.thickness
        fillColor: "transparent"
        capStyle: ShapePath.RoundCap
        joinStyle: ShapePath.RoundJoin
        PathPolyline { path: waveShape.polyPoints }
      }
    }

    MouseArea {
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onClicked: SettingsState.openTab(3, root.QsWindow.window)
      onWheel: VisualizerState.cycleMode()
    }
  }
}
