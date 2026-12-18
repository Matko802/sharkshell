pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  property string kind: "off"
  property int sig: 0
  property string ssid: ""
  property bool wifiEnabled: false
  property bool wifiPresent: false
  property string iface: ""
  property real downRate: 0
  property real upRate: 0

  property var networks: []
  property bool scanning: false
  property string connecting: ""
  property string lastError: ""
  property bool expanded: false
  property string activeSsid: ""
  property var knownSsids: []
  property string failedSsid: ""
  property var ethDevices: []
  property var ethPending: ({})
  property var ethQueue: []
  property string wifiPending: ""

  readonly property bool hasEthernet: ethDevices.length > 0
  readonly property bool wifiToggleChecked: wifiPending !== "" ? wifiPending === "on" : wifiEnabled

  readonly property bool online: kind === "eth" || kind === "wifi"
  readonly property string icon: {
    if (kind === "eth")
      return "network-wired"
    if (kind === "wifi")
      return sigIcon(sig)
    return "wifi-off"
  }

  function sigIcon(s) {
    const names = ["wifi-none", "wifi-weak", "wifi-ok", "wifi-good", "wifi-excellent"]
    let idx = Math.floor(s / 20)
    idx = Math.min(4, Math.max(0, idx))
    if (s >= 100) idx = 4
    else if (s === 0) idx = 0
    return names[idx]
  }

  function fmtRate(r) {
    r = Math.max(0, Math.round(r))
    if (r < 1024)
      return r + " B/s"
    if (r < 1048576)
      return (r / 1024).toFixed(1) + " KiB/s"
    return (r / 1048576).toFixed(1) + " MiB/s"
  }

  readonly property string tooltip: {
    if (kind === "wifi")
      return (ssid || "wifi") + " (" + sig + "%)\n↓ " + fmtRate(downRate) + "  ↑ " + fmtRate(upRate)
    if (kind === "eth")
      return (iface || "ethernet") + "\n↓ " + fmtRate(downRate) + "  ↑ " + fmtRate(upRate)
    return "no network"
  }

  Timer {
    id: errTimer
    interval: 3000
    onTriggered: root.lastError = ""
  }

  function toggleWifi() {
    const target = root.wifiToggleChecked ? "off" : "on"
    root.wifiPending = target
    if (target === "off")
      root.expanded = false
    Daemon.send({ op: "net.toggleWifi", on: target === "on" })
  }

  function ethConnected(state) {
    return String(state || "").indexOf("connected") === 0
  }

  function ethChecked(device) {
    if (root.ethPending[device] !== undefined)
      return root.ethPending[device]
    for (let i = 0; i < root.ethDevices.length; i++) {
      if (root.ethDevices[i].name === device)
        return root.ethConnected(root.ethDevices[i].state)
    }
    return false
  }

  function sameEthDevices(devs) {
    if (devs.length !== root.ethDevices.length)
      return false
    for (let i = 0; i < devs.length; i++) {
      if (devs[i].name !== root.ethDevices[i].name || devs[i].state !== root.ethDevices[i].state)
        return false
    }
    return true
  }

  function clearEthPending(device) {
    if (root.ethPending[device] === undefined)
      return
    const pending = Object.assign({}, root.ethPending)
    delete pending[device]
    root.ethPending = pending
  }

  function reconcileEthPending() {
    const pending = Object.assign({}, root.ethPending)
    let changed = false
    for (const device in pending) {
      let state = ""
      for (let i = 0; i < root.ethDevices.length; i++) {
        if (root.ethDevices[i].name === device) {
          state = root.ethDevices[i].state
          break
        }
      }
      if (pending[device] ? root.ethConnected(state) : (state === "disconnected" || state === "unavailable" || state === "unmanaged")) {
        delete pending[device]
        changed = true
      }
    }
    if (changed)
      root.ethPending = pending
  }

  function setEthernet(device, on) {
    const pending = Object.assign({}, root.ethPending)
    pending[device] = on
    root.ethPending = pending
    Daemon.send({ op: "net.setEthernet", device: device, on: on })
  }

  function scan() {
    if (!root.wifiPresent || !root.wifiToggleChecked)
      return
    root.scanning = true
    Daemon.send({ op: "net.scan" })
  }

  function forget(ssid) {
    if (root.knownSsids.indexOf(ssid) < 0)
      return
    Daemon.send({ op: "net.forget", ssid: ssid })
  }

  function connectTo(ssid, password) {
    if (root.connecting !== "")
      return
    root.lastError = ""
    root.failedSsid = ""
    root.connecting = ssid
    Daemon.send({ op: "net.connect", ssid: ssid, password: password || "" })
  }

  onExpandedChanged: {
    if (root.expanded)
      root.scan()
  }

  onEthDevicesChanged: root.reconcileEthPending()

  onWifiPresentChanged: {
    if (!root.wifiPresent) {
      root.expanded = false
      root.wifiPending = ""
    }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "net")
        return
      root.kind = msg.kind || "off"
      root.sig = msg.sig || 0
      root.activeSsid = msg.active_ssid || msg.ssid || ""
      root.ssid = msg.ssid || root.activeSsid
      root.wifiEnabled = msg.radio === "enabled"
      root.wifiPresent = !!msg.wifi_present
      root.iface = msg.iface || ""
      root.downRate = msg.down || 0
      root.upRate = msg.up || 0
      const devs = Array.isArray(msg.eth) ? msg.eth : []
      if (!root.sameEthDevices(devs))
        root.ethDevices = devs
      root.networks = Array.isArray(msg.networks) ? msg.networks : []
      root.knownSsids = Array.isArray(msg.known_ssids) ? msg.known_ssids : []
      root.scanning = !!msg.scanning
      root.connecting = msg.connecting || ""
      const err = msg.last_error || ""
      if (err !== "" && err !== root.lastError)
        errTimer.restart()
      root.lastError = err
      root.failedSsid = msg.failed_ssid || ""
      root.wifiPending = msg.wifi_pending || ""
      const pending = msg.eth_pending
      root.ethPending = pending && typeof pending === "object" ? Object.assign({}, pending) : ({})
    }
  }
}
