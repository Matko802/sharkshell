import QtQuick
import QtMultimedia
import qs.components
import qs.utils

Item {
  id: bg

  property string filePath: ""
  property real positionX: 0.5
  property real positionY: 0.5
  property bool paused: false

  readonly property var currentSlot: bg.frontIsA ? slotA : slotB
  readonly property real naturalWidth: bg.currentSlot.naturalWidth
  readonly property real naturalHeight: bg.currentSlot.naturalHeight

  property bool frontIsA: true
  property var pendingSlot: null
  property int retryCount: 0
  readonly property int maxRetries: 4

  clip: true

  function clamp01(value) {
    return Math.min(1, Math.max(0, value))
  }

  function layoutSlot(slot) {
    if (!slot || slot.naturalWidth <= 0 || slot.naturalHeight <= 0 || bg.width <= 0 || bg.height <= 0)
      return
    const scale = Math.max(bg.width / slot.naturalWidth, bg.height / slot.naturalHeight)
    const width = slot.naturalWidth * scale
    const height = slot.naturalHeight * scale
    slot.contentWidth = width
    slot.contentHeight = height
    slot.contentX = (bg.width - width) * bg.clamp01(bg.positionX)
    slot.contentY = (bg.height - height) * bg.clamp01(bg.positionY)
  }

  function layoutAll() {
    bg.layoutSlot(slotA)
    bg.layoutSlot(slotB)
  }

  onWidthChanged: bg.layoutAll()
  onHeightChanged: bg.layoutAll()
  onPositionXChanged: bg.layoutAll()
  onPositionYChanged: bg.layoutAll()
  onPausedChanged: {
    slotA.syncPlayback()
    slotB.syncPlayback()
  }
  MediaKindProbe {
    id: mediaProbe
    path: bg.filePath
    onResolved: function(path, kind) { bg.showResolved(path, kind) }
  }

  function showResolved(path, kind) {
    const front = bg.frontIsA ? slotA : slotB
    if (front.filePath === path && front.kind === kind && front.ready)
      return
    const back = bg.frontIsA ? slotB : slotA
    if (back === bg.pendingSlot && back.filePath === path && back.kind === kind) {
      bg.checkSlot(back)
      return
    }
    bg.pendingSlot = back
    bg.retryCount = 0
    back.setMedia(path, kind)
    bg.layoutSlot(back)
    bg.checkSlot(back)
  }

  function checkSlot(slot) {
    if (slot !== bg.pendingSlot)
      return
    if (slot.ready)
      bg.promote(slot)
    else if (slot.failed)
      bg.retry(slot)
  }

  function promote(slot) {
    if (slot !== bg.pendingSlot)
      return
    bg.pendingSlot = null
    bg.retryCount = 0
    bg.frontIsA = slot === slotA
    bg.layoutSlot(slot)
    slot.opacity = 1
    const other = slot === slotA ? slotB : slotA
    other.opacity = 0
    slot.syncPlayback()
    other.syncPlayback()
    other.scheduleRelease()
  }

  function releaseSlot(slot) {
    if (!slot || slot === bg.pendingSlot || slot.isFront)
      return
    if (slot.opacity > 0.001) {
      slot.scheduleRelease()
      return
    }
    slot.release()
  }

  function retry(slot) {
    if (slot !== bg.pendingSlot)
      return
    bg.pendingSlot = null
    if (bg.retryCount >= bg.maxRetries)
      return
    bg.retryCount += 1
    retryTimer.slot = slot
    retryTimer.interval = Math.min(15000, 1500 * Math.pow(2, bg.retryCount - 1))
    retryTimer.restart()
  }

  Timer {
    id: retryTimer

    property var slot: null

    onTriggered: {
      if (bg.pendingSlot !== null || retryTimer.slot === null)
        return
      bg.pendingSlot = retryTimer.slot
      retryTimer.slot.reload()
      bg.checkSlot(retryTimer.slot)
    }
  }

  component Slot: Item {
    id: slot

    property string filePath: ""
    property string kind: ""
    property bool ready: false
    property bool failed: false
    property real naturalWidth: 0
    property real naturalHeight: 0
    property real contentX: 0
    property real contentY: 0
    property real contentWidth: 0
    property real contentHeight: 0
    property bool activePlayback: false
    property string mediaSource: ""

    readonly property bool isFront: bg.frontIsA ? slot === slotA : slot === slotB

    signal loaded()
    signal errored()

    function videoPlayer() {
      return videoLoader.item ? videoLoader.item.player : null
    }

    function setMedia(path, mediaKind) {
      releaseTimer.stop()
      const current = slot.videoPlayer()
      if (current)
        current.stop()
      mediaSource = ""
      filePath = path
      kind = mediaKind
      ready = false
      failed = false
      naturalWidth = 0
      naturalHeight = 0
      activePlayback = false
      image.source = ""
      animated.source = ""
      const url = Util.fileUrl(path)
      if (kind === "video") {
        mediaSource = url
        slot.syncPlayback(true)
      } else if (kind === "animated") {
        animated.source = url
      } else {
        image.source = url
      }
    }

    function reload() {
      if (filePath === "")
        return
      releaseTimer.stop()
      ready = false
      failed = false
      const url = Util.fileUrl(filePath)
      if (kind === "video") {
        activePlayback = false
        mediaSource = ""
        mediaSource = url
        slot.syncPlayback(true)
      } else if (kind === "animated") {
        animated.source = ""
        animated.source = url
      } else {
        image.source = ""
        image.source = url
      }
    }

    function syncPlayback(force) {
      if (slot.kind !== "video")
        return
      const shouldPlay = !bg.paused && (slot.isFront || slot === bg.pendingSlot || slot.opacity > 0)
      if (!force && shouldPlay === slot.activePlayback)
        return
      slot.activePlayback = shouldPlay
      const current = slot.videoPlayer()
      if (!current)
        return
      if (shouldPlay)
        current.play()
      else
        current.pause()
    }

    function scheduleRelease() {
      releaseTimer.restart()
    }

    function release() {
      releaseTimer.stop()
      const current = slot.videoPlayer()
      if (current)
        current.stop()
      mediaSource = ""
      filePath = ""
      kind = ""
      ready = false
      failed = false
      naturalWidth = 0
      naturalHeight = 0
      contentX = 0
      contentY = 0
      contentWidth = 0
      contentHeight = 0
      activePlayback = false
      image.source = ""
      animated.source = ""
    }

    Timer {
      id: releaseTimer
      interval: 540
      onTriggered: bg.releaseSlot(slot)
    }

    onOpacityChanged: slot.syncPlayback()

    Behavior on opacity { NumberAnimation { duration: 500; easing.type: Easing.OutCubic } }

    Image {
      id: image

      x: slot.contentX
      y: slot.contentY
      width: slot.contentWidth
      height: slot.contentHeight
      visible: slot.kind === "image"
      fillMode: Image.Stretch
      asynchronous: true
      cache: false
      sourceSize: {
        const w = Math.max(1, bg.width || 1920)
        const h = Math.max(1, bg.height || 1080)
        const scale = Math.min(1, 1920 / w, 1080 / h)
        return Qt.size(Math.max(1, Math.round(w * scale)), Math.max(1, Math.round(h * scale)))
      }
      onStatusChanged: {
        if (!visible)
          return
        if (status === Image.Ready) {
          slot.naturalWidth = implicitWidth
          slot.naturalHeight = implicitHeight
          slot.ready = true
          slot.loaded()
        } else if (status === Image.Error) {
          slot.failed = true
          slot.errored()
        }
      }
    }

    AnimatedImage {
      id: animated

      x: slot.contentX
      y: slot.contentY
      width: slot.contentWidth
      height: slot.contentHeight
      visible: slot.kind === "animated"
      fillMode: Image.Stretch
      asynchronous: true
      cache: false
      playing: (slot.isFront || slot.opacity > 0) && !bg.paused
      onStatusChanged: {
        if (!visible)
          return
        if (status === Image.Ready) {
          slot.naturalWidth = implicitWidth
          slot.naturalHeight = implicitHeight
          slot.ready = true
          slot.loaded()
        } else if (status === Image.Error) {
          slot.failed = true
          slot.errored()
        }
      }
    }

    Loader {
      id: videoLoader

      anchors.fill: parent
      active: slot.kind === "video" && (slot.isFront || slot === bg.pendingSlot || slot.opacity > 0)
      onLoaded: slot.syncPlayback(true)
      sourceComponent: Component {
        Item {
          id: videoRoot

          anchors.fill: parent
          property alias player: player

          MediaPlayer {
            id: player

            source: slot.mediaSource
            loops: MediaPlayer.Infinite
            videoOutput: videoOut
            audioOutput: AudioOutput {
              muted: true
              volume: 0
            }
            onErrorOccurred: {
              if (error === MediaPlayer.NoError || slot.kind !== "video")
                return
              slot.failed = true
              slot.errored()
            }
          }

          VideoOutput {
            id: videoOut

            x: slot.contentWidth > 0 ? slot.contentX : 0
            y: slot.contentHeight > 0 ? slot.contentY : 0
            width: slot.contentWidth > 0 ? slot.contentWidth : bg.width
            height: slot.contentHeight > 0 ? slot.contentHeight : bg.height
            visible: slot.kind === "video"
            fillMode: VideoOutput.Stretch
            onSourceRectChanged: {
              if (slot.kind !== "video" || sourceRect.width <= 0 || sourceRect.height <= 0)
                return
              slot.naturalWidth = sourceRect.width
              slot.naturalHeight = sourceRect.height
              if (!slot.ready && !slot.failed) {
                slot.ready = true
                slot.loaded()
              }
            }
          }
        }
      }
    }
  }

  Slot {
    id: slotA
    anchors.fill: parent
    opacity: 0
    onLoaded: bg.checkSlot(slotA)
    onErrored: bg.checkSlot(slotA)
  }

  Slot {
    id: slotB
    anchors.fill: parent
    opacity: 0
    onLoaded: bg.checkSlot(slotB)
    onErrored: bg.checkSlot(slotB)
  }
}
