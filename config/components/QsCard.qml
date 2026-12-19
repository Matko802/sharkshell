import QtQuick
import QtQuick.Window
import Quickshell
import QtQuick.Layouts
import Quickshell.Io
import Quickshell.Services.Pipewire
import qs.services
import qs.utils

Rectangle {
  id: root

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  property bool active: true
  property bool swallowClicks: false
  property bool open: false
  property bool surfaceBlur: true
  property real restY: 0
  readonly property real contentHeight: qs.implicitHeight
  readonly property bool shown: root.offsetScale < 1
  property real offsetScale: root.open ? 0 : 1
  Behavior on offsetScale {
    Anim {}
  }

  signal activity()

  color: M3.overlay(M3.surfaceContainerLow, root.surfaceBlur ? Theme.surfaceAlpha : 1)
  border.color: M3.borderActive
  border.width: Pixel.hairline(root.dpr)
  radius: M3.shapeExtraLarge
  clip: true

  y: root.restY - (root.height + root.restY + 8) * root.offsetScale
  opacity: TransparencyState.transparent ? 1 : 1 - root.offsetScale

  MouseArea {
    anchors.fill: parent
    enabled: root.swallowClicks
  }

  Flickable {
    id: flick
    anchors.fill: parent
    anchors.margins: Pixel.snap(14, root.dpr)
    contentWidth: flick.width
    contentHeight: qs.height
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    flickableDirection: Flickable.VerticalFlick

    QuickSettings {
      id: qs
      width: flick.width
      active: root.active
      onActivity: root.activity()
    }
  }

  component Label: Text {
    renderType: Text.NativeRendering
    textFormat: Text.PlainText
    font.family: Theme.fontFamily
  }

  component QuickSettings: ColumnLayout {
    id: root

    spacing: M3.paddingSmall

    property string pwFor: ""
    property bool appsExpanded: false
    property bool active: true
    onActiveChanged: {
      if (active) {
        Network.expanded = false
        root.appsExpanded = false
      }
    }

    signal activity()

    readonly property var sinkInputs: !root.active ? [] : (Pipewire.nodes.values || []).filter(n => n && n.isStream && n.audio && n.isSink)

    PwObjectTracker {
      objects: root.active ? root.sinkInputs : []
    }

    function submitPw() {
      if (root.pwFor === "")
        return
      Network.connectTo(root.pwFor, pwInput.text)
      root.pwFor = ""
    }

    Timer {
      running: Network.wifiPresent && Network.wifiToggleChecked && root.active
      interval: 15000
      repeat: true
      triggeredOnStart: true
      onTriggered: Network.scan()
    }

    Label {
      Layout.fillWidth: true
      text: "Quick Settings"
      color: M3.surfaceOn
      font.pixelSize: 11
      font.weight: Font.Medium
      font.letterSpacing: 1
      horizontalAlignment: Text.AlignHCenter
    }

    RowLayout {
      Layout.fillWidth: true
      spacing: 10
      Item {
        Layout.preferredWidth: 20
        Layout.minimumWidth: 20
        Layout.maximumWidth: 20
        Layout.preferredHeight: 20
        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: Audio.icon
          size: 20
          color: M3.surfaceOn
        }
        MouseArea {
          anchors.fill: parent
          cursorShape: Qt.PointingHandCursor
          onClicked: Audio.toggleMute()
        }
      }
      CSlider {
        id: volSlider
        Layout.fillWidth: true
        wheelStep: 0.05
        wavy: true
        value: Audio.vol < 0 ? 0 : Audio.vol / 100
        onUserSet: v => Audio.setVol(v * 100)
      }
      Label {
        text: Math.round(volSlider.shown * 100) + "%"
        color: M3.surfaceOn
        font.pixelSize: 11
        font.weight: Font.Medium
        font.features: ({ "tnum": 1 })
        Layout.preferredWidth: 40
        Layout.minimumWidth: 40
        Layout.maximumWidth: 40
        horizontalAlignment: Text.AlignRight
      }
    }

    RowLayout {
      Layout.fillWidth: true
      spacing: 10
      Item {
        Layout.preferredWidth: 20
        Layout.minimumWidth: 20
        Layout.maximumWidth: 20
        Layout.preferredHeight: 20
        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: Audio.micIcon
          size: 20
          color: M3.surfaceOn
        }
        MouseArea {
          anchors.fill: parent
          cursorShape: Qt.PointingHandCursor
          onClicked: Audio.toggleMicMute()
        }
      }
      CSlider {
        id: micSlider
        Layout.fillWidth: true
        wheelStep: 0.05
        wavy: true
        value: Audio.micVol < 0 ? 0 : Audio.micVol / 100
        onUserSet: v => Audio.setMicVol(v * 100)
      }
      Label {
        text: Math.round(micSlider.shown * 100) + "%"
        color: M3.surfaceOn
        font.pixelSize: 11
        font.weight: Font.Medium
        font.features: ({ "tnum": 1 })
        Layout.preferredWidth: 40
        Layout.minimumWidth: 40
        Layout.maximumWidth: 40
        horizontalAlignment: Text.AlignRight
      }
    }

    RowLayout {
      visible: BrightnessState.available
      Layout.fillWidth: true
      spacing: 10
      Item {
        Layout.preferredWidth: 20
        Layout.minimumWidth: 20
        Layout.maximumWidth: 20
        Layout.preferredHeight: 20
        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: BrightnessState.bright < 0.25 ? "brightness-low" : "brightness"
          size: 20
          color: M3.surfaceOn
        }
      }
      CSlider {
        id: brightSlider
        Layout.fillWidth: true
        value: BrightnessState.bright < 0 ? 0 : BrightnessState.bright
        onUserSet: v => BrightnessState.set(v)
      }
      Label {
        text: BrightnessState.bright < 0 ? "" : Math.round(brightSlider.shown * 100) + "%"
        color: M3.surfaceOn
        font.pixelSize: 11
        font.weight: Font.Medium
        font.features: ({ "tnum": 1 })
        Layout.preferredWidth: 40
        Layout.minimumWidth: 40
        Layout.maximumWidth: 40
        horizontalAlignment: Text.AlignRight
      }
    }

    RowLayout {
      visible: root.sinkInputs.length > 0
      Layout.fillWidth: true
      spacing: 8
      Item { Layout.fillWidth: true }
      IconBtn {
        implicitWidth: 18
        implicitHeight: 18
        icon: root.appsExpanded ? "pan-up" : "pan-down"
        iconSize: 14
        onClicked: root.appsExpanded = !root.appsExpanded
      }
    }

    Flickable {
      id: appsFlick
      Layout.fillWidth: true
      Layout.preferredHeight: root.appsExpanded ? Math.min(appsCol.implicitHeight, 150) : 0
      visible: root.appsExpanded || height > 0.5
      Behavior on Layout.preferredHeight {
        NumberAnimation {
          duration: 180
          easing.type: Easing.OutCubic
        }
      }
      contentWidth: width
      contentHeight: appsCol.height
      clip: true
      boundsBehavior: Flickable.StopAtBounds
      flickableDirection: Flickable.VerticalFlick
      ColumnLayout {
        id: appsCol
        width: parent.width
        spacing: 6
        Repeater {
          model: root.sinkInputs
          delegate: RowLayout {
            required property var modelData
            Layout.fillWidth: true
            spacing: 8
            Label {
              Layout.preferredWidth: 110
              Layout.minimumWidth: 110
              Layout.maximumWidth: 110
              text: {
                const p = modelData.properties || {}
                return (p["application.name"] || modelData.description || modelData.name || "app").toString().slice(0, 22)
              }
              color: M3.surfaceOn
              font.pixelSize: 10
              elide: Text.ElideRight
            }
            Item {
              Layout.preferredWidth: 16
              Layout.preferredHeight: 16
              QIcon {
                x: (parent.width - width) / 2
                y: (parent.height - height) / 2
                name: modelData.audio && modelData.audio.muted ? "audio-volume-muted" : "audio-volume-high"
                size: 16
                color: M3.surfaceOn
              }
              MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: if (modelData.audio) modelData.audio.muted = !modelData.audio.muted
              }
            }
            CSlider {
              Layout.fillWidth: true
              wheelStep: 0.05
              wavy: true
              value: modelData.audio ? modelData.audio.volume : 0
              onUserSet: v => { if (modelData.audio) modelData.audio.volume = Math.max(0, Math.min(1.5, v)) }
            }
            Label {
              text: modelData.audio ? Math.round(modelData.audio.volume * 100) + "%" : ""
              color: M3.surfaceOn
              font.pixelSize: 10
              Layout.preferredWidth: 32
              horizontalAlignment: Text.AlignRight
            }
          }
        }
      }
    }

    ColumnLayout {
      Layout.fillWidth: true
      spacing: 6

      Repeater {
        model: Network.ethDevices
        delegate: RowLayout {
          required property var modelData
          Layout.fillWidth: true
          spacing: 10
          Item {
            Layout.preferredWidth: 20
            Layout.minimumWidth: 20
            Layout.maximumWidth: 20
            Layout.preferredHeight: 20
            QIcon {
              x: (parent.width - width) / 2
              y: (parent.height - height) / 2
              name: "network-wired"
              size: 20
              color: Network.ethChecked(modelData.name) ? M3.surfaceOn : M3.surfaceVariantOn
            }
          }
          Label {
            text: modelData.name
            color: Network.ethChecked(modelData.name) ? M3.surfaceOn : M3.surfaceVariantOn
            font.pixelSize: 12
            font.weight: Font.Medium
            elide: Text.ElideRight
            Layout.maximumWidth: 220
            Layout.fillWidth: true
          }
          Item {
            Layout.fillWidth: true
          }
          CToggle {
            id: ethToggle

            checked: Network.ethChecked(modelData.name)
            enabled: modelData.state !== "unavailable" && modelData.state !== "unmanaged"
            onToggled: Network.setEthernet(modelData.name, ethToggle.checked)
          }
          Item {
            Layout.preferredWidth: 18
            Layout.minimumWidth: 18
            Layout.maximumWidth: 18
            Layout.preferredHeight: 18
          }
        }
      }

      Item {
        Layout.fillWidth: true
        implicitHeight: wifiRow.implicitHeight
        visible: Network.wifiPresent
        MouseArea {
          anchors.fill: parent
          onClicked: {
            if (!Network.wifiToggleChecked)
              Network.toggleWifi()
            else
              Network.expanded = !Network.expanded
          }
        }
        RowLayout {
          id: wifiRow
          anchors.fill: parent
          spacing: 10
          Item {
            Layout.preferredWidth: 20
            Layout.minimumWidth: 20
            Layout.maximumWidth: 20
            Layout.preferredHeight: 20
            QIcon {
              x: (parent.width - width) / 2
              y: (parent.height - height) / 2
              name: Network.wifiToggleChecked ? Network.sigIcon(Network.sig) : "wifi-off"
              size: 20
              color: Network.wifiToggleChecked ? M3.surfaceOn : M3.surfaceVariantOn
            }
          }
          Label {
            text: Network.ssid !== "" ? Network.ssid : (Network.wifiToggleChecked ? "Wi-Fi on" : "Wi-Fi off")
            color: Network.wifiToggleChecked ? M3.surfaceOn : M3.surfaceVariantOn
            font.pixelSize: 12
            font.weight: Font.Medium
            elide: Text.ElideRight
            Layout.maximumWidth: 220
            Layout.fillWidth: true
          }
          Item {
            Layout.fillWidth: true
          }
          CToggle {
            id: wifiToggle

            checked: Network.wifiToggleChecked
            onToggled: Network.toggleWifi()
          }
          IconBtn {
            implicitWidth: 18
            implicitHeight: 18
            icon: Network.expanded ? "pan-up" : "pan-down"
            iconSize: 14
            visible: Network.wifiToggleChecked
            onClicked: Network.expanded = !Network.expanded
          }
        }
      }

      Item {
        id: wifiPanel
        readonly property bool shown: Network.wifiPresent && Network.wifiToggleChecked && Network.expanded
        Layout.fillWidth: true
        Layout.preferredHeight: shown ? Math.min(wifiInner.implicitHeight, 220) : 0
        visible: shown || height > 0.5
        Behavior on Layout.preferredHeight {
          NumberAnimation {
            duration: 180
            easing.type: Easing.OutCubic
          }
        }
        clip: true

        ColumnLayout {
          id: wifiInner
          anchors.top: parent.top
          anchors.left: parent.left
          anchors.right: parent.right
          spacing: 4

          RowLayout {
            Layout.fillWidth: true
            Label {
              text: "Networks"
              color: M3.surfaceVariantOn
              font.pixelSize: 10
              font.letterSpacing: 1
            }
            Label {
              text: Network.connecting !== "" ? "connecting to " + Network.connecting : (Network.scanning ? "scanning" : "")
              color: M3.surfaceVariantOn
              font.pixelSize: 10
              Layout.leftMargin: 6
              Layout.fillWidth: text !== ""
              Layout.maximumWidth: 150
              elide: Text.ElideRight
            }
            Item {
              Layout.fillWidth: true
            }
            Label {
              text: Network.lastError
              color: M3.error
              font.pixelSize: 10
              visible: Network.lastError !== ""
              Layout.maximumWidth: 120
              elide: Text.ElideRight
            }
            IconBtn {
              implicitWidth: 18
              implicitHeight: 18
              icon: "refresh"
              iconSize: 14
              onClicked: Network.scan()
            }
          }

          ColumnLayout {
            visible: root.pwFor !== ""
            Layout.fillWidth: true
            spacing: 4
            Label {
              text: "password for " + root.pwFor
              color: M3.surfaceVariantOn
              font.pixelSize: 10
            }
            Rectangle {
              Layout.fillWidth: true
              implicitHeight: 22
              radius: M3.shapeSmall
              color: M3.surfaceContainerHighest
              border.color: pwInput.activeFocus ? M3.primary : M3.outline
              border.width: Pixel.hairline(root.dpr)
              TextInput {
                id: pwInput
                anchors.fill: parent
                anchors.margins: 4
                renderType: TextInput.QtRendering
                echoMode: TextInput.Password
                color: M3.surfaceOn
                selectionColor: M3.alpha(M3.primary, 0.4)
                selectedTextColor: M3.primaryOn
                font.pixelSize: 11
                clip: true
                onVisibleChanged: {
                  if (visible)
                    forceActiveFocus()
                }
                onTextChanged: root.activity()
                Keys.onPressed: root.activity()
                Keys.onReturnPressed: root.submitPw()
                Keys.onEnterPressed: root.submitPw()
                Keys.onEscapePressed: {
                  root.pwFor = ""
                  text = ""
                }
              }
            }
            RowLayout {
              spacing: 6
              layoutDirection: Qt.RightToLeft
              Rectangle {
                implicitWidth: 54
                implicitHeight: 20
                radius: M3.shapeFull
                color: pwOkMa.pressed ? M3.primary : M3.secondaryContainer
                border.color: M3.outlineVariant
                border.width: Pixel.hairline(root.dpr)
                Label {
                  anchors.centerIn: parent
                  text: "connect"
                  color: pwOkMa.pressed ? M3.primaryOn : M3.secondaryContainerOn
                  font.pixelSize: 9
                }
                MouseArea {
                  id: pwOkMa
                  anchors.fill: parent
                  cursorShape: Qt.PointingHandCursor
                  onClicked: root.submitPw()
                }
              }
              Rectangle {
                implicitWidth: 48
                implicitHeight: 20
                radius: M3.shapeFull
                color: pwNoMa.pressed ? M3.surfaceContainerHighest : "transparent"
                border.color: M3.outlineVariant
                border.width: Pixel.hairline(root.dpr)
                Label {
                  anchors.centerIn: parent
                  text: "cancel"
                  color: M3.primary
                  font.pixelSize: 9
                }
                MouseArea {
                  id: pwNoMa
                  anchors.fill: parent
                  cursorShape: Qt.PointingHandCursor
                  onClicked: {
                    root.pwFor = ""
                    pwInput.text = ""
                  }
                }
              }
            }
          }

          Flickable {
            id: netFlick
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(netCol.height, 150)
            clip: true
            contentWidth: netFlick.width
            contentHeight: netCol.height
            boundsBehavior: Flickable.StopAtBounds
            flickableDirection: Flickable.VerticalFlick
            ColumnLayout {
              id: netCol
              width: netFlick.width
              spacing: 3
              Repeater {
                model: Network.networks
                delegate: Item {
                  required property var modelData
                  readonly property bool isActive: modelData.active || modelData.ssid === Network.activeSsid
                  readonly property bool isConnecting: Network.connecting === modelData.ssid
                  readonly property bool needsPw: modelData.secure && (Network.knownSsids.indexOf(modelData.ssid) < 0 || modelData.ssid === Network.failedSsid)
                  Layout.fillWidth: true
                  implicitHeight: 20
                  MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                      if (Network.connecting !== "" || isActive)
                        return
                      if (needsPw) {
                        root.pwFor = modelData.ssid
                        pwInput.text = ""
                      } else {
                        Network.connectTo(modelData.ssid, "")
                      }
                    }
                  }
                  RowLayout {
                    anchors.fill: parent
                    spacing: 8
                    Item {
                      Layout.preferredWidth: 13
                      Layout.preferredHeight: 13
                      QIcon {
                        x: (parent.width - width) / 2
                        y: (parent.height - height) / 2
                        name: isConnecting ? Network.sigIcon(connAnim.step * 25) : Network.sigIcon(modelData.sig)
                        size: 13
                        color: (isActive || isConnecting) ? M3.surfaceOn : M3.surfaceVariantOn
                      }
                    }
                    Label {
                      text: modelData.ssid
                      color: (isActive || isConnecting) ? M3.surfaceOn : M3.surfaceVariantOn
                      font.pixelSize: 11
                      elide: Text.ElideRight
                      Layout.fillWidth: true
                    }
                    Item {
                      Layout.preferredWidth: 12
                      Layout.preferredHeight: 12
                      visible: isActive || needsPw
                      QIcon {
                        x: (parent.width - width) / 2
                        y: (parent.height - height) / 2
                        name: isActive ? "check" : (needsPw ? "wifi-lock" : "")
                        size: 12
                        color: isActive ? M3.surfaceOn : M3.surfaceVariantOn
                      }
                    }
                    IconBtn {
                      implicitWidth: 16
                      implicitHeight: 16
                      icon: "trash"
                      iconSize: 12
                      visible: Network.knownSsids.indexOf(modelData.ssid) >= 0
                      onClicked: Network.forget(modelData.ssid)
                    }
                  }
                }
              }
            }
          }
        }
      }
    }

    Timer {
      id: connAnim
      running: Network.connecting !== ""
      interval: 250
      repeat: true
      property int step: 0
      onRunningChanged: if (running) step = 0
      onTriggered: step = (step + 1) % 5
    }
    RowLayout {
      Layout.fillWidth: true
      spacing: 10
      Item {
        Layout.preferredWidth: 20
        Layout.preferredHeight: 20
        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: "shutdown"
          size: 20
          color: M3.surfaceOn
        }
        MouseArea {
          id: powerMa
          anchors.fill: parent
          hoverEnabled: true
          cursorShape: Qt.PointingHandCursor
          onClicked: {
            ControlState.close()
            Quickshell.execDetached(["sharkshell", "ipc", "call", "power", "toggle"])
          }
        }
      }
      Item { Layout.fillWidth: true }
    }
  }
}
