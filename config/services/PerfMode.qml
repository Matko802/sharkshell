pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.UPower
import qs.services

Scope {
  id: root

  readonly property var modes: ["performance", "balanced", "power-saver"]
  readonly property var modeNames: ["Performance", "Balanced", "Power Saver"]
  readonly property var modeIcons: ["cpu", "tune", "hibernate"]
  readonly property string modeName: root.modeNames[Math.max(0, root.modes.indexOf(root.mode))] || "Balanced"

  property string mode: "balanced"
  property bool _syncing: false
  property bool _loading: false

  readonly property bool hasPerformance: PowerProfiles.hasPerformanceProfile
  readonly property bool degraded: PowerProfiles.degradationReason !== PerformanceDegradationReason.None

  function enumFor(m) {
    if (m === "performance")
      return PowerProfile.Performance
    if (m === "power-saver")
      return PowerProfile.PowerSaver
    return PowerProfile.Balanced
  }

  function stringFor(p) {
    if (p === PowerProfile.Performance)
      return "performance"
    if (p === PowerProfile.PowerSaver)
      return "power-saver"
    return "balanced"
  }

  function setMode(m) {
    m = String(m || "").toLowerCase()
    if (m === "powersaver" || m === "power_saver")
      m = "power-saver"
    if (root.modes.indexOf(m) < 0)
      return
    if (m === "performance" && !root.hasPerformance)
      m = "balanced"
    root.mode = m
  }

  function cycle() {
    const order = root.hasPerformance ? root.modes : ["balanced", "power-saver"]
    const i = order.indexOf(root.mode)
    root.setMode(order[(i + 1) % order.length])
  }

  function applySystemProfile() {
    if (root.mode === "performance" && !root.hasPerformance)
      return
    const target = root.enumFor(root.mode)
    if (PowerProfiles.profile === target)
      return
    root._syncing = true
    PowerProfiles.profile = target
  }

  Connections {
    target: PowerProfiles
    function onProfileChanged() {
      if (root._syncing) {
        root._syncing = false
        return
      }
      const s = root.stringFor(PowerProfiles.profile)
      if (s !== root.mode)
        root.mode = s
    }
  }

  IpcHandler {
    target: "perf"
    function set(m: string): void { root.setMode(m) }
    function cycle(): void { root.cycle() }
    function get(): string { return root.mode }
  }

  function loadFromSettings() {
    const t = String(SettingsStore.value("power", "profile", "balanced")).trim().toLowerCase()
    if (t !== root.mode && root.modes.indexOf(t) >= 0) {
      root._loading = true
      root.mode = t
      root._loading = false
    }
  }

  Connections {
    target: SettingsStore
    function onReloaded() { root.loadFromSettings() }
  }

  Component.onCompleted: {
    if (SettingsStore.ready)
      root.loadFromSettings()
  }

  onModeChanged: {
    root.applySystemProfile()
    if (!root._loading && SettingsStore.ready)
      SettingsStore.set("power", "profile", root.mode)
  }
}
