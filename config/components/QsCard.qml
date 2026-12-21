import QtQuick
import QtQuick.Window
import Quickshell
import QtQuick.Layouts
import Quickshell.Bluetooth
import qs.services
import qs.utils

Rectangle {
  id: card

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
  readonly property color qsTile: M3.surfaceContainerHighest
  readonly property color qsAccent: M3.primary
  readonly property color qsAccentForeground: M3.primaryOn
  readonly property color qsOn: M3.surfaceOn
  readonly property color qsMuted: M3.surfaceVariantOn
  readonly property color qsError: M3.error
  readonly property color qsTrack: M3.secondaryContainer
  readonly property color qsTrackForeground: M3.secondaryContainerOn
  readonly property color qsDivider: M3.outlineVariant
  readonly property string qsFont: Theme.googleFontFamily

  property bool active: true
  property bool swallowClicks: false
  property bool open: false
  property bool surfaceBlur: true
  property real restY: 0
  readonly property real contentHeight: qs.implicitHeight
  readonly property bool shown: card.offsetScale < 1
  property real offsetScale: card.open ? 0 : 1
  Behavior on offsetScale {
    Anim {}
  }

  signal activity()

  color: M3.overlay(M3.surfaceContainerLow, card.surfaceBlur ? Theme.surfaceAlpha : 1)
  border.color: M3.borderActive
  border.width: Pixel.hairline(card.dpr)
  radius: M3.shapeExtraLarge
  antialiasing: true
  clip: true

  y: card.restY - (card.height + card.restY + 8) * card.offsetScale
  opacity: TransparencyState.transparent ? 1 : 1 - card.offsetScale

  MouseArea {
    anchors.fill: parent
    enabled: card.swallowClicks
  }

  Flickable {
    id: flick
    anchors.fill: parent
    anchors.margins: Pixel.snap(16, card.dpr)
    contentWidth: flick.width
    contentHeight: qs.height
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    flickableDirection: Flickable.VerticalFlick

    ColumnLayout {
      id: qs
      width: flick.width
      spacing: 10

      property bool active: card.active
      property string pwFor: ""
      readonly property bool bluetoothAvailable: !!Bluetooth.defaultAdapter
      readonly property bool bluetoothOn: qs.bluetoothAvailable && Bluetooth.defaultAdapter.enabled
      readonly property string userInitial: {
        const user = Quickshell.env("USER") || "M"
        return user.charAt(0).toUpperCase()
      }

      onActiveChanged: {
        if (active) {
          Network.expanded = false
          qs.pwFor = ""
        }
      }

      function toggleBluetooth() {
        const adapter = Bluetooth.defaultAdapter
        if (adapter)
          adapter.enabled = !adapter.enabled
      }

      function submitPw() {
        if (qs.pwFor === "")
          return
        Network.connectTo(qs.pwFor, pwInput.text)
        qs.pwFor = ""
      }

      Timer {
        running: Network.wifiPresent && Network.wifiToggleChecked && qs.active
        interval: 15000
        repeat: true
        triggeredOnStart: true
        onTriggered: Network.scan()
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 30
        spacing: 4

        RoundIconButton {
          diameter: 30
          iconSize: 19
          icon: "settings"
          fgColor: card.qsOn
          onClicked: {
            card.activity()
            SettingsState.openTab(0, Window.window)
          }
        }

        Item {
          Layout.fillWidth: true
          Layout.preferredHeight: 1
        }

        RoundIconButton {
          diameter: 30
          iconSize: 19
          icon: "shutdown"
          fgColor: card.qsOn
          onClicked: {
            card.activity()
            ControlState.close()
            Quickshell.execDetached(["sharkshell", "ipc", "call", "power", "toggle"])
          }
        }

        RoundIconButton {
          diameter: 30
          iconSize: 20
          icon: "expand-more"
          fgColor: card.qsOn
          onClicked: {
            card.activity()
            ControlState.close()
          }
        }
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 42
        spacing: 10

        ExpressiveSlider {
          Layout.fillWidth: true
          Layout.preferredHeight: 30
          Layout.alignment: Qt.AlignVCenter
          icon: Audio.micMuted ? "mic-muted" : "mic"
          value: Audio.micVol < 0 ? 0 : Audio.micVol / 100
          accent: card.qsAccent
          accentForeground: card.qsAccentForeground
          trackForeground: card.qsTrackForeground
          trackColor: card.qsTrack
          iconClickable: true
          onMoved: v => Audio.setMicVol(v * 100)
          onIconClicked: Audio.toggleMicMute()
          onInteracted: card.activity()
        }

        Rectangle {
          Layout.preferredWidth: 1
          Layout.preferredHeight: 26
          Layout.alignment: Qt.AlignVCenter
          color: card.qsDivider
        }

        Rectangle {
          id: avatarButton
          implicitWidth: 42
          implicitHeight: 42
          Layout.preferredWidth: 42
          Layout.preferredHeight: 42
          Layout.alignment: Qt.AlignVCenter
          radius: width / 2
          color: card.qsTile
          clip: true
          scale: avatarLayer.pressed ? 0.94 : 1

          Behavior on scale {
            Anim {
              type: Anim.FastSpatial
            }
          }

          StateLayer {
            id: avatarLayer
            anchors.fill: parent
            color: card.qsAccent
            onClicked: {
              card.activity()
              SettingsState.openTab(2, Window.window)
            }
          }

          QIcon {
            anchors.centerIn: parent
            name: "new-releases"
            size: 40
            color: card.qsAccent
          }

          Rectangle {
            anchors.centerIn: parent
            width: 25
            height: 25
            radius: width / 2
            color: card.qsTile
          }

          Text {
            anchors.centerIn: parent
            text: qs.userInitial
            color: card.qsAccent
            renderType: Text.NativeRendering
            font.family: card.qsFont
            font.pixelSize: 16
            font.weight: Font.Bold
          }
        }
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 30
        spacing: 10

        ExpressiveSlider {
          Layout.fillWidth: true
          Layout.preferredHeight: 30
          Layout.alignment: Qt.AlignVCenter
          icon: Audio.icon
          value: Audio.vol < 0 ? 0 : Audio.vol / 100
          accent: card.qsAccent
          accentForeground: card.qsAccentForeground
          trackForeground: card.qsTrackForeground
          trackColor: card.qsTrack
          iconClickable: true
          onMoved: v => Audio.setVol(v * 100)
          onIconClicked: Audio.toggleMute()
          onInteracted: card.activity()
        }

        Rectangle {
          Layout.preferredWidth: 1
          Layout.preferredHeight: 22
          Layout.alignment: Qt.AlignVCenter
          color: card.qsDivider
        }

        RoundIconButton {
          diameter: 30
          iconSize: 20
          icon: "more-vert"
          bgColor: card.qsAccent
          fgColor: card.qsAccentForeground
          Layout.alignment: Qt.AlignVCenter
          onClicked: {
            card.activity()
            SettingsState.openTab(1, Window.window)
          }
        }
      }

      RowLayout {
        visible: BrightnessState.available
        Layout.fillWidth: true
        Layout.preferredHeight: 30
        spacing: 10

        ExpressiveSlider {
          Layout.fillWidth: true
          Layout.preferredHeight: 30
          Layout.alignment: Qt.AlignVCenter
          icon: BrightnessState.bright < 0.25 ? "brightness-low" : "brightness-high"
          value: BrightnessState.bright < 0 ? 0 : BrightnessState.bright
          accent: card.qsAccent
          accentForeground: card.qsAccentForeground
          trackForeground: card.qsTrackForeground
          trackColor: card.qsTrack
          onMoved: v => BrightnessState.set(v)
          onInteracted: card.activity()
        }
      }

      RowLayout {
        visible: Network.wifiPresent || qs.bluetoothAvailable
        Layout.fillWidth: true
        Layout.preferredHeight: 40
        spacing: 8

        TileButton {
          visible: Network.wifiPresent
          Layout.fillWidth: true
          Layout.fillHeight: true
          icon: Network.wifiToggleChecked ? Network.sigIcon(Network.sig) : "wifi-off"
          label: "Wi-Fi"
          checked: Network.wifiToggleChecked
          accent: card.qsAccent
          accentForeground: card.qsAccentForeground
          tileColor: card.qsTile
          tileForeground: card.qsOn
          onCircleClicked: {
            card.activity()
            Network.toggleWifi()
          }
          onBodyClicked: {
            card.activity()
            if (!Network.wifiToggleChecked)
              Network.toggleWifi()
            Network.expanded = !Network.expanded
          }
        }

        TileButton {
          visible: qs.bluetoothAvailable
          Layout.fillWidth: true
          Layout.fillHeight: true
          icon: qs.bluetoothOn ? "bluetooth" : "bluetooth-off"
          label: "Bluetooth"
          checked: qs.bluetoothOn
          accent: card.qsAccent
          accentForeground: card.qsAccentForeground
          tileColor: card.qsTile
          tileForeground: card.qsOn
          onCircleClicked: {
            card.activity()
            qs.toggleBluetooth()
          }
          onBodyClicked: {
            card.activity()
            qs.toggleBluetooth()
          }
        }
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 40
        spacing: 8

        TileButton {
          Layout.fillWidth: true
          Layout.fillHeight: true
          icon: "do-not-disturb-on"
          label: "Modes"
          checked: NotificationServer.dnd
          accent: card.qsAccent
          accentForeground: card.qsAccentForeground
          tileColor: card.qsTile
          tileForeground: card.qsOn
          onCircleClicked: {
            card.activity()
            NotificationServer.toggleDnd()
          }
          onBodyClicked: {
            card.activity()
            NotificationServer.toggleDnd()
          }
        }

        Repeater {
          model: Network.ethDevices
          delegate: TileButton {
            required property var modelData

            Layout.fillWidth: true
            Layout.fillHeight: true
            icon: "network-wired"
            label: modelData.name
            checked: Network.ethChecked(modelData.name)
            interactive: modelData.state !== "unavailable" && modelData.state !== "unmanaged"
            accent: card.qsAccent
            accentForeground: card.qsAccentForeground
            tileColor: card.qsTile
            tileForeground: card.qsOn
            onCircleClicked: {
              card.activity()
              Network.setEthernet(modelData.name, !Network.ethChecked(modelData.name))
            }
            onBodyClicked: {
              card.activity()
              Network.setEthernet(modelData.name, !Network.ethChecked(modelData.name))
            }
          }
        }
      }

      Item {
        id: wifiPanel
        readonly property bool shown: Network.wifiPresent && Network.wifiToggleChecked && Network.expanded
        Layout.fillWidth: true
        Layout.preferredHeight: shown ? wifiCard.implicitHeight : 0
        visible: shown || height > 0.5
        clip: true

        Behavior on Layout.preferredHeight {
          NumberAnimation {
            duration: 200
            easing.type: Easing.OutCubic
          }
        }

        Rectangle {
          id: wifiCard
          anchors.top: parent.top
          anchors.left: parent.left
          anchors.right: parent.right
          implicitHeight: wifiInner.implicitHeight + 20
          height: implicitHeight
          radius: 20
          color: card.qsTile
          clip: true

          ColumnLayout {
            id: wifiInner
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 10
            spacing: 6

            RowLayout {
              Layout.fillWidth: true
              spacing: 6

              Label {
                text: "Networks"
                color: card.qsOn
                font.pixelSize: 12
                font.weight: Font.DemiBold
                Layout.alignment: Qt.AlignVCenter
              }

              Label {
                text: Network.connecting !== "" ? "connecting to " + Network.connecting : (Network.scanning ? "scanning" : "")
                color: card.qsMuted
                font.pixelSize: 11
                visible: text !== ""
                Layout.fillWidth: text !== ""
                Layout.maximumWidth: 130
                elide: Text.ElideRight
                Layout.alignment: Qt.AlignVCenter
              }

              Item {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
              }

              Label {
                text: Network.lastError
                color: card.qsError
                font.pixelSize: 10
                visible: text !== ""
                Layout.maximumWidth: 100
                elide: Text.ElideRight
                Layout.alignment: Qt.AlignVCenter
              }

              RoundIconButton {
                diameter: 26
                iconSize: 16
                icon: "refresh"
                fgColor: card.qsOn
                onClicked: {
                  card.activity()
                  Network.scan()
                }
              }

              RoundIconButton {
                diameter: 26
                iconSize: 16
                icon: "pan-up"
                fgColor: card.qsOn
                onClicked: {
                  card.activity()
                  Network.expanded = false
                }
              }
            }

            ColumnLayout {
              id: pwForm
              visible: qs.pwFor !== ""
              Layout.fillWidth: true
              spacing: 6
              onVisibleChanged: {
                if (visible)
                  pwInput.forceActiveFocus()
              }

              Label {
                text: "Password for " + qs.pwFor
                color: card.qsOn
                font.pixelSize: 11
                font.weight: Font.Medium
                elide: Text.ElideRight
                Layout.fillWidth: true
              }

              Rectangle {
                Layout.fillWidth: true
                implicitHeight: 30
                radius: 15
                color: card.qsTrack
                border.color: pwInput.activeFocus ? card.qsAccent : "transparent"
                border.width: pwInput.activeFocus ? 1.5 : 0

                TextInput {
                  id: pwInput
                  anchors.fill: parent
                  anchors.leftMargin: 12
                  anchors.rightMargin: 12
                  renderType: TextInput.QtRendering
                  echoMode: TextInput.Password
                  color: card.qsOn
                  selectionColor: card.qsAccent
                  selectedTextColor: card.qsAccentForeground
                  font.family: card.qsFont
                  font.pixelSize: 12
                  verticalAlignment: TextInput.AlignVCenter
                  clip: true
                  onVisibleChanged: {
                    if (visible)
                      forceActiveFocus()
                  }
                  onTextChanged: if (qs.pwFor !== "") card.activity()
                  Keys.onPressed: card.activity()
                  Keys.onReturnPressed: qs.submitPw()
                  Keys.onEnterPressed: qs.submitPw()
                  Keys.onEscapePressed: {
                    qs.pwFor = ""
                    text = ""
                  }
                }
              }

              RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Item {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 1
                }

                Rectangle {
                  implicitWidth: 64
                  implicitHeight: 28
                  radius: 14
                  color: cancelMa.pressed ? card.qsTrack : "transparent"

                  Label {
                    anchors.centerIn: parent
                    text: "Cancel"
                    color: card.qsAccent
                    font.pixelSize: 12
                    font.weight: Font.Medium
                  }

                  MouseArea {
                    id: cancelMa
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                      card.activity()
                      qs.pwFor = ""
                      pwInput.text = ""
                    }
                  }
                }

                Rectangle {
                  implicitWidth: 76
                  implicitHeight: 28
                  radius: 14
                  color: connectMa.pressed ? Qt.darker(card.qsAccent, 1.15) : card.qsAccent

                  Label {
                    anchors.centerIn: parent
                    text: "Connect"
                    color: card.qsAccentForeground
                    font.pixelSize: 12
                    font.weight: Font.Medium
                  }

                  MouseArea {
                    id: connectMa
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                      card.activity()
                      qs.submitPw()
                    }
                  }
                }
              }
            }

            Flickable {
              id: netFlick
              Layout.fillWidth: true
              Layout.preferredHeight: Math.min(netCol.implicitHeight, 150)
              visible: Network.networks.length > 0
              clip: true
              contentWidth: netFlick.width
              contentHeight: netCol.implicitHeight
              boundsBehavior: Flickable.StopAtBounds
              flickableDirection: Flickable.VerticalFlick

              ColumnLayout {
                id: netCol
                width: netFlick.width
                spacing: 2

                Repeater {
                  model: Network.networks
                  delegate: Rectangle {
                    required property var modelData
                    readonly property bool isActive: modelData.active || modelData.ssid === Network.activeSsid
                    readonly property bool isConnecting: Network.connecting === modelData.ssid
                    readonly property bool needsPw: modelData.secure && (Network.knownSsids.indexOf(modelData.ssid) < 0 || modelData.ssid === Network.failedSsid)

                    Layout.fillWidth: true
                    implicitHeight: 28
                    radius: 14
                    color: netMa.containsMouse ? card.qsTrack : "transparent"

                    MouseArea {
                      id: netMa
                      anchors.fill: parent
                      hoverEnabled: true
                      cursorShape: Qt.PointingHandCursor
                      onClicked: {
                        card.activity()
                        if (Network.connecting !== "" || isActive)
                          return
                        if (needsPw) {
                          qs.pwFor = modelData.ssid
                          pwInput.text = ""
                        } else {
                          Network.connectTo(modelData.ssid, "")
                        }
                      }
                    }

                    RowLayout {
                      anchors.fill: parent
                      anchors.leftMargin: 8
                      anchors.rightMargin: 6
                      spacing: 8

                      Item {
                        Layout.preferredWidth: 16
                        Layout.preferredHeight: 16
                        Layout.alignment: Qt.AlignVCenter

                        QIcon {
                          anchors.centerIn: parent
                          name: isConnecting ? Network.sigIcon(connAnim.step * 25) : Network.sigIcon(modelData.sig)
                          size: 14
                          color: (isActive || isConnecting) ? card.qsAccent : card.qsMuted
                        }
                      }

                      Label {
                        text: modelData.ssid
                        color: (isActive || isConnecting) ? card.qsOn : card.qsMuted
                        font.pixelSize: 12
                        font.weight: (isActive || isConnecting) ? Font.Medium : Font.Normal
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                      }

                      Item {
                        Layout.preferredWidth: 14
                        Layout.preferredHeight: 14
                        Layout.alignment: Qt.AlignVCenter
                        visible: isActive || needsPw

                        QIcon {
                          anchors.centerIn: parent
                          name: isActive ? "check" : "wifi-lock"
                          size: 13
                          color: isActive ? card.qsAccent : card.qsMuted
                        }
                      }

                      RoundIconButton {
                        diameter: 22
                        iconSize: 13
                        icon: "trash"
                        fgColor: card.qsMuted
                        visible: Network.knownSsids.indexOf(modelData.ssid) >= 0
                        onClicked: {
                          card.activity()
                          Network.forget(modelData.ssid)
                        }
                      }
                    }
                  }
                }
              }
            }

            Label {
              visible: Network.networks.length === 0
              Layout.fillWidth: true
              horizontalAlignment: Text.AlignHCenter
              text: Network.scanning ? "Scanning..." : "No networks found"
              color: card.qsMuted
              font.pixelSize: 11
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
    }
  }

  component Label: Text {
    renderType: Text.NativeRendering
    textFormat: Text.PlainText
    font.family: Theme.googleFontFamily
    color: M3.surfaceOn
    verticalAlignment: Text.AlignVCenter

    Behavior on color {
      ColorAnimation {
        duration: M3.motionExpressiveFastEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveFastEffects
      }
    }
  }

  component TileIcon: Item {
    id: ti

    property string icon
    property int size: 20
    property bool checked: false
    property color activeColor: M3.primaryOn
    property color inactiveColor: M3.surfaceOn

    implicitWidth: size
    implicitHeight: size

    QIcon {
      anchors.centerIn: parent
      name: ti.icon
      size: ti.size
      color: ti.inactiveColor
      opacity: ti.checked ? 0 : 1

      Behavior on opacity {
        NumberAnimation {
          duration: M3.motionExpressiveFastEffects
          easing.type: Easing.OutCubic
        }
      }
    }

    QIcon {
      anchors.centerIn: parent
      name: ti.icon
      size: ti.size
      color: ti.activeColor
      opacity: ti.checked ? 1 : 0

      Behavior on opacity {
        NumberAnimation {
          duration: M3.motionExpressiveFastEffects
          easing.type: Easing.OutCubic
        }
      }
    }
  }

  component RoundIconButton: Rectangle {
    id: rb

    property string icon
    property int iconSize: 20
    property int diameter: 30
    property color bgColor: "transparent"
    property color fgColor: M3.surfaceOn

    signal clicked()

    implicitWidth: diameter
    implicitHeight: diameter
    radius: width / 2
    color: bgColor
    scale: stateLayer.pressed ? 0.93 : 1

    Behavior on scale {
      Anim {
        type: Anim.FastSpatial
      }
    }

    Behavior on color {
      ColorAnimation {
        duration: M3.motionExpressiveFastEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveFastEffects
      }
    }

    StateLayer {
      id: stateLayer
      anchors.fill: parent
      color: rb.fgColor
      onClicked: rb.clicked()
    }

    QIcon {
      anchors.centerIn: parent
      name: rb.icon
      size: rb.iconSize
      color: rb.fgColor
    }
  }

  component TileButton: Rectangle {
    id: tb

    property string icon
    property string label: ""
    property bool checked: false
    property bool interactive: true
    property color accent: M3.primary
    property color accentForeground: M3.primaryOn
    property color tileColor: M3.surfaceContainerHighest
    property color tileForeground: M3.surfaceOn

    signal circleClicked()
    signal bodyClicked()

    implicitHeight: 40
    implicitWidth: 150
    radius: height / 2
    color: checked ? accent : tileColor
    opacity: interactive ? 1 : 0.5
    scale: (bodyLayer.pressed || circleLayer.pressed) ? 0.97 : 1

    Behavior on color {
      ColorAnimation {
        duration: M3.motionExpressiveDefaultEffects
        easing.type: Easing.BezierSpline
        easing.bezierCurve: M3.expressiveDefaultEffects
      }
    }

    Behavior on scale {
      Anim {
        type: Anim.FastSpatial
      }
    }

    StateLayer {
      id: bodyLayer
      anchors.fill: parent
      disabled: !tb.interactive
      color: tb.checked ? tb.accentForeground : tb.tileForeground
      onClicked: tb.bodyClicked()
    }

    Rectangle {
      id: iconCircle
      x: 5
      anchors.verticalCenter: parent.verticalCenter
      width: 30
      height: 30
      radius: 15
      color: tb.checked
        ? Qt.rgba(tb.accentForeground.r, tb.accentForeground.g, tb.accentForeground.b, 0.18)
        : Qt.rgba(tb.tileForeground.r, tb.tileForeground.g, tb.tileForeground.b, 0.08)

      Behavior on color {
        ColorAnimation {
          duration: M3.motionExpressiveDefaultEffects
          easing.type: Easing.BezierSpline
          easing.bezierCurve: M3.expressiveDefaultEffects
        }
      }

      StateLayer {
        id: circleLayer
        anchors.fill: parent
        disabled: !tb.interactive
        color: tb.checked ? tb.accentForeground : tb.tileForeground
        onClicked: tb.circleClicked()
      }

      TileIcon {
        anchors.centerIn: parent
        icon: tb.icon
        size: 20
        checked: tb.checked
        activeColor: tb.accentForeground
        inactiveColor: tb.tileForeground
      }
    }

    Label {
      anchors.left: iconCircle.right
      anchors.leftMargin: 8
      anchors.right: parent.right
      anchors.rightMargin: 12
      anchors.verticalCenter: parent.verticalCenter
      text: tb.label
      color: tb.checked ? tb.accentForeground : tb.tileForeground
      font.pixelSize: 13
      font.weight: Font.Medium
      elide: Text.ElideRight
      maximumLineCount: 1
    }
  }

  component ExpressiveSlider: Item {
    id: sroot

    property real value: 0
    property string icon: ""
    property int iconSize: 20
    property color accent: M3.primary
    property color accentForeground: M3.primaryOn
    property color trackForeground: M3.secondaryContainerOn
    property color trackColor: M3.secondaryContainer
    property bool iconClickable: false
    property bool dragging: false
    property bool held: false
    property real heldValue: 0
    property real dragValue: 0

    readonly property real clamped: isNaN(value) ? 0 : Math.max(0, Math.min(1, value))
    readonly property real shown: dragging ? dragValue : (held ? heldValue : clamped)
    readonly property real cornerRadius: height / 2
    readonly property real fillWidth: shown * width

    signal moved(real v)
    signal interacted()
    signal iconClicked()

    implicitHeight: 30

    onClampedChanged: {
      if (sroot.held && Math.abs(sroot.clamped - sroot.heldValue) <= 0.02) {
        sroot.held = false
        holdTimer.stop()
      }
    }

    function clamp01(v) {
      return Math.max(0, Math.min(1, v))
    }

    function applyAt(px) {
      const v = clamp01(px / Math.max(1, width))
      dragValue = v
      moved(v)
    }

    function beginDrag(px) {
      held = false
      holdTimer.stop()
      dragging = true
      ControlState.sliderDrags++
      applyAt(px)
    }

    function endDrag() {
      if (!dragging)
        return
      dragging = false
      if (ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
      if (Math.abs(clamped - dragValue) > 0.01) {
        heldValue = dragValue
        held = true
        holdTimer.restart()
      } else {
        held = false
      }
    }

    function wheelBy(delta) {
      const base = held ? heldValue : (dragging ? dragValue : clamped)
      const next = clamp01(base + delta)
      heldValue = next
      held = true
      holdTimer.restart()
      moved(next)
      interacted()
    }

    Timer {
      id: holdTimer
      interval: 2500
      onTriggered: sroot.held = false
    }

    Component.onDestruction: {
      if (sroot.dragging && ControlState.sliderDrags > 0)
        ControlState.sliderDrags--
    }

    Rectangle {
      anchors.fill: parent
      radius: sroot.cornerRadius
      color: sroot.trackColor
    }

    Rectangle {
      anchors.left: parent.left
      anchors.top: parent.top
      anchors.bottom: parent.bottom
      width: Math.max(0, Math.min(sroot.width, sroot.fillWidth))
      radius: sroot.cornerRadius
      color: sroot.accent

      Behavior on width {
        enabled: !sroot.dragging
        NumberAnimation {
          duration: M3.motionExpressiveFastEffects
          easing.type: Easing.BezierSpline
          easing.bezierCurve: M3.expressiveFastEffects
        }
      }
    }

    QIcon {
      anchors.right: parent.right
      anchors.rightMargin: 7
      anchors.verticalCenter: parent.verticalCenter
      name: sroot.icon
      size: sroot.iconSize
      color: sroot.fillWidth >= sroot.width - (sroot.iconSize + 12) ? sroot.accentForeground : sroot.trackForeground
    }

    MouseArea {
      anchors.fill: parent
      cursorShape: Qt.PointingHandCursor
      preventStealing: true
      onPressed: e => {
        sroot.beginDrag(e.x)
        sroot.interacted()
      }
      onPositionChanged: e => {
        if (sroot.dragging)
          sroot.applyAt(e.x)
      }
      onReleased: sroot.endDrag()
      onCanceled: {
        if (sroot.dragging) {
          sroot.dragging = false
          if (ControlState.sliderDrags > 0)
            ControlState.sliderDrags--
        }
        sroot.held = false
        holdTimer.stop()
      }
      onWheel: wheel => {
        if (wheel.angleDelta.y === 0)
          return
        wheel.accepted = true
        sroot.wheelBy(wheel.angleDelta.y > 0 ? 0.05 : -0.05)
      }
    }

    MouseArea {
      visible: sroot.iconClickable
      enabled: sroot.iconClickable
      anchors.right: parent.right
      anchors.rightMargin: 2
      anchors.verticalCenter: parent.verticalCenter
      width: sroot.iconSize + 10
      height: sroot.height
      cursorShape: Qt.PointingHandCursor
      preventStealing: true
      onClicked: {
        sroot.iconClicked()
        sroot.interacted()
      }
      onWheel: wheel => {
        if (wheel.angleDelta.y === 0)
          return
        wheel.accepted = true
        sroot.wheelBy(wheel.angleDelta.y > 0 ? 0.05 : -0.05)
      }
    }
  }
}
