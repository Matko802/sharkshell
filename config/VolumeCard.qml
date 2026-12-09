import QtQuick
import QtQuick.Layouts
import Quickshell

Rectangle {
  id: root

  property bool shown: false

  readonly property bool muted: Audio.muted || Audio.vol <= 0

  width: 380
  height: 64
  radius: height / 2
  color: M3.overlay(M3.surfaceContainer, Theme.surfaceAlpha)
  border.width: 1
  border.color: M3.overlay(M3.outlineVariant, 0.45 * Theme.surfaceAlpha)
  opacity: root.shown ? 1 : 0
  scale: root.shown ? 1 : 0.94
  anchors.bottomMargin: root.shown ? 64 : -(root.height + 20)
  transformOrigin: Item.Bottom
  visible: opacity > 0.01

  Behavior on opacity { NumberAnimation { duration: M3.motionMedium2; easing.type: Easing.OutCubic } }
  Behavior on scale { NumberAnimation { duration: M3.motionMedium2; easing.type: Easing.OutCubic } }
  Behavior on anchors.bottomMargin { NumberAnimation { duration: 300; easing.type: Easing.OutCubic } }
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
      radius: width / 2
      color: root.muted ? M3.errorContainer : M3.secondaryContainer

      Behavior on color { ColorAnimation { duration: M3.motionShort2 } }

      QIcon {
        anchors.centerIn: parent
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

    M3Slider {
      id: osdSlider
      Layout.fillWidth: true
      value: Audio.vol < 0 ? 0 : Audio.vol / 100
      activeColor: M3.primary
      inactiveColor: M3.secondaryContainer
      handleColor: M3.primary
      stateLayerColor: M3.primary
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

  function show() {
    root.shown = true
    hideTimer.restart()
  }
}
