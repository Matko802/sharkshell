pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services
import qs.utils

Scope {
  id: root

  readonly property bool enabled: true
  property bool generating: false
  property bool appsThemed: false
  property var roles: ({})
  property bool darkMode: true
  property string scheme: "dynamic"
  property string flavour: "default"
  property string variant: "tonalspot"
  property string schemeWall: ""
  property string coverPath: ""
  property real coverRatio: 1.0

  readonly property color bg: root.role("background", "#111111")
  readonly property color bgAlt: root.role("surface_container", "#111111")
  readonly property color fg: root.role("on_surface", "#ffffff")
  readonly property color outline: root.role("primary", "#ffffff")
  readonly property color border: root.role("outline_variant", "#444444")
  readonly property color borderStrong: root.role("outline", "#888888")
  readonly property color muted: root.role("on_surface_variant", "#888888")
  readonly property color muted2: root.role("outline", "#888888")
  readonly property color muted3: root.role("outline_variant", "#444444")

  readonly property string cacheDir: Quickshell.env("HOME") + "/.cache/sharkshell"
  readonly property string genDir: Quickshell.env("HOME") + "/.config/sharkshell"
  readonly property string kittyConfName: "kitty-dynamic.conf"
  readonly property string footConfName: "foot-dynamic.ini"
  readonly property string niriDir: Quickshell.env("HOME") + "/.config/sharkshell"
  readonly property string niriBorders: root.niriDir + "/niri/borders.kdl"

  function toCamel(name) {
    var parts = String(name).split("_")
    var out = parts[0]
    for (var i = 1; i < parts.length; i++)
      out += parts[i].charAt(0).toUpperCase() + parts[i].slice(1)
    return out
  }

  function toSnake(name) {
    return String(name).replace(/([A-Z])/g, function(m) { return "_" + m.toLowerCase() })
  }

  function role(name, fallback) {
    if (root.roles[name] && DynamicColor.isValid(root.roles[name]))
      return String(root.roles[name])
    var c = root.toCamel(name)
    if (root.roles[c] && DynamicColor.isValid(root.roles[c]))
      return String(root.roles[c])
    var s = root.toSnake(name)
    if (root.roles[s] && DynamicColor.isValid(root.roles[s]))
      return String(root.roles[s])
    return DynamicColor.validOr(root.roles[name], fallback)
  }

  function setEnabled(v) {
  }

  function toggle() {
  }

  function setDarkMode(v) {
    v = !!v
    if (root.darkMode === v)
      return
    root.darkMode = v
    Daemon.send({ op: "theme.setDark", dark: v })
  }

  function toggleDarkMode() {
    root.setDarkMode(!root.darkMode)
  }

  function regenerate() {
    Daemon.send({ op: "theme.regenerate" })
  }

  function refreshFoot() {
    Daemon.send({ op: "theme.refreshFoot" })
  }

  function schemeMode() {
    return root.darkMode ? "dark" : "light"
  }

  IpcHandler {
    target: "dynamictheme"
    function regenerate(): void { root.regenerate() }
    function setDark(v: bool): void { root.setDarkMode(v) }
    function toggleDark(): void { root.toggleDarkMode() }
    function state(): string {
      return "enabled=true darkMode=" + root.darkMode
        + " generating=" + root.generating + " appsThemed=" + root.appsThemed
        + " roles=" + Object.keys(root.roles).length
        + " scheme=" + root.scheme + "/" + root.flavour + "/" + root.variant
        + " wall=" + root.schemeWall
    }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "theme")
        return
      if (msg.roles && typeof msg.roles === "object")
        root.roles = msg.roles
      if (msg.darkMode !== undefined)
        root.darkMode = !!msg.darkMode
      if (msg.generating !== undefined)
        root.generating = !!msg.generating
      if (msg.appsThemed !== undefined)
        root.appsThemed = !!msg.appsThemed
      if (msg.scheme !== undefined)
        root.scheme = String(msg.scheme)
      if (msg.flavour !== undefined)
        root.flavour = String(msg.flavour)
      if (msg.variant !== undefined)
        root.variant = String(msg.variant)
      if (msg.schemeWall !== undefined)
        root.schemeWall = String(msg.schemeWall)
      if (msg.coverPath !== undefined)
        root.coverPath = String(msg.coverPath)
      if (msg.coverRatio !== undefined)
        root.coverRatio = Number(msg.coverRatio) > 0 ? Number(msg.coverRatio) : 1.0
    }
  }

  Connections {
    target: WallpaperState
    function onPathChanged() {
      Daemon.send({ op: "look.wallpaper", path: WallpaperState.path })
    }
  }

  Component.onCompleted: {
    Daemon.send({ op: "look.wallpaper", path: WallpaperState.path })
  }
}
