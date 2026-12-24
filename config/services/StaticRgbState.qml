pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  property bool enabled: false
  property bool available: false

  function sync() {
    Daemon.send({ op: "rgb.sync" })
  }

  function setEnabled(v) {
    v = !!v
    if (root.enabled === v)
      return
    root.enabled = v
    Daemon.send({ op: "rgb.setEnabled", enabled: v })
  }

  Component.onCompleted: root.sync()

  Connections {
    target: Daemon
    function onConnectedChanged() {
      if (Daemon.connected)
        root.sync()
    }
    function onMessage(msg) {
      if (!msg || msg.type !== "rgb")
        return
      if (msg.enabled !== undefined)
        root.enabled = !!msg.enabled
      if (msg.available !== undefined)
        root.available = !!msg.available
    }
  }
}
