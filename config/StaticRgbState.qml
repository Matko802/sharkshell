pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
  id: root

  readonly property string cacheDir: Quickshell.env("HOME") + "/.cache/sharkshell"
  property bool enabled: false
  property bool available: false
  property bool enabledLoaded: false
  property int deviceIndex: 0
  property int ledCount: 1
  property string lastSignature: ""
  property var pendingArgs: null
  property string pendingSignature: ""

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

  function staticColors() {
    const n = Math.max(1, root.ledCount)
    const out = []
    for (let i = 0; i < n; i++) {
      const t = n === 1 ? 0 : i / (n - 1)
      out.push(root.gradientColor(t))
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

  function sendArgs(args, signature) {
    if (!root.enabled || !root.available || !args || args.length === 0)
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
    if (!root.enabled || cmdProc.running || !root.pendingArgs)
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
    if (!root.enabled || !root.available)
      return
    const colors = root.staticColors()
    const hex = root.hexTriple(colors)
    root.sendArgs(root.colorsCommand(colors), "s:" + root.deviceIndex + ":" + hex.join(","))
  }

  function scheduleApply() {
    if (!root.enabled || !root.available)
      return
    applyTimer.restart()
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

  function setEnabled(v) {
    v = !!v
    if (root.enabled === v)
      return
    root.enabled = v
  }

  onEnabledChanged: {
    if (root.enabledLoaded)
      enabledFile.setText(root.enabled ? "1" : "0")
    root.lastSignature = ""
    if (!root.enabled) {
      applyTimer.stop()
      retryTimer.stop()
      root.pendingArgs = null
      root.pendingSignature = ""
      return
    }
    if (root.available)
      root.scheduleApply()
    else
      root.detect()
  }

  Connections {
    target: DynamicTheme
    function onRolesChanged() {
      if (root.enabled && root.available)
        root.scheduleApply()
    }
  }

  Component.onCompleted: root.detect()

  FileView {
    id: enabledFile
    path: root.cacheDir + "/static-rgb-enabled"
    watchChanges: false
    printErrors: false
    onLoaded: {
      const t = text().trim().toLowerCase()
      root.enabled = t === "1" || t === "true" || t === "on"
      root.enabledLoaded = true
    }
    onLoadFailed: root.enabledLoaded = true
  }

  Timer {
    id: applyTimer
    interval: 120
    repeat: false
    onTriggered: root.applyNow()
  }

  Timer {
    id: retryTimer
    interval: 5000
    repeat: false
    onTriggered: if (root.enabled)
      root.detect()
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
        root.available = true
        root.deviceIndex = 0
        root.ledCount = Math.max(1, list[0].ledCount || 1)
        root.lastSignature = ""
        if (root.enabled)
          root.scheduleApply()
      } else {
        root.available = false
        if (root.enabled)
          retryTimer.restart()
      }
    }
  }

  Process {
    id: cmdProc
    onExited: root.flushArgs()
  }
}
