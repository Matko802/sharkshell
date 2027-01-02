pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services

Scope {
  id: root

  property string mode: "bars"
  property int bars: 48
  property int thickness: 1
  property int fps: 15
  property int maxFps: 60
  property int maxRenderFps: 30
  readonly property int effectiveFps: Math.min(Math.max(1, root.fps), root.maxFps)
  readonly property int renderFps: Math.min(root.effectiveFps, root.maxRenderFps)
  property int visWidth: 140
  property double waveSmoothing: 0.5
  property bool topbar: false
  property bool followMusic: false
  property bool sharkvisAvailable: false
  property bool cavaAvailable: false
  property bool builtinAvailable: false
  property bool backendsChecked: false
  property var owners: ({})
  signal frame(var arr)
  readonly property bool visualizerAvailable: root.sharkvisAvailable || root.cavaAvailable
  readonly property var modes: ["bars", "wave", "oscilloscope"]
  readonly property var barOptions: [24, 32, 48, 64]
  readonly property var widthOptions: [80, 100, 120, 140, 160, 180, 200, 240]
  readonly property var thicknessOptions: [1, 2, 3, 4]
  readonly property var fpsOptions: [10, 15, 20, 30, 45, 60]
  readonly property var waveSmoothOptions: [0, 0.25, 0.5, 0.75, 0.9, 0.95]
  readonly property string cacheHome: Quickshell.env("XDG_CACHE_HOME") || (Quickshell.env("HOME") + "/.cache")
  readonly property string cacheDir: root.cacheHome + "/sharkshell"
  readonly property string localSharkvis: "/mnt/ssd/My-Files/Projects/linux stuff/sharkvis/target/release/sharkvis"

  function loadFromSettings() {
    const s = SettingsStore.section("visualizer")
    if (root.modes.indexOf(s.mode) >= 0 && root.mode !== s.mode)
      root.mode = s.mode
    const nextBars = parseInt(s.bars, 10)
    if (!isNaN(nextBars) && root.barOptions.indexOf(nextBars) >= 0 && root.bars !== nextBars)
      root.bars = nextBars
    const nextWidth = parseInt(s.width, 10)
    if (!isNaN(nextWidth) && root.widthOptions.indexOf(nextWidth) >= 0 && root.visWidth !== nextWidth)
      root.visWidth = nextWidth
    const nextThickness = parseInt(s.thickness, 10)
    if (!isNaN(nextThickness) && root.thicknessOptions.indexOf(nextThickness) >= 0 && root.thickness !== nextThickness)
      root.thickness = nextThickness
    const nextFps = parseInt(s.fps, 10)
    if (!isNaN(nextFps)) {
      const clamped = Math.max(1, Math.min(nextFps, root.maxFps))
      if (root.fps !== clamped)
        root.fps = clamped
    }
    const nextSmoothing = parseFloat(s.waveSmoothing)
    if (!isNaN(nextSmoothing) && nextSmoothing >= 0 && nextSmoothing <= 0.95 && root.waveSmoothing !== nextSmoothing)
      root.waveSmoothing = nextSmoothing
    const nextTopbar = !!s.topbar
    if (root.topbar !== nextTopbar)
      root.topbar = nextTopbar
    const nextFollow = !!s.followMusic
    if (root.followMusic !== nextFollow)
      root.followMusic = nextFollow
    if (root.topbar)
      root.checkBackends()
  }

  function persist(key) {
    const name = key === "visWidth" ? "width" : key
    SettingsStore.set("visualizer", name, root[key])
  }

  function cavaConfText() {
    return "[general]\nbars = " + root.bars + "\nframerate = " + root.renderFps + "\n[input]\nmethod = pulse\nsource = auto\n[output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\nascii_max_range = 100\nbar_delimiter = 59\nframe_delimiter = 10\n"
  }

  function cycleMode() {
    var i = root.modes.indexOf(root.mode)
    root.mode = root.modes[(i + 1) % root.modes.length]
    root.persist("mode")
  }
  function cycleBars() {
    var i = root.barOptions.indexOf(root.bars)
    root.bars = root.barOptions[(i + 1) % root.barOptions.length]
    root.persist("bars")
  }
  function cycleWidth() {
    var i = root.widthOptions.indexOf(root.visWidth)
    if (i < 0) {
      root.visWidth = root.widthOptions[3]
      root.persist("visWidth")
      return
    }
    root.visWidth = root.widthOptions[(i + 1) % root.widthOptions.length]
    root.persist("visWidth")
  }
  function widthLabel() {
    return root.visWidth + "px"
  }
  function cycleThickness() {
    var i = root.thicknessOptions.indexOf(root.thickness)
    root.thickness = root.thicknessOptions[(i + 1) % root.thicknessOptions.length]
    root.persist("thickness")
  }
  function cycleFps() {
    var i = root.fpsOptions.indexOf(root.fps)
    if (i < 0) {
      root.fps = root.fpsOptions[1]
      root.persist("fps")
      return
    }
    root.fps = root.fpsOptions[(i + 1) % root.fpsOptions.length]
    root.persist("fps")
  }
  function cycleWaveSmoothing() {
    var i = root.waveSmoothOptions.indexOf(root.waveSmoothing)
    if (i < 0) {
      root.waveSmoothing = root.waveSmoothOptions[2]
      root.persist("waveSmoothing")
      return
    }
    root.waveSmoothing = root.waveSmoothOptions[(i + 1) % root.waveSmoothOptions.length]
    root.persist("waveSmoothing")
  }
  function fpsLabel() {
    return root.fps + " fps"
  }
  function waveSmoothLabel() {
    if (root.waveSmoothing <= 0) return "Off"
    return Math.round(root.waveSmoothing * 100) + "%"
  }
  function stabilize(prev, next) {
    if (!next || next.length === 0) return next
    var s = Math.max(0, Math.min(0.95, root.waveSmoothing))
    if (s <= 0) return next
    var k = Math.pow(s, 60 / root.renderFps)
    var same = prev && prev.length === next.length
    var out = []
    for (var i = 0; i < next.length; i++) {
      var target = next[i]
      var base = same ? prev[i] : target
      out.push(base + (target - base) * (1 - k))
    }
    return out
  }
  function modeLabel() {
    if (root.mode === "wave") return "Wave"
    if (root.mode === "oscilloscope") return "Oscilloscope"
    return "Bars"
  }
  function command(mode, bars) {
    const cfg = root.cacheDir + "/cava.conf"
    const sharkvis = "if [ -x \"" + root.localSharkvis + "\" ]; then exec \"" + root.localSharkvis + "\" --raw --raw-mode \"" + mode + "\" --bars " + bars + " --fps " + root.renderFps + "; elif command -v sharkvis >/dev/null 2>&1; then exec sharkvis --raw --raw-mode \"" + mode + "\" --bars " + bars + " --fps " + root.renderFps + "; fi"
    const cava = "if command -v cava >/dev/null 2>&1; then exec cava -p \"" + cfg + "\"; fi"
    return sharkvis + "; " + cava + "; exit 0"
  }
  function checkBackends() {
    if (root.builtinAvailable || root.backendsChecked || backendCheck.running)
      return
    backendCheck.running = true
  }
  function hasOwners() {
    return Object.keys(root.owners).length > 0
  }
  function refreshStream(force) {
    if (!root.hasOwners())
      return
    Daemon.send({
      op: "visualizer.streamStart",
      consumer: "qml",
      mode: root.mode,
      bars: root.bars,
      fps: root.renderFps,
      force: !!force
    })
  }
  function acquireVisualizer(owner) {
    if (root.owners[owner])
      return
    root.owners[owner] = true
    root.refreshStream()
  }
  function releaseVisualizer(owner) {
    if (!root.owners[owner])
      return
    delete root.owners[owner]
    if (!root.hasOwners())
      Daemon.send({ op: "visualizer.streamStop", consumer: "qml" })
  }
  function setTopbar(v) {
    root.topbar = !!v
    root.persist("topbar")
    if (root.topbar)
      root.checkBackends()
  }
  function toggleTopbar() {
    root.topbar = !root.topbar
    root.persist("topbar")
    if (root.topbar)
      root.checkBackends()
  }
  function setFollowMusic(v) {
    root.followMusic = !!v
    root.persist("followMusic")
  }
  function toggleFollowMusic() {
    root.followMusic = !root.followMusic
    root.persist("followMusic")
  }

  Connections {
    target: SettingsStore
    function onReloaded() { root.loadFromSettings() }
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg)
        return
      if (msg.type === "visualizer") {
        if (msg.sharkvis_available !== undefined) {
          root.builtinAvailable = !!msg.sharkvis_available
          root.backendsChecked = true
          root.sharkvisAvailable = root.builtinAvailable
          root.cavaAvailable = root.builtinAvailable ? false : root.cavaAvailable
        }
      } else if (msg.type === "visualizer_frame") {
        root.frame(msg.data)
      }
    }
  }

  Component.onCompleted: {
    cavaConfFile.setText(root.cavaConfText())
    if (SettingsStore.ready)
      root.loadFromSettings()
  }

  FileView {
    id: cavaConfFile
    path: root.cacheDir + "/cava.conf"
    printErrors: false
  }
  property bool foundSharkvis: false
  property bool foundCava: false
  Process {
    id: backendCheck
    running: false
    command: ["sh", "-c", "if [ -x \"" + root.localSharkvis + "\" ] || command -v sharkvis >/dev/null 2>&1; then echo sharkvis; fi; if command -v cava >/dev/null 2>&1; then echo cava; fi"]
    onStarted: {
      root.foundSharkvis = false
      root.foundCava = false
    }
    stdout: SplitParser {
      onRead: data => {
        const t = String(data).trim()
        if (t === "sharkvis") root.foundSharkvis = true
        else if (t === "cava") root.foundCava = true
      }
    }
    onExited: {
      root.backendsChecked = true
      root.sharkvisAvailable = root.builtinAvailable || root.foundSharkvis
      root.cavaAvailable = root.builtinAvailable ? false : root.foundCava
    }
  }
  onModeChanged: root.refreshStream()
  onBarsChanged: { cavaConfFile.setText(root.cavaConfText()); root.refreshStream() }
  onFpsChanged: { cavaConfFile.setText(root.cavaConfText()); root.refreshStream() }
}
