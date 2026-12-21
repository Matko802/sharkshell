pragma Singleton
import QtQuick
import Quickshell

Singleton {
  id: root

  function toRgb(hex) {
    var h = String(hex || "").trim()
    if (h.charAt(0) === "#")
      h = h.slice(1)
    if (h.length === 3)
      h = h[0] + h[0] + h[1] + h[1] + h[2] + h[2]
    if (!/^[0-9a-fA-F]{6}$/.test(h))
      return null
    return {
      r: parseInt(h.slice(0, 2), 16),
      g: parseInt(h.slice(2, 4), 16),
      b: parseInt(h.slice(4, 6), 16)
    }
  }

  function isValid(hex) {
    return root.toRgb(hex) !== null
  }

  function validOr(hex, fallback) {
    return root.isValid(hex) ? String(hex) : fallback
  }
}
