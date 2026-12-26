import QtQuick
import QtQuick.Layouts
import Quickshell.Services.UPower
import qs.components
import qs.services
import qs.utils

Item {
  id: root

  property bool menuOpen: false
  property bool qsHover: false
  readonly property real qsBtnWidth: quickSettingsBtn.implicitWidth
  signal menuRequested(string section)

  onMenuOpenChanged: root.qsHover = false

  RowLayout {
    anchors.right: parent.right
    anchors.top: parent.top
    anchors.bottom: parent.bottom
    spacing: Theme.spacingS

    Item {
      Layout.preferredWidth: langLabel.implicitWidth
      Layout.preferredHeight: 18
      Text {
        id: langLabel
        anchors.fill: parent
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        color: Theme.fg
        font.pixelSize: 12
        readonly property var layouts: Daemon.niriKeyboardLayouts
        readonly property var layoutNames: layouts && layouts.names ? layouts.names : []
        readonly property int currentIndex: layouts && layouts.current_idx !== undefined ? layouts.current_idx : 0
        text: {
          const names = langLabel.layoutNames
          const current = String(names[langLabel.currentIndex] || "").toLowerCase()
          if (current.startsWith("slovak"))
            return "sk"
          if (current.startsWith("english"))
            return "us"
          if (current !== "")
            return current.split(/[\s(]/)[0] || "?"
          return "?"
        }
      }
      MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: Env.switchLayout()
      }
    }

    Rectangle {
      id: quickSettingsBtn
      Layout.fillHeight: true
      Layout.topMargin: 4
      Layout.bottomMargin: 4
      implicitWidth: quickSettingsRow.implicitWidth + 14
      Behavior on implicitWidth { NumberAnimation { duration: Theme.animFast; easing.type: Theme.easingOut } }
      radius: M3.shapeFull
      color: (root.qsHover && !root.menuOpen) ? Theme.fg : "transparent"

      readonly property string batName: {
        try {
          const dev = UPower.displayDevice
          if (!dev || !dev.ready || !dev.isLaptopBattery)
            return ""
          const p = Math.max(0, Math.min(100, Math.round(dev.percentage * 100)))
          const lv = Math.floor(p / 10) * 10
          if (dev.state === UPowerDeviceState.Charging && lv < 100)
            return "bat-" + lv + "-chg"
          if (dev.state === UPowerDeviceState.FullyCharged)
            return "bat-charged"
          return "bat-" + lv
        } catch (e) {
          return ""
        }
      }

      RowLayout {
        id: quickSettingsRow
        anchors.centerIn: parent
        spacing: Theme.spacingS

        Item { Layout.preferredWidth: 18; Layout.preferredHeight: 18; QIcon { anchors.centerIn: parent; name: Daemon.audioIcon; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : Theme.fg } }
        Item { Layout.preferredWidth: 18; Layout.preferredHeight: 18; QIcon { anchors.centerIn: parent; name: Daemon.netOnline ? Daemon.netIcon : "wifi-off"; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : (Daemon.netOnline ? Theme.fg : Theme.muted2) } }
        Item {
          Layout.preferredWidth: 18; Layout.preferredHeight: 18
          visible: quickSettingsBtn.batName !== ""
          QIcon { anchors.centerIn: parent; name: quickSettingsBtn.batName; size: 18; color: (root.qsHover && !root.menuOpen) ? Theme.bg : Theme.fg }
        }
      }

      MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onEntered: root.qsHover = true
        onExited: root.qsHover = false
        onClicked: root.menuRequested("quick")
        onWheel: wheel => {
          Daemon.audioSetVol((Daemon.audioVol < 0 ? 50 : Daemon.audioVol) + (wheel.angleDelta.y > 0 ? 5 : -5))
        }
      }
    }
  }
}
