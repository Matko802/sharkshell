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

  property bool _amountDirty: false
  property bool _flagDirty: false
  property bool _awaitAmount: false
  property bool _awaitFlag: false
  property real _targetAmount: root.amount
  property bool _targetFlag: root.transparent
  property real _remoteAmount: root.amount
  property bool _remoteFlag: root.transparent

  function setTransparent(v) {
    v = !!v
    if (root.transparent === v)
      return
    root.transparent = v
    root._targetFlag = v
    root._flagDirty = true
    root._flush()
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
    root._targetAmount = v
    root._amountDirty = true
    root._flush()
  }

  function resetAmount() {
    root.setAmount(root.amountDef)
  }

  function _flush() {
    if (ControlState.sliderDrags > 0)
      return
    if (root._amountDirty) {
      root._amountDirty = false
      root._awaitAmount = true
      Daemon.send({ op: "transparency.setAmount", value: root._targetAmount })
    }
    if (root._flagDirty) {
      root._flagDirty = false
      root._awaitFlag = true
      Daemon.send({ op: "transparency.set", value: root._targetFlag })
    }
    if (root._awaitAmount || root._awaitFlag)
      awaitTimer.restart()
  }

  function _applyAmount(value) {
    root._remoteAmount = value
    if (ControlState.sliderDrags > 0 || root._amountDirty)
      return
    if (root._awaitAmount) {
      if (Math.abs(value - root._targetAmount) > 0.001)
        return
      root._awaitAmount = false
      if (!root._awaitFlag)
        awaitTimer.stop()
    }
    root.amount = value
  }

  function _applyFlag(value) {
    root._remoteFlag = value
    if (ControlState.sliderDrags > 0 || root._flagDirty)
      return
    if (root._awaitFlag) {
      if (value !== root._targetFlag)
        return
      root._awaitFlag = false
      if (!root._awaitAmount)
        awaitTimer.stop()
    }
    root.transparent = value
  }

  Timer {
    id: awaitTimer
    interval: 750
    repeat: false
    onTriggered: {
      root._awaitAmount = false
      root._awaitFlag = false
      if (ControlState.sliderDrags === 0) {
        if (!root._amountDirty)
          root.amount = root._remoteAmount
        if (!root._flagDirty)
          root.transparent = root._remoteFlag
      }
    }
  }

  IpcHandler {
    target: "transparency"
    function toggle(): void { root.toggle() }
    function enable(): void { root.setTransparent(true) }
    function disable(): void { root.setTransparent(false) }
    function setAmount(v: real): void { root.setAmount(v) }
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
      if (!msg || msg.type !== "transparency")
        return
      if (msg.transparent !== undefined)
        root._applyFlag(!!msg.transparent)
      if (msg.amount !== undefined)
        root._applyAmount(Math.min(root.amountMax, Math.max(0, Number(msg.amount) || 0)))
    }
  }
}
