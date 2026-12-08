pragma Singleton
import QtQuick
import Quickshell

Singleton {
  id: root

  readonly property var videoExtensions: [
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "ogv", "mpg", "mpeg",
    "m2ts", "mts", "ts", "3gp", "3g2", "flv", "wmv", "asf", "vob", "divx",
    "f4v", "rm", "rmvb", "mxf", "m2v", "m1v", "apng"
  ]
  readonly property var animatedExtensions: ["gif", "webp"]

  function extensionOf(path) {
    const match = /\.([^.\/]+)$/.exec(String(path))
    return match ? match[1].toLowerCase() : ""
  }

  function mediaKind(path) {
    const ext = root.extensionOf(path)
    if (root.videoExtensions.indexOf(ext) !== -1)
      return "video"
    if (root.animatedExtensions.indexOf(ext) !== -1)
      return "animated"
    return "image"
  }

  function shellQuote(value) {
    return "'" + String(value).replace(/'/g, "'\\''") + "'"
  }

  function fileUrl(path) {
    return "file://" + String(path).split("/").map(encodeURIComponent).join("/")
  }

  function clamp01(v) {
    return Math.min(1, Math.max(0, v))
  }

  function clampPct(v) {
    return Math.max(0, Math.min(100, v))
  }
}
