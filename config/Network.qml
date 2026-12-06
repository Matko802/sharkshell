pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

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
  property bool watcherStopped: false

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

  function toggleWifi() {
    const target = root.wifiToggleChecked ? "off" : "on"
    console.log("[net] toggling wifi radio:", target)
    root.wifiPending = target
    wifiPendingTimer.restart()
    if (target === "off")
      root.expanded = false
    toggleProc.command = ["nmcli", "radio", "wifi", target]
    toggleProc.running = true
    if (target === "on")
      scanTimer.restart()
  }

  Process {
    id: toggleProc
    onExited: code => {
      console.log("[net] toggle exit code:", code)
      if (code !== 0) {
        root.wifiPending = ""
        wifiPendingTimer.stop()
      }
    }
    stderr: StdioCollector {
      onStreamFinished: {
        if (this.text.trim() !== "")
          console.log("[net] toggle stderr:", this.text.trim())
      }
    }
  }

  Timer {
    id: wifiPendingTimer
    interval: 5000
    onTriggered: root.wifiPending = ""
  }

  function ethConnected(state) {
    return state.indexOf("connected") === 0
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
    ethPendingTimer.restart()
    if (ethProc.running) {
      root.ethQueue = [...root.ethQueue, { "device": device, "on": on }]
      return
    }
    root.runEth(device, on)
  }

  function runEth(device, on) {
    ethProc.device = device
    ethProc.command = ["nmcli", "device", on ? "connect" : "disconnect", device]
    ethProc.running = true
  }

  Process {
    id: ethProc
    property string device: ""
    onExited: code => {
      if (code !== 0) {
        console.log("[net] ethernet toggle exit code:", code)
        root.clearEthPending(ethProc.device)
      }
      if (root.ethQueue.length > 0) {
        const next = root.ethQueue[0]
        root.ethQueue = root.ethQueue.slice(1)
        root.runEth(next.device, next.on)
      }
    }
    stderr: StdioCollector {
      onStreamFinished: {
        if (this.text.trim() !== "")
          console.log("[net] ethernet toggle stderr:", this.text.trim())
      }
    }
  }

  Timer {
    id: ethPendingTimer
    interval: 10000
    onTriggered: {
      if (!ethProc.running)
        root.ethPending = ({})
    }
  }

  function scan() {
    if (!root.wifiPresent || !root.wifiToggleChecked)
      return
    root.scanning = true
    if (scanProc.running)
      scanProc.running = false
    scanProc.running = true
    if (knownProc.running)
      knownProc.running = false
    knownProc.running = true
  }

  Process {
    id: knownProc
    command: ["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show"]
    stdout: StdioCollector {
      onStreamFinished: {
        const out = []
        for (const line of text.split("\n")) {
          if (!line.endsWith(":802-11-wireless"))
            continue
          out.push(line.slice(0, -16).replace(/\\:/g, ":"))
        }
        root.knownSsids = out
      }
    }
  }

  function forget(ssid) {
    if (forgetProc.running || root.knownSsids.indexOf(ssid) < 0)
      return
    forgetProc.ssid = ssid
    forgetProc.command = ["nmcli", "connection", "delete", ssid]
    root.lastError = ""
    forgetProc.running = true
  }

  Process {
    id: forgetProc
    property string ssid: ""
    onExited: code => {
      if (code === 0) {
        console.log("[net] forgot", forgetProc.ssid)
        root.knownSsids = root.knownSsids.filter(s => s !== forgetProc.ssid)
      } else {
        root.lastError = "failed to forget " + forgetProc.ssid
        errTimer.restart()
      }
      scanTimer.restart()
    }
  }

  function connectTo(ssid, password) {
    if (root.connecting !== "")
      return
    root.lastError = ""
    root.failedSsid = ""
    root.connecting = ssid
    connProc.command = password ? ["nmcli", "device", "wifi", "connect", ssid, "password", password] : ["nmcli", "device", "wifi", "connect", ssid]
    connProc.running = true
  }

  function reportConnectDone(ok) {
    const was = root.connecting
    root.connecting = ""
    if (!ok)
      root.lastError = "failed to connect to " + was
    else {
      root.activeSsid = was
      root.failedSsid = ""
    }
    errTimer.restart()
    scanTimer.restart()
  }

  Timer {
    id: errTimer
    interval: 3000
    onTriggered: root.lastError = ""
  }

  Timer {
    id: scanTimer
    interval: 800
    onTriggered: root.scan()
  }

  Process {
    id: scanProc
    command: ["nmcli", "-t", "-e", "no", "-f", "in-use,signal,security,ssid", "device", "wifi", "list"]
    stdout: StdioCollector {
      onStreamFinished: {
        const seen = {}
        const list = []
        this.text.split("\n").forEach(line => {
          if (!line.trim())
            return
          const p = line.split(":")
          if (p.length < 3)
            return
          const inUse = p[0] === "*"
          const signal = parseInt(p[1]) || 0
          const secure = (p[2] || "").trim() !== ""
          const name = p.slice(3).join(":")
          if (!name)
            return
          if (seen[name] !== undefined) {
            if (signal > seen[name].sig) {
              seen[name].sig = signal
              seen[name].secure = seen[name].secure || secure
            }
            seen[name].active = seen[name].active || inUse
            return
          }
          const obj = {
            "ssid": name,
            "sig": signal,
            "secure": secure,
            "active": inUse
          }
          seen[name] = obj
          list.push(obj)
        })
        list.sort((a, b) => (b.active - a.active) || (b.sig - a.sig))
        root.networks = list
        root.scanning = false
      }
    }
  }

  Process {
    id: connProc
    onExited: ok => root.reportConnectDone(ok === 0)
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

  function reconcileWifiPending() {
    if (root.wifiPending === "")
      return
    if ((root.wifiPending === "on") === root.wifiEnabled) {
      root.wifiPending = ""
      wifiPendingTimer.stop()
    }
  }

  Process {
    id: watcher
    running: !IdleManager.gaming && !root.watcherStopped
    onRunningChanged: {
      if (running || IdleManager.gaming)
        return
      root.watcherStopped = true
      watcherRestartTimer.restart()
    }
    command: Daemon.guarded(["stdbuf", "-oL", "sh", "-c",
      "P=$PPID; L=\"\"; PR=-1; PT=-1; C=0; T=\"${XDG_RUNTIME_DIR:-/tmp}/sharkshell-net.$$\"; while kill -0 \"$P\" 2>/dev/null; do"
      + " R=enabled; for f in /sys/class/rfkill/*/type; do"
      + " [ -r \"$f\" ] && read -r t < \"$f\" || continue; [ \"$t\" = wlan ] || continue;"
      + " b=${f%/type}; read -r s < \"$b/soft\" 2>/dev/null; read -r h < \"$b/hard\" 2>/dev/null;"
      + " { [ \"$s\" = 1 ] || [ \"$h\" = 1 ]; } && R=disabled; done;"
      + " WP=0; K=off; S=0; IF=\"\"; WIF=\"\"; ETH=\"\";"
      + " for d in /sys/class/net/*; do n=${d##*/}; st=\"\"; read -r st < \"$d/operstate\" 2>/dev/null;"
      + " if [ -d \"$d/wireless\" ]; then WP=1;"
      + " [ \"$st\" = up ] && { WIF=$n; [ \"$K\" = eth ] || { K=wifi; IF=$n; }; };"
      + " else [ -e \"$d/device\" ] || continue; c=disconnected; ix=\"\"; read -r ix < \"$d/ifindex\" 2>/dev/null;"
      + " if [ -n \"$ix\" ] && [ -r \"/run/NetworkManager/devices/$ix\" ]; then while IFS= read -r ln; do case $ln in connection-uuid=*) [ -n \"${ln#connection-uuid=}\" ] && c=connected;; esac; done < \"/run/NetworkManager/devices/$ix\"; fi;"
      + " [ \"$st\" = up ] || [ \"$c\" = connected ] || c=unavailable;"
      + " [ \"$c\" = connected ] && { K=eth; IF=$n; }; ETH=\"$ETH$n=$c,\"; fi; done;"
      + " if [ -n \"$WIF\" ] && { [ \"$C\" = 0 ] || [ -z \"$N\" ]; }; then nmcli -t -f GENERAL.CONNECTION device show \"$WIF\" > \"$T\" 2>/dev/null;"
      + " while IFS= read -r ln; do case $ln in GENERAL.CONNECTION:*) N=${ln#GENERAL.CONNECTION:};; esac; done < \"$T\"; fi;"
      + " C=$(((C+1)%5));"
      + " if [ -n \"$WIF\" ] && [ -r /proc/net/wireless ]; then while read -r ln; do case $ln in \"$WIF\":*) set -- $ln; q=${3%.};"
      + " case $q in ''|*[!0-9]*) q=0;; esac; [ \"$q\" -gt 100 ] && q=100;"
      + " if [ \"$q\" -le 70 ]; then S=$((q*100/70)); else S=$q; fi; break;; esac; done < /proc/net/wireless; fi;"
      + " [ -z \"$WIF\" ] && N=\"\";"
      + " RX=0; TX=0; [ -n \"$IF\" ] && { read -r RX < \"/sys/class/net/$IF/statistics/rx_bytes\" 2>/dev/null; read -r TX < \"/sys/class/net/$IF/statistics/tx_bytes\" 2>/dev/null; };"
      + " RX=${RX:-0}; TX=${TX:-0};"
      + " DN=0; UP=0; [ \"$PR\" -ge 0 ] && { DN=$(((RX-PR)/2)); UP=$(((TX-PT)/2)); };"
      + " [ \"$DN\" -ge 0 ] || DN=0; [ \"$UP\" -ge 0 ] || UP=0; PR=$RX; PT=$TX;"
      + " V=\"kind:$K|sig:$S|ssid:$N|radio:$R|wp:$WP|if:$IF|dn:$DN|up:$UP|ac:$N|eth:$ETH\";"
      + " if [ \"$V\" != \"$L\" ]; then printf '%s\\n' \"$V\"; L=\"$V\"; fi; sleep 2; done; rm -f \"$T\""])
    stdout: SplitParser {
      onRead: data => {
        let k = "off", s = 0, n = "", r = "", wp = 0, ifn = "", dn = 0, up = 0
        data.split("|").forEach(seg => {
          const i = seg.indexOf(":")
          if (i < 0)
            return
          const key = seg.slice(0, i)
          const val = seg.slice(i + 1)
          if (key === "kind") k = val
          else if (key === "sig") s = parseInt(val) || 0
          else if (key === "ssid") n = val
          else if (key === "radio") r = val
          else if (key === "wp") wp = parseInt(val) || 0
          else if (key === "if") ifn = val
          else if (key === "dn") dn = parseInt(val) || 0
          else if (key === "up") up = parseInt(val) || 0
          else if (key === "ac") root.activeSsid = val
          else if (key === "eth") {
            const devs = []
            val.split(",").forEach(item => {
              if (item === "")
                return
              const eq = item.indexOf("=")
              if (eq < 0)
                return
              devs.push({ "name": item.slice(0, eq), "state": item.slice(eq + 1) })
            })
            if (!root.sameEthDevices(devs))
              root.ethDevices = devs
          }
        })
        root.kind = k
        root.sig = s
        root.ssid = n !== "" ? n : root.activeSsid
        root.wifiEnabled = r.trim() === "enabled"
        root.wifiPresent = wp === 1
        root.reconcileWifiPending()
        root.iface = ifn
        root.downRate = dn
        root.upRate = up
      }
    }
  }

  Timer {
    id: watcherRestartTimer
    interval: 2000
    onTriggered: root.watcherStopped = false
  }
}
