pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.utils

Singleton {
  id: root

  readonly property string socketPath: {
    const dir = Quickshell.env("XDG_RUNTIME_DIR")
    return dir && dir.length > 0 ? dir + "/sharkshell.sock" : "/tmp/sharkshell.sock"
  }
  readonly property bool connected: socket.connected
  readonly property bool guardAvailable: Quickshell.env("SHARKSHELL_DAEMON") === "1" || root.daemonAvailable
  property bool daemonAvailable: false
  property var pending: []
  property string wallpaperPath: ""
  property string lockWallpaperPath: ""
  readonly property string effectiveLockWallpaperPath: root.lockWallpaperPath !== "" ? root.lockWallpaperPath : root.wallpaperPath
  property real wallpaperPositionX: 0.5
  property real wallpaperPositionY: 0.5
  property real lockWallpaperPositionX: 0.5
  property real lockWallpaperPositionY: 0.5
  property string wallpaperPauseMode: "off"
  property string avatarPath: ""
  property int statsCpu: -1
  property int statsMem: -1
  property int statsDisk: -1
  property int statsGpu: -1
  property real statsMemUsed: 0
  property real statsMemTotal: 0
  property bool brightnessAvailable: false
  property real brightness: -1
  property real brightnessTarget: -1
  property real brightnessTargetUntil: 0
  property real brightnessQueued: -1
  property var themeRoles: ({})
  property bool themeGenerating: false
  property bool themeAppsThemed: false
  property bool themeDarkMode: true
  property string themeScheme: "dynamic"
  property string themeFlavour: "default"
  property string themeVariant: "tonalspot"
  property string themeSchemeWall: ""
  property string themeCoverPath: ""
  property real themeCoverRatio: 1.0
  property bool transparent: false
  property real transparencyAmount: 0.15
  property real blurRadius: 16
  property real cornerRadius: 16
  property bool rgbEnabled: false
  property bool rgbAvailable: false
  property bool locked: false
  property bool clockOpen: false
  property string clockScreen: ""
  property int clockTab: 0
  property bool controlOpen: false
  property string controlScreen: ""
  property int controlSliderDrags: 0
  property bool settingsOpen: false
  property string settingsScreen: ""
  property int settingsStartTab: 0
  property bool settingsEnterFromRight: false
  property bool powerOpen: false
  property bool powerClosePending: false
  property bool overviewOpen: false
  property bool settingsReady: false
  property bool settingsInvalid: false
  property int settingsRevision: 0
  property var settingsData: ({})
  property bool idleEnabled: true
  property int idleLockTimeout: 300
  property int idleScreenOffDelay: 300
  property int idleLockedScreenOffDelay: 60
  property int idleSuspendTimeout: 900
  property int idleLockDef: 300
  property int idleScreenOffDef: 300
  property int idleLockedScreenOffDef: 60
  property int idleSuspendDef: 900
  property real idleDimRatio: 0.3
  property bool idleDimmed: false
  property bool idleScreenIsOff: false
  property bool idleWakeHeld: false
  property bool idleGameMode: false
  property bool idleFullscreenActive: false
  property bool idleStayAwake: false
  property int idleLockRequest: 0
  readonly property bool idleWakeGuard: root.idleScreenIsOff || root.idleWakeHeld
  readonly property bool idleGaming: root.idleGameMode || root.idleFullscreenActive
  property string netKind: "off"
  property int netSig: 0
  property bool netWifiEnabled: false
  property bool netWifiPresent: false
  property var netNetworks: []
  property bool netScanning: false
  property string netConnecting: ""
  property string netLastError: ""
  property bool netExpanded: false
  property string netActiveSsid: ""
  property var netKnownSsids: []
  property string netFailedSsid: ""
  property var netEthDevices: []
  property var netEthPending: ({})
  property string netWifiPending: ""
  readonly property bool netWifiToggleChecked: root.netWifiPending !== "" ? root.netWifiPending === "on" : root.netWifiEnabled
  readonly property bool netOnline: root.netKind === "eth" || root.netKind === "wifi"
  readonly property string netIcon: {
    if (root.netKind === "eth")
      return "network-wired"
    if (root.netKind === "wifi")
      return root.netSigIcon(root.netSig)
    return "wifi-off"
  }
  property var appsEntries: []
  property var appsBrowsers: []
  property var appsFileManagers: []
  property var appsMailClients: []
  property var appsTerminals: []
  property string appsBrowserId: ""
  property string appsFilesId: ""
  property string appsMailId: ""
  property string appsTermChoice: ""
  property var appsTerminalCmd: []
  property bool appsHasTerminalChoice: false
  property var appsMimeDefaults: ({})
  property bool niriAvailable: false
  property var niriWorkspaces: []
  property var niriWindows: []
  property var niriFocusedWindow: null
  property var niriKeyboardLayouts: ({ names: [], current_idx: 0 })
  property string perfMode: "balanced"
  property bool perfHasPerformance: false
  property bool perfDegraded: false
  readonly property string perfModeName: root.perfMode === "performance" ? "Performance" : (root.perfMode === "power-saver" ? "Power Saver" : "Balanced")
  property string iconThemeDefault: "sharkshell-material"
  property var iconThemeThemes: []
  property string iconThemeCurrent: "sharkshell-material"
  property string visualizerMode: "bars"
  property int visualizerBars: 48
  property int visualizerWidth: 140
  property int visualizerThickness: 1
  property int visualizerFps: 15
  property int visualizerEffectiveFps: 15
  property int visualizerRenderFps: 15
  property real visualizerWaveSmoothing: 0.5
  property bool visualizerTopbar: false
  property bool visualizerFollowMusic: false
  property bool visualizerSharkvisAvailable: false
  property bool visualizerCavaAvailable: false
  readonly property bool visualizerAvailable: root.visualizerSharkvisAvailable || root.visualizerCavaAvailable
  readonly property string visualizerCacheHome: Quickshell.env("XDG_CACHE_HOME") || (Quickshell.env("HOME") + "/.cache")
  readonly property string visualizerCacheDir: root.visualizerCacheHome + "/sharkshell"
  readonly property string visualizerLocalSharkvis: "/mnt/ssd/My-Files/Projects/linux stuff/sharkvis/target/release/sharkvis"
  property int audioVol: -1
  property bool audioMuted: false
  property int audioMicVol: -1
  property bool audioMicMuted: false
  property var audioStreams: []
  property int audioVolTarget: -1
  property real audioVolTargetUntil: 0
  property int audioVolQueued: -1
  property bool audioMutedPending: false
  property bool audioMutedTarget: false
  property real audioMutedTargetUntil: 0
  property int audioMicVolTarget: -1
  property real audioMicVolTargetUntil: 0
  property int audioMicVolQueued: -1
  property bool audioMicMutedPending: false
  property bool audioMicMutedTarget: false
  property real audioMicMutedTargetUntil: 0
  property var audioStreamLevelTargets: ({})
  property var audioStreamVolQueued: ({})
  property double audioVolSeq: 0
  property double audioVolQueuedSeq: 0
  property double audioMutedSeq: 0
  property double audioMicVolSeq: 0
  property double audioMicVolQueuedSeq: 0
  property double audioMicMutedSeq: 0
  property double audioSeqClock: 0
  property double audioSeqLast: 0
  property real audioLastSound: 0
  readonly property bool audioHasStreams: root.audioStreams.length > 0
  readonly property string audioIcon: root.audioMuted
    ? "audio-volume-muted"
    : (root.audioVol <= 30 ? "audio-volume-low" : (root.audioVol < 65 ? "audio-volume-medium" : "audio-volume-high"))
  readonly property string audioMicIcon: root.audioMicMuted ? "mic-muted" : "mic"
  property var mediaPlayers: []
  property int mediaIndex: 0
  property string mediaSelectedKey: ""
  property var mediaCurrent: null
  property string mediaSentArt: ""
  readonly property bool mediaPlaying: !!(root.mediaCurrent && root.mediaCurrent.isPlaying)
  readonly property real mediaPosition: root.mediaCurrent && root.mediaCurrent.positionSupported ? Number(root.mediaCurrent.position || 0) : 0
  readonly property real mediaLength: root.mediaCurrent && root.mediaCurrent.lengthSupported ? Number(root.mediaCurrent.length || 0) : 0
  readonly property int mediaPlayerCount: root.mediaPlayers.length
  property bool notifDnd: false
  property int notifRevision: 0
  property int notifMeaningfulCount: 0
  property alias notifCenterModel: notifCenterList
  property alias notifPopupModel: notifPopupList

  readonly property color themeBg: root.themeColor("background", "#111111")
  readonly property color themeBgAlt: root.themeColor("surface_container", "#111111")
  readonly property color themeFg: root.themeColor("on_surface", "#ffffff")
  readonly property color themeOutline: root.themeColor("primary", "#ffffff")
  readonly property color themeBorder: root.themeColor("outline_variant", "#444444")
  readonly property color themeBorderStrong: root.themeColor("outline", "#888888")
  readonly property color themeMuted: root.themeColor("on_surface_variant", "#888888")
  readonly property color themeMuted2: root.themeColor("outline", "#888888")

  signal statsUpdated()
  signal settingsReloaded()
  signal settingsChanged(string section, string key)
  signal niriEvent(var event)

  function validColor(value) {
    const s = String(value || "").trim().replace(/^#/, "")
    return /^([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/.test(s)
  }

  function themeRole(name, fallback) {
    if (root.themeRoles[name] && root.validColor(root.themeRoles[name]))
      return String(root.themeRoles[name])
    const parts = String(name).split("_")
    let camel = parts[0]
    for (let i = 1; i < parts.length; i++)
      camel += parts[i].charAt(0).toUpperCase() + parts[i].slice(1)
    if (root.themeRoles[camel] && root.validColor(root.themeRoles[camel]))
      return String(root.themeRoles[camel])
    const snake = String(name).replace(/([A-Z])/g, function(m) { return "_" + m.toLowerCase() })
    if (root.themeRoles[snake] && root.validColor(root.themeRoles[snake]))
      return String(root.themeRoles[snake])
    return root.validColor(root.themeRoles[name]) ? String(root.themeRoles[name]) : fallback
  }

  function themeColor(name, fallback) {
    return root.themeRole(name, fallback)
  }

  function screenKey(s) {
    if (!s)
      return ""
    if (typeof s === "string")
      return s
    if (s.screen !== undefined)
      return root.screenKey(s.screen)
    return s.name !== undefined ? String(s.name) : ""
  }

  function setLocked(v) {
    root.locked = !!v
    root.send({ op: "ui.lock", locked: !!v })
  }

  function setIdleStayAwake(v) {
    root.idleStayAwake = !!v
    root.send({ op: "idle.setStayAwake", value: !!v })
  }

  function toggleIdleStayAwake() {
    root.setIdleStayAwake(!root.idleStayAwake)
  }

  function setIdleEnabled(v) {
    root.idleEnabled = !!v
    root.send({
      op: "idle.sync",
      enabled: root.idleEnabled,
      stay_awake: root.idleStayAwake,
      fullscreen_active: root.idleFullscreenActive,
      locked: root.locked
    })
  }

  function setIdleFullscreenActive(v) {
    root.idleFullscreenActive = !!v
    root.send({
      op: "idle.sync",
      enabled: root.idleEnabled,
      stay_awake: root.idleStayAwake,
      fullscreen_active: root.idleFullscreenActive,
      locked: root.locked
    })
  }

  function setIdleLockTimeout(v) {
    const n = Math.round(Number(v))
    if (isNaN(n))
      return
    root.idleLockTimeout = Math.min(1800, Math.max(0, n))
    root.send({ op: "idle.setLockTimeout", value: root.idleLockTimeout })
  }

  function setIdleScreenOffDelay(v) {
    const n = Math.round(Number(v))
    if (isNaN(n))
      return
    root.idleScreenOffDelay = Math.min(1800, Math.max(0, n))
    root.send({ op: "idle.setScreenOffDelay", value: root.idleScreenOffDelay })
  }

  function setIdleLockedScreenOffDelay(v) {
    const n = Math.round(Number(v))
    if (isNaN(n))
      return
    root.idleLockedScreenOffDelay = Math.min(3600, Math.max(-1, n))
    root.send({ op: "idle.setLockedScreenOffDelay", value: root.idleLockedScreenOffDelay })
  }

  function setIdleSuspendTimeout(v) {
    const n = Math.round(Number(v))
    if (isNaN(n))
      return
    root.idleSuspendTimeout = Math.min(3600, Math.max(0, n))
    root.send({ op: "idle.setSuspendTimeout", value: root.idleSuspendTimeout })
  }

  function wake() {
    root.idleWakeHeld = true
    root.send({ op: "idle.wake" })
  }

  function wakeRelease() {
    root.idleWakeHeld = false
    root.send({ op: "idle.wakeRelease" })
  }

  function netSigIcon(s) {
    const names = ["wifi-none", "wifi-weak", "wifi-ok", "wifi-good", "wifi-excellent"]
    let idx = Math.floor(Number(s) / 20)
    idx = Math.min(4, Math.max(0, idx))
    if (s >= 100) idx = 4
    else if (s === 0) idx = 0
    return names[idx]
  }

  function netEthConnected(state) {
    return String(state || "").indexOf("connected") === 0
  }

  function netEthChecked(device) {
    if (root.netEthPending && root.netEthPending[device] !== undefined)
      return root.netEthPending[device]
    for (let i = 0; i < root.netEthDevices.length; i++) {
      const item = root.netEthDevices[i]
      if (item && item.name === device)
        return root.netEthConnected(item.state)
    }
    return false
  }

  function netToggleWifi() {
    const target = root.netWifiToggleChecked ? "off" : "on"
    root.netWifiPending = target
    if (target === "off")
      root.netExpanded = false
    root.send({ op: "net.toggleWifi", on: target === "on" })
  }

  function netSetEthernet(device, on) {
    const pending = Object.assign({}, root.netEthPending || {})
    pending[device] = !!on
    root.netEthPending = pending
    root.send({ op: "net.setEthernet", device: String(device), on: !!on })
  }

  function netScan() {
    if (!root.netWifiPresent || !root.netWifiToggleChecked)
      return
    root.netScanning = true
    root.send({ op: "net.scan" })
  }

  function netForget(ssid) {
    if (root.netKnownSsids.indexOf(ssid) < 0)
      return
    root.send({ op: "net.forget", ssid: String(ssid) })
  }

  function netConnectTo(ssid, password) {
    if (root.netConnecting !== "")
      return
    root.netLastError = ""
    root.netFailedSsid = ""
    root.netConnecting = String(ssid)
    root.send({ op: "net.connect", ssid: String(ssid), password: password || "" })
  }

  onNetExpandedChanged: {
    if (root.netExpanded)
      root.netScan()
  }

  function niriRefreshFocused() {
    let focused = null
    for (let i = 0; i < root.niriWindows.length; i++) {
      const win = root.niriWindows[i]
      if (win && win.is_focused) {
        focused = win
        break
      }
    }
    root.niriFocusedWindow = focused
  }

  function niriReplaceWindow(win) {
    if (!win)
      return
    const list = root.niriWindows.slice()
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
    root.niriWindows = list
    root.niriRefreshFocused()
  }

  function niriRemoveWindow(id) {
    root.niriWindows = root.niriWindows.filter(win => win && win.id !== id)
    root.niriRefreshFocused()
  }

  function niriSetFocus(id) {
    const list = root.niriWindows.slice()
    for (let i = 0; i < list.length; i++) {
      if (list[i])
        list[i] = Object.assign({}, list[i], { is_focused: list[i].id === id })
    }
    root.niriWindows = list
    root.niriRefreshFocused()
  }

  function niriUpdateWorkspace(id, patch) {
    const list = root.niriWorkspaces.slice()
    for (let i = 0; i < list.length; i++) {
      if (list[i] && list[i].id === id) {
        list[i] = Object.assign({}, list[i], patch)
        break
      }
    }
    root.niriWorkspaces = list
  }

  function niriActivateWorkspace(id, focused) {
    let output = ""
    for (let i = 0; i < root.niriWorkspaces.length; i++) {
      if (root.niriWorkspaces[i] && root.niriWorkspaces[i].id === id)
        output = root.niriWorkspaces[i].output
    }
    const list = root.niriWorkspaces.map(workspace => {
      if (!workspace)
        return workspace
      const copy = Object.assign({}, workspace)
      if (focused)
        copy.is_focused = workspace.id === id
      if (workspace.output === output)
        copy.is_active = workspace.id === id
      return copy
    })
    root.niriWorkspaces = list
  }

  function niriApplySnapshot(msg) {
    root.niriAvailable = true
    root.niriWorkspaces = msg.workspaces || []
    root.niriWindows = msg.windows || []
    root.niriKeyboardLayouts = msg.keyboard_layouts || ({ names: [], current_idx: 0 })
    if (msg.overview && msg.overview.is_open !== undefined)
      root.overviewOpen = !!msg.overview.is_open
    root.niriRefreshFocused()
  }

  function niriHandleEvent(event) {
    if (!event)
      return
    root.niriAvailable = true
    if (event.WorkspacesChanged) {
      root.niriWorkspaces = event.WorkspacesChanged.workspaces || []
    } else if (event.WorkspaceActivated) {
      const activated = event.WorkspaceActivated
      root.niriActivateWorkspace(activated.id, !!activated.focused)
    } else if (event.WorkspaceActiveWindowChanged) {
      const changed = event.WorkspaceActiveWindowChanged
      root.niriUpdateWorkspace(changed.workspace_id, { active_window_id: changed.active_window_id })
    } else if (event.WorkspaceUrgencyChanged) {
      const urgency = event.WorkspaceUrgencyChanged
      root.niriUpdateWorkspace(urgency.id, { is_urgent: !!urgency.urgent })
    } else if (event.WindowsChanged) {
      root.niriWindows = event.WindowsChanged.windows || []
      root.niriRefreshFocused()
    } else if (event.WindowOpenedOrChanged) {
      root.niriReplaceWindow(event.WindowOpenedOrChanged.window)
    } else if (event.WindowClosed) {
      root.niriRemoveWindow(event.WindowClosed.id)
    } else if (event.WindowFocusChanged) {
      root.niriSetFocus(event.WindowFocusChanged.id)
    } else if (event.WindowUrgencyChanged) {
      const urgency = event.WindowUrgencyChanged
      const list = root.niriWindows.slice()
      for (let i = 0; i < list.length; i++) {
        if (list[i] && list[i].id === urgency.id)
          list[i] = Object.assign({}, list[i], { is_urgent: !!urgency.urgent })
      }
      root.niriWindows = list
    } else if (event.KeyboardLayoutsChanged) {
      root.niriKeyboardLayouts = event.KeyboardLayoutsChanged.keyboard_layouts || root.niriKeyboardLayouts
    } else if (event.KeyboardLayoutSwitched) {
      root.niriKeyboardLayouts = Object.assign({}, root.niriKeyboardLayouts, { current_idx: event.KeyboardLayoutSwitched.idx })
    } else if (event.OverviewOpenedOrClosed) {
      root.overviewOpen = !!event.OverviewOpenedOrClosed.is_open
    }
    root.niriEvent(event)
  }

  function iconThemeNormalize(value) {
    const name = String(value || "").trim()
    return name === "" ? root.iconThemeDefault : name
  }

  function parseIconThemes(text) {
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
      if (a.id === root.iconThemeDefault)
        return -1
      if (b.id === root.iconThemeDefault)
        return 1
      return a.name.localeCompare(b.name)
    })
    root.iconThemeThemes = list
  }

  function setIconTheme(name) {
    const value = root.iconThemeNormalize(name)
    root.iconThemeCurrent = value
    root.settingsSet("appearance", "iconTheme", value)
    root.send({ op: "theme.setIconTheme", theme: value })
  }

  function cycleIconTheme() {
    if (root.iconThemeThemes.length === 0) {
      root.setIconTheme(root.iconThemeCurrent)
      return
    }
    let idx = -1
    for (let i = 0; i < root.iconThemeThemes.length; i++) {
      if (root.iconThemeThemes[i].id === root.iconThemeCurrent) {
        idx = i
        break
      }
    }
    const next = root.iconThemeThemes[(idx + 1) % root.iconThemeThemes.length]
    if (next)
      root.setIconTheme(next.id)
  }

  function rescanIconThemes() {
    if (!iconThemeScan.running)
      iconThemeScan.running = true
  }

  function perfSetMode(mode) {
    root.send({ op: "perf.set", mode: String(mode) })
  }

  function perfCycle() {
    root.send({ op: "perf.cycle" })
  }

  function visualizerSetTopbar(v) {
    root.visualizerTopbar = !!v
    root.send({ op: "visualizer.setTopbar", value: !!v })
  }

  function visualizerToggleTopbar() {
    root.visualizerSetTopbar(!root.visualizerTopbar)
  }

  function visualizerSetFollowMusic(v) {
    root.visualizerFollowMusic = !!v
    root.send({ op: "visualizer.setFollowMusic", value: !!v })
  }

  function visualizerToggleFollowMusic() {
    root.visualizerSetFollowMusic(!root.visualizerFollowMusic)
  }

  function nextAudioSeq() {
    let seq = Date.now() * 1000 + (root.audioSeqClock % 1000)
    root.audioSeqClock = (root.audioSeqClock + 1) % 1000
    if (seq <= root.audioSeqLast)
      seq = root.audioSeqLast + 1
    root.audioSeqLast = seq
    return seq
  }

  function audioSetVol(v) {
    const pct = Math.max(0, Math.min(100, Math.round(Number(v) || 0)))
    const seq = root.nextAudioSeq()
    root.audioVol = pct
    root.audioVolTarget = pct
    root.audioVolTargetUntil = Date.now() + 5000
    root.audioVolSeq = seq
    root.audioVolQueued = pct
    root.audioVolQueuedSeq = seq
    if (!audioVolSendTimer.running)
      audioVolSendTimer.start()
  }

  function audioToggleMute() {
    const next = !root.audioMuted
    const seq = root.nextAudioSeq()
    root.audioMuted = next
    root.audioMutedPending = true
    root.audioMutedTarget = next
    root.audioMutedTargetUntil = Date.now() + 5000
    root.audioMutedSeq = seq
    root.send({ op: "audio.toggleMute", seq: seq })
  }

  function audioSetMicVol(v) {
    const pct = Math.max(0, Math.min(100, Math.round(Number(v) || 0)))
    const seq = root.nextAudioSeq()
    root.audioMicVol = pct
    root.audioMicVolTarget = pct
    root.audioMicVolTargetUntil = Date.now() + 5000
    root.audioMicVolSeq = seq
    root.audioMicVolQueued = pct
    root.audioMicVolQueuedSeq = seq
    if (!audioMicVolSendTimer.running)
      audioMicVolSendTimer.start()
  }

  function audioToggleMicMute() {
    const next = !root.audioMicMuted
    const seq = root.nextAudioSeq()
    root.audioMicMuted = next
    root.audioMicMutedPending = true
    root.audioMicMutedTarget = next
    root.audioMicMutedTargetUntil = Date.now() + 5000
    root.audioMicMutedSeq = seq
    root.send({ op: "audio.toggleMicMute", seq: seq })
  }

  function audioSetStreamVol(id, v) {
    const pct = Math.max(0, Math.min(100, Math.round(Number(v) || 0)))
    const streamId = Number(id) || 0
    const seq = root.nextAudioSeq()
    const targets = root.audioStreamLevelTargets
    targets[streamId] = { value: pct / 100, until: Date.now() + 5000, seq: seq }
    root.audioStreamLevelTargets = targets
    const queued = root.audioStreamVolQueued
    queued[streamId] = { value: pct, seq: seq }
    root.audioStreamVolQueued = queued
    if (!audioStreamVolSendTimer.running)
      audioStreamVolSendTimer.start()
  }

  function audioToggleStreamMute(id) {
    root.send({ op: "audio.toggleStreamMute", id: Number(id) || 0 })
  }

  function audioSetDefaultSink(id) {
    root.send({ op: "audio.setDefaultSink", id: Number(id) || 0 })
  }

  function audioSetDefaultSource(id) {
    root.send({ op: "audio.setDefaultSource", id: Number(id) || 0 })
  }

  function mediaPlayPause() {
    root.send({ op: "media.playPause" })
  }

  function mediaNext() {
    root.send({ op: "media.next" })
  }

  function mediaPrevious() {
    root.send({ op: "media.previous" })
  }

  function mediaSelect(index) {
    root.send({ op: "media.select", index: Number(index) || 0 })
  }

  function mediaSeek(position) {
    root.send({ op: "media.seek", position: Number(position) || 0 })
  }

  function mediaSyncArt(force) {
    const current = root.mediaCurrent
    const art = root.mediaPlaying && current && current.trackArtUrl ? String(current.trackArtUrl) : ""
    if (!force && art === root.mediaSentArt)
      return
    root.mediaSentArt = art
    root.send({ op: "look.art", art: art })
  }

  function playVolumeSound() {
    const now = Date.now()
    if (now - root.audioLastSound < 150)
      return
    root.audioLastSound = now
    Env.playVolumeSound()
  }

  function visualizerStabilize(prev, next) {
    if (!next || next.length === 0)
      return next
    const s = Math.max(0, Math.min(0.95, root.visualizerWaveSmoothing))
    if (s <= 0)
      return next
    const k = Math.pow(s, 60 / Math.max(1, root.visualizerRenderFps))
    const same = prev && prev.length === next.length
    const out = []
    for (let i = 0; i < next.length; i++) {
      const target = next[i]
      const base = same ? prev[i] : target
      out.push(base + (target - base) * (1 - k))
    }
    return out
  }

  function visualizerCommand(mode, bars) {
    const cfg = root.visualizerCacheDir + "/cava.conf"
    const fps = Math.max(1, root.visualizerRenderFps)
    const sharkvis = "if [ -x \"" + root.visualizerLocalSharkvis + "\" ]; then exec \"" + root.visualizerLocalSharkvis + "\" --raw --raw-mode \"" + mode + "\" --bars " + bars + " --fps " + fps + "; elif command -v sharkvis >/dev/null 2>&1; then exec sharkvis --raw --raw-mode \"" + mode + "\" --bars " + bars + " --fps " + fps + "; fi"
    const cava = "if command -v cava >/dev/null 2>&1; then exec cava -p \"" + cfg + "\"; fi"
    return sharkvis + "; " + cava + "; exit 0"
  }

  function notifUpdateCenterRow(index, row) {
    const fields = ["app", "desktopEntry", "appName", "appIcon", "summary", "body", "urgency", "expireTimeout", "image", "time"]
    for (let i = 0; i < fields.length; i++) {
      const key = fields[i]
      notifCenterList.setProperty(index, key, row[key] !== undefined ? row[key] : "")
    }
  }

  function notifUpdatePopupRow(index, row) {
    const fields = ["app", "desktopEntry", "appName", "appIcon", "summary", "body", "urgency", "expireTimeout", "image", "time"]
    for (let i = 0; i < fields.length; i++) {
      const key = fields[i]
      notifPopupList.setProperty(index, key, row[key] !== undefined ? row[key] : "")
    }
    notifPopupList.setProperty(index, "actions", Array.isArray(row.actions) ? row.actions : [])
    notifPopupList.setProperty(index, "leaving", !!row.leaving)
  }

  function syncNotifModel(model, rows, kind) {
    const ids = []
    for (let i = 0; i < rows.length; i++)
      ids.push(Number(rows[i].notifId))
    for (let i = model.count - 1; i >= 0; i--) {
      const id = Number(model.get(i).notifId)
      if (ids.indexOf(id) < 0)
        model.remove(i)
    }
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i]
      const id = Number(row.notifId)
      let idx = -1
      for (let j = 0; j < model.count; j++) {
        if (Number(model.get(j).notifId) === id) {
          idx = j
          break
        }
      }
      if (idx < 0) {
        model.insert(i, row)
        idx = i
      } else if (idx !== i) {
        model.move(idx, i, 1)
        idx = i
      }
      if (kind === "center")
        root.notifUpdateCenterRow(idx, row)
      else
        root.notifUpdatePopupRow(idx, row)
    }
  }

  function notifSetDnd(value) {
    const next = !!value
    root.notifDnd = next
    root.send({ op: "notif.dnd", value: next })
  }

  function notifToggleDnd() {
    root.notifSetDnd(!root.notifDnd)
  }

  function notifClearAll() {
    root.send({ op: "notif.clear" })
  }

  function notifDismissById(id) {
    root.send({ op: "notif.dismiss", id: Number(id) || 0 })
  }

  function notifHideAllPopups() {
    root.send({ op: "notif.hidePopups" })
  }

  function notifRemovePopup(id) {
    root.send({ op: "notif.removePopup", id: Number(id) || 0 })
  }

  function notifInvokeAction(id, action) {
    root.send({ op: "notif.invokeAction", id: Number(id) || 0, action: String(action) })
  }

  function notifActivate(id) {
    root.send({ op: "notif.activate", id: Number(id) || 0 })
  }

  function notifFocusPopup(id) {
    root.send({ op: "notif.activate", id: Number(id) || 0 })
  }

  function niriApplyFallback(text) {
    const parts = String(text).split("\n@@\n")
    if (parts.length < 4)
      return
    try {
      const workspaces = JSON.parse(parts[0])
      const windows = JSON.parse(parts[1])
      const layouts = JSON.parse(parts[2])
      const overview = JSON.parse(parts[3])
      root.niriAvailable = true
      root.niriWorkspaces = Array.isArray(workspaces) ? workspaces : []
      root.niriWindows = Array.isArray(windows) ? windows : []
      root.niriKeyboardLayouts = layouts && layouts.names ? layouts : ({ names: [], current_idx: 0 })
      if (overview && overview.is_open !== undefined)
        root.overviewOpen = !!overview.is_open
      root.niriRefreshFocused()
    } catch (e) {
    }
  }

  function toggleClock(screen) {
    root.send({ op: "ui.clock.toggle", screen: root.screenKey(screen) })
  }

  function openClock() {
    root.send({ op: "ui.clock.open" })
  }

  function closeClock() {
    root.send({ op: "ui.clock.close" })
  }

  function setClockTab(tab) {
    root.send({ op: "ui.clock.setTab", tab: Number(tab) || 0 })
  }

  function toggleControl(screen) {
    root.send({ op: "ui.control.toggle", screen: root.screenKey(screen) })
  }

  function closeControl() {
    root.send({ op: "ui.control.close" })
  }

  function adjustControlSliderDrags(delta) {
    root.send({ op: "ui.control.sliderDrags", delta: Number(delta) || 0 })
  }

  function toggleSettings(screen) {
    root.send({ op: "ui.settings.toggle", screen: root.screenKey(screen) })
  }

  function openSettingsTab(tab, screen) {
    root.send({ op: "ui.settings.openTab", tab: Number(tab) || 0, screen: root.screenKey(screen) })
  }

  function openSettingsFromClock(screen) {
    root.send({ op: "ui.settings.openFromClock", screen: root.screenKey(screen) })
  }

  function closeSettings() {
    root.send({ op: "ui.settings.close" })
  }

  function togglePower() {
    root.send({ op: "ui.power.toggle" })
  }

  function requestClosePower() {
    root.send({ op: "ui.power.requestClose" })
  }

  function forceClosePower() {
    root.send({ op: "ui.power.forceClose" })
  }

  function isSettingsSection(value) {
    return value !== null && typeof value === "object" && !Array.isArray(value)
  }

  function settingsValue(section, key, fallback) {
    const sectionData = root.settingsData ? root.settingsData[section] : null
    if (root.isSettingsSection(sectionData) && sectionData[key] !== undefined)
      return sectionData[key]
    return fallback
  }

  function settingsSection(name, fallback) {
    const sectionData = root.settingsData ? root.settingsData[name] : null
    return root.isSettingsSection(sectionData) ? sectionData : (fallback || {})
  }

  function settingsSet(section, key, value) {
    root.send({
      op: "settings.store.set",
      section: String(section),
      key: String(key),
      value: value
    })
  }

  function settingsSetValues(section, patch) {
    root.send({
      op: "settings.store.setValues",
      section: String(section),
      patch: patch
    })
  }

  function settingsReload() {
    root.send({ op: "settings.store.reload" })
  }

  function setAvatar(p) {
    root.send({ op: "avatar.set", path: String(p) })
  }

  function clearAvatar() {
    root.send({ op: "avatar.clear" })
  }

  function setBrightness(v) {
    const n = Math.max(0, Math.min(1, Number(v) || 0))
    root.brightness = n
    root.brightnessTarget = n
    root.brightnessTargetUntil = Date.now() + 5000
    root.brightnessQueued = n
    if (!brightnessSendTimer.running)
      brightnessSendTimer.start()
  }

  function applyBrightness(value) {
    const n = Number(value)
    if (n < 0) {
      root.brightnessTarget = -1
      root.brightness = -1
      return
    }
    if (root.brightnessTarget >= 0) {
      if (Math.abs(n - root.brightnessTarget) <= 0.02) {
        root.brightnessTarget = -1
        root.brightness = n
      } else if (Date.now() < root.brightnessTargetUntil) {
        return
      } else {
        root.brightnessTarget = -1
        root.brightness = n
      }
      return
    }
    root.brightness = n
  }

  function applyAudioVol(value, seq) {
    const n = Number(value)
    if (root.audioVolTarget >= 0) {
      if (typeof seq === "number") {
        if (seq >= root.audioVolSeq) {
          root.audioVolTarget = -1
          root.audioVol = n
        } else if (Date.now() < root.audioVolTargetUntil) {
          return
        } else {
          root.audioVolTarget = -1
          root.audioVol = n
        }
        return
      }
      if (Math.abs(n - root.audioVolTarget) <= 0.5) {
        root.audioVolTarget = -1
        root.audioVol = n
      } else if (Date.now() < root.audioVolTargetUntil) {
        return
      } else {
        root.audioVolTarget = -1
        root.audioVol = n
      }
      return
    }
    root.audioVol = n
  }

  function applyAudioMuted(value, seq) {
    const v = !!value
    if (root.audioMutedPending) {
      if (typeof seq === "number") {
        if (seq >= root.audioMutedSeq) {
          root.audioMutedPending = false
          root.audioMuted = v
        } else if (Date.now() < root.audioMutedTargetUntil) {
          return
        } else {
          root.audioMutedPending = false
          root.audioMuted = v
        }
        return
      }
      if (v === root.audioMutedTarget) {
        root.audioMutedPending = false
        root.audioMuted = v
      } else if (Date.now() < root.audioMutedTargetUntil) {
        return
      } else {
        root.audioMutedPending = false
        root.audioMuted = v
      }
      return
    }
    root.audioMuted = v
  }

  function applyAudioMicVol(value, seq) {
    const n = Number(value)
    if (root.audioMicVolTarget >= 0) {
      if (typeof seq === "number") {
        if (seq >= root.audioMicVolSeq) {
          root.audioMicVolTarget = -1
          root.audioMicVol = n
        } else if (Date.now() < root.audioMicVolTargetUntil) {
          return
        } else {
          root.audioMicVolTarget = -1
          root.audioMicVol = n
        }
        return
      }
      if (Math.abs(n - root.audioMicVolTarget) <= 0.5) {
        root.audioMicVolTarget = -1
        root.audioMicVol = n
      } else if (Date.now() < root.audioMicVolTargetUntil) {
        return
      } else {
        root.audioMicVolTarget = -1
        root.audioMicVol = n
      }
      return
    }
    root.audioMicVol = n
  }

  function applyAudioMicMuted(value, seq) {
    const v = !!value
    if (root.audioMicMutedPending) {
      if (typeof seq === "number") {
        if (seq >= root.audioMicMutedSeq) {
          root.audioMicMutedPending = false
          root.audioMicMuted = v
        } else if (Date.now() < root.audioMicMutedTargetUntil) {
          return
        } else {
          root.audioMicMutedPending = false
          root.audioMicMuted = v
        }
        return
      }
      if (v === root.audioMicMutedTarget) {
        root.audioMicMutedPending = false
        root.audioMicMuted = v
      } else if (Date.now() < root.audioMicMutedTargetUntil) {
        return
      } else {
        root.audioMicMutedPending = false
        root.audioMicMuted = v
      }
      return
    }
    root.audioMicMuted = v
  }

  function applyAudioStreams(list, seqs) {
    const now = Date.now()
    const targets = root.audioStreamLevelTargets
    const out = list.map(s => {
      const id = Number(s.id) || 0
      const target = targets[id]
      if (!target)
        return s
      const level = Number(s.level)
      if (seqs && typeof seqs === "object") {
        const echoed = Number(seqs[id])
        if (!isNaN(echoed) && echoed >= target.seq) {
          delete targets[id]
          return s
        }
        if (now < target.until) {
          const old = root.audioStreams.find(item => Number(item.id) === id)
          if (old)
            return Object.assign({}, s, { level: old.level })
          return s
        }
        delete targets[id]
        return s
      }
      if (Math.abs(level - target.value) <= 0.005) {
        delete targets[id]
        return s
      }
      if (now < target.until) {
        const old = root.audioStreams.find(item => Number(item.id) === id)
        if (old)
          return Object.assign({}, s, { level: old.level })
        return s
      }
      delete targets[id]
      return s
    })
    const keys = Object.keys(targets)
    for (let i = 0; i < keys.length; i++) {
      if (now >= targets[keys[i]].until)
        delete targets[keys[i]]
    }
    root.audioStreamLevelTargets = targets
    root.audioStreams = out
  }

  function setStaticRgbEnabled(v) {
    root.send({ op: "rgb.setEnabled", enabled: !!v })
  }

  function setBlurRadius(v) {
    root.send({ op: "blur.set", value: v })
  }

  function resetBlurRadius() {
    root.send({ op: "blur.reset" })
  }

  function setCornerRadius(v) {
    root.send({ op: "corner.set", value: v })
  }

  function resetCornerRadius() {
    root.send({ op: "corner.reset" })
  }

  function setTransparent(v) {
    root.send({ op: "transparency.set", value: !!v })
  }

  function toggleTransparency() {
    root.send({ op: "transparency.toggle" })
  }

  function setTransparencyAmount(v) {
    root.send({ op: "transparency.setAmount", value: v })
  }

  function resetTransparencyAmount() {
    root.send({ op: "transparency.resetAmount" })
  }

  function setDarkMode(v) {
    root.send({ op: "theme.setDark", dark: !!v })
  }

  function toggleDarkMode() {
    root.setDarkMode(!root.themeDarkMode)
  }

  function regenerateTheme() {
    root.send({ op: "theme.regenerate" })
  }

  function setWallpaper(p) {
    root.send({ op: "wallpaper.set", path: String(p) })
  }

  function setLockWallpaper(p) {
    root.send({ op: "wallpaper.setLock", path: String(p) })
  }

  function setWallpaperPosition(x, y) {
    root.send({ op: "wallpaper.setPosition", x: x, y: y })
  }

  function setLockWallpaperPosition(x, y) {
    root.send({ op: "wallpaper.setLockPosition", x: x, y: y })
  }

  function resetWallpaperPosition() {
    root.send({ op: "wallpaper.resetPosition" })
  }

  function resetLockWallpaperPosition() {
    root.send({ op: "wallpaper.resetLockPosition" })
  }

  function setWallpaperPauseMode(mode) {
    root.send({ op: "wallpaper.setPauseMode", mode: String(mode) })
  }

  Connections {
    target: root
    function onLockedChanged() {
      root.send({ op: "idle.locked", locked: root.locked })
    }
  }

  Connections {
    target: root
    function onConnectedChanged() {
      if (root.connected)
        root.mediaSyncArt(true)
    }
  }

  Connections {
    target: root
    function onMessage(msg) {
      if (!msg)
        return
      if (msg.type === "settings_changed") {
        root.settingsChanged(String(msg.section || ""), String(msg.key || ""))
        return
      }
      if (msg.type === "settings_state") {
        if (msg.ready !== undefined)
          root.settingsReady = !!msg.ready
        if (msg.invalid !== undefined)
          root.settingsInvalid = !!msg.invalid
        if (msg.revision !== undefined)
          root.settingsRevision = Number(msg.revision) || 0
        if (msg.data && typeof msg.data === "object")
          root.settingsData = msg.data
        root.iconThemeCurrent = root.iconThemeNormalize(root.settingsValue("appearance", "iconTheme", root.iconThemeDefault))
        root.settingsReloaded()
        return
      }
      if (msg.type === "notifications") {
        if (msg.dnd !== undefined)
          root.notifDnd = !!msg.dnd
        if (msg.meaningful_count !== undefined)
          root.notifMeaningfulCount = Number(msg.meaningful_count) || 0
        root.syncNotifModel(notifCenterList, Array.isArray(msg.notifications) ? msg.notifications : [], "center")
        root.syncNotifModel(notifPopupList, Array.isArray(msg.popups) ? msg.popups : [], "popup")
        if (msg.revision !== undefined)
          root.notifRevision = Number(msg.revision) || 0
        else
          root.notifRevision = root.notifRevision + 1
        return
      }
      if (msg.type === "media") {
        root.mediaPlayers = Array.isArray(msg.players) ? msg.players : []
        root.mediaIndex = Number(msg.index) || 0
        root.mediaSelectedKey = String(msg.selected_key || "")
        root.mediaCurrent = msg.current && typeof msg.current === "object" ? msg.current : null
        root.mediaSyncArt()
        return
      }
      if (msg.type === "audio") {
        if (msg.vol !== undefined)
          root.applyAudioVol(msg.vol, msg.vol_seq)
        if (msg.muted !== undefined)
          root.applyAudioMuted(msg.muted, msg.muted_seq)
        if (msg.mic_vol !== undefined)
          root.applyAudioMicVol(msg.mic_vol, msg.mic_vol_seq)
        if (msg.mic_muted !== undefined)
          root.applyAudioMicMuted(msg.mic_muted, msg.mic_muted_seq)
        if (msg.streams !== undefined)
          root.applyAudioStreams(Array.isArray(msg.streams) ? msg.streams : [], msg.stream_seqs)
        return
      }
      if (msg.type === "visualizer") {
        if (msg.mode !== undefined)
          root.visualizerMode = String(msg.mode || "bars")
        if (msg.bars !== undefined)
          root.visualizerBars = Number(msg.bars) || 48
        if (msg.width !== undefined)
          root.visualizerWidth = Number(msg.width) || 140
        if (msg.thickness !== undefined)
          root.visualizerThickness = Number(msg.thickness) || 1
        if (msg.fps !== undefined)
          root.visualizerFps = Number(msg.fps) || 15
        if (msg.effective_fps !== undefined)
          root.visualizerEffectiveFps = Number(msg.effective_fps) || 1
        if (msg.render_fps !== undefined)
          root.visualizerRenderFps = Number(msg.render_fps) || 1
        if (msg.wave_smoothing !== undefined)
          root.visualizerWaveSmoothing = Number(msg.wave_smoothing)
        if (msg.topbar !== undefined)
          root.visualizerTopbar = !!msg.topbar
        if (msg.follow_music !== undefined)
          root.visualizerFollowMusic = !!msg.follow_music
        if (msg.sharkvis_available !== undefined)
          root.visualizerSharkvisAvailable = !!msg.sharkvis_available
        if (msg.cava_available !== undefined)
          root.visualizerCavaAvailable = !!msg.cava_available
        return
      }
      if (msg.type === "perf") {
        if (msg.mode !== undefined)
          root.perfMode = String(msg.mode || "balanced")
        if (msg.has_performance !== undefined)
          root.perfHasPerformance = !!msg.has_performance
        if (msg.degraded !== undefined)
          root.perfDegraded = !!msg.degraded
        return
      }
      if (msg.type === "apps") {
        root.appsEntries = Array.isArray(msg.entries) ? msg.entries : []
        root.appsBrowsers = Array.isArray(msg.browsers) ? msg.browsers : []
        root.appsFileManagers = Array.isArray(msg.fileManagers) ? msg.fileManagers : []
        root.appsMailClients = Array.isArray(msg.mailClients) ? msg.mailClients : []
        root.appsTerminals = Array.isArray(msg.terminals) ? msg.terminals : []
        root.appsBrowserId = msg.browserId || ""
        root.appsFilesId = msg.filesId || ""
        root.appsMailId = msg.mailId || ""
        root.appsTermChoice = msg.termChoice || ""
        root.appsTerminalCmd = Array.isArray(msg.terminalCmd) ? msg.terminalCmd : []
        root.appsHasTerminalChoice = !!msg.hasTerminalChoice && root.appsTerminalCmd.length > 0
        root.appsMimeDefaults = msg.mimeDefaults && typeof msg.mimeDefaults === "object" ? msg.mimeDefaults : ({})
        return
      }
      if (msg.type === "snapshot") {
        root.niriApplySnapshot(msg)
        return
      }
      if (msg.type === "niri_status") {
        root.niriAvailable = !!msg.connected
        if (!root.niriAvailable) {
          root.niriWorkspaces = []
          root.niriWindows = []
          root.niriFocusedWindow = null
          root.overviewOpen = false
        }
        return
      }
      if (msg.type === "niri") {
        root.niriHandleEvent(msg.event)
        return
      }
      if (msg.type === "net") {
        root.netKind = msg.kind || "off"
        root.netSig = Number(msg.sig) || 0
        root.netActiveSsid = msg.active_ssid || msg.ssid || ""
        root.netWifiEnabled = msg.radio === "enabled"
        root.netWifiPresent = !!msg.wifi_present
        root.netEthDevices = Array.isArray(msg.eth) ? msg.eth : []
        root.netNetworks = Array.isArray(msg.networks) ? msg.networks : []
        root.netKnownSsids = Array.isArray(msg.known_ssids) ? msg.known_ssids : []
        root.netScanning = !!msg.scanning
        root.netConnecting = msg.connecting || ""
        const err = msg.last_error || ""
        if (err !== "" && err !== root.netLastError)
          netErrTimer.restart()
        root.netLastError = err
        root.netFailedSsid = msg.failed_ssid || ""
        root.netWifiPending = msg.wifi_pending || ""
        const pending = msg.eth_pending
        root.netEthPending = pending && typeof pending === "object" ? Object.assign({}, pending) : ({})
        if (!root.netWifiPresent && root.netEthDevices.length === 0)
          root.netExpanded = false
        return
      }
      if (msg.type === "idle") {
        if (msg.enabled !== undefined)
          root.idleEnabled = !!msg.enabled
        if (msg.lock_timeout !== undefined)
          root.idleLockTimeout = Number(msg.lock_timeout) || 0
        if (msg.screen_off_delay !== undefined)
          root.idleScreenOffDelay = Number(msg.screen_off_delay) || 0
        if (msg.locked_screen_off_delay !== undefined)
          root.idleLockedScreenOffDelay = Number(msg.locked_screen_off_delay) || 0
        if (msg.suspend_timeout !== undefined)
          root.idleSuspendTimeout = Number(msg.suspend_timeout) || 0
        if (msg.lock_def !== undefined)
          root.idleLockDef = Number(msg.lock_def) || 0
        if (msg.screen_off_def !== undefined)
          root.idleScreenOffDef = Number(msg.screen_off_def) || 0
        if (msg.locked_screen_off_def !== undefined)
          root.idleLockedScreenOffDef = Number(msg.locked_screen_off_def) || 0
        if (msg.suspend_def !== undefined)
          root.idleSuspendDef = Number(msg.suspend_def) || 0
        if (msg.dim_ratio !== undefined)
          root.idleDimRatio = Number(msg.dim_ratio)
        if (msg.stay_awake !== undefined)
          root.idleStayAwake = !!msg.stay_awake
        if (msg.wake_held !== undefined)
          root.idleWakeHeld = !!msg.wake_held
        if (msg.fullscreen_active !== undefined)
          root.idleFullscreenActive = !!msg.fullscreen_active
        if (msg.dimmed !== undefined)
          root.idleDimmed = !!msg.dimmed
        if (msg.screen_is_off !== undefined)
          root.idleScreenIsOff = !!msg.screen_is_off
        if (msg.game_mode !== undefined)
          root.idleGameMode = !!msg.game_mode
        if (msg.lock_request !== undefined && Number(msg.lock_request) > root.idleLockRequest) {
          root.idleLockRequest = Number(msg.lock_request) || 0
          if (!root.locked)
            root.setLocked(true)
        }
        return
      }
      if (msg.type === "ui_state") {
        if (msg.locked !== undefined)
          root.locked = !!msg.locked
        if (msg.clock_open !== undefined)
          root.clockOpen = !!msg.clock_open
        if (msg.clock_screen !== undefined)
          root.clockScreen = String(msg.clock_screen)
        if (msg.clock_tab !== undefined)
          root.clockTab = Number(msg.clock_tab) || 0
        if (msg.control_open !== undefined)
          root.controlOpen = !!msg.control_open
        if (msg.control_screen !== undefined)
          root.controlScreen = String(msg.control_screen)
        if (msg.control_slider_drags !== undefined)
          root.controlSliderDrags = Number(msg.control_slider_drags) || 0
        if (msg.settings_open !== undefined)
          root.settingsOpen = !!msg.settings_open
        if (msg.settings_screen !== undefined)
          root.settingsScreen = String(msg.settings_screen)
        if (msg.settings_start_tab !== undefined)
          root.settingsStartTab = Number(msg.settings_start_tab) || 0
        if (msg.settings_enter_from_right !== undefined)
          root.settingsEnterFromRight = !!msg.settings_enter_from_right
        if (msg.power_open !== undefined)
          root.powerOpen = !!msg.power_open
        if (msg.power_close_pending !== undefined)
          root.powerClosePending = !!msg.power_close_pending
        if (msg.overview_open !== undefined)
          root.overviewOpen = !!msg.overview_open
        return
      }
      if (msg.type === "wallpaper_state") {
        if (msg.path !== undefined)
          root.wallpaperPath = String(msg.path)
        if (msg.lock_path !== undefined)
          root.lockWallpaperPath = String(msg.lock_path)
        if (msg.pos_x !== undefined)
          root.wallpaperPositionX = Number(msg.pos_x)
        if (msg.pos_y !== undefined)
          root.wallpaperPositionY = Number(msg.pos_y)
        if (msg.lock_pos_x !== undefined)
          root.lockWallpaperPositionX = Number(msg.lock_pos_x)
        if (msg.lock_pos_y !== undefined)
          root.lockWallpaperPositionY = Number(msg.lock_pos_y)
        if (msg.pause_mode !== undefined)
          root.wallpaperPauseMode = String(msg.pause_mode)
        return
      }
      if (msg.type === "avatar") {
        if (msg.path !== undefined)
          root.avatarPath = String(msg.path)
        return
      }
      if (msg.type === "theme") {
        if (msg.iconTheme !== undefined)
          root.iconThemeCurrent = root.iconThemeNormalize(msg.iconTheme)
        if (msg.roles && typeof msg.roles === "object")
          root.themeRoles = msg.roles
        if (msg.darkMode !== undefined)
          root.themeDarkMode = !!msg.darkMode
        if (msg.generating !== undefined)
          root.themeGenerating = !!msg.generating
        if (msg.appsThemed !== undefined)
          root.themeAppsThemed = !!msg.appsThemed
        if (msg.scheme !== undefined)
          root.themeScheme = String(msg.scheme)
        if (msg.flavour !== undefined)
          root.themeFlavour = String(msg.flavour)
        if (msg.variant !== undefined)
          root.themeVariant = String(msg.variant)
        if (msg.schemeWall !== undefined)
          root.themeSchemeWall = String(msg.schemeWall)
        if (msg.coverPath !== undefined)
          root.themeCoverPath = String(msg.coverPath)
        if (msg.coverRatio !== undefined)
          root.themeCoverRatio = Number(msg.coverRatio) > 0 ? Number(msg.coverRatio) : 1.0
        return
      }
      if (msg.type === "transparency") {
        if (msg.transparent !== undefined)
          root.transparent = !!msg.transparent
        if (msg.amount !== undefined)
          root.transparencyAmount = Math.min(0.5, Math.max(0, Number(msg.amount) || 0))
        return
      }
      if (msg.type === "blur") {
        if (msg.radius !== undefined)
          root.blurRadius = Math.min(32, Math.max(0, Number(msg.radius) || 0))
        return
      }
      if (msg.type === "corner") {
        if (msg.radius !== undefined)
          root.cornerRadius = Math.min(32, Math.max(0, Number(msg.radius) || 0))
        return
      }
      if (msg.type === "rgb") {
        if (msg.enabled !== undefined)
          root.rgbEnabled = !!msg.enabled
        if (msg.available !== undefined)
          root.rgbAvailable = !!msg.available
        return
      }
      if (msg.type === "stats") {
        root.statsCpu = typeof msg.cpu === "number" ? msg.cpu : -1
        root.statsMem = typeof msg.mem === "number" ? msg.mem : -1
        root.statsDisk = typeof msg.disk === "number" ? msg.disk : -1
        root.statsGpu = typeof msg.gpu === "number" ? msg.gpu : -1
        root.statsMemUsed = msg.mem_used || 0
        root.statsMemTotal = msg.mem_total || 0
        root.brightnessAvailable = !!msg.backlight_available
        root.applyBrightness(typeof msg.backlight_bright === "number" ? msg.backlight_bright : -1)
        root.statsUpdated()
      }
    }
  }

  function guarded(cmd) {
    return root.guardAvailable ? ["sharkshelld", "spawn", "--"].concat(cmd) : cmd
  }

  function send(data) {
    const line = JSON.stringify(data) + "\n"
    if (!socket.connected) {
      const q = root.pending.slice()
      q.push(line)
      if (q.length > 128)
        q.shift()
      root.pending = q
      return
    }
    socket.write(line)
    socket.flush()
  }

  function flushPending() {
    if (!socket.connected || root.pending.length === 0)
      return
    const q = root.pending
    root.pending = []
    for (let i = 0; i < q.length; i++)
      socket.write(q[i])
    socket.flush()
  }

  signal message(var data)

  Process {
    running: Quickshell.env("SHARKSHELL_DAEMON") !== "1"
    command: ["sh", "-c", "command -v sharkshelld >/dev/null 2>&1"]
    onExited: exitCode => root.daemonAvailable = exitCode === 0
  }

  Socket {
    id: socket
    path: root.socketPath
    connected: false
    parser: SplitParser {
      onRead: line => {
        if (!line || line.length < 2)
          return
        try {
          root.message(JSON.parse(line))
        } catch (e) {
        }
      }
    }
    onConnectionStateChanged: {
      if (socket.connected)
        root.flushPending()
    }
  }

  ListModel { id: notifCenterList }
  ListModel { id: notifPopupList }

  Timer {
    id: audioVolSendTimer
    interval: 30
    repeat: false
    onTriggered: {
      if (root.audioVolQueued < 0)
        return
      const pct = root.audioVolQueued
      const seq = root.audioVolQueuedSeq
      root.audioVolQueued = -1
      root.send({ op: "audio.setVol", value: pct, seq: seq })
    }
  }

  Timer {
    id: audioMicVolSendTimer
    interval: 30
    repeat: false
    onTriggered: {
      if (root.audioMicVolQueued < 0)
        return
      const pct = root.audioMicVolQueued
      const seq = root.audioMicVolQueuedSeq
      root.audioMicVolQueued = -1
      root.send({ op: "audio.setMicVol", value: pct, seq: seq })
    }
  }

  Timer {
    id: audioStreamVolSendTimer
    interval: 30
    repeat: false
    onTriggered: {
      const queued = root.audioStreamVolQueued
      const keys = Object.keys(queued)
      for (let i = 0; i < keys.length; i++) {
        const key = keys[i]
        const item = queued[key]
        delete queued[key]
        root.send({ op: "audio.setStreamVol", id: Number(key), value: item.value, seq: item.seq })
      }
      root.audioStreamVolQueued = queued
    }
  }

  Timer {
    id: brightnessSendTimer
    interval: 30
    repeat: false
    onTriggered: {
      if (root.brightnessQueued < 0)
        return
      const value = root.brightnessQueued
      root.brightnessQueued = -1
      root.send({ op: "brightness.set", value: value })
    }
  }

  Timer {
    id: netErrTimer
    interval: 3000
    onTriggered: root.netLastError = ""
  }

  Process {
    id: niriFallback
    running: false
    command: ["sh", "-c",
      "niri msg -j workspaces 2>/dev/null; printf '\\n@@\\n'; niri msg -j windows 2>/dev/null; printf '\\n@@\\n'; niri msg -j keyboard-layouts 2>/dev/null; printf '\\n@@\\n'; niri msg -j overview-state 2>/dev/null"]
    stdout: StdioCollector {
      onStreamFinished: root.niriApplyFallback(text())
    }
  }

  Timer {
    interval: 3000
    repeat: true
    running: !root.connected
    onTriggered: if (!niriFallback.running) niriFallback.running = true
  }

  Process {
    id: iconThemeScan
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
      onStreamFinished: root.parseIconThemes(text())
    }
  }

  Component.onCompleted: {
    socket.connected = true
    root.send({ op: "apps.refresh" })
    root.mediaSyncArt(true)
    root.iconThemeCurrent = root.iconThemeNormalize(root.settingsValue("appearance", "iconTheme", root.iconThemeDefault))
  }

  Timer {
    interval: 100
    repeat: true
    running: !socket.connected
    onTriggered: socket.connected = true
  }
}
