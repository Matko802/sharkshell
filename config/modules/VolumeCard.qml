import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import qs.components
import qs.services
import qs.utils

Rectangle {
  id: root

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  property bool shown: false
  property bool exiting: false

  readonly property bool muted: Audio.muted || Audio.vol <= 0

  width: Pixel.snap(380, root.dpr)
  height: Pixel.snap(56, root.dpr)
  radius: M3.shapeExtraLarge
  color: M3.overlay(M3.surfaceContainer, Theme.surfaceAlpha)
  border.width: Pixel.hairline(root.dpr)
  border.color: M3.borderInactive
  opacity: TransparencyState.transparent ? 1 : (root.shown ? 1 : 0)
  scale: TransparencyState.transparent ? 1 : (root.shown ? 1 : 0.94)
  anchors.bottomMargin: root.shown ? Pixel.snap(64, root.dpr) : -(root.height + 20)
  transformOrigin: Item.Bottom
  visible: root.shown || root.exiting

  onShownChanged: {
    if (root.shown) {
      root.exiting = false
      exitTimer.stop()
    } else {
      root.exiting = true
      exitTimer.restart()
    }
  }

  Behavior on opacity {
    enabled: !TransparencyState.transparent
    Anim {}
  }
  Behavior on scale {
    enabled: !TransparencyState.transparent
    Anim {}
  }
  Behavior on anchors.bottomMargin {
    Anim {}
  }
  Behavior on color { ColorAnimation { duration: M3.motionShort2 } }

  RowLayout {
    anchors.fill: parent
    anchors.leftMargin: 14
    anchors.rightMargin: 20
    spacing: 14

    Rectangle {
      Layout.preferredWidth: 36
      Layout.minimumWidth: 36
      Layout.maximumWidth: 36
      Layout.preferredHeight: 36
      Layout.minimumHeight: 36
      Layout.maximumHeight: 36
      radius: M3.shapeExtraLarge
      color: root.muted ? M3.errorContainer : M3.secondaryContainer

      Behavior on color { ColorAnimation { duration: M3.motionShort2 } }

      QIcon {
        x: (parent.width - width) / 2
        y: (parent.height - height) / 2
        name: Audio.icon
        size: 20
        color: root.muted ? M3.errorContainerOn : M3.secondaryContainerOn

        Behavior on color { ColorAnimation { duration: M3.motionShort2 } }
      }

      MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: Audio.toggleMute()
      }
    }

    CSlider {
      id: osdSlider
      Layout.fillWidth: true
      Layout.preferredHeight: 36
      Layout.alignment: Qt.AlignVCenter
      wavy: true
      value: Audio.vol < 0 ? 0 : Audio.vol / 100
      onUserSet: v => {
        Audio.setVol(v * 100)
        hideTimer.restart()
      }
    }

    Text {
      text: Math.max(0, Math.round(osdSlider.shown * 100))
      color: root.muted ? M3.surfaceVariantOn : M3.primary
      font.family: Theme.fontFamily
      font.pixelSize: M3.labelLarge
      font.weight: Font.Medium
      font.features: ({ "tnum": 1 })
      Layout.preferredWidth: 40
      Layout.minimumWidth: 40
      Layout.maximumWidth: 40
      horizontalAlignment: Text.AlignRight
      verticalAlignment: Text.AlignVCenter

      Behavior on color { ColorAnimation { duration: M3.motionShort2 } }
    }
  }

  Timer {
    id: hideTimer
    interval: 1800
    onTriggered: root.shown = false
  }

  Timer {
    id: exitTimer
    interval: 520
    onTriggered: root.exiting = false
  }

  function show() {
    root.shown = true
    hideTimer.restart()
  }
}
