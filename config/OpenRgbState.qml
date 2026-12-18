pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Pipewire

Scope {
  id: root

  readonly property string cacheDir: Quickshell.env("HOME") + "/.cache/sharkshell"
  readonly property string visStateDir: root.cacheDir + "/openrgb-visualizer"
  readonly property string visConfigDir: root.visStateDir + "/OpenRGB"
  readonly property string guiPidFile: root.visStateDir + "/gui.pid"
  readonly property string helperScript: Quickshell.shellPath("openrgb_visualizer.py")
  readonly property int effectFps: 60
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

  property var pendingArgs: null
  property string pendingSignature: ""
  property string lastSignature: ""

  readonly property bool visualizerActive: root.enabled && root.mode === "visualizer"
    && root.ready && root.available
  readonly property string sinkKey: {
    const sink = Pipewire.defaultAudioSink
    return sink ? String(sink.id) + ":" + String(sink.description || sink.name || "") : ""
  }
  readonly property string wantedHelperSignature: root.visualizerActive
    ? String(root.brightness) + "|" + root.sinkKey : ""
  property string helperRunningSignature: ""
  property bool helperDirty: false
  property bool helperApplied: false
  property bool guiStopping: false

  readonly property var wallpaperColors: root.paletteColors()

  function hueDistance(a, b) {
    const d = Math.abs(a - b) % 360
    return d > 180 ? 360 - d : d
  }

  function paletteColors() {
    const roles = DynamicTheme.roles || {}
    const seen = {}
    const candidates = []
    for (const key in roles) {
      const raw = String(roles[key] || "")
      if (!DynamicColor.isValid(raw))
        continue
      const color = raw.toLowerCase()
      if (seen[color])
        continue
      seen[color] = true
      const hsl = DynamicColor.toHsl(color)
      if (!hsl)
        continue
      const chroma = hsl.s * (1 - Math.abs(2 * hsl.l - 1))
      const score = chroma * (0.4 + 0.6 * hsl.s)
        * (0.6 + 0.4 * (1 - Math.abs(2 * hsl.l - 1)))
      if (chroma < 0.12 || score <= 0.15)
        continue
      candidates.push({ color: color, hue: hsl.h * 360, score: score })
    }
    candidates.sort((a, b) => b.score - a.score)
    const picks = []
    for (let pass = 0; pass < 2 && picks.length < 3; pass++) {
      for (let i = 0; i < candidates.length && picks.length < 3; i++) {
        const candidate = candidates[i]
        if (pass === 0) {
          let tooClose = false
          for (let j = 0; j < picks.length; j++) {
            if (root.hueDistance(picks[j].hue, candidate.hue) < 40) {
              tooClose = true
              break
            }
          }
          if (tooClose)
            continue
        }
        let duplicate = false
        for (let j = 0; j < picks.length; j++) {
          if (picks[j].color === candidate.color) {
            duplicate = true
            break
          }
        }
        if (!duplicate)
          picks.push(candidate)
      }
    }
    if (picks.length === 0) {
      return [
        DynamicTheme.role("primary", "#eeb7d1"),
        DynamicTheme.role("secondary", "#dfbdcc"),
        DynamicTheme.role("tertiary", "#f3d5ff")
      ]
    }
    if (picks.length === 1)
      picks.push(picks[0])
    if (picks.length === 2)
      picks.push(picks[0])
    return [picks[0].color, picks[1].color, picks[2].color]
  }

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
    if (root.mode === m) {
      root.lastSignature = ""
      if (root.visualizerActive)
        root.requestHelper()
      else
        root.scheduleApply()
      return
    }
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
    if (root.visualizerActive || root.guiStopping)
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

  function helperArgs() {
    return ["python3", root.helperScript, "apply",
      "--state-dir", root.visStateDir,
      "--brightness", String(root.brightness),
      "--fps", String(root.effectFps)]
  }

  function requestHelper() {
    if (!root.visualizerActive)
      return
    if (helperProc.running) {
      root.helperDirty = root.helperRunningSignature !== root.wantedHelperSignature
      return
    }
    const sig = root.wantedHelperSignature
    if (!sig)
      return
    root.helperDirty = false
    root.helperRunningSignature = sig
    helperProc.command = root.helperArgs()
    helperProc.running = true
  }

  function guiCommand() {
    return ["sh", "-c",
      "mkdir -p \"$1\" && printf '%s\\n' \"$$\" > \"$2\" && exec openrgb --config \"$3\" --startminimized",
      "sh", root.visStateDir, root.guiPidFile, root.visConfigDir]
  }

  function cleanupStaleGui() {
    if (cleanupProc.running)
      return
    cleanupProc.running = true
  }

  function startVisualizerGui() {
    if (!root.visualizerActive || !root.helperApplied || root.guiStopping
        || guiProc.running || cleanupProc.running)
      return
    guiProc.running = true
  }

  function stopVisualizerGui() {
    if (guiProc.running) {
      root.guiStopping = true
      guiStopTimer.restart()
      guiProc.running = false
    }
  }

  onEnabledChanged: {
    if (root.enabledLoaded)
      enabledFile.setText(root.enabled ? "1" : "0")
    root.scheduleApply()
  }

  onModeChanged: {
    if (root.modeLoaded)
      modeFile.setText(root.mode)
    root.scheduleApply()
  }

  onBrightnessChanged: {
    if (root.brightnessLoaded)
      brightnessFile.setText(String(root.brightness))
    root.lastSignature = ""
    if (root.visualizerActive)
      root.requestHelper()
    else
      root.scheduleApply()
  }

  onDeviceIndexChanged: {
    if (root.deviceLoaded)
      deviceFile.setText(String(root.deviceIndex))
    root.lastSignature = ""
    if (!root.visualizerActive)
      root.scheduleApply()
  }

  onLedCountChanged: {
    root.lastSignature = ""
    if (!root.visualizerActive)
      root.scheduleApply()
  }

  onReadyChanged: root.scheduleApply()

  onWantedHelperSignatureChanged: {
    if (root.visualizerActive)
      root.requestHelper()
  }

  onSinkKeyChanged: {
    if (root.visualizerActive)
      root.requestHelper()
  }

  onVisualizerActiveChanged: {
    root.lastSignature = ""
    if (root.visualizerActive) {
      root.helperApplied = false
      root.helperDirty = false
      root.requestHelper()
    } else {
      root.helperDirty = false
      root.stopVisualizerGui()
      root.cleanupStaleGui()
      if (!root.guiStopping)
        root.scheduleApply()
    }
  }

  Component.onCompleted: {
    root.cleanupStaleGui()
    root.detect()
  }

  Connections {
    target: DynamicTheme
    function onRolesChanged() {
      root.lastSignature = ""
      if (!root.visualizerActive)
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
        + " visualizer=" + root.visualizerActive
        + " helper=" + root.helperApplied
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
    id: helperRetry
    interval: 5000
    repeat: false
    onTriggered: {
      if (root.visualizerActive)
        root.requestHelper()
    }
  }

  Timer {
    id: guiRestart
    interval: 2000
    repeat: false
    onTriggered: {
      if (!root.visualizerActive)
        return
      if (root.guiStopping || guiProc.running)
        return
      root.requestHelper()
    }
  }

  Timer {
    id: guiStopTimer
    interval: 1000
    repeat: false
    onTriggered: {
      if (guiProc.running) {
        guiStopTimer.restart()
        return
      }
      root.guiStopping = false
      if (!root.visualizerActive)
        root.scheduleApply()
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
    id: cleanupProc
    command: ["sh", "-c",
      "cfg=\"$1\"; pidf=\"$2\"; "
      + "if [ -s \"$pidf\" ]; then "
      + "p=$(cat \"$pidf\" 2>/dev/null); "
      + "case \"$p\" in ''|*[!0-9]*) ;; *) "
      + "if kill -0 \"$p\" 2>/dev/null && tr '\\0' ' ' < \"/proc/$p/cmdline\" 2>/dev/null | grep -F -- \"openrgb --config $cfg\" >/dev/null; then "
      + "kill \"$p\" 2>/dev/null || true; fi;; esac; fi; "
      + "for d in /proc/[0-9]*; do "
      + "p=${d#/proc/}; [ \"$p\" = \"$$\" ] && continue; "
      + "cmd=$(tr '\\0' ' ' < \"$d/cmdline\" 2>/dev/null) || continue; "
      + "case \"$cmd\" in *\"openrgb --config $cfg\"*) kill \"$p\" 2>/dev/null || true;; esac; "
      + "done; rm -f \"$pidf\"",
      "sh", root.visConfigDir, root.guiPidFile]
    onExited: if (root.visualizerActive && root.helperApplied)
      root.startVisualizerGui()
  }

  Process {
    id: helperProc
    onExited: exitCode => {
      const sig = root.helperRunningSignature
      root.helperRunningSignature = ""
      if (!root.visualizerActive) {
        root.helperDirty = false
        root.scheduleApply()
        return
      }
      if (exitCode === 0)
        root.helperApplied = true
      if (root.helperDirty || root.wantedHelperSignature !== sig) {
        root.helperDirty = false
        root.requestHelper()
        return
      }
      if (exitCode === 0) {
        root.startVisualizerGui()
      } else {
        helperRetry.restart()
      }
    }
  }

  Process {
    id: guiProc
    command: root.guiCommand()
    environment: ({
      "QT_QPA_PLATFORM": "offscreen",
      "XDG_CONFIG_HOME": root.visStateDir,
      "XDG_CACHE_HOME": root.visStateDir + "/cache"
    })
    onExited: exitCode => {
      guiStopTimer.stop()
      root.guiStopping = false
      if (!root.visualizerActive) {
        root.cleanupStaleGui()
        root.scheduleApply()
      } else if (root.helperApplied) {
        guiRestart.restart()
      }
    }
  }
}
