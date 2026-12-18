pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services

Scope {
  id: root

  property bool transparent: false
  property real amount: 0.15
  readonly property real amountDef: 0.15
  readonly property real amountMax: 0.5
  readonly property real terminalOpacity: 1.0 - root.amount
  readonly property bool ready: true

  readonly property string cacheDir: Quickshell.env("HOME") + "/.cache/sharkshell"
  readonly property string kittyTransName: "kitty-transparency.conf"
  readonly property string niriDir: Quickshell.env("HOME") + "/.config/sharkshell"
  readonly property string niriTransparency: root.niriDir + "/niri/transparency.kdl"
  readonly property string niriBlur: root.niriDir + "/niri/blur.kdl"
  readonly property string niriCorners: root.niriDir + "/niri/corners.kdl"

  function setTransparent(v) {
    v = !!v
    if (root.transparent === v)
      return
    root.transparent = v
    Daemon.send({ op: "transparency.set", value: v })
  }

  function toggle() {
    root.setTransparent(!root.transparent)
  }

  function setAmount(v) {
    v = parseFloat(v)
    if (isNaN(v))
      return
    v = Math.min(root.amountMax, Math.max(0, v))
    root.amount = v
    Daemon.send({ op: "transparency.setAmount", value: v })
  }

  function resetAmount() {
    root.setAmount(root.amountDef)
  }

  IpcHandler {
    target: "transparency"
    function toggle(): void { root.toggle() }
    function enable(): void { root.setTransparent(true) }
    function disable(): void { root.setTransparent(false) }
    function setAmount(v: real): void { root.setAmount(v) }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "transparency")
        return
      if (msg.transparent !== undefined)
        root.transparent = !!msg.transparent
      if (msg.amount !== undefined)
        root.amount = Math.min(root.amountMax, Math.max(0, Number(msg.amount) || 0))
    }
  }
}
