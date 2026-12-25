pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services

Scope {
  id: root

  property bool enabled: true
  property int lockTimeout: 300
  property int screenOffDelay: 300
  property int lockedScreenOffDelay: 60
  property int suspendTimeout: 900
  property int lockDef: 300
  property int screenOffDef: 300
  property int lockedScreenOffDef: 60
  property int suspendDef: 900
  property real dimRatio: 0.3

  property bool dimmed: false
  property bool screenIsOff: false
  property bool wakeHeld: false
  readonly property bool wakeGuard: root.screenIsOff || root.wakeHeld
  property bool gameMode: false
  property bool fullscreenActive: false
  readonly property bool gaming: root.gameMode || root.fullscreenActive
  property bool stayAwake: false

  property bool _syncing: false
  property int _lockRequest: 0

  function setLockTimeout(v) {
    v = Math.round(v)
    if (isNaN(v)) return
    root.lockTimeout = Math.min(1800, Math.max(0, v))
    Daemon.send({ op: "idle.setLockTimeout", value: root.lockTimeout })
  }

  function setScreenOffDelay(v) {
    v = Math.round(v)
    if (isNaN(v)) return
    root.screenOffDelay = Math.min(1800, Math.max(0, v))
    Daemon.send({ op: "idle.setScreenOffDelay", value: root.screenOffDelay })
  }

  function setLockedScreenOffDelay(v) {
    v = Math.round(v)
    if (isNaN(v)) return
    root.lockedScreenOffDelay = Math.min(3600, Math.max(-1, v))
    Daemon.send({ op: "idle.setLockedScreenOffDelay", value: root.lockedScreenOffDelay })
  }

  function setSuspendTimeout(v) {
    v = Math.round(v)
    if (isNaN(v)) return
    root.suspendTimeout = Math.min(3600, Math.max(0, v))
    Daemon.send({ op: "idle.setSuspendTimeout", value: root.suspendTimeout })
  }

  function wake() {
    root.wakeHeld = true
    Daemon.send({ op: "idle.wake" })
  }

  function wakeRelease() {
    root.wakeHeld = false
    Daemon.send({ op: "idle.wakeRelease" })
  }

  function _sendState() {
    if (root._syncing)
      return
    Daemon.send({
      op: "idle.sync",
      enabled: root.enabled,
      stay_awake: root.stayAwake,
      fullscreen_active: root.fullscreenActive,
      locked: LockState.locked
    })
  }

  onEnabledChanged: root._sendState()
  onStayAwakeChanged: root._sendState()
  onFullscreenActiveChanged: root._sendState()

  IpcHandler {
    target: "idle"
    function setLock(v: real): void { root.setLockTimeout(v) }
    function setScreenOff(v: real): void { root.setScreenOffDelay(v) }
    function setLockedScreenOff(v: real): void { root.setLockedScreenOffDelay(v) }
    function setSuspend(v: real): void { root.setSuspendTimeout(v) }
  }

  Connections {
    target: LockState
    function onLockedChanged() {
      Daemon.send({ op: "idle.locked", locked: LockState.locked })
    }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "idle")
        return
      root._syncing = true
      if (msg.enabled !== undefined && root.enabled !== !!msg.enabled)
        root.enabled = !!msg.enabled
      if (msg.lock_timeout !== undefined)
        root.lockTimeout = msg.lock_timeout
      if (msg.screen_off_delay !== undefined)
        root.screenOffDelay = msg.screen_off_delay
      if (msg.locked_screen_off_delay !== undefined)
        root.lockedScreenOffDelay = msg.locked_screen_off_delay
      if (msg.suspend_timeout !== undefined)
        root.suspendTimeout = msg.suspend_timeout
      if (msg.lock_def !== undefined)
        root.lockDef = msg.lock_def
      if (msg.screen_off_def !== undefined)
        root.screenOffDef = msg.screen_off_def
      if (msg.locked_screen_off_def !== undefined)
        root.lockedScreenOffDef = msg.locked_screen_off_def
      if (msg.suspend_def !== undefined)
        root.suspendDef = msg.suspend_def
      if (msg.dim_ratio !== undefined)
        root.dimRatio = Number(msg.dim_ratio)
      if (msg.stay_awake !== undefined && root.stayAwake !== !!msg.stay_awake)
        root.stayAwake = !!msg.stay_awake
      if (msg.wake_held !== undefined && root.wakeHeld !== !!msg.wake_held)
        root.wakeHeld = !!msg.wake_held
      root.dimmed = !!msg.dimmed
      root.screenIsOff = !!msg.screen_is_off
      root.gameMode = !!msg.game_mode
      root._syncing = false
      if (msg.lock_request !== undefined && msg.lock_request > root._lockRequest) {
        root._lockRequest = msg.lock_request
        if (!LockState.locked)
          LockState.locked = true
      }
    }
  }

  Component.onCompleted: root._sendState()
}
