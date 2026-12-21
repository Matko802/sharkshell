pragma Singleton
import QtQuick
import Quickshell
import qs.services
import qs.utils

Singleton {
  id: root

  property string fontFamily: Quickshell.env("QUICKSHELL_FONT") || "DepartureMono Nerd Font"

  readonly property int barHeight: 30
  readonly property int spacingXS: 4
  readonly property int spacing6: 6
  readonly property int spacingS: 8
  readonly property int spacingM: 12
  readonly property int spacingL: 16
  readonly property int paddingXS: 4
  readonly property int paddingS: 8
  readonly property int paddingM: 12
  readonly property int paddingL: 16
  readonly property int rounding: 0
  readonly property int radius: 0
  readonly property int animFast: 90
  readonly property int animDefault: 140
  readonly property int animSlow: 200
  readonly property int themeTransition: 600
  readonly property real surfaceAlpha: TransparencyState.transparent ? 1.0 - TransparencyState.amount : 1.0
  readonly property int easingOut: Easing.OutCubic
  readonly property int easingIn: Easing.InCubic
  readonly property int easingDefault: Easing.OutCubic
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
  property color muted3: DynamicTheme.muted3
  readonly property color hover: "#33ffffff"
  readonly property color match: DynamicTheme.role("tertiary", "#cb4b16")
  readonly property color onSelect: "#586e75"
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
  FontLoader {
    id: googleLoader
    source: "../fonts/GoogleSansFlex.ttf"
  }
  readonly property string materialFontFamily: materialLoader.name || "Material Icons"
  readonly property string outlinedFontFamily: outlinedLoader.name || "Material Icons Outlined"
  readonly property string googleFontFamily: googleLoader.name || "Google Sans Flex"
}
