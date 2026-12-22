pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
  id: root

  readonly property string path: Quickshell.env("HOME") + "/.config/sharkshell/settings.jsonc"

  property bool ready: false
  property bool _writing: false
  property string _lastRaw: ""
  property bool _invalid: false
  property int revision: 0
  property var data: root.defaults()

  signal reloaded()
  signal changed(string section, string key)

  function defaults() {
    return {
      appearance: {
        wallpaper: "",
        wallpaperPosition: { x: 0.5, y: 0.5 },
        lockWallpaper: "",
        lockWallpaperPosition: { x: 0.5, y: 0.5 },
        pauseWallpaper: "off",
        darkMode: true,
        iconTheme: "sharkshell-material",
        blurRadius: 16,
        cornerRadius: 16,
        transparency: false,
        transparencyAmount: 0.15,
        staticRgb: false
      },
      visualizer: {
        mode: "bars",
        bars: 48,
        width: 140,
        thickness: 1,
        fps: 15,
        waveSmoothing: 0.5,
        topbar: false,
        followMusic: false
      },
      power: {
        profile: "balanced",
        lockTimeout: 300,
        screenOffDelay: 300,
        lockedScreenOffDelay: 60,
        suspendTimeout: 900
      },
      account: {
        avatar: ""
      },
      quickSettings: {
        tiles: [
          { id: "wifi", span: 2, slot: 0 },
          { id: "bluetooth", span: 1, slot: 2 }
        ]
      },
      desktop: {
        iconsHidden: false,
        iconPositions: {}
      },
      apps: {
        defaultTerminal: "",
        launcherPinned: []
      },
      wallpaperPicker: {
        directories: ""
      }
    }
  }

  function clone(value) {
    if (value === undefined)
      return undefined
    return JSON.parse(JSON.stringify(value))
  }

  function isObject(value) {
    return value !== null && typeof value === "object" && !Array.isArray(value)
  }

  function stripComments(text) {
    let out = ""
    let inString = false
    let escape = false
    for (let i = 0; i < text.length; i++) {
      const c = text.charAt(i)
      if (inString) {
        out += c
        if (escape)
          escape = false
        else if (c === "\\")
          escape = true
        else if (c === '"')
          inString = false
        continue
      }
      if (c === '"') {
        inString = true
        out += c
        continue
      }
      if (c === "/" && text.charAt(i + 1) === "/") {
        i += 2
        while (i < text.length && text.charAt(i) !== "\n")
          i++
        if (i < text.length)
          out += "\n"
        continue
      }
      if (c === "/" && text.charAt(i + 1) === "*") {
        i += 2
        while (i < text.length && !(text.charAt(i) === "*" && text.charAt(i + 1) === "/")) {
          if (text.charAt(i) === "\n")
            out += "\n"
          i++
        }
        i++
        continue
      }
      out += c
    }
    return out
  }

  function stripTrailingCommas(text) {
    let out = ""
    let inString = false
    let escape = false
    for (let i = 0; i < text.length; i++) {
      const c = text.charAt(i)
      if (inString) {
        out += c
        if (escape)
          escape = false
        else if (c === "\\")
          escape = true
        else if (c === '"')
          inString = false
        continue
      }
      if (c === '"') {
        inString = true
        out += c
        continue
      }
      if (c === ",") {
        let j = i + 1
        while (j < text.length && /\s/.test(text.charAt(j)))
          j++
        if (j < text.length && (text.charAt(j) === "}" || text.charAt(j) === "]"))
          continue
      }
      out += c
    }
    return out
  }

  function parseJsonc(text) {
    try {
      const clean = root.stripTrailingCommas(root.stripComments(text))
      const parsed = JSON.parse(clean)
      return root.isObject(parsed) ? parsed : null
    } catch (e) {
      return null
    }
  }

  function mergeDefaults(base, loaded) {
    if (!root.isObject(base))
      return loaded === undefined ? root.clone(base) : root.clone(loaded)
    const out = {}
    for (const key in base)
      out[key] = root.clone(base[key])
    if (root.isObject(loaded)) {
      for (const key in loaded) {
        if (root.isObject(base[key]) && root.isObject(loaded[key]))
          out[key] = root.mergeDefaults(base[key], loaded[key])
        else
          out[key] = root.clone(loaded[key])
      }
    }
    return out
  }

  function _apply(doc) {
    const next = root.mergeDefaults(root.defaults(), doc)
    const changed = JSON.stringify(next) !== JSON.stringify(root.data)
    if (changed) {
      root.data = next
      root.revision += 1
    }
    if (!root.ready) {
      root.ready = true
      root.reloaded()
    } else if (changed) {
      root.reloaded()
    }
  }

  function _loadText(raw) {
    if (raw === root._lastRaw && root.ready)
      return
    root._lastRaw = raw
    const parsed = root.parseJsonc(raw)
    if (!parsed) {
      root._invalid = raw.trim() !== ""
      if (!root.ready)
        root._apply(root.defaults())
      return
    }
    root._invalid = false
    root._apply(parsed)
  }

  function _loadFailed() {
    if (!root.ready)
      root._apply(root.defaults())
  }

  function _commit(next, section, key) {
    root.data = next
    root.revision += 1
    const text = JSON.stringify(next, null, 2) + "\n"
    root._lastRaw = text
    root._writing = true
    settingsFile.setText(text)
    root._writing = false
    if (section !== "" && key !== "")
      root.changed(section, key)
    root.reloaded()
  }

  function setValues(section, patch) {
    if (!root.isObject(patch) || !root.ready || root._invalid)
      return false
    const next = root.clone(root.data)
    if (!root.isObject(next[section]))
      next[section] = {}
    let changed = false
    let firstKey = ""
    for (const key in patch) {
      if (firstKey === "")
        firstKey = key
      if (JSON.stringify(next[section][key]) !== JSON.stringify(patch[key])) {
        next[section][key] = root.clone(patch[key])
        changed = true
      }
    }
    if (!changed)
      return false
    root._commit(next, section, firstKey)
    return true
  }

  function set(section, key, value) {
    const patch = {}
    patch[key] = value
    return root.setValues(section, patch)
  }

  function value(section, key, fallback) {
    const sectionData = root.data ? root.data[section] : null
    if (root.isObject(sectionData) && sectionData[key] !== undefined)
      return sectionData[key]
    return fallback
  }

  function section(name, fallback) {
    const sectionData = root.data ? root.data[name] : null
    return root.isObject(sectionData) ? sectionData : (fallback || {})
  }

  function reload() {
    settingsFile.reload()
  }

  FileView {
    id: settingsFile
    path: root.path
    watchChanges: true
    atomicWrites: true
    printErrors: false
    onLoaded: root._loadText(text())
    onLoadFailed: root._loadFailed()
    onFileChanged: settingsFile.reload()
  }

  Process {
    running: true
    command: ["mkdir", "-p", Quickshell.env("HOME") + "/.config/sharkshell"]
  }

  Timer {
    interval: 2000
    repeat: true
    running: true
    onTriggered: {
      if (!root._writing)
        settingsFile.reload()
    }
  }
}
