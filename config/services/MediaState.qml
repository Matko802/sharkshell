pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Mpris

Scope {
  id: root

  readonly property var players: (Mpris.players && Mpris.players.values) ? Mpris.players.values : []
  property int index: 0
  property string selectedKey: ""
  readonly property var current: (root.players.length > 0 && root.index >= 0 && root.index < root.players.length) ? root.players[root.index] : null
  property int _positionTick: 0
  readonly property real position: {
    root._positionTick
    const p = root.current
    return p && p.positionSupported ? p.position : 0
  }
  readonly property real length: root.current && root.current.lengthSupported ? root.current.length : 0
  readonly property string artUrl: {
    const p = root.current
    return p && p.trackArtUrl ? String(p.trackArtUrl) : ""
  }

  onArtUrlChanged: Daemon.send({ op: "look.art", art: root.artUrl })

  property var _prevStates: ({})

  onPlayersChanged: root.clamp()
  onIndexChanged: root.clamp()

  function playerKey(p, i) {
    if (!p)
      return ""
    return String(p.dbusName || p.uniqueId || ("i" + i))
  }

  function syncKey() {
    const p = root.players.length > 0 ? root.players[Math.max(0, Math.min(root.players.length - 1, root.index))] : null
    root.selectedKey = root.playerKey(p, root.index)
  }

  function clamp() {
    if (root.players.length === 0) {
      if (root.index !== 0) root.index = 0
      if (root.selectedKey !== "") root.selectedKey = ""
      return
    }
    if (root.selectedKey !== "") {
      for (let i = 0; i < root.players.length; i++) {
        if (root.playerKey(root.players[i], i) === root.selectedKey) {
          if (root.index !== i) root.index = i
          return
        }
      }
    }
    if (root.index < 0) root.index = 0
    if (root.index >= root.players.length) root.index = root.players.length - 1
    root.syncKey()
  }

  function select(i) {
    if (i < 0 || i >= root.players.length) return
    root.selectedKey = root.playerKey(root.players[i], i)
    root.index = i
  }

  function follow() {
    const vals = root.players
    const prev = root._prevStates || ({})
    const next = ({})
    let latest = -1
    let anyPlaying = -1
    for (let i = 0; i < vals.length; i++) {
      const p = vals[i]
      if (!p) continue
      const key = root.playerKey(p, i)
      const playing = !!p.isPlaying
      next[key] = playing
      if (playing && prev[key] !== true) latest = i
      if (playing) anyPlaying = i
    }
    root._prevStates = next
    if (latest >= 0) {
      if (latest !== root.index || root.playerKey(vals[latest], latest) !== root.selectedKey)
        root.select(latest)
      return
    }
    if (root.selectedKey === "" && vals.length > 0)
      root.select(anyPlaying >= 0 ? anyPlaying : Math.min(root.index, vals.length - 1))
  }

  function playPause() {
    root.clamp()
    const p = root.current
    if (p) {
      p.togglePlaying()
      return
    }
    if (root.players.length > 0) {
      root.select(0)
      root.players[0].togglePlaying()
    }
  }

  function nextTrack() {
    root.clamp()
    if (root.current) root.current.next()
  }

  function previousTrack() {
    root.clamp()
    if (root.current) root.current.previous()
  }

  IpcHandler {
    target: "media"
    function playPause(): void { root.playPause() }
    function toggle(): void { root.playPause() }
    function next(): void { root.nextTrack() }
    function previous(): void { root.previousTrack() }
  }

  Connections {
    target: Mpris.players
    function onValuesChanged() {
      root.clamp()
      if (root.players.length === 0)
        root._prevStates = ({})
    }
  }

  Timer {
    interval: 400
    repeat: true
    running: root.players.length > 0
    triggeredOnStart: true
    onTriggered: root.follow()
  }

  Timer {
    interval: 250
    repeat: true
    running: root.current !== null
    onTriggered: root._positionTick = (root._positionTick + 1) % 1000000
  }

  Component.onCompleted: Daemon.send({ op: "look.art", art: root.artUrl })
}
