pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import qs.services

Item {
  id: root

  property bool enabled: true
  property int lockTimeout: 300
  property int screenOffDelay: 300
  property int lockedScreenOffDelay: 60
  property int suspendTimeout: 900
  readonly property int lockDef: 300
  readonly property int screenOffDef: 300
  readonly property int lockedScreenOffDef: 60
  readonly property int suspendDef: 900
  readonly property int dimTimeout: 30
  readonly property real dimRatio: 0.3

  property bool screenIsOff: false
  property bool dimmed: false
  property bool audioActive: false
  property bool gameMode: false
  property bool fullscreenActive: false
  readonly property bool gaming: gameMode || fullscreenActive
  property bool stayAwake: false
  property bool taskRunning: false
  readonly property bool inhibited: stayAwake || gaming || audioActive
  readonly property bool sessionInhibited: inhibited || taskRunning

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

  function dimScreen() {
    Daemon.send({ op: "idle.dim" })
  }

  function undimScreen() {
    Daemon.send({ op: "idle.undim" })
  }

  function markActive() {
    Daemon.send({ op: "idle.activity" })
  }

  function toggle() {
    root.enabled = !root.enabled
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

  IdleMonitor {
    id: nativeIdle
    enabled: root.enabled
    timeout: 1
    respectInhibitors: true
    onIsIdleChanged: Daemon.send({ op: "idle.state", idle: isIdle })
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
      if (msg.stay_awake !== undefined && root.stayAwake !== !!msg.stay_awake)
        root.stayAwake = !!msg.stay_awake
      root.dimmed = !!msg.dimmed
      root.screenIsOff = !!msg.screen_is_off
      root.audioActive = !!msg.audio_active
      root.gameMode = !!msg.game_mode
      root.taskRunning = !!msg.task_running
      root._syncing = false
      if (msg.lock_request !== undefined && msg.lock_request > root._lockRequest) {
        root._lockRequest = msg.lock_request
        if (!LockState.locked)
          LockState.locked = true
      }
    }
  }

  Component.onCompleted: {
    root._sendState()
    Daemon.send({ op: "idle.state", idle: nativeIdle.isIdle })
  }
}
