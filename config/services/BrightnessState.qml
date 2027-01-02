pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  property bool available: false
  property string device: ""
  property real bright: -1
  property bool keyboardAvailable: false
  property real keyboardBright: -1

  function set(p) {
    const v = Math.min(1, Math.max(0, p))
    root.bright = v
    Daemon.send({ op: "brightness.set", value: v })
  }

  function setKeyboard(p) {
    const v = Math.min(1, Math.max(0, p))
    root.keyboardBright = v
    Daemon.send({ op: "keyboard_brightness.set", value: v })
  }

  function stepKeyboard(delta) {
    Daemon.send({ op: "keyboard_brightness.step", delta: Math.round(delta) })
  }

  function resetKeyboard() {
    root.setKeyboard(1)
  }

  function apply() {
    root.available = SystemStats.backlightAvailable
    root.device = SystemStats.backlightDevice
    root.bright = SystemStats.backlightBright >= 0
      ? Math.min(1, Math.max(0, SystemStats.backlightBright))
      : (SystemStats.backlightMax > 0 && SystemStats.backlightValue >= 0
        ? Math.min(1, Math.max(0, SystemStats.backlightValue / SystemStats.backlightMax))
        : -1)
    root.keyboardAvailable = SystemStats.keyboardAvailable
    root.keyboardBright = SystemStats.keyboardBright >= 0
      ? Math.min(1, Math.max(0, SystemStats.keyboardBright))
      : -1
  }

  Connections {
    target: SystemStats
    function onUpdated() {
      root.apply()
    }
  }

  Component.onCompleted: root.apply()
}
