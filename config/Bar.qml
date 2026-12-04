import QtQuick
import QtQuick.Layouts
import QtQuick.Controls
import Quickshell
import Quickshell.Io
import Quickshell.Widgets
import Quickshell.Services.UPower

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
          running: (root.QsWindow?.window?.visible ?? true) && !IdleManager.gaming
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
        radius: 3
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
      visible: !root.rightOnly && VisualizerState.topbar && rightVisualizer.hasAudio && !IdleManager.gaming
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
      radius: Theme.rounding
      color: (root.qsHover && !root.menuOpen) ? Theme.fg : "transparent"

      Battery { id: bat }

      RowLayout {
        id: quickSettingsRow
        anchors.centerIn: parent
        spacing: Theme.spacingS

        Item { Layout.preferredWidth: 18; Layout.preferredHeight: 18; QIcon { anchors.centerIn: parent; name: Audio.icon; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : Theme.fg } }
        Item { Layout.preferredWidth: 18; Layout.preferredHeight: 18; QIcon { anchors.centerIn: parent; name: Network.online ? Network.icon : "wifi-off"; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : (Network.online ? Theme.fg : Theme.muted2) } }
        Item {
          Layout.preferredWidth: 18; Layout.preferredHeight: 18
          visible: bat.batName !== ""
          QIcon { anchors.centerIn: parent; name: bat.batName; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : Theme.fg }
        }
      }

      MouseArea {
        id: quickSettingsMa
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
    text: "?"
    color: Theme.fg
    font.pixelSize: 12
    visible: text !== "" && text !== "niri"

    Process {
      id: detect
      running: true
      command: ["sh", "-c", "command -v niri >/dev/null 2>&1 && niri msg -j workspaces >/dev/null 2>&1 && echo niri || echo mango"]
      stdout: SplitParser {
        onRead: data => {
          if (data.trim() === "niri") {
            layoutLabel.text = ""
            mangoWatch.running = false
          } else {
            mangoWatch.running = true
          }
        }
      }
    }

    Process {
      id: mangoWatch
      running: false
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
      id: appIcon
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
      id: windowLabel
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
    readonly property string batName: {
      try {
        const dev = UPower.displayDevice
        if (!dev || !dev.ready || !dev.isLaptopBattery)
          return ""
        const p = Math.max(0, Math.min(100, Math.round(dev.percentage * 100)))
        const lv = Math.floor(p / 10) * 10
        if (dev.state === UPowerDeviceState.Charging && lv < 100)
          return "bat-" + lv + "-chg"
        if (dev.state === UPowerDeviceState.FullyCharged)
          return "bat-charged"
        return "bat-" + lv
      } catch (e) {
        return ""
      }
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

    property var levels: []
    property var waveLevels: []
    property var waveHistory: []
    readonly property int historyCap: 2048
    readonly property int topBars: VisualizerState.bars
    readonly property int idleMs: 20000
    readonly property int silenceMs: 700
    readonly property int hideMs: 400
    readonly property bool visWanted: VisualizerState.topbar && VisualizerState.visualizerAvailable && !IdleManager.gaming

    property bool hasAudio: false
    property double lastActive: 0
    property double lastSound: 0
    property double lastFrame: 0
    property double lastRestart: 0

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

    function visibleFlat() {
      const pts = VisualizerState.mode === "oscilloscope" ? root.levels : root.waveHistory
      const n = pts ? pts.length : 0
      if (n < 2) return true
      if (VisualizerState.mode === "oscilloscope") {
        for (let i = 1; i < n; i += 2)
          if (Math.abs(Util.clampPct(pts[i] || 0) - 50) > 0.5) return false
        return true
      }
      const count = Math.max(2, Math.min(n, Math.floor(root.width)))
      const start = n - count
      for (let i = start; i < n; i++) {
        const v = Util.clampPct(pts[i] || 0)
        if (VisualizerState.mode === "bars") {
          if (v > 0.5) return false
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
      visProc.running = false
      restartTimer.restart()
    }

    onVisWantedChanged: {
      if (!root.visWanted) {
        hideTimer.stop()
        root.clearVisual()
        root.hasAudio = false
        root.lastSound = 0
        visProc.running = false
      }
    }

    Timer {
      id: idleCheck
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
      id: procWatch
      interval: 1000
      repeat: true
      running: root.visWanted
      triggeredOnStart: true
      onTriggered: {
        if (!root.visWanted) return
        const now = Date.now()
        if (!visProc.running) {
          if (now - root.lastRestart < 1000) return
          root.lastRestart = now
          visProc.running = true
          return
        }
        if (root.lastFrame > 0 && now - root.lastFrame > 5000 && now - root.lastRestart > 5000)
          root.restartVis()
      }
    }

    Timer {
      id: restartTimer
      interval: 200
      repeat: false
      onTriggered: if (root.visWanted) visProc.running = true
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

    Process {
      id: visProc
      command: Daemon.guarded(["sh", "-c", VisualizerState.command(VisualizerState.mode, root.topBars)])
      onStarted: root.lastFrame = Date.now()
      onExited: {
        hideTimer.stop()
        root.clearVisual()
      }
      stdout: SplitParser {
        onRead: data => {
          const parts = String(data).split(";")
          const arr = []
          for (let i = 0; i < parts.length; i++) {
            const v = parseInt(parts[i], 10)
            if (!isNaN(v)) arr.push(Util.clampPct(v))
          }
          if (arr.length === 0) return
          root.lastFrame = Date.now()
          const silent = root.frameSilent(arr)
          root.levels = arr
          root.waveLevels = VisualizerState.stabilize(root.waveLevels, arr)
          root.waveHistory = root.waveHistory.concat(root.waveLevels).slice(-root.historyCap)
          if (silent) {
            if (root.lastSound > 0 && Date.now() - root.lastSound > root.silenceMs) {
              if (root.visibleFlat()) {
                if (!hideTimer.running) hideTimer.restart()
              } else {
                hideTimer.stop()
              }
            }
            return
          }
          hideTimer.stop()
          root.lastSound = Date.now()
          root.noteSignal()
        }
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
            Behavior on height {
              NumberAnimation {
                duration: 90
                easing.type: Easing.OutCubic
              }
            }
          }
        }
      }
    }

    Canvas {
      id: waveCanvas
      anchors.fill: parent
      visible: VisualizerState.mode !== "bars"
      property var pts: VisualizerState.mode === "oscilloscope" ? root.levels : root.waveHistory
      onPtsChanged: if (visible) requestPaint()
      onVisibleChanged: if (visible) requestPaint()
      onWidthChanged: if (visible) requestPaint()
      onHeightChanged: if (visible) requestPaint()
      Connections {
        target: VisualizerState
        function onModeChanged() {
          if (waveCanvas.visible) waveCanvas.requestPaint()
        }
      }
      function strokePath(ctx, w, a) {
        ctx.strokeStyle = Theme.fg
        ctx.lineWidth = w
        ctx.globalAlpha = a
        ctx.beginPath()
        const n = pts ? pts.length : 0
        const count = Math.max(2, Math.min(n, Math.floor(width)))
        const start = n - count
        for (var i = 0; i < count; i++) {
          var v = Util.clampPct(pts[start + i] || 0)
          var x = (i / (count - 1)) * width
          var y = height - (v / 100) * height
          if (i === 0) ctx.moveTo(x, y)
          else ctx.lineTo(x, y)
        }
        ctx.stroke()
        ctx.globalAlpha = 1
      }
      function scopePath(ctx, w, a) {
        ctx.strokeStyle = Theme.fg
        ctx.lineWidth = w
        ctx.globalAlpha = a
        ctx.beginPath()
        const n = Math.floor((pts ? pts.length : 0) / 2)
        for (var i = 0; i < n; i++) {
          var x = Util.clampPct(pts[2 * i] || 0) / 100 * width
          var y = height - Util.clampPct(pts[2 * i + 1] || 0) / 100 * height
          if (i === 0) ctx.moveTo(x, y)
          else ctx.lineTo(x, y)
        }
        ctx.stroke()
        ctx.globalAlpha = 1
      }
      onPaint: {
        var ctx = getContext("2d")
        var n = pts ? pts.length : 0
        if (width <= 0 || height <= 0) return
        ctx.lineJoin = "round"
        if (VisualizerState.mode === "oscilloscope") {
          if (n < 4) return
          ctx.clearRect(0, 0, width, height)
          scopePath(ctx, VisualizerState.thickness, 1)
        } else {
          if (n < 2) return
          ctx.clearRect(0, 0, width, height)
          strokePath(ctx, VisualizerState.thickness, 1)
        }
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
