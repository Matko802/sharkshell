pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
  id: root

  property bool available: false
  property var workspaces: []
  property var windows: []
  property var focusedWindow: null
  property var lastFocusedWindow: null
  property var keyboardLayouts: ({ names: [], current_idx: 0 })
  property bool overviewOpen: false

  signal niriEvent(var event)

  function applySnapshot(msg) {
    root.available = true
    root.workspaces = msg.workspaces || []
    root.windows = msg.windows || []
    root.keyboardLayouts = msg.keyboard_layouts || ({ names: [], current_idx: 0 })
    root.overviewOpen = !!(msg.overview && msg.overview.is_open)
    root.refreshFocused()
  }

  function refreshFocused() {
    let focused = null
    for (let i = 0; i < root.windows.length; i++) {
      const win = root.windows[i]
      if (win && win.is_focused) {
        focused = win
        break
      }
    }
    if (focused)
      root.lastFocusedWindow = focused
    root.focusedWindow = focused || (root.overviewOpen ? root.lastFocusedWindow : null)
  }

  function replaceWindow(win) {
    if (!win)
      return
    const list = root.windows.slice()
    let found = false
    for (let i = 0; i < list.length; i++) {
      if (list[i] && list[i].id === win.id) {
        list[i] = win
        found = true
        break
      }
    }
    if (!found)
      list.push(win)
    if (win.is_focused) {
      for (let i = 0; i < list.length; i++) {
        if (list[i] && list[i].id !== win.id)
          list[i] = Object.assign({}, list[i], { is_focused: false })
      }
    }
    root.windows = list
    root.refreshFocused()
  }

  function removeWindow(id) {
    root.windows = root.windows.filter(win => win && win.id !== id)
    if (root.lastFocusedWindow && root.lastFocusedWindow.id === id)
      root.lastFocusedWindow = null
    root.refreshFocused()
  }

  function setFocus(id) {
    const list = root.windows.slice()
    for (let i = 0; i < list.length; i++) {
      if (list[i])
        list[i] = Object.assign({}, list[i], { is_focused: list[i].id === id })
    }
    root.windows = list
    root.refreshFocused()
  }

  function updateWorkspace(id, patch) {
    const list = root.workspaces.slice()
    for (let i = 0; i < list.length; i++) {
      if (list[i] && list[i].id === id) {
        list[i] = Object.assign({}, list[i], patch)
        break
      }
    }
    root.workspaces = list
  }

  function activateWorkspace(id, focused) {
    let output = ""
    for (let i = 0; i < root.workspaces.length; i++) {
      if (root.workspaces[i] && root.workspaces[i].id === id)
        output = root.workspaces[i].output
    }
    const list = root.workspaces.map(workspace => {
      if (!workspace)
        return workspace
      const copy = Object.assign({}, workspace)
      if (focused)
        copy.is_focused = workspace.id === id
      if (workspace.output === output)
        copy.is_active = workspace.id === id
      return copy
    })
    root.workspaces = list
  }

  function handleEvent(event) {
    if (!event)
      return
    root.available = true

    if (event.WorkspacesChanged) {
      root.workspaces = event.WorkspacesChanged.workspaces || []
    } else if (event.WorkspaceActivated) {
      const activated = event.WorkspaceActivated
      root.activateWorkspace(activated.id, !!activated.focused)
    } else if (event.WorkspaceActiveWindowChanged) {
      const changed = event.WorkspaceActiveWindowChanged
      root.updateWorkspace(changed.workspace_id, { active_window_id: changed.active_window_id })
    } else if (event.WorkspaceUrgencyChanged) {
      const urgency = event.WorkspaceUrgencyChanged
      root.updateWorkspace(urgency.id, { is_urgent: !!urgency.urgent })
    } else if (event.WindowsChanged) {
      root.windows = event.WindowsChanged.windows || []
      root.refreshFocused()
    } else if (event.WindowOpenedOrChanged) {
      root.replaceWindow(event.WindowOpenedOrChanged.window)
    } else if (event.WindowClosed) {
      root.removeWindow(event.WindowClosed.id)
    } else if (event.WindowFocusChanged) {
      root.setFocus(event.WindowFocusChanged.id)
    } else if (event.WindowUrgencyChanged) {
      const urgency = event.WindowUrgencyChanged
      const list = root.windows.slice()
      for (let i = 0; i < list.length; i++) {
        if (list[i] && list[i].id === urgency.id)
          list[i] = Object.assign({}, list[i], { is_urgent: !!urgency.urgent })
      }
      root.windows = list
    } else if (event.KeyboardLayoutsChanged) {
      root.keyboardLayouts = event.KeyboardLayoutsChanged.keyboard_layouts || root.keyboardLayouts
    } else if (event.KeyboardLayoutSwitched) {
      root.keyboardLayouts = Object.assign({}, root.keyboardLayouts, { current_idx: event.KeyboardLayoutSwitched.idx })
    } else if (event.OverviewOpenedOrClosed) {
      root.overviewOpen = !!event.OverviewOpenedOrClosed.is_open
      root.refreshFocused()
    }

    root.niriEvent(event)
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg)
        return
      if (msg.type === "snapshot") {
        root.applySnapshot(msg)
      } else if (msg.type === "niri_status") {
        root.available = !!msg.connected
        if (!root.available) {
          root.workspaces = []
          root.windows = []
          root.focusedWindow = null
          root.overviewOpen = false
        }
      } else if (msg.type === "niri") {
        root.handleEvent(msg.event)
      }
    }
  }

  function applyFallback(text) {
    const parts = String(text).split("\n@@\n")
    if (parts.length < 4)
      return
    try {
      const workspaces = JSON.parse(parts[0])
      const windows = JSON.parse(parts[1])
      const layouts = JSON.parse(parts[2])
      const overview = JSON.parse(parts[3])
      root.available = true
      root.workspaces = Array.isArray(workspaces) ? workspaces : []
      root.windows = Array.isArray(windows) ? windows : []
      root.keyboardLayouts = layouts && layouts.names ? layouts : ({ names: [], current_idx: 0 })
      root.overviewOpen = !!(overview && overview.is_open)
      root.refreshFocused()
    } catch (e) {
    }
  }

  Process {
    id: fallback
    running: false
    command: ["sh", "-c",
      "niri msg -j workspaces 2>/dev/null; printf '\\n@@\\n'; niri msg -j windows 2>/dev/null; printf '\\n@@\\n'; niri msg -j keyboard-layouts 2>/dev/null; printf '\\n@@\\n'; niri msg -j overview-state 2>/dev/null"]
    stdout: StdioCollector {
      onStreamFinished: root.applyFallback(text)
    }
  }

  Timer {
    interval: 3000
    repeat: true
    running: !Daemon.connected
    triggeredOnStart: true
    onTriggered: if (!fallback.running) fallback.running = true
  }
}
