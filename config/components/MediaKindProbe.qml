import QtQuick
import Quickshell.Io
import qs.utils

Item {
  id: root

  property string path: ""
  property bool enabled: true
  property bool probeReady: false
  property bool animated: false
  property int probeToken: 0
  property bool ready: false

  readonly property bool webp: Util.extensionOf(root.path) === "webp"
  readonly property string kind: {
    if (!root.enabled || root.path === "")
      return ""
    if (!root.webp)
      return Util.mediaKind(root.path)
    return root.probeReady ? (root.animated ? "animated" : "image") : ""
  }

  signal resolved(string path, string kind)

  visible: false
  width: 0
  height: 0

  onPathChanged: if (root.ready) root.refresh()
  onEnabledChanged: if (root.ready) root.refresh()
  Component.onCompleted: {
    root.ready = true
    root.refresh()
  }

  function emitResolved() {
    const path = root.path
    const kind = root.kind
    Qt.callLater(function() {
      if (root.path === path && root.kind === kind)
        root.resolved(path, kind)
    })
  }

  function refresh() {
    root.probeToken += 1
    root.probeReady = false
    root.animated = false
    if (!root.enabled || root.path === "") {
      probe.running = false
      return
    }
    if (!root.webp) {
      probe.running = false
      root.emitResolved()
      return
    }
    root.startProbe()
  }

  function startProbe() {
    if (probe.running || !root.enabled || !root.webp)
      return
    probe.token = root.probeToken
    probe.candidate = root.path
    probe.command = ["sh", "-c", "head -c 64 -- \"$1\" 2>/dev/null | grep -aq ANIM", "_", root.path]
    probe.running = true
  }

  Process {
    id: probe

    property int token: 0
    property string candidate: ""

    onExited: function(exitCode) {
      if (probe.token !== root.probeToken || probe.candidate !== root.path) {
        if (root.enabled && root.webp)
          Qt.callLater(root.startProbe)
        return
      }
      if (!root.enabled || !root.webp)
        return
      root.animated = exitCode === 0
      root.probeReady = true
      root.emitResolved()
    }
  }
}
