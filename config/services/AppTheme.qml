pragma Singleton
import QtQuick
import Quickshell
import qs.services

Singleton {
  id: root

  readonly property string homeDir: Quickshell.env("HOME")
  readonly property string genDir: root.homeDir + "/.config/sharkshell"
  readonly property string kdeColorsPath: root.genDir + "/kde-dynamic.colors"
  readonly property string qtengineConfigPath: root.homeDir + "/.config/qtengine/config.json"
  readonly property string gtk3CssPath: root.homeDir + "/.config/gtk-3.0/gtk.css"
  readonly property string gtk4CssPath: root.homeDir + "/.config/gtk-4.0/gtk.css"
  readonly property string gtk3IniPath: root.homeDir + "/.config/gtk-3.0/settings.ini"
  readonly property string gtk4IniPath: root.homeDir + "/.config/gtk-4.0/settings.ini"
  readonly property string flatpakOverridesPath: root.homeDir + "/.local/share/flatpak/overrides/global"

  function gtkTheme(dark) {
    var d = (dark === undefined ? DynamicTheme.darkMode : !!dark)
    return d ? "adw-gtk3-dark" : "adw-gtk3"
  }

  function iconTheme(dark) {
    var d = (dark === undefined ? DynamicTheme.darkMode : !!dark)
    return d ? "Papirus-Dark" : "Papirus"
  }

  function push() {
    Daemon.send({ op: "apptheme.push" })
  }

  function reset() {
    Daemon.send({ op: "apptheme.reset" })
  }
}
