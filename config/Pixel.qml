pragma Singleton
import QtQuick
import Quickshell

Singleton {
  id: root

  function snap(v, dpr) {
    const d = dpr > 0 ? dpr : 1
    return Math.round(v * d) / d
  }

  function even(v, dpr) {
    const d = dpr > 0 ? dpr : 1
    return Math.round(v * d / 2) * 2 / d
  }

  function hairline(dpr) {
    return 1 / (dpr > 0 ? dpr : 1)
  }
}
