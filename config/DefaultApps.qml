pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
  id: root

  readonly property var browserRes: [
    /firefox/i, /librewolf/i, /floorp/i, /waterfox/i, /mercury/i, /palemoon/i,
    /chrome/i, /chromium/i, /\bhelium\b/i, /\bzen\b/i, /brave/i, /vivaldi/i,
    /edge/i, /opera/i, /qutebrowser/i, /falkon/i, /epiphany/i, /konqueror/i,
    /ladybird/i, /nyxt/i, /seamonkey/i, /dillo/i
  ]
  readonly property var browserNameRes: [/browser/i, /firefox/i, /chrome/i, /chromium/i, /\bzen\b/i, /helium/i, /brave/i, /vivaldi/i, /edge/i, /opera/i]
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
  readonly property var filesRes: [
    /nautilus/i, /dolphin/i, /thunar/i, /nemo/i, /pcmanfm/i, /caja/i,
    /konqueror/i, /krusader/i, /sunflower/i, /doublecmd/i, /spacefm/i,
    /\branger\b/i, /\byazi\b/i, /\blf\b/i, /\bnnn\b/i, /vifm/i
  ]
  readonly property var filesNameRes: [/file manager/i, /^files$/i]
  readonly property var filesExcludeRes: [/baobab/i, /gnome-disk-utility/i]
  readonly property var fileManagerPref: [
    /^org\.gnome\.Nautilus\.desktop$/i, /nautilus/i,
    /^org\.kde\.dolphin\.desktop$/i, /dolphin/i,
    /nemo/i, /thunar/i, /caja/i, /pcmanfm/i, /krusader/i, /spacefm/i
  ]
  readonly property var mailRes: [
    /thunderbird/i, /betterbird/i, /evolution/i, /geary/i, /mailspring/i,
    /kmail/i, /clawsmail/i, /sylpheed/i, /neomutt/i, /\bmutt\b/i, /aerc/i, /alpine/i
  ]
  readonly property var mailNameRes: [/mail/i, /e-mail/i, /email/i]
  readonly property var termRes: [
    /kitty/i, /alacritty/i, /\bfoot\b/i, /wezterm/i, /gnome-terminal/i,
    /konsole/i, /xfce4-terminal/i, /tilix/i, /\bxterm\b/i, /\bst\b/i,
    /terminator/i, /terminology/i, /hyper/i, /tabby/i, /prompt/i,
    /console/i, /ptyxis/i, /blackbox/i, /ghostty/i, /\brio\b/i, /cool-retro-term/i
  ]
  readonly property var termNameRes: [/terminal/i, /console/i]
  readonly property string kgScript: [
    "import sys, os",
    "bid = sys.argv[1]",
    "p = os.path.expanduser(\"~/.config/kdeglobals\")",
    "t = \"\"",
    "if os.path.exists(p):",
    "    t = open(p, encoding=\"utf-8\", errors=\"replace\").read()",
    "lines = t.splitlines()",
    "out = []",
    "sec = None",
    "done = False",
    "for ln in lines:",
    "    s = ln.strip()",
    "    if s.startswith(\"[\"):",
    "        if sec == \"General\" and not done:",
    "            out.append(\"BrowserApplication=\" + bid)",
    "            done = True",
    "        sec = s.strip(\"[]\").strip()",
    "    elif sec == \"General\" and s.startswith(\"BrowserApplication=\"):",
    "        if not done:",
    "            out.append(\"BrowserApplication=\" + bid)",
    "            done = True",
    "        continue",
    "    out.append(ln)",
    "if sec == \"General\" and not done:",
    "    out.append(\"BrowserApplication=\" + bid)",
    "    done = True",
    "if not done:",
    "    if out and out[-1] != \"\":",
    "        out.append(\"\")",
    "    out.append(\"[General]\")",
    "    out.append(\"BrowserApplication=\" + bid)",
    "open(p, \"w\", encoding=\"utf-8\").write(\"\\n\".join(out) + \"\\n\")"
  ].join("\n")

  function matchEntries(entries, res, nameRes, excludeRes) {
    var out = []
    var seen = {}
    for (var i = 0; i < (entries || []).length; i++) {
      var e = entries[i]
      if (!e || e.noDisplay)
        continue
      var id = String(e.id || "")
      var nm = String(e.name || "")
      if (id === "")
        continue
      var excluded = false
      for (var x = 0; x < (excludeRes || []).length; x++) {
        if (excludeRes[x].test(id)) {
          excluded = true
          break
        }
      }
      if (excluded)
        continue
      var hit = false
      for (var r = 0; r < res.length; r++) {
        if (res[r].test(id)) {
          hit = true
          break
        }
      }
      if (!hit && nm !== "") {
        for (var q = 0; q < (nameRes || []).length; q++) {
          if (nameRes[q].test(nm)) {
            hit = true
            break
          }
        }
      }
      if (!hit)
        continue
      if (seen[id])
        continue
      seen[id] = true
      out.push({ id: id, name: nm !== "" ? nm : id.replace(/\.desktop$/, "") })
    }
    out.sort(function(a, b) {
      var x = a.name.toLowerCase()
      var y = b.name.toLowerCase()
      return x < y ? -1 : (x > y ? 1 : 0)
    })
    return out
  }

  function nextId(currentId, candidates) {
    if (!candidates || candidates.length === 0)
      return null
    var idx = candidates.indexOf(currentId)
    return candidates[(idx + 1) % candidates.length]
  }

  function parseMimeapps(text) {
    var out = {}
    var lines = String(text || "").split("\n")
    var inDefaults = false
    for (var i = 0; i < lines.length; i++) {
      var t = lines[i].trim()
      if (t === "")
        continue
      if (t.charAt(0) === "[") {
        inDefaults = (t === "[Default Applications]")
        continue
      }
      if (!inDefaults)
        continue
      if (t.charAt(0) === "#" || t.charAt(0) === ";")
        continue
      var eq = lines[i].indexOf("=")
      if (eq < 0)
        continue
      var key = lines[i].slice(0, eq).trim()
      var val = lines[i].slice(eq + 1).split(";")[0].trim()
      if (key !== "" && val !== "" && !(key in out))
        out[key] = val
    }
    return out
  }

  function serializeMimeapps(curText, updates) {
    var text = String(curText || "")
    var lines = text === "" ? [] : text.split("\n")
    var keys = []
    for (var k in updates) {
      if (Object.prototype.hasOwnProperty.call(updates, k))
        keys.push(k)
    }
    var headerIdx = -1
    for (var i = 0; i < lines.length; i++) {
      if (lines[i].trim() === "[Default Applications]") {
        headerIdx = i
        break
      }
    }
    if (headerIdx < 0) {
      if (lines.length > 0 && lines[lines.length - 1].trim() !== "")
        lines.push("")
      lines.push("[Default Applications]")
      for (var a = 0; a < keys.length; a++)
        lines.push(keys[a] + "=" + updates[keys[a]] + ";")
      lines.push("")
      return lines.join("\n")
    }
    var seen = {}
    var j = headerIdx + 1
    for (; j < lines.length; j++) {
      var t = lines[j].trim()
      if (t !== "" && t.charAt(0) === "[")
        break
      if (t === "" || t.charAt(0) === "#" || t.charAt(0) === ";")
        continue
      var eq = lines[j].indexOf("=")
      if (eq < 0)
        continue
      var key = lines[j].slice(0, eq).trim()
      for (var u = 0; u < keys.length; u++) {
        if (keys[u] === key && !seen[key]) {
          lines[j] = key + "=" + updates[key] + ";"
          seen[key] = true
        }
      }
    }
    var missing = []
    for (var m = 0; m < keys.length; m++) {
      if (!seen[keys[m]])
        missing.push(keys[m] + "=" + updates[keys[m]] + ";")
    }
    if (missing.length > 0) {
      var insertAt = j
      var merged = lines.slice(0, insertAt).concat(missing).concat(lines.slice(insertAt))
      lines = merged
    }
    return lines.join("\n").replace(/\n*$/, "\n")
  }

  function binFromExec(exec) {
    var parts = String(exec || "").trim().split(/\s+/)
    for (var i = 0; i < parts.length; i++) {
      var tok = parts[i].replace(/^["']|["']$/g, "")
      if (tok === "" || tok === "env" || tok.indexOf("=") >= 0 || tok.charAt(0) === "%")
        continue
      var slash = tok.lastIndexOf("/")
      var bin = slash >= 0 ? tok.slice(slash + 1) : tok
      return bin.replace(/%[A-Za-z]/g, "")
    }
    return ""
  }

  function termCmdForBin(bin) {
    if (bin === "foot")
      return ["foot"]
    if (bin === "wezterm")
      return ["wezterm", "start", "--"]
    if (bin === "gnome-terminal")
      return ["gnome-terminal", "--"]
    if (bin === "xdg-terminal-exec")
      return ["xdg-terminal-exec"]
    return [bin, "-e"]
  }

  function closestIds(stem, ids) {
    var s = String(stem || "").replace(/\.desktop$/, "").toLowerCase()
    if (s === "")
      return []
    var hit = []
    for (var i = 0; i < (ids || []).length; i++) {
      var x = String(ids[i])
      if (x.toLowerCase().indexOf(s) >= 0)
        hit.push(x)
    }
    hit.sort(function(a, b) { return a.length - b.length })
    return hit
  }

  function preferredId(entries) {
    var ids = []
    for (var i = 0; i < (entries || []).length; i++)
      ids.push(String(entries[i].id || ""))
    for (var p = 0; p < root.fileManagerPref.length; p++) {
      for (var j = 0; j < ids.length; j++) {
        if (root.fileManagerPref[p].test(ids[j]))
          return ids[j]
      }
    }
    return ids.length > 0 ? ids[0] : ""
  }

  readonly property string homeDir: Quickshell.env("HOME")
  readonly property string mimeappsPath: root.homeDir + "/.config/mimeapps.list"
  readonly property string termChoicePath: root.homeDir + "/.config/sharkshell/default-terminal"
  readonly property string xdgTermsPath: root.homeDir + "/.config/xdg-terminals.list"

  property string mimeText: ""
  property string termChoice: ""
  property var systemDefaults: ({})
  property bool mimeLoaded: false

  readonly property var allEntries: DesktopEntries.applications.values.filter(function(e) { return e && !e.noDisplay })

  function findEntry(id) {
    for (var i = 0; i < root.allEntries.length; i++) {
      var e = root.allEntries[i]
      if (e && e.id === id) return e
    }
    return null
  }

  function hasEntry(id) {
    var s = String(id || "")
    return !!root.findEntry(s) || !!root.findEntry(s.replace(/\.desktop$/, ""))
  }

  function fullId(id) {
    var s = String(id || "")
    if (s === "" || s.endsWith(".desktop")) return s
    if (root.findEntry(s + ".desktop")) return s + ".desktop"
    return s
  }

  function effectiveDefault(key) {
    var v = String(root.mimeDefaults[key] || "")
    if (v !== "" && root.hasEntry(root.fullId(v))) return root.fullId(v)
    var s = String(root.systemDefaults[key] || "")
    if (s !== "") return root.fullId(s)
    return v
  }

  function knownId(id, list) {
    var s = root.fullId(id)
    if (s === "") return false
    for (var i = 0; i < list.length; i++) {
      if (list[i].id === s) return true
    }
    return false
  }

  function preferredFileManager() {
    return root.preferredId(root.fileManagers)
  }

  function healIds() {
    if (!root.mimeLoaded) return
    var rawB = String(root.mimeDefaults["x-scheme-handler/http"] || "")
    var b = root.fullId(root.effectiveDefault("x-scheme-handler/http"))
    if (b !== "" && !root.hasEntry(b)) {
      var bh = root.closestIds(b, root.idsOf(root.browsers))
      if (bh && bh.length === 1) root.setBrowser(bh[0])
    } else if (b !== "" && b !== rawB) {
      root.setBrowser(b)
    }
    var rawF = String(root.mimeDefaults["inode/directory"] || "")
    var f = root.fullId(root.effectiveDefault("inode/directory"))
    if (f !== "" && !root.hasEntry(f)) {
      var fh = root.closestIds(f, root.idsOf(root.fileManagers))
      if (fh && fh.length === 1) root.setFiles(fh[0])
      else {
        var fp = root.preferredFileManager()
        if (fp !== "") root.setFiles(fp)
      }
    } else if (f === "" || !root.knownId(f, root.fileManagers)) {
      var pref = root.preferredFileManager()
      if (pref !== "" && pref !== f) root.setFiles(pref)
    } else if (f !== rawF) {
      root.setFiles(f)
    }
    var rawM = String(root.mimeDefaults["x-scheme-handler/mailto"] || "")
    var m = root.fullId(root.effectiveDefault("x-scheme-handler/mailto"))
    if (m !== "" && !root.hasEntry(m)) {
      var mh = root.closestIds(m, root.idsOf(root.mailClients))
      if (mh && mh.length === 1) root.setMail(mh[0])
    } else if (m !== "" && m !== rawM) {
      root.setMail(m)
    }
    var t = root.fullId(root.termChoice)
    if (t !== "" && t !== root.termChoice) root.setTerminal(t)
  }

  function plainEntries() {
    return root.allEntries.map(function(e) {
      return { id: String(e.id || ""), name: String(e.name || ""), noDisplay: !!e.noDisplay }
    })
  }

  readonly property var browsers: root.matchEntries(root.plainEntries(), root.browserRes, root.browserNameRes, [/^chrome-.+\.desktop$/i])
  readonly property var fileManagers: root.matchEntries(root.plainEntries(), root.filesRes, root.filesNameRes, root.filesExcludeRes)
  onFileManagersChanged: root.healIds()
  readonly property var mailClients: root.matchEntries(root.plainEntries(), root.mailRes, root.mailNameRes)
  readonly property var terminals: root.matchEntries(root.plainEntries(), root.termRes, root.termNameRes)

  readonly property var mimeDefaults: root.parseMimeapps(root.mimeText)

  readonly property string browserId: root.fullId(root.effectiveDefault("x-scheme-handler/http"))
  readonly property string filesId: root.fullId(root.effectiveDefault("inode/directory"))
  readonly property string mailId: root.fullId(root.effectiveDefault("x-scheme-handler/mailto"))

  function displayName(id) {
    if (!id) return ""
    var e = root.findEntry(id) || root.findEntry(root.fullId(id))
    if (e && e.name) return String(e.name)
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
    return list.map(function(x) { return x.id })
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
    id = root.fullId(id)
    if (id === "" || mimes.length === 0) return
    var updates = {}
    for (var i = 0; i < mimes.length; i++) updates[mimes[i]] = id
    root.mimeText = root.serializeMimeapps(root.mimeText, updates)
    mimeProc.running = false
    mimeProc.command = ["xdg-mime", "default", id].concat(mimes)
    mimeProc.running = true
  }

  function setBrowser(id) {
    root.setMimeDefault(id, root.browserMimes)
    kdeProc.running = false
    kdeProc.command = ["python3", "-c", root.kgScript, root.fullId(id)]
    kdeProc.running = true
  }

  function setFiles(id) {
    root.setMimeDefault(id, ["inode/directory"])
  }

  function setMail(id) {
    root.setMimeDefault(id, ["x-scheme-handler/mailto"])
  }

  function setTerminal(id) {
    id = root.fullId(id)
    root.termChoice = id
    termFile.setText(id + "\n")
    termListFile.setText(id + "\n")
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

  readonly property var terminalCmd: {
    if (root.termChoice === "") return []
    var e = root.findEntry(root.termChoice) || root.findEntry(root.fullId(root.termChoice))
    var bin = e && e.execString ? root.binFromExec(String(e.execString)) : root.termChoice.replace(/\.desktop$/, "")
    if (bin === "") return []
    return root.termCmdForBin(bin)
  }
  readonly property bool hasTerminalChoice: root.termChoice !== "" && root.terminalCmd.length > 0

  FileView {
    id: mimeFile
    path: root.mimeappsPath
    watchChanges: true
    printErrors: false
    onLoaded: {
      root.mimeText = text()
      root.mimeLoaded = true
      root.healIds()
    }
    onFileChanged: reload()
  }

  Process {
    id: mimeProc
  }

  Process {
    id: defaultQueryProc
    running: true
    command: ["sh", "-c",
      "for k in x-scheme-handler/http inode/directory x-scheme-handler/mailto; do "
      + "printf '%s\\t%s\\n' \"$k\" \"$(xdg-mime query default \"$k\" 2>/dev/null)\"; done"]
    stdout: StdioCollector {
      id: defaultQueryOut
      waitForEnd: true
    }
    onExited: {
      var map = {}
      var lines = String(defaultQueryOut.text || "").split("\n")
      for (var i = 0; i < lines.length; i++) {
        var t = lines[i].trim()
        if (t === "") continue
        var tab = t.indexOf("\t")
        if (tab < 0) continue
        var key = t.slice(0, tab)
        var val = t.slice(tab + 1).trim()
        if (key !== "" && val !== "") map[key] = val
      }
      root.systemDefaults = map
      root.healIds()
    }
  }

  Process {
    id: kdeProc
  }

  FileView {
    id: termFile
    path: root.termChoicePath
    watchChanges: true
    printErrors: false
    onLoaded: {
      root.termChoice = text().trim()
      root.healIds()
    }
    onFileChanged: reload()
  }

  FileView {
    id: termListFile
    path: root.xdgTermsPath
    watchChanges: false
    printErrors: false
  }
}
