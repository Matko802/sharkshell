pragma Singleton
import QtQuick
import Quickshell

Singleton {
  id: root

  property int cpu: -1
  property int mem: -1
  property int disk: -1
  property int gpu: -1
  property real memUsed: 0
  property real memTotal: 0
  property bool backlightAvailable: false
  property string backlightDevice: ""
  property real backlightValue: -1
  property real backlightMax: -1
  property real backlightBright: -1
  property bool keyboardAvailable: false
  property real keyboardBright: -1
  property int chargeLimit: -1

  signal updated()

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg)
        return
      if (msg.type === "stats") {
        root.cpu = typeof msg.cpu === "number" ? msg.cpu : -1
        root.mem = typeof msg.mem === "number" ? msg.mem : -1
        root.disk = typeof msg.disk === "number" ? msg.disk : -1
        root.gpu = typeof msg.gpu === "number" ? msg.gpu : -1
        root.memUsed = msg.mem_used || 0
        root.memTotal = msg.mem_total || 0
        root.backlightAvailable = !!msg.backlight_available
        root.backlightDevice = msg.backlight_device || ""
        root.backlightValue = typeof msg.backlight_value === "number" ? msg.backlight_value : -1
        root.backlightMax = typeof msg.backlight_max === "number" ? msg.backlight_max : -1
        root.backlightBright = typeof msg.backlight_bright === "number" ? msg.backlight_bright : -1
        root.keyboardAvailable = !!msg.keyboard_backlight_available
        root.keyboardBright = typeof msg.keyboard_backlight_bright === "number" ? msg.keyboard_backlight_bright : -1
        root.chargeLimit = typeof msg.charge_limit === "number" ? msg.charge_limit : -1
        root.updated()
      } else if (msg.type === "brightness") {
        root.backlightAvailable = !!msg.available
        root.backlightBright = typeof msg.bright === "number" ? msg.bright : -1
        root.updated()
      } else if (msg.type === "keyboard_brightness") {
        root.keyboardAvailable = !!msg.available
        root.keyboardBright = typeof msg.bright === "number" ? msg.bright : -1
        root.updated()
      } else if (msg.type === "charge") {
        root.chargeLimit = typeof msg.limit === "number" ? msg.limit : -1
        root.updated()
      }
    }
  }
}
