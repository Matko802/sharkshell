pragma Singleton
import QtQuick
import Quickshell

Singleton {
  id: root

  function role(name, fallback) {
    return DynamicTheme.role(name, fallback)
  }

  function overlay(c, alpha) {
    return Qt.rgba(c.r, c.g, c.b, alpha)
  }

  readonly property color background: role("background", "#141313")
  readonly property color backgroundOn: role("on_background", "#e6e1e1")
  readonly property color surface: role("surface", "#141313")
  readonly property color surfaceDim: role("surface_dim", "#141313")
  readonly property color surfaceBright: role("surface_bright", "#3a3939")
  readonly property color surfaceContainerLowest: role("surface_container_lowest", "#0f0e0e")
  readonly property color surfaceContainerLow: role("surface_container_low", "#1c1b1c")
  readonly property color surfaceContainer: role("surface_container", "#201f20")
  readonly property color surfaceContainerHigh: role("surface_container_high", "#2b2a2a")
  readonly property color surfaceContainerHighest: role("surface_container_highest", "#363435")
  readonly property color surfaceOn: role("on_surface", "#e6e1e1")
  readonly property color surfaceVariant: role("surface_variant", "#49464a")
  readonly property color surfaceVariantOn: role("on_surface_variant", "#cbc5ca")
  readonly property color inverseSurface: role("inverse_surface", "#e6e1e1")
  readonly property color inverseSurfaceOn: role("inverse_on_surface", "#313030")
  readonly property color outline: role("outline", "#948f94")
  readonly property color outlineVariant: role("outline_variant", "#49464a")
  readonly property color shadow: role("shadow", "#000000")
  readonly property color scrim: role("scrim", "#000000")
  readonly property color surfaceTint: role("surface_tint", "#cbc4cb")

  readonly property color primary: role("primary", "#cbc4cb")
  readonly property color primaryOn: role("on_primary", "#322f34")
  readonly property color primaryContainer: role("primary_container", "#2d2a2f")
  readonly property color primaryContainerOn: role("on_primary_container", "#bcb6bc")
  readonly property color inversePrimary: role("inverse_primary", "#615d63")

  readonly property color secondary: role("secondary", "#cac5c8")
  readonly property color secondaryOn: role("on_secondary", "#323032")
  readonly property color secondaryContainer: role("secondary_container", "#4d4b4d")
  readonly property color secondaryContainerOn: role("on_secondary_container", "#ece6e9")

  readonly property color tertiary: role("tertiary", "#d1c3c6")
  readonly property color tertiaryOn: role("on_tertiary", "#372e30")
  readonly property color tertiaryContainer: role("tertiary_container", "#31292b")
  readonly property color tertiaryContainerOn: role("on_tertiary_container", "#c1b4b7")

  readonly property color error: role("error", "#ffb4ab")
  readonly property color errorOn: role("on_error", "#690005")
  readonly property color errorContainer: role("error_container", "#93000a")
  readonly property color errorContainerOn: role("on_error_container", "#ffdad6")

  readonly property int shapeNone: 0
  readonly property int shapeExtraSmall: 4
  readonly property int shapeSmall: 8
  readonly property int shapeMedium: 12
  readonly property int shapeLarge: 16
  readonly property int shapeExtraLarge: 28
  readonly property int shapeFull: 9999

  readonly property int elevationMargin: 10
  readonly property int stateLayerOpacity: 12
  readonly property int spacingExtraSmall: 4
  readonly property int spacingSmall: 8
  readonly property int spacingMedium: 12
  readonly property int spacingLarge: 16

  readonly property int motionShort1: 100
  readonly property int motionShort2: 150
  readonly property int motionMedium1: 200
  readonly property int motionMedium2: 250
  readonly property int motionLong1: 400
  readonly property int motionLong2: 500
  readonly property int motionExpressiveFastSpatial: 350
  readonly property int motionExpressiveDefaultSpatial: 500

  readonly property var expressiveFastSpatial: [0.42, 1.67, 0.21, 0.9, 1, 1]
  readonly property var expressiveDefaultSpatial: [0.38, 1.21, 0.22, 1, 1, 1]
  readonly property var emphasizedDecel: [0.05, 0.7, 0.1, 1, 1, 1]
  readonly property var emphasizedAccel: [0.3, 0, 0.8, 0.15, 1, 1]
  readonly property var standardCurve: [0.2, 0, 0, 1, 1, 1]

  readonly property int labelLarge: 14
  readonly property int labelMedium: 12
  readonly property int bodyLarge: 16
  readonly property int bodyMedium: 14
  readonly property int titleMedium: 16
  readonly property int headlineSmall: 24

  readonly property real surfaceAlpha: Theme.surfaceAlpha
}
