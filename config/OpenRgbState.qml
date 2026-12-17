pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
  id: root

  readonly property string cacheDir: Quickshell.env("HOME") + "/.cache/sharkshell"
  readonly property var modes: ["static", "visualizer"]
  readonly property var modeLabels: ["Static", "Visualizer"]
  readonly property int brightnessDef: 100

  property bool available: false
  property bool detected: false
  property var devices: []
  property int deviceIndex: 0
  readonly property var device: {
    if (!root.devices || root.devices.length === 0)
      return null
    const i = Math.min(Math.max(0, root.deviceIndex), root.devices.length - 1)
    return root.devices[i]
  }
  readonly property string deviceName: root.device ? String(root.device.name) : ""
  readonly property int ledCount: Math.max(1, root.device && root.device.ledCount ? root.device.ledCount : 1)
  readonly property int deviceCount: root.devices ? root.devices.length : 0

  property bool enabled: true
  property string mode: "static"
  property int brightness: root.brightnessDef

  property bool enabledLoaded: false
  property bool modeLoaded: false
  property bool brightnessLoaded: false
  property bool deviceLoaded: false
  readonly property bool ready: root.enabledLoaded && root.modeLoaded
    && root.brightnessLoaded && root.deviceLoaded

  property var visLevels: []
  property double lastVisFrame: 0
  property var pendingArgs: null
  property string pendingSignature: ""
  property string lastSignature: ""

  readonly property bool visualizerActive: root.enabled && root.mode === "visualizer"
    && root.ready && root.available && VisualizerState.visualizerAvailable

  readonly property var wallpaperColors: [
    DynamicTheme.role("primary", "#eeb7d1"),
    DynamicTheme.role("secondary", "#dfbdcc"),
    DynamicTheme.role("tertiary", "#f3d5ff")
  ]

  function modeLabel(m) {
    const i = root.modes.indexOf(m || root.mode)
    return i >= 0 ? root.modeLabels[i] : "Static"
  }

  function setEnabled(v) {
    root.enabled = !!v
  }

  function setMode(m) {
    m = String(m || "").toLowerCase()
    if (root.modes.indexOf(m) < 0)
      return
    root.mode = m
  }

  function cycleMode() {
    const i = root.modes.indexOf(root.mode)
    root.mode = root.modes[(i + 1) % root.modes.length]
  }

  function setBrightness(v) {
    v = parseFloat(v)
    if (isNaN(v))
      return
    root.brightness = Math.max(0, Math.min(100, Math.round(v)))
  }

  function resetBrightness() {
    root.brightness = root.brightnessDef
  }

  function cycleDevice() {
    if (root.deviceCount <= 1)
      return
    root.deviceIndex = (Math.min(root.deviceIndex, root.deviceCount - 1) + 1) % root.deviceCount
  }

  function parseDevices(text) {
    const lines = String(text || "").split("\n")
    const out = []
    let cur = null
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i]
      const m = /^(\d+):\s*(.*)$/.exec(line)
      if (m) {
        if (cur)
          out.push(cur)
        cur = { index: parseInt(m[1], 10), name: m[2].trim(), ledCount: 1 }
        continue
      }
      if (cur && /^\s*LEDs:\s*/.test(line)) {
        const part = line.slice(line.indexOf("LEDs:") + 5)
        const names = part.match(/'[^']*'/g)
        if (names && names.length > 0)
          cur.ledCount = names.length
      }
    }
    if (cur)
      out.push(cur)
    return out
  }

  function detect() {
    if (detectProc.running)
      return
    detectProc.output = ""
    detectProc.running = true
  }

  function sampleLevels(arr, n) {
    const out = []
    if (!arr || arr.length === 0 || n <= 0)
      return out
    for (let i = 0; i < n; i++) {
      const start = Math.floor(i * arr.length / n)
      const end = Math.max(start + 1, Math.floor((i + 1) * arr.length / n))
      let sum = 0
      let count = 0
      for (let j = start; j < end && j < arr.length; j++) {
        sum += arr[j]
        count++
      }
      out.push(count > 0 ? sum / count : 0)
    }
    return out
  }

  function handleFrame(data) {
    const parts = String(data).split(";")
    const arr = []
    for (let i = 0; i < parts.length; i++) {
      const v = parseInt(parts[i], 10)
      if (!isNaN(v))
        arr.push(Util.clampPct(v))
    }
    if (arr.length === 0)
      return
    const raw = root.sampleLevels(arr, root.ledCount)
    const prev = root.visLevels || []
    const next = []
    for (let i = 0; i < raw.length; i++) {
      const p = prev[i] || 0
      const t = raw[i]
      const factor = t > p ? 0.7 : 0.35
      next.push(p + (t - p) * factor)
    }
    root.visLevels = next
    root.lastVisFrame = Date.now()
  }

  function gradientColor(t) {
    t = Math.max(0, Math.min(1, t))
    const stops = root.wallpaperColors
    if (!stops || stops.length === 0)
      return "#ffffff"
    if (stops.length === 1)
      return String(stops[0])
    const pos = t * (stops.length - 1)
    const idx = Math.min(stops.length - 2, Math.floor(pos))
    return DynamicColor.mix(stops[idx], stops[idx + 1], pos - idx)
  }

  function applyBrightness(hex, level) {
    const b = Math.max(0, Math.min(1, (root.brightness / 100) * level))
    if (b <= 0)
      return "#000000"
    return DynamicColor.shade(hex, -(1 - b))
  }

  function staticColors() {
    const n = Math.max(1, root.ledCount)
    const out = []
    for (let i = 0; i < n; i++) {
      const t = n === 1 ? 0 : i / (n - 1)
      out.push(root.applyBrightness(root.gradientColor(t), 1))
    }
    return out
  }

  function visualizerColors(levels) {
    const n = Math.max(1, root.ledCount)
    const out = []
    for (let i = 0; i < n; i++) {
      const lvl = Math.max(0, Math.min(100, (levels && levels[i]) || 0)) / 100
      const base = root.gradientColor(n === 1 ? 0 : i / (n - 1))
      const boosted = DynamicColor.mix(base, "#ffffff", lvl * 0.25)
      out.push(root.applyBrightness(boosted, 0.12 + 0.88 * lvl))
    }
    return out
  }

  function hexTriple(colors) {
    const out = []
    for (let i = 0; i < colors.length; i++) {
      let h = String(colors[i] || "#000000")
      if (h.charAt(0) === "#")
        h = h.slice(1)
      if (!/^[0-9a-fA-F]{6}$/.test(h))
        h = "000000"
      out.push(h.toUpperCase())
    }
    return out
  }

  function colorsCommand(colors) {
    return ["openrgb", "--device", String(root.deviceIndex), "--mode", "Direct",
      "--color", root.hexTriple(colors).join(",")]
  }

  function offCommand() {
    return ["openrgb", "--device", String(root.deviceIndex), "--mode", "Off"]
  }

  function sendArgs(args, signature) {
    if (!root.available || !args || args.length === 0)
      return
    if (root.pendingArgs && root.pendingSignature === signature)
      return
    if (!root.pendingArgs && cmdProc.running && root.lastSignature === signature)
      return
    if (!root.pendingArgs && !cmdProc.running && root.lastSignature === signature)
      return
    root.pendingArgs = args
    root.pendingSignature = signature
    if (!cmdProc.running)
      root.flushArgs()
  }

  function flushArgs() {
    if (cmdProc.running || !root.pendingArgs)
      return
    const args = root.pendingArgs
    const signature = root.pendingSignature
    root.pendingArgs = null
    root.pendingSignature = ""
    root.lastSignature = signature
    cmdProc.command = args
    cmdProc.running = true
  }

  function applyNow() {
    if (!root.ready || !root.available)
      return
    if (!root.enabled) {
      root.sendArgs(root.offCommand(), "off:" + root.deviceIndex)
      return
    }
    if (root.visualizerActive)
      return
    const colors = root.staticColors()
    const hex = root.hexTriple(colors)
    root.sendArgs(root.colorsCommand(colors), "d:" + root.deviceIndex + ":" + hex.join(","))
  }

  function scheduleApply() {
    if (!root.ready || !root.available)
      return
    applyTimer.restart()
  }

  function pushVisualFrame() {
    if (!root.visualizerActive)
      return
    const now = Date.now()
    let levels = root.visLevels || []
    if (root.lastVisFrame > 0 && now - root.lastVisFrame > 800) {
      const decayed = []
      for (let i = 0; i < root.ledCount; i++)
        decayed.push((levels[i] || 0) * 0.85)
      levels = decayed
      root.visLevels = levels
    }
    const colors = root.visualizerColors(levels)
    const hex = root.hexTriple(colors)
    root.sendArgs(root.colorsCommand(colors), "d:" + root.deviceIndex + ":" + hex.join(","))
  }

  onEnabledChanged: {
    if (root.enabledLoaded)
      enabledFile.setText(root.enabled ? "1" : "0")
    root.scheduleApply()
  }

  onModeChanged: {
    if (root.modeLoaded)
      modeFile.setText(root.mode)
    root.visLevels = []
    root.lastVisFrame = 0
    root.scheduleApply()
  }

  onBrightnessChanged: {
    if (root.brightnessLoaded)
      brightnessFile.setText(String(root.brightness))
    root.lastSignature = ""
    root.scheduleApply()
  }

  onDeviceIndexChanged: {
    if (root.deviceLoaded)
      deviceFile.setText(String(root.deviceIndex))
    root.visLevels = []
    root.lastVisFrame = 0
    root.lastSignature = ""
    root.scheduleApply()
  }

  onLedCountChanged: {
    root.visLevels = []
    root.lastSignature = ""
    root.scheduleApply()
  }

  onReadyChanged: root.scheduleApply()

  onVisualizerActiveChanged: {
    if (root.visualizerActive) {
      root.visLevels = []
      root.lastVisFrame = 0
      visRestart.stop()
      if (!visProc.running)
        visProc.running = true
    } else {
      visRestart.stop()
      if (visProc.running)
        visProc.running = false
      root.visLevels = []
      root.lastVisFrame = 0
      root.scheduleApply()
    }
  }

  Component.onCompleted: root.detect()

  Connections {
    target: VisualizerState
    function onVisualizerAvailableChanged() {
      root.lastSignature = ""
      root.scheduleApply()
    }
  }

  Connections {
    target: DynamicTheme
    function onRolesChanged() {
      root.lastSignature = ""
      root.scheduleApply()
    }
  }

  IpcHandler {
    target: "openrgb"
    function enable(): void { root.setEnabled(true) }
    function disable(): void { root.setEnabled(false) }
    function toggle(): void { root.setEnabled(!root.enabled) }
    function mode(m: string): void { root.setMode(m) }
    function brightness(v: int): void { root.setBrightness(v) }
    function state(): string {
      return "enabled=" + root.enabled + " mode=" + root.mode
        + " brightness=" + root.brightness
        + " available=" + root.available
        + " device=" + root.deviceIndex
        + " leds=" + root.ledCount
    }
  }

  FileView {
    id: enabledFile
    path: root.cacheDir + "/openrgb-enabled"
    watchChanges: true
    printErrors: false
    onLoaded: {
      const t = text().trim().toLowerCase()
      root.enabled = !(t === "0" || t === "false" || t === "off")
      root.enabledLoaded = true
    }
    onLoadFailed: root.enabledLoaded = true
    onFileChanged: reload()
  }

  FileView {
    id: modeFile
    path: root.cacheDir + "/openrgb-mode"
    watchChanges: true
    printErrors: false
    onLoaded: {
      const t = text().trim().toLowerCase()
      if (root.modes.indexOf(t) >= 0)
        root.mode = t
      root.modeLoaded = true
    }
    onLoadFailed: root.modeLoaded = true
    onFileChanged: reload()
  }

  FileView {
    id: brightnessFile
    path: root.cacheDir + "/openrgb-brightness"
    watchChanges: true
    printErrors: false
    onLoaded: {
      const v = parseInt(text().trim(), 10)
      if (!isNaN(v))
        root.brightness = Math.max(0, Math.min(100, v))
      root.brightnessLoaded = true
    }
    onLoadFailed: root.brightnessLoaded = true
    onFileChanged: reload()
  }

  FileView {
    id: deviceFile
    path: root.cacheDir + "/openrgb-device"
    watchChanges: true
    printErrors: false
    onLoaded: {
      const v = parseInt(text().trim(), 10)
      if (!isNaN(v) && v >= 0)
        root.deviceIndex = v
      root.deviceLoaded = true
    }
    onLoadFailed: root.deviceLoaded = true
    onFileChanged: reload()
  }

  Timer {
    id: applyTimer
    interval: 120
    repeat: false
    onTriggered: root.applyNow()
  }

  Timer {
    id: visTimer
    interval: Math.max(70, Math.round(1000 / Math.min(Math.max(VisualizerState.renderFps, 1), 12)))
    repeat: true
    running: root.visualizerActive
    triggeredOnStart: true
    onTriggered: root.pushVisualFrame()
  }

  Timer {
    id: visRestart
    interval: 800
    repeat: false
    onTriggered: {
      if (root.visualizerActive && !visProc.running)
        visProc.running = true
    }
  }

  Timer {
    id: checkTimer
    interval: 15000
    repeat: false
    onTriggered: {
      if (!root.available)
        root.detect()
    }
  }

  Process {
    id: mkdirProc
    running: true
    command: ["mkdir", "-p", root.cacheDir]
  }

  Process {
    id: detectProc
    property string output: ""
    command: ["timeout", "4", "openrgb", "--list-detailed"]
    stdout: SplitParser {
      onRead: data => detectProc.output += data + "\n"
    }
    onExited: exitCode => {
      const out = detectProc.output
      detectProc.output = ""
      const list = root.parseDevices(out)
      if (exitCode === 0 && list.length > 0) {
        root.devices = list
        root.available = true
        root.lastSignature = ""
        if (root.deviceIndex >= list.length)
          root.deviceIndex = 0
        root.scheduleApply()
      } else {
        root.devices = []
        root.available = false
        checkTimer.restart()
      }
      root.detected = true
    }
  }

  Process {
    id: cmdProc
    onExited: root.flushArgs()
  }

  Process {
    id: visProc
    command: Daemon.guarded(["sh", "-c", VisualizerState.command("bars", 32)])
    stdout: SplitParser {
      onRead: data => root.handleFrame(data)
    }
    onExited: {
      if (root.visualizerActive)
        visRestart.restart()
    }
  }
}
