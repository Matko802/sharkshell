import QtQuick
import qs.utils

Item {
  id: root

  property string filePath: ""
  property real sourceRatio: 1.0
  property color backgroundColor: "#000000"
  property bool paused: false
  property bool playing: true

  property string activePath: ""
  property real activeRatio: 1.0
  property string previousPath: ""
  property real previousRatio: 1.0
  property bool activeReady: false
  property bool crossfadeActive: false
  property real crossfade: 1.0
  property real crossfadeElapsed: 0
  property double rotationTimeMs: 0
  property double _lastTick: 0

  readonly property bool shaderFailed: shader.status === ShaderEffect.Error
  readonly property bool ready: root.activePath !== "" && (root.activeReady || root.previousPath !== "") && !root.shaderFailed
  readonly property bool lightTheme: {
    const c = root.backgroundColor
    function linear(v) {
      return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4)
    }
    return 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b) >= 0.5
  }
  readonly property vector2d ratios: Qt.vector2d(root.activeRatio, root.previousPath !== "" ? root.previousRatio : root.activeRatio)
  readonly property vector3d cosines: {
    const t = root.rotationTimeMs
    const a0 = -2 * Math.PI * (t % 130000) / 130000
    const a1 = 2 * Math.PI * (t % 90000) / 90000
    const a2 = 2 * Math.PI * (t % 70000) / 70000
    return Qt.vector3d(Math.cos(a0), Math.cos(a1), Math.cos(a2))
  }
  readonly property vector3d sines: {
    const t = root.rotationTimeMs
    const a0 = -2 * Math.PI * (t % 130000) / 130000
    const a1 = 2 * Math.PI * (t % 90000) / 90000
    const a2 = 2 * Math.PI * (t % 70000) / 70000
    return Qt.vector3d(Math.sin(a0), Math.sin(a1), Math.sin(a2))
  }

  function crossfadeEase(x) {
    x = Math.max(0, Math.min(1, x))
    let t = x
    for (let i = 0; i < 8; i++) {
      const mt = 1 - t
      const cx = 3 * mt * mt * t * 0.4 + 3 * mt * t * t * 0.2 + t * t * t
      const dx = 3 * mt * mt * 0.4 + 6 * mt * t * (0.2 - 0.4) + 3 * t * t * (1 - 0.2)
      if (Math.abs(dx) < 0.00001)
        break
      t = Math.max(0, Math.min(1, t - (cx - x) / dx))
    }
    return t * t * (3 - 2 * t)
  }

  function setPath(path, ratio) {
    path = String(path || "")
    ratio = ratio > 0 ? ratio : 1.0
    if (path === root.activePath && ratio === root.activeRatio)
      return
    if (path === "") {
      root.cleared()
      return
    }
    if (root.activeReady && root.activePath !== "" && root.activePath !== path) {
      root.previousPath = root.activePath
      root.previousRatio = root.activeRatio
    } else if (root.previousPath === path) {
      root.previousPath = ""
    }
    root.activePath = path
    root.activeRatio = ratio
    root.activeReady = false
    root.crossfadeActive = false
    root.crossfade = root.previousPath !== "" ? 0.0 : 1.0
    root.crossfadeElapsed = 0
    if (activeImage.status === Image.Ready)
      root.handleActiveReady()
  }

  function cleared() {
    root.activePath = ""
    root.activeRatio = 1.0
    root.previousPath = ""
    root.previousRatio = 1.0
    root.activeReady = false
    root.crossfadeActive = false
    root.crossfade = 1.0
    root.crossfadeElapsed = 0
  }

  function handleActiveReady() {
    if (root.activeReady || root.activePath === "" || activeImage.status !== Image.Ready)
      return
    root.activeReady = true
    if (root.previousPath !== "" && root.previousPath !== root.activePath) {
      root.crossfade = 0.0
      root.crossfadeElapsed = 0
      root.crossfadeActive = true
    } else {
      root.previousPath = ""
      root.crossfade = 1.0
      root.crossfadeActive = false
    }
  }

  function handleActiveError() {
    if (root.activePath === "" || activeImage.status !== Image.Error)
      return
    if (root.previousPath !== "") {
      root.activePath = root.previousPath
      root.activeRatio = root.previousRatio
      root.previousPath = ""
      root.activeReady = false
      root.crossfade = 1.0
      root.crossfadeActive = false
      if (activeImage.status === Image.Ready)
        root.handleActiveReady()
      return
    }
    root.cleared()
  }

  function tick() {
    const now = Date.now()
    let dt = root._lastTick > 0 ? now - root._lastTick : 66
    root._lastTick = now
    dt = Math.max(0, Math.min(dt, 100))
    root.rotationTimeMs = (root.rotationTimeMs + dt) % 8190000
    if (!root.crossfadeActive)
      return
    root.crossfadeElapsed += dt
    const progress = Math.min(1, root.crossfadeElapsed / 1000)
    root.crossfade = root.crossfadeEase(progress)
    if (progress >= 1) {
      root.crossfade = 1.0
      root.crossfadeActive = false
      root.previousPath = ""
    }
  }

  onFilePathChanged: root.setPath(root.filePath, root.sourceRatio)
  onSourceRatioChanged: {
    if (root.filePath !== "" && root.filePath === root.activePath)
      root.activeRatio = root.sourceRatio > 0 ? root.sourceRatio : 1.0
  }
  Component.onCompleted: root.setPath(root.filePath, root.sourceRatio)

  Timer {
    interval: 66
    repeat: true
    running: !root.paused && (root.crossfadeActive || (root.playing && root.ready))
    onRunningChanged: {
      if (!running)
        return
      root._lastTick = 0
      root.tick()
    }
    onTriggered: root.tick()
  }

  Item {

    anchors.fill: parent
    visible: root.ready

    Item {
      id: renderSurface

      width: Math.max(1, root.width * 0.5)
      height: Math.max(1, root.height * 0.5)
      scale: 2
      transformOrigin: Item.TopLeft

      Image {
        id: activeImage

        width: 1
        height: 1
        visible: true
        asynchronous: false
        cache: false
        smooth: true
        sourceSize.width: 512
        sourceSize.height: 512
        source: root.activePath !== "" ? Util.fileUrl(root.activePath) : ""
        onStatusChanged: {
          if (status === Image.Ready)
            root.handleActiveReady()
          else if (status === Image.Error)
            root.handleActiveError()
        }
      }

      Image {
        id: previousImage

        width: 1
        height: 1
        visible: true
        asynchronous: false
        cache: false
        smooth: true
        sourceSize.width: 512
        sourceSize.height: 512
        source: {
          const path = root.previousPath !== "" ? root.previousPath : root.activePath
          return path !== "" ? Util.fileUrl(path) : ""
        }
      }

      ShaderEffect {
        id: shader

        anchors.fill: parent
        blending: false
        fragmentShader: "../shaders/liquid.frag.qsb"
        property var artwork: activeImage
        property var previous: previousImage
        property vector2d viewport: Qt.vector2d(root.width, root.height)
        property vector2d ratios: root.ratios
        property vector3d cosines: root.cosines
        property vector3d sines: root.sines
        property real crossfade: root.crossfade
        property color backgroundColor: root.backgroundColor
        property real lightMode: root.lightTheme ? 1.0 : 0.0
      }
    }
  }
}
