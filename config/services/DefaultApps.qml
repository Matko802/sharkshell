pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  property var entries: []
  property var browsers: []
  property var fileManagers: []
  property var mailClients: []
  property var terminals: []
  property string browserId: ""
  property string filesId: ""
  property string mailId: ""
  property string termChoice: ""
  property var terminalCmd: []
  property bool hasTerminalChoice: false
  property var mimeDefaults: ({})

  function findEntry(id) {
    var s = String(id || "")
    if (s === "")
      return null
    for (var i = 0; i < root.entries.length; i++) {
      var e = root.entries[i]
      if (e && e.id === s)
        return e
    }
    return null
  }

  function fullId(id) {
    var s = String(id || "")
    if (s === "" || s.endsWith(".desktop"))
      return s
    if (root.findEntry(s + ".desktop"))
      return s + ".desktop"
    return s
  }

  function displayName(id) {
    if (!id)
      return ""
    var e = root.findEntry(id) || root.findEntry(root.fullId(id))
    if (e && e.name)
      return String(e.name)
    return String(id).replace(/\.desktop$/, "")
  }

  readonly property string browserName: root.browserId !== "" ? root.displayName(root.browserId) : "System default"
  readonly property string filesName: root.filesId !== "" ? root.displayName(root.filesId) : "System default"
  readonly property string mailName: root.mailId !== "" ? root.displayName(root.mailId) : "Not set"
  readonly property string terminalName: root.termChoice === "" ? "Automatic" : root.displayName(root.termChoice)

  readonly property var rows: [
    { cat: "browser", label: "Web browser", icon: "search", current: root.browserName },
    { cat: "files", label: "File manager", icon: "folder", current: root.filesName },
    { cat: "terminal", label: "Terminal", icon: "cpu", current: root.terminalName },
    { cat: "mail", label: "Email client", icon: "notifications", current: root.mailName }
  ]

  function setBrowser(id) {
    var full = root.fullId(id)
    if (full === "")
      return
    root.browserId = full
    Daemon.send({ op: "apps.set", cat: "browser", id: full })
  }

  function setFiles(id) {
    var full = root.fullId(id)
    if (full === "")
      return
    root.filesId = full
    Daemon.send({ op: "apps.set", cat: "files", id: full })
  }

  function setMail(id) {
    var full = root.fullId(id)
    if (full === "")
      return
    root.mailId = full
    Daemon.send({ op: "apps.set", cat: "mail", id: full })
  }

  function setTerminal(id) {
    var full = root.fullId(id)
    if (full === "")
      return
    root.termChoice = full
    Daemon.send({ op: "apps.set", cat: "terminal", id: full })
  }

  function setApp(cat, id) {
    if (cat === "browser") root.setBrowser(id)
    else if (cat === "files") root.setFiles(id)
    else if (cat === "mail") root.setMail(id)
    else if (cat === "terminal") root.setTerminal(id)
  }

  function resetLabel(cat) {
    if (cat === "terminal") return "Automatic"
    if (cat === "mail") return "Not set"
    return "System default"
  }

  function isDefault(cat) {
    if (cat === "terminal")
      return root.termChoice === ""
    const key = cat === "browser" ? "x-scheme-handler/http" : (cat === "files" ? "inode/directory" : (cat === "mail" ? "x-scheme-handler/mailto" : ""))
    if (key === "")
      return true
    return !root.mimeDefaults || !root.mimeDefaults[key]
  }

  function resetApp(cat) {
    if (cat === "browser") root.browserId = ""
    else if (cat === "files") root.filesId = ""
    else if (cat === "mail") root.mailId = ""
    else if (cat === "terminal") root.termChoice = ""
    Daemon.send({ op: "apps.reset", cat: cat })
  }

  function currentIdOf(cat) {
    if (cat === "browser") return root.browserId
    if (cat === "files") return root.filesId
    if (cat === "mail") return root.mailId
    if (cat === "terminal") return root.termChoice
    return ""
  }

  function optsFor(cat) {
    if (cat === "browser") return root.browsers
    if (cat === "files") return root.fileManagers
    if (cat === "mail") return root.mailClients
    if (cat === "terminal") return root.terminals
    return []
  }

  function allOptsFor(cat) {
    const rec = root.optsFor(cat)
    const out = []
    const seen = {}
    for (let i = 0; i < rec.length; i++) {
      const e = rec[i]
      if (!e || !e.id || seen[e.id])
        continue
      seen[e.id] = true
      out.push({ id: e.id, name: e.name || e.id, recommended: true })
    }
    for (let i = 0; i < root.entries.length; i++) {
      const e = root.entries[i]
      if (!e || !e.id || seen[e.id])
        continue
      seen[e.id] = true
      out.push({ id: e.id, name: e.name || e.id, recommended: false })
    }
    return out
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "apps")
        return
      root.entries = Array.isArray(msg.entries) ? msg.entries : []
      root.browsers = Array.isArray(msg.browsers) ? msg.browsers : []
      root.fileManagers = Array.isArray(msg.fileManagers) ? msg.fileManagers : []
      root.mailClients = Array.isArray(msg.mailClients) ? msg.mailClients : []
      root.terminals = Array.isArray(msg.terminals) ? msg.terminals : []
      root.browserId = msg.browserId || ""
      root.filesId = msg.filesId || ""
      root.mailId = msg.mailId || ""
      root.termChoice = msg.termChoice || ""
      root.terminalCmd = Array.isArray(msg.terminalCmd) ? msg.terminalCmd : []
      root.hasTerminalChoice = !!msg.hasTerminalChoice && root.terminalCmd.length > 0
      root.mimeDefaults = msg.mimeDefaults && typeof msg.mimeDefaults === "object" ? msg.mimeDefaults : ({})
    }
  }

  Component.onCompleted: Daemon.send({ op: "apps.refresh" })
}
