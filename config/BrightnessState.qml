pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
  id: root

  property bool available: false
  property string device: ""
  property real bright: -1

  function set(p) {
    if (!root.available)
      return
    if (setProc.running)
      return
    setProc.pct = Math.round(Math.min(1, Math.max(0, p)) * 100)
    setProc.command = root.setCommand(setProc.pct)
    setProc.running = true
  }

  function setCommand(pct) {
    const dev = root.device
    let s = "if command -v brightnessctl >/dev/null 2>&1; then"
    s += " brightnessctl --quiet set " + pct + "%;"
    s += " elif [ -n \"" + dev + "\" ]; then"
    s += " m=$(cat /sys/class/backlight/" + dev + "/max_brightness 2>/dev/null);"
    s += " v=$((m * " + pct + " / 100));"
    s += " [ \"$v\" -lt 1 ] && v=1;"
    s += " busctl call org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.login1.Manager SetBrightness ssu backlight \"" + dev + "\" \"$v\";"
    s += " fi"
    return ["bash", "-c", s]
  }

  function apply() {
    root.available = SystemStats.backlightAvailable
    root.device = SystemStats.backlightDevice
    root.bright = SystemStats.backlightMax > 0 && SystemStats.backlightValue >= 0
      ? Math.min(1, Math.max(0, SystemStats.backlightValue / SystemStats.backlightMax))
      : -1
  }

  Connections {
    target: SystemStats
    function onUpdated() {
      root.apply()
    }
  }

  Process {
    id: setProc
    property int pct: 50
  }
}
