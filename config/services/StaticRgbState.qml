pragma Singleton
import QtQuick
import Quickshell
import qs.services
import qs.utils

Scope {
  id: root

  readonly property string cacheDir: Quickshell.env("HOME") + "/.cache/sharkshell"
  property bool enabled: false
  property bool available: false
  property bool enabledLoaded: false
  property int deviceIndex: 0
  property int ledCount: 1
  property var _palette: []
  readonly property var wallpaperColors: root._palette

  function hueDistance(a, b) {
    const d = Math.abs(a - b) % 360
    return d > 180 ? 360 - d : d
  }

  function paletteColors() {
    return root._palette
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

  function intenseColor(hex) {
    let h = String(hex || "#000000").replace("#", "")
    if (!/^[0-9a-fA-F]{6}$/.test(h))
      return "#000000"
    const r = parseInt(h.slice(0, 2), 16) / 255
    const g = parseInt(h.slice(2, 4), 16) / 255
    const b = parseInt(h.slice(4, 6), 16) / 255
    const max = Math.max(r, g, b)
    const min = Math.min(r, g, b)
    const delta = max - min
    const val = Math.min(0.94, Math.max(0.73, max))
    if (delta <= 0)
      return "#" + [val, val, val].map(v => Math.round(v * 255).toString(16).padStart(2, "0").toUpperCase()).join("")
    let hue = max === r ? 60 * (((g - b) / delta) % 6) : max === g ? 60 * ((b - r) / delta + 2) : 60 * ((r - g) / delta + 4)
    if (hue < 0)
      hue += 360
    const origSat = delta / max
    const sat = origSat < 0.06 ? origSat : origSat < 0.3 ? Math.min(1, origSat * 1.2) : origSat < 0.62 ? Math.min(1, origSat * 1.4) : Math.min(1, origSat * 1.25)
    const c = val * sat
    const x = c * (1 - Math.abs((hue / 60) % 2 - 1))
    const m = val - c
    let rp = 0, gp = 0, bp = 0
    if (hue < 60) { rp = c; gp = x; bp = 0 }
    else if (hue < 120) { rp = x; gp = c; bp = 0 }
    else if (hue < 180) { rp = 0; gp = c; bp = x }
    else if (hue < 240) { rp = 0; gp = x; bp = c }
    else if (hue < 300) { rp = x; gp = 0; bp = c }
    else { rp = c; gp = 0; bp = x }
    const toHex = v => Math.round(Math.max(0, Math.min(1, v + m)) * 255).toString(16).padStart(2, "0").toUpperCase()
    return "#" + toHex(rp) + toHex(gp) + toHex(bp)
  }

  function colorsCommand(colors) {
    return ["openrgb", "--device", String(root.deviceIndex), "--mode", "Static",
      "--color", root.hexTriple([root.intenseColor(colors[0])]).join(",")]
  }

  function applyNow() {
    Daemon.send({ op: "rgb.detect" })
  }

  function detect() {
    Daemon.send({ op: "rgb.detect" })
  }

  function setEnabled(v) {
    v = !!v
    if (root.enabled === v)
      return
    root.enabled = v
    Daemon.send({ op: "rgb.setEnabled", enabled: v })
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "rgb")
        return
      if (msg.enabled !== undefined)
        root.enabled = !!msg.enabled
      if (msg.available !== undefined)
        root.available = !!msg.available
      if (msg.palette && Array.isArray(msg.palette))
        root._palette = msg.palette
      if (msg.deviceIndex !== undefined)
        root.deviceIndex = Number(msg.deviceIndex) || 0
      if (msg.ledCount !== undefined)
        root.ledCount = Math.max(1, Number(msg.ledCount) || 1)
      root.enabledLoaded = true
    }
  }

  Component.onCompleted: Daemon.send({ op: "rgb.detect" })
}
