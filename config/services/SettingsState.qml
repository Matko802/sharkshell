pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services

Scope {
  id: root

  property bool open: false
  property var screen: null
  property int startTab: 0
  property bool enterFromRight: false

  function screenKey(s) {
    if (!s)
      return ""
    if (typeof s === "string")
      return s
    return s.name !== undefined ? String(s.name) : ""
  }

  function sendState(isOpen, tab) {
    Daemon.send({
      op: "settings.set",
      open: isOpen,
      tab: tab,
      screen: root.screenKey(root.screen)
    })
  }

  function toggle(win) {
    const s = win ? root.screenKey(win.screen) : ""
    const current = root.screenKey(root.screen)
    if (root.open && current === s) {
      root.open = false
      root.sendState(false, root.startTab)
    } else {
      root.screen = s
      root.startTab = 0
      root.open = true
      ControlState.close()
      ClockState.close()
      root.sendState(true, 0)
    }
  }

  function openTab(tab, win) {
    const s = win ? root.screenKey(win.screen) : ""
    root.screen = s
    root.startTab = tab
    root.enterFromRight = false
    root.open = true
    ControlState.close()
    ClockState.close()
    root.sendState(true, tab)
  }

  function openFromClock(win) {
    const s = win ? root.screenKey(win.screen) : ""
    root.screen = s
    root.startTab = 0
    root.enterFromRight = true
    root.open = true
    ControlState.close()
    ClockState.close()
    root.sendState(true, 0)
  }

  function close() {
    if (!root.open)
      return
    root.open = false
    root.sendState(false, root.startTab)
  }

  IpcHandler {
    target: "settings"
    function toggle(): void { root.toggle(null) }
    function open(): void { root.openTab(root.startTab, null) }
    function close(): void { root.close() }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "settings")
        return
      root.open = !!msg.open
      if (msg.screen !== undefined)
        root.screen = msg.screen ? String(msg.screen) : null
      if (msg.tab !== undefined)
        root.startTab = Number(msg.tab) || 0
    }
  }
}
