pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services

Scope {
  id: root

  readonly property string defaultTheme: "sharkshell-material"
  property var themes: []
  property string current: root.defaultTheme
  readonly property string currentLabel: {
    for (let i = 0; i < root.themes.length; i++) {
      if (root.themes[i].id === root.current)
        return root.themes[i].name
    }
    return root.current
  }

  function normalize(value) {
    const name = String(value || "").trim()
    return name === "" ? root.defaultTheme : name
  }

  function parse(text) {
    const list = []
    const lines = String(text || "").split("\n")
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i]
      if (line.length === 0)
        continue
      const parts = line.split("\t")
      if (parts.length < 2)
        continue
      const id = parts[0].trim()
      const name = parts[1].trim() || id
      if (id !== "")
        list.push({ id: id, name: name })
    }
    list.sort((a, b) => {
      if (a.id === root.defaultTheme)
        return -1
      if (b.id === root.defaultTheme)
        return 1
      return a.name.localeCompare(b.name)
    })
    root.themes = list
  }

  function setTheme(name) {
    const value = root.normalize(name)
    root.current = value
    SettingsStore.set("appearance", "iconTheme", value)
    Daemon.send({ op: "theme.setIconTheme", theme: value })
  }

  function cycle() {
    if (root.themes.length === 0) {
      root.setTheme(root.current)
      return
    }
    let idx = -1
    for (let i = 0; i < root.themes.length; i++) {
      if (root.themes[i].id === root.current) {
        idx = i
        break
      }
    }
    const next = root.themes[(idx + 1) % root.themes.length]
    if (next)
      root.setTheme(next.id)
  }

  function rescan() {
    if (!scan.running)
      scan.running = true
  }

  Process {
    id: scan
    running: false
    command: ["sh", "-c",
      "for dir in \"${XDG_DATA_HOME:-$HOME/.local/share}/icons\" \"$HOME/.icons\" /usr/share/icons /run/current-system/sw/share/icons; do "
      + "[ -d \"$dir\" ] || continue; "
      + "for f in \"$dir\"/*/index.theme; do "
      + "[ -f \"$f\" ] || continue; "
      + "grep -q '^Directories=' \"$f\" || continue; "
      + "id=$(basename \"$(dirname \"$f\")\"); "
      + "name=$(sed -n 's/^Name=//p' \"$f\" | head -n1); "
      + "[ -n \"$name\" ] || name=\"$id\"; "
      + "printf '%s\\t%s\\n' \"$id\" \"$name\"; "
      + "done; "
      + "done | awk -F '\\t' '!seen[$1]++'"]
    stdout: StdioCollector {
      onStreamFinished: root.parse(text())
    }
  }

  Connections {
    target: SettingsStore
    function onReloaded() {
      root.current = root.normalize(SettingsStore.value("appearance", "iconTheme", root.defaultTheme))
    }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "theme" || msg.iconTheme === undefined)
        return
      root.current = root.normalize(msg.iconTheme)
    }
  }

  Component.onCompleted: {
    root.current = root.normalize(SettingsStore.value("appearance", "iconTheme", root.defaultTheme))
  }

  IpcHandler {
    target: "icontheme"
    function set(name: string): void { root.setTheme(name) }
    function cycle(): void { root.cycle() }
    function rescan(): void { root.rescan() }
    function state(): string {
      return "current=" + root.current + " label=" + root.currentLabel + " themes=" + root.themes.length
    }
  }
}
