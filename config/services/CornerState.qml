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
  property bool _dirty: false
  property bool _awaiting: false
  property real _target: root.def
  property real _remote: root.def

  function setRadius(v) {
    v = parseFloat(v)
    if (isNaN(v))
      return
    v = Math.min(root.max, Math.max(0, v))
    root.radius = v
    root._target = v
    root._dirty = true
    root._flush()
  }

  function reset() {
    root.setRadius(root.def)
  }

  function _flush() {
    if (!root._dirty || ControlState.sliderDrags > 0)
      return
    root._dirty = false
    root._awaiting = true
    awaitTimer.restart()
    Daemon.send({ op: "corner.set", value: root._target })
  }

  function _applySnapshot(value) {
    root._remote = value
    if (ControlState.sliderDrags > 0 || root._dirty)
      return
    if (root._awaiting) {
      if (Math.abs(value - root._target) > 0.001)
        return
      root._awaiting = false
      awaitTimer.stop()
    }
    root.radius = value
  }

  Timer {
    id: awaitTimer
    interval: 750
    repeat: false
    onTriggered: {
      root._awaiting = false
      if (ControlState.sliderDrags === 0 && !root._dirty)
        root.radius = root._remote
    }
  }

  IpcHandler {
    target: "corner"
    function set(v: real): void { root.setRadius(v) }
    function reset(): void { root.reset() }
  }

  Connections {
    target: ControlState
    function onSliderDragsChanged() {
      if (ControlState.sliderDrags === 0)
        root._flush()
    }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "corner")
        return
      if (msg.radius !== undefined)
        root._applySnapshot(Math.min(root.max, Math.max(0, Number(msg.radius) || 0)))
      root.ready = true
    }
  }
}
