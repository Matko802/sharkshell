pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  property bool enabled: false
  property bool available: false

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
    }
  }

  Component.onCompleted: Daemon.send({ op: "rgb.detect" })
}
