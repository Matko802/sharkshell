pragma Singleton
import QtQuick
import Quickshell
import qs.services

Singleton {
  function role(name, fallback) {
    return Daemon.themeRole(name, fallback)
  }

  function overlay(c, alpha) {
    return Qt.rgba(c.r, c.g, c.b, alpha)
  }

  readonly property color surface: role("surface", "#141313")
  readonly property color surfaceContainerLow: role("surface_container_low", "#1c1b1c")
  readonly property color surfaceContainer: role("surface_container", "#201f20")
  readonly property color surfaceContainerHigh: role("surface_container_high", "#2b2a2a")
  readonly property color surfaceContainerHighest: role("surface_container_highest", "#363435")
  readonly property color surfaceOn: role("on_surface", "#e6e1e1")
  readonly property color surfaceVariantOn: role("on_surface_variant", "#cbc5ca")
  readonly property color outline: role("outline", "#948f94")
  readonly property color outlineVariant: role("outline_variant", "#49464a")

  readonly property color primary: role("primary", "#cbc4cb")
  readonly property color primaryOn: role("on_primary", "#322f34")

  readonly property color secondary: role("secondary", "#cac5c8")
  readonly property color secondaryOn: role("on_secondary", "#323032")
  readonly property color secondaryContainer: role("secondary_container", "#4d4b4d")
  readonly property color secondaryContainerOn: role("on_secondary_container", "#ece6e9")

  readonly property color tertiary: role("tertiary", "#d1c3c6")

  readonly property color error: role("error", "#ffb4ab")
  readonly property color errorOn: role("on_error", "#690005")
  readonly property color errorContainer: role("error_container", "#93000a")
  readonly property color errorContainerOn: role("on_error_container", "#ffdad6")

  readonly property int shapeSmall: Math.round(Daemon.cornerRadius / 2)
  readonly property int shapeMedium: Math.round(Daemon.cornerRadius * 0.75)
  readonly property int shapeLarge: Math.round(Daemon.cornerRadius)
  readonly property int shapeExtraLarge: Math.round(Daemon.cornerRadius * 1.75)
  readonly property int shapeFull: Math.round(Daemon.cornerRadius * 2)

  readonly property color borderActive: primary
  readonly property color borderInactive: outlineVariant

  readonly property int paddingExtraSmall: 4
  readonly property int paddingSmall: 8
  readonly property int paddingMedium: 12

  readonly property int motionShort2: 150
  readonly property int motionExpressiveFastSpatial: 350
  readonly property int motionExpressiveDefaultSpatial: 500
  readonly property int motionExpressiveSlowSpatial: 650
  readonly property int motionExpressiveFastEffects: 150
  readonly property int motionExpressiveDefaultEffects: 200
  readonly property int motionExpressiveSlowEffects: 300
  readonly property int motionStandardSmall: 200
  readonly property int motionStandard: 400
  readonly property int motionStandardLarge: 600
  readonly property int motionStandardExtraLarge: 1000

  readonly property var expressiveFastSpatial: [0.42, 1.67, 0.21, 0.9, 1, 1]
  readonly property var expressiveDefaultSpatial: [0.38, 1.21, 0.22, 1, 1, 1]
  readonly property var expressiveSlowSpatial: [0.39, 1.29, 0.35, 0.98, 1, 1]
  readonly property var expressiveFastEffects: [0.31, 0.94, 0.34, 1, 1, 1]
  readonly property var expressiveDefaultEffects: [0.34, 0.8, 0.34, 1, 1, 1]
  readonly property var expressiveSlowEffects: [0.34, 0.88, 0.34, 1, 1, 1]
  readonly property var emphasized: [0.05, 0, 0.133333, 0.06, 0.166667, 0.4, 0.208333, 0.82, 0.25, 1, 1, 1]
  readonly property var standardCurve: [0.2, 0, 0, 1, 1, 1]

  readonly property int labelLarge: 14
  readonly property int bodyLarge: 16
  readonly property int bodyMedium: 14
  readonly property int iconMedium: 20

  readonly property font fontLabelLarge: Qt.font({ family: Theme.fontFamily, pixelSize: 14, weight: Font.Medium })
  readonly property font fontBodySmall: Qt.font({ family: Theme.fontFamily, pixelSize: 13, weight: Font.Normal })
  readonly property font fontTitleSmall: Qt.font({ family: Theme.fontFamily, pixelSize: 16, weight: Font.Medium })

  function alpha(c, amount) {
    return Qt.rgba(c.r, c.g, c.b, amount)
  }
}
