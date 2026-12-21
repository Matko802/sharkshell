pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  property string path: ""
  property string lockPath: ""

  readonly property string effectiveLockPath: lockPath !== "" ? lockPath : path

  property real positionX: 0.5
  property real positionY: 0.5
  property string position: "center"

  property real lockPositionX: 0.5
  property real lockPositionY: 0.5
  property string lockPosition: "center"

  property string pauseMode: "off"

  function clamp01(v) {
    v = parseFloat(v);
    if (isNaN(v)) return 0.5;
    return Math.min(1, Math.max(0, v));
  }

  onPositionChanged: {
    var p = String(position).toLowerCase().replace(/[-_ ]/g, "");
    function set(x, y) {
      root.positionX = x;
      root.positionY = y;
    }
    if (p === "center" || p === "middle") set(0.5, 0.5);
    else if (p === "top" || p === "topcenter") set(0.5, 0.0);
    else if (p === "bottom" || p === "bottomcenter") set(0.5, 1.0);
    else if (p === "left" || p === "centerleft") set(0.0, 0.5);
    else if (p === "right" || p === "centerright") set(1.0, 0.5);
    else if (p === "topleft") set(0.0, 0.0);
    else if (p === "topright") set(1.0, 0.0);
    else if (p === "bottomleft") set(0.0, 1.0);
    else if (p === "bottomright") set(1.0, 1.0);
  }

  onLockPositionChanged: {
    var p = String(lockPosition).toLowerCase().replace(/[-_ ]/g, "");
    function setL(x, y) {
      root.lockPositionX = x;
      root.lockPositionY = y;
    }
    if (p === "center" || p === "middle") setL(0.5, 0.5);
    else if (p === "top" || p === "topcenter") setL(0.5, 0.0);
    else if (p === "bottom" || p === "bottomcenter") setL(0.5, 1.0);
    else if (p === "left" || p === "centerleft") setL(0.0, 0.5);
    else if (p === "right" || p === "centerright") setL(1.0, 0.5);
    else if (p === "topleft") setL(0.0, 0.0);
    else if (p === "topright") setL(1.0, 0.0);
    else if (p === "bottomleft") setL(0.0, 1.0);
    else if (p === "bottomright") setL(1.0, 1.0);
  }

  function loadFromSettings() {
    const a = SettingsStore.section("appearance")
    const nextPath = typeof a.wallpaper === "string" ? a.wallpaper : ""
    if (root.path !== nextPath)
      root.path = nextPath
    const nextLock = typeof a.lockWallpaper === "string" ? a.lockWallpaper : ""
    if (root.lockPath !== nextLock)
      root.lockPath = nextLock
    if (a.wallpaperPosition && typeof a.wallpaperPosition === "object") {
      const x = root.clamp01(a.wallpaperPosition.x)
      const y = root.clamp01(a.wallpaperPosition.y)
      if (root.positionX !== x)
        root.positionX = x
      if (root.positionY !== y)
        root.positionY = y
    }
    if (a.lockWallpaperPosition && typeof a.lockWallpaperPosition === "object") {
      const lx = root.clamp01(a.lockWallpaperPosition.x)
      const ly = root.clamp01(a.lockWallpaperPosition.y)
      if (root.lockPositionX !== lx)
        root.lockPositionX = lx
      if (root.lockPositionY !== ly)
        root.lockPositionY = ly
    }
    const mode = String(a.pauseWallpaper || "")
    if ((mode === "off" || mode === "fullscreen" || mode === "window") && root.pauseMode !== mode)
      root.pauseMode = mode
  }

  Connections {
    target: SettingsStore
    function onReloaded() { root.loadFromSettings() }
  }

  Component.onCompleted: {
    if (SettingsStore.ready)
      root.loadFromSettings()
  }

  function setPauseMode(mode) {
    const valid = mode === "fullscreen" || mode === "window" ? mode : "off"
    root.pauseMode = valid
    SettingsStore.set("appearance", "pauseWallpaper", valid)
  }

  function cyclePauseMode() {
    const modes = ["off", "fullscreen", "window"]
    const idx = modes.indexOf(root.pauseMode)
    root.setPauseMode(modes[(idx + 1) % modes.length])
  }

  function pauseModeLabel() {
    if (root.pauseMode === "fullscreen")
      return "Fullscreen"
    if (root.pauseMode === "window")
      return "Active window"
    return "Never"
  }

  function set(p) {
    root.path = p
    SettingsStore.set("appearance", "wallpaper", p)
  }

  function setPosition(x, y) {
    root.position = "custom"
    root.positionX = root.clamp01(x)
    root.positionY = root.clamp01(y)
    SettingsStore.set("appearance", "wallpaperPosition", { x: root.positionX, y: root.positionY })
  }

  function setLock(p) {
    root.lockPath = p
    SettingsStore.set("appearance", "lockWallpaper", p)
  }

  function resetPosition() {
    root.position = "center"
    root.positionX = 0.5
    root.positionY = 0.5
    SettingsStore.set("appearance", "wallpaperPosition", { x: 0.5, y: 0.5 })
  }

  function resetLockPosition() {
    root.lockPosition = "center"
    root.lockPositionX = 0.5
    root.lockPositionY = 0.5
    SettingsStore.set("appearance", "lockWallpaperPosition", { x: 0.5, y: 0.5 })
  }

  function setLockPosition(x, y) {
    root.lockPosition = "custom"
    root.lockPositionX = root.clamp01(x)
    root.lockPositionY = root.clamp01(y)
    SettingsStore.set("appearance", "lockWallpaperPosition", { x: root.lockPositionX, y: root.lockPositionY })
  }
}
