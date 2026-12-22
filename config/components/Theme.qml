pragma Singleton
import QtQuick
import Quickshell
import qs.services

Singleton {
  id: root

  property string fontFamily: Quickshell.env("QUICKSHELL_FONT") || "DepartureMono Nerd Font"

  readonly property int barHeight: 30
  readonly property int spacingS: 8
  readonly property int spacingL: 16
  readonly property int radius: 0
  readonly property int animFast: 90
  readonly property int animDefault: 140
  readonly property real surfaceAlpha: {
    if (!TransparencyState.transparent)
      return 1.0
    const alpha = 1.0 - TransparencyState.amount
    return DynamicTheme.darkMode ? alpha : Math.max(alpha, 0.9)
  }
  readonly property int easingOut: Easing.OutCubic
  readonly property int animSwipe: 260
  readonly property int easingSwipe: Easing.InOutCubic

  property color bgBase: DynamicTheme.bg
  property color bg: Qt.rgba(bgBase.r, bgBase.g, bgBase.b, root.surfaceAlpha)
  Behavior on bg { ColorAnimation { duration: 150; easing.type: Easing.OutCubic } }
  property color bgAltBase: DynamicTheme.bgAlt
  property color bgAlt: Qt.rgba(bgAltBase.r, bgAltBase.g, bgAltBase.b, root.surfaceAlpha)
  property color fg: DynamicTheme.fg
  Behavior on fg { ColorAnimation { duration: 150; easing.type: Easing.OutCubic } }
  property color outline: DynamicTheme.outline
  property color border: DynamicTheme.border
  property color borderStrong: DynamicTheme.borderStrong
  property color muted: DynamicTheme.muted
  property color muted2: DynamicTheme.muted2
  readonly property color error: "#ff5555"
  property color lockBgBase: TransparencyState.transparent ? DynamicTheme.bg : "#000000"
  property color lockBg: Qt.rgba(lockBgBase.r, lockBgBase.g, lockBgBase.b, root.surfaceAlpha)
  FontLoader {
    id: materialLoader
    source: "../fonts/material-icons.ttf"
  }
  FontLoader {
    id: outlinedLoader
    source: "../fonts/material-icons-outlined.otf"
  }
  readonly property string materialFontFamily: materialLoader.name || "Material Icons"
  readonly property string outlinedFontFamily: outlinedLoader.name || "Material Icons Outlined"
}
