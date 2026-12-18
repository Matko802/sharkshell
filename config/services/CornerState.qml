pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services

Scope {
  id: root

  readonly property real def: 16
  readonly property real max: 32
  property real radius: root.def
  property bool ready: false
  property bool loading: false

  function setRadius(v) {
    v = parseFloat(v)
    if (isNaN(v))
      return
    v = Math.min(root.max, Math.max(0, v))
    root.radius = v
    Daemon.send({ op: "corner.set", value: v })
  }

  function reset() {
    root.setRadius(root.def)
  }

  IpcHandler {
    target: "corner"
    function set(v: real): void { root.setRadius(v) }
    function reset(): void { root.reset() }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "corner")
        return
      if (msg.radius !== undefined)
        root.radius = Math.min(root.max, Math.max(0, Number(msg.radius) || 0))
      root.ready = true
    }
  }
}
