pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  readonly property string homeDir: Quickshell.env("HOME")
  readonly property string mimeappsPath: root.homeDir + "/.config/mimeapps.list"
  readonly property string termChoicePath: root.homeDir + "/.config/sharkshell/default-terminal"
  readonly property string xdgTermsPath: root.homeDir + "/.config/xdg-terminals.list"

  readonly property var browserMimes: [
    "text/html",
    "x-scheme-handler/http",
    "x-scheme-handler/https",
    "x-scheme-handler/chrome",
    "x-scheme-handler/about",
    "x-scheme-handler/question",
    "x-scheme-handler/unknown",
    "application/x-extension-htm",
    "application/x-extension-html",
    "application/x-extension-shtml",
    "application/xhtml+xml",
    "application/x-extension-xhtml",
    "application/x-extension-xht"
  ]

  readonly property var fileManagerPref: [
    /^org\.gnome\.Nautilus\.desktop$/i, /nautilus/i,
    /^org\.kde\.dolphin\.desktop$/i, /dolphin/i,
    /nemo/i, /thunar/i, /caja/i, /pcmanfm/i, /krusader/i, /spacefm/i
  ]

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
  property var systemDefaults: ({})
  property var mimeDefaults: ({})

  readonly property var allEntries: root.entries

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

  function hasEntry(id) {
    var s = String(id || "")
    return !!root.findEntry(s) || !!root.findEntry(s.replace(/\.desktop$/, ""))
  }

  function fullId(id) {
    var s = String(id || "")
    if (s === "" || s.endsWith(".desktop"))
      return s
    if (root.findEntry(s + ".desktop"))
      return s + ".desktop"
    return s
  }

  function effectiveDefault(key) {
    var v = String(root.mimeDefaults[key] || "")
    if (v !== "" && root.hasEntry(root.fullId(v)))
      return root.fullId(v)
    var s = String(root.systemDefaults[key] || "")
    if (s !== "")
      return root.fullId(s)
    return v
  }

  function knownId(id, list) {
    var s = root.fullId(id)
    if (s === "")
      return false
    for (var i = 0; i < (list || []).length; i++) {
      if (list[i].id === s)
        return true
    }
    return false
  }

  function nextId(currentId, candidates) {
    if (!candidates || candidates.length === 0)
      return null
    var idx = candidates.indexOf(currentId)
    return candidates[(idx + 1) % candidates.length]
  }

  function preferredId(list) {
    var ids = root.idsOf(list || [])
    for (var p = 0; p < root.fileManagerPref.length; p++) {
      for (var j = 0; j < ids.length; j++) {
        if (root.fileManagerPref[p].test(ids[j]))
          return ids[j]
      }
    }
    return ids.length > 0 ? ids[0] : ""
  }

  function preferredFileManager() {
    return root.preferredId(root.fileManagers)
  }

  function healIds() {
  }

  function plainEntries() {
    return root.entries.map(function(e) {
      return { id: String(e.id || ""), name: String(e.name || ""), noDisplay: !!e.noDisplay }
    })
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

  function idsOf(list) {
    return (list || []).map(function(x) { return x.id })
  }

  function cycle(cat) {
    var n = null
    if (cat === "browser") {
      n = root.nextId(root.browserId, root.idsOf(root.browsers))
      if (n) root.setBrowser(n)
    } else if (cat === "files") {
      n = root.nextId(root.filesId, root.idsOf(root.fileManagers))
      if (n) root.setFiles(n)
    } else if (cat === "mail") {
      n = root.nextId(root.mailId, root.idsOf(root.mailClients))
      if (n) root.setMail(n)
    } else if (cat === "terminal") {
      n = root.nextId(root.termChoice, root.idsOf(root.terminals))
      if (n) root.setTerminal(n)
    }
  }

  function setMimeDefault(id, mimes) {
    var full = root.fullId(id)
    if (full === "" || !mimes || mimes.length === 0)
      return
    var next = Object.assign({}, root.mimeDefaults)
    for (var i = 0; i < mimes.length; i++)
      next[mimes[i]] = full
    root.mimeDefaults = next
    Daemon.send({ op: "apps.setMimeDefault", id: full, mimes: mimes })
  }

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
      root.systemDefaults = msg.systemDefaults && typeof msg.systemDefaults === "object" ? msg.systemDefaults : ({})
      root.mimeDefaults = msg.mimeDefaults && typeof msg.mimeDefaults === "object" ? msg.mimeDefaults : ({})
    }
  }

  Component.onCompleted: Daemon.send({ op: "apps.refresh" })
}
