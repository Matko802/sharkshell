pragma Singleton
import QtQuick
import Quickshell
import qs.services

Scope {
  id: root

  property string path: ""

  function loadFromSettings() {
    const value = SettingsStore.value("account", "avatar", "")
    const next = typeof value === "string" ? value : ""
    if (root.path !== next)
      root.path = next
  }

  Connections {
    target: SettingsStore
    function onReloaded() { root.loadFromSettings() }
  }

  Component.onCompleted: {
    if (SettingsStore.ready)
      root.loadFromSettings()
  }

  function set(p) {
    root.path = p
    SettingsStore.set("account", "avatar", p)
  }

  function clear() {
    root.path = ""
    SettingsStore.set("account", "avatar", "")
  }
}
