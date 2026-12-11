import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Services.Pipewire

Item {
  id: root

  property bool shown: false

  signal choose(string action)
  property int activeTab: 0
  property int selIdx: 0
  property int hoverIdx: -1
  property int hoverTab: -1
  property int tabRepeatInterval: 200
  property int tabRepeatDir: 1
  property int swipeDuration: Theme.animSwipe
  property real lastTabSwitch: 0
  readonly property string fontFamily: Theme.fontFamily
  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
  function snap(v) { return Math.round(v * root.dpr) / root.dpr }

  readonly property var tabs: [
    { name: "Theme", glyph: "wallpaper" },
    { name: "Sound", glyph: "audio-volume-high" },
    { name: "User", glyph: "user-circle" },
    { name: "Visualizer", glyph: "equalizer" },
    { name: "Power", glyph: "suspend" },
    { name: "Apps", glyph: "settings" },
    { name: "Info", glyph: "info" }
  ]

  function fmtDur(s) {
    if (s <= 0) return "off"
    if (s < 60) return s + "s"
    const m = Math.round(s / 6) / 10
    return (m % 1 === 0 ? String(m) : m.toFixed(1)) + "m"
  }

  readonly property var themeItems: [
    { name: "Wallpaper", glyph: "wallpaper", action: "wallpaper", hint: "Set desktop wallpaper" }
  ]

  readonly property var sources: !root.shown ? [] : Pipewire.nodes.values
    .filter(n => n && n.audio && !n.isStream && !n.isSink)
    .map(n => ({ id: n.id, name: String(n.name), desc: String(n.description || n.name) }))
  readonly property var sinks: !root.shown ? [] : Pipewire.nodes.values
    .filter(n => n && n.audio && !n.isStream && n.isSink)
    .map(n => ({ id: n.id, name: String(n.name), desc: String(n.description || n.name) }))

  function isDefaultSink(id) {
    return Pipewire.defaultAudioSink != null && Pipewire.defaultAudioSink.id === id
  }
  function isDefaultSource(id) {
    return Pipewire.defaultAudioSource != null && Pipewire.defaultAudioSource.id === id
  }

  readonly property var audioModel: {
    const arr = []
    arr.push({ header: true, label: "INPUT" })
    for (const s of root.sources) arr.push({ header: false, id: s.id, desc: s.desc, name: s.name, def: root.isDefaultSource(s.id), type: "source" })
    arr.push({ header: true, label: "OUTPUT" })
    for (const k of root.sinks) arr.push({ header: false, id: k.id, desc: k.desc, name: k.name, def: root.isDefaultSink(k.id), type: "sink" })
    return arr
  }

  readonly property var visualItems: !VisualizerState.visualizerAvailable ? [] : [{ kind: "mode" }, { kind: "bars" }, { kind: "topbar" }, { kind: "thickness" }, { kind: "fps" }, { kind: "smoothing" }, { kind: "width" }]
  readonly property var currentItems: root.activeTab === 0 ? root.themeItems : (root.activeTab === 5 ? root.appsItems : (root.activeTab === 3 ? root.visualItems : (root.activeTab === 4 || root.activeTab === 6 ? [] : root.audioModel)))

  property int expandedApp: -1
  readonly property var appsItems: DefaultApps.rows
  function toggleApp(i) {
    root.expandedApp = root.expandedApp === i ? -1 : i
  }
  function chooseApp(cat, id) {
    DefaultApps.setApp(cat, id)
    root.expandedApp = -1
  }

  property string shellVersion: "@SHARKSHELL_VERSION@"
  property string qsVersion: ""
  property string kernelVersion: ""
  property string uptimeText: ""
  property string hostText: ""

  readonly property var infoRows: [
    { label: "Quickshell", value: root.qsVersion || "unknown" },
    { label: "Compositor", value: Env.compositor || "unknown" },
    { label: "Kernel", value: root.kernelVersion || "unknown" },
    { label: "Uptime", value: root.uptimeText || "unknown" },
    { label: "Host", value: root.hostText || "unknown" }
  ]

  Process {
    id: infoProc
    running: true
    command: ["sh", "-c",
      "qs=$(sharkshell --version 2>/dev/null | head -n1); "
      + "kr=$(uname -r 2>/dev/null); "
      + "up=$(awk '{s=$1; d=int(s/86400); h=int(s%86400/3600); m=int(s%3600/60); r=\"\"; if(d>0) r=r d \"d \"; if(d>0||h>0) r=r h \"h \"; print r m \"m\"}' /proc/uptime); "
      + "us=${USER:-$(id -un)}; hn=$(hostname 2>/dev/null); "
      + "printf '%s\\n%s\\n%s\\n%s\\n' \"$qs\" \"$kr\" \"$up\" \"$us@$hn\""]
    stdout: SplitParser {
      onRead: function(data) { infoProc.lines.push(data) }
    }
    property var lines: []
    onExited: {
      const l = infoProc.lines
      root.qsVersion = l.length > 0 ? l[0] : ""
      root.kernelVersion = l.length > 1 ? l[1] : ""
      root.uptimeText = l.length > 2 ? l[2] : ""
      root.hostText = l.length > 3 ? l[3] : ""
    }
  }

  function activate(i) {
    const item = root.currentItems[i]
    if (!item || item.header)
      return
    if (root.activeTab === 0) {
      SettingsState.close()
      root.choose(item.action)
    } else if (root.activeTab === 5) {
      root.toggleApp(i)
    } else if (root.activeTab === 3) {
      root.selIdx = i
      if (i === 0) VisualizerState.cycleMode()
      else if (i === 1) VisualizerState.cycleBars()
      else if (i === 2) VisualizerState.toggleTopbar()
      else if (i === 3) VisualizerState.cycleThickness()
      else if (i === 4) VisualizerState.cycleFps()
      else if (i === 5) VisualizerState.cycleWaveSmoothing()
      else VisualizerState.cycleWidth()
    } else {
      root.selIdx = i
      if (item.type === "source")
        Audio.setDefaultSource(item.id)
      else
        Audio.setDefaultSink(item.id)
    }
  }

  onActiveTabChanged: {
    root.selIdx = 0
    root.hoverIdx = -1
    root.expandedApp = -1
    root.skipHeader(1)
    pageFlick.contentY = 0
  }
  onCurrentItemsChanged: {
    if (root.selIdx >= root.currentItems.length)
      root.selIdx = Math.max(0, root.currentItems.length - 1)
  }

  function skipHeader(dir) {
    const items = root.currentItems
    if (items.length === 0) {
      root.selIdx = 0
      return
    }
    let guard = 0
    while (root.selIdx >= 0 && root.selIdx < items.length && items[root.selIdx] && items[root.selIdx].header && guard++ < 50)
      root.selIdx += dir
    if (root.selIdx < 0) root.selIdx = 0
    if (root.selIdx >= items.length) root.selIdx = items.length - 1
  }

  function switchTab(dir) {
    const now = Date.now()
    if (now - root.lastTabSwitch > 350)
      root.tabRepeatInterval = 200
    root.lastTabSwitch = now
    root.swipeDuration = root.tabRepeatInterval < 200 ? Math.max(80, root.tabRepeatInterval) : Theme.animSwipe
    root.activeTab = (root.activeTab + dir + root.tabs.length) % root.tabs.length
  }

  function beginTabRepeat(dir) {
    root.tabRepeatDir = dir
    root.tabRepeatInterval = 200
    root.switchTab(dir)
    tabRepeat.restart()
  }

  function endTabRepeat() {
    tabRepeat.stop()
    root.tabRepeatInterval = 200
    swipeReset.restart()
  }

  Timer {
    id: tabRepeat
    repeat: true
    interval: root.tabRepeatInterval
    onTriggered: {
      root.tabRepeatInterval = Math.max(80, Math.round(root.tabRepeatInterval * 0.82))
      root.switchTab(root.tabRepeatDir)
    }
  }

  Timer {
    id: swipeReset
    interval: 350
    repeat: false
    onTriggered: root.swipeDuration = Theme.animSwipe
  }

  function prepareOpen() {
    root.activeTab = SettingsState.startTab
    root.selIdx = 0
    root.hoverIdx = -1
    root.hoverTab = -1
    SettingsState.startTab = 0
    VisualizerState.checkBackends()
  }
  function grabFocus() {
    focusTimer.restart()
  }
  onShownChanged: {
    if (shown)
      focusTimer.restart()
    else
      root.endTabRepeat()
  }
  Timer {
    id: focusTimer
    interval: 50
    repeat: false
    onTriggered: {
      if (root.shown && !kbFocus.activeFocus)
        kbFocus.forceActiveFocus()
    }
  }

  Item {
    id: card
    anchors.fill: parent
    clip: true

      ColumnLayout {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: 424
        spacing: 0

        RowLayout {
          Layout.fillWidth: true
          Layout.topMargin: 16
          spacing: 0
          Item { Layout.fillWidth: true }
          Repeater {
            model: root.tabs
            delegate: Item {
              required property var modelData
              required property int index
              Layout.preferredWidth: 80
              Layout.preferredHeight: 28
              property bool active: root.activeTab === index
              Rectangle {
                anchors.fill: parent
                anchors.margins: 2
                radius: M3.shapeFull
                color: parent.active ? M3.secondaryContainer : (tabArea.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                Behavior on color { CAnim {} }
              }
              Text {
                anchors.centerIn: parent
                text: modelData.name
                color: parent.active ? M3.secondaryContainerOn : M3.surfaceVariantOn
                font.family: root.fontFamily
                font.pixelSize: 12
              }
              MouseArea {
                id: tabArea
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.activeTab = index
              }
            }
          }
          Item { Layout.fillWidth: true }
        }

        Item {
          Layout.fillWidth: true
          Layout.fillHeight: true
          clip: true

          Flickable {
            id: pageFlick
            anchors.fill: parent
            contentWidth: swipeContent.width
            contentHeight: swipeContent.height
            contentX: root.activeTab * pageFlick.width
            Behavior on contentX {
              Anim { type: Anim.DefaultSpatial }
            }
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            flickableDirection: Flickable.VerticalFlick

            Item {
              id: swipeContent
              width: swipeRow.width + 32
              height: swipeRow.height

              Row {
                id: swipeRow
                x: 16
                spacing: 32

              ColumnLayout {
                id: tab0col
                width: pageFlick.width - 32
                spacing: 8

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  color: root.hoverIdx === 0 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"
                  border.color: root.hoverIdx === 0 ? M3.outline : M3.outlineVariant
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = 0
                    onExited: { if (root.hoverIdx === 0) root.hoverIdx = -1 }
                    onClicked: root.activate(0)
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "wallpaper"
                        size: 18
                        color: M3.surfaceOn
                      }
                    }
                    ColumnLayout {
                      Layout.fillWidth: true
                      Layout.fillHeight: true
                      Layout.topMargin: 8
                      Layout.bottomMargin: 8
                      spacing: 2
                      Text {
                        text: "Wallpaper"
                        color: M3.surfaceOn
                        font.family: root.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.DemiBold
                      }
                    }
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  color: root.hoverIdx === -9 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"
                  border.color: root.hoverIdx === -9 ? M3.outline : M3.outlineVariant
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -9
                    onExited: { if (root.hoverIdx === -9) root.hoverIdx = -1 }
                    onClicked: DynamicTheme.toggleDarkMode()
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 56
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "wallpaper"
                        size: 18
                        color: M3.surfaceOn
                      }
                    }
                    ColumnLayout {
                      Layout.fillWidth: true
                      Layout.fillHeight: true
                      Layout.topMargin: 8
                      Layout.bottomMargin: 8
                      spacing: 2
                      Text {
                        text: DynamicTheme.darkMode ? "Dark mode" : "Light mode"
                        color: M3.surfaceOn
                        font.family: root.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.DemiBold
                      }
                    }
                  }
                  CToggle {
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    checked: DynamicTheme.darkMode
                    onToggled: v => DynamicTheme.setDarkMode(v)
                  }
                }

                SettingSlider {
                  label: "Blur"
                  icon: "opacity"
                  value: BlurState.radius / BlurState.max
                  text: String(Math.round(BlurState.radius))
                  onUserSet: v => BlurState.setRadius(v * BlurState.max)
                  onReset: BlurState.reset()
                }

                SettingSlider {
                  label: "Corners"
                  icon: "rounded-corner"
                  value: CornerState.radius / CornerState.max
                  text: String(Math.round(CornerState.radius))
                  onUserSet: v => CornerState.setRadius(v * CornerState.max)
                  onReset: CornerState.reset()
                }

                SettingSlider {
                  label: "Transparency"
                  icon: "layers"
                  value: TransparencyState.amount / TransparencyState.amountMax
                  text: Math.round(TransparencyState.amount * 100) + "%"
                  onUserSet: v => {
                    const a = v * TransparencyState.amountMax
                    TransparencyState.setAmount(a)
                    TransparencyState.setTransparent(a > 0)
                  }
                  onReset: {
                    TransparencyState.resetAmount()
                    TransparencyState.setTransparent(true)
                  }
                }

              }

              ColumnLayout {
                id: tab1col
                width: pageFlick.width - 32
                spacing: 6
                Repeater {
                  model: root.audioModel
                  delegate: audioCardComp
                }
              }

              ColumnLayout {
                id: tab2col
                width: pageFlick.width - 32
                spacing: 8

                Text {
                  text: "PROFILE"
                  color: M3.surfaceVariantOn
                  font.family: root.fontFamily
                  font.pixelSize: 9
                  font.letterSpacing: 2
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 48
                  color: "transparent"
                  border.color: M3.outlineVariant
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Rectangle {
                      Layout.preferredWidth: 36
                      Layout.preferredHeight: 36
                      radius: M3.shapeFull
                      clip: true
    color: M3.surfaceContainerHighest
                      border.color: M3.outlineVariant
                      border.width: 1 / root.dpr
                      Image {
                        anchors.fill: parent
                        source: AvatarState.path !== "" ? Util.fileUrl(AvatarState.path) : ""
                        fillMode: Image.PreserveAspectCrop
                        asynchronous: true
                        cache: false
                        smooth: true
                      }
                      Text {
                        anchors.centerIn: parent
                        visible: AvatarState.path === ""
                        text: "?"
                        color: M3.surfaceVariantOn
                        font.family: root.fontFamily
                        font.pixelSize: 16
                      }
                    }
                    ColumnLayout {
                      Layout.fillWidth: true
                      Layout.fillHeight: true
                      Layout.topMargin: 8
                      Layout.bottomMargin: 8
                      spacing: 2
                      Text {
                        Layout.fillWidth: true
                        text: AvatarState.path !== "" ? AvatarState.path.split("/").pop() : "No profile picture"
                        color: M3.surfaceOn
                        font.family: root.fontFamily
                        font.pixelSize: 11
                        elide: Text.ElideMiddle
                      }
                    }
                    Rectangle {
                      Layout.preferredWidth: 60
                      Layout.preferredHeight: 26
                      color: root.hoverIdx === -6 ? M3.primary : "transparent"
                      border.color: M3.outlineVariant
                      border.width: 1 / root.dpr
                      Text {
                        anchors.centerIn: parent
                        text: "Choose"
                        color: root.hoverIdx === -6 ? M3.primaryOn : M3.surfaceOn
                        font.family: root.fontFamily
                        font.pixelSize: 10
                      }
                      MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onEntered: root.hoverIdx = -6
                        onExited: { if (root.hoverIdx === -6) root.hoverIdx = -1 }
                        onClicked: root.choose("avatar")
                      }
                    }
                    Rectangle {
                      Layout.preferredWidth: 52
                      Layout.preferredHeight: 26
                      visible: AvatarState.path !== ""
                      color: root.hoverIdx === -7 ? M3.primary : "transparent"
                      border.color: M3.outlineVariant
                      border.width: 1 / root.dpr
                      Text {
                        anchors.centerIn: parent
                        text: "Clear"
                        color: root.hoverIdx === -7 ? M3.primaryOn : M3.surfaceOn
                        font.family: root.fontFamily
                        font.pixelSize: 10
                      }
                      MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onEntered: root.hoverIdx = -7
                        onExited: { if (root.hoverIdx === -7) root.hoverIdx = -1 }
                        onClicked: AvatarState.clear()
                      }
                    }
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 44
                  color: "transparent"
                  border.color: M3.outlineVariant
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    QIcon { name: "camera-photo"; size: 18; color: M3.surfaceVariantOn }
                    ColumnLayout {
                      Layout.fillWidth: true
                      Layout.fillHeight: true
                      Layout.topMargin: 6
                      Layout.bottomMargin: 6
                      spacing: 2
                      Text {
                        text: "Avatar file"
                        color: M3.surfaceOn
                        font.family: root.fontFamily
                        font.pixelSize: 11
                      }
                      Text {
                        text: AvatarState.path !== "" ? AvatarState.path : "No file selected"
                        color: M3.surfaceVariantOn
                        font.family: root.fontFamily
                        font.pixelSize: 9
                        elide: Text.ElideMiddle
                      }
                    }
                  }
                }
              }
              ColumnLayout {
                id: tab3col
                width: pageFlick.width - 32
                spacing: 8

                Item {
                  Layout.fillWidth: true
                  Layout.preferredHeight: pageFlick.height
                  visible: !VisualizerState.visualizerAvailable
                  ColumnLayout {
                    anchors.centerIn: parent
                    spacing: 10
                    QIcon {
                      Layout.alignment: Qt.AlignHCenter
                      name: "error"
                      size: 28
                      color: M3.surfaceVariantOn
                    }
                    Text {
                      Layout.alignment: Qt.AlignHCenter
                      text: "Install sharkvis or cava to use this feature"
                      color: M3.surfaceVariantOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                    }
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  visible: VisualizerState.visualizerAvailable
                  color: root.selIdx === 0 ? M3.primary
                       : (root.hoverIdx === -10 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                  border.color: root.selIdx === 0 ? M3.primary
                       : (root.hoverIdx === -10 ? M3.outline : M3.outlineVariant)
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -10
                    onExited: { if (root.hoverIdx === -10) root.hoverIdx = -1 }
                    onClicked: { root.selIdx = 0; VisualizerState.cycleMode() }
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "equalizer"
                        size: 18
                        color: root.selIdx === 0 ? M3.primaryOn : M3.surfaceOn
                      }
                    }
                    Text {
                      Layout.fillWidth: true
                      text: "Mode"
                      color: root.selIdx === 0 ? M3.primaryOn : M3.surfaceOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                      font.weight: Font.DemiBold
                    }
                    Text {
                      text: VisualizerState.modeLabel()
                      color: root.selIdx === 0 ? M3.primaryOn : M3.surfaceVariantOn
                      font.family: root.fontFamily
                      font.pixelSize: 11
                    }
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  visible: VisualizerState.visualizerAvailable
                  color: root.selIdx === 1 ? M3.primary
                       : (root.hoverIdx === -11 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                  border.color: root.selIdx === 1 ? M3.primary
                       : (root.hoverIdx === -11 ? M3.outline : M3.outlineVariant)
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -11
                    onExited: { if (root.hoverIdx === -11) root.hoverIdx = -1 }
                    onClicked: { root.selIdx = 1; VisualizerState.cycleBars() }
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "tune"
                        size: 18
                        color: root.selIdx === 1 ? M3.primaryOn : M3.surfaceOn
                      }
                    }
                    Text {
                      Layout.fillWidth: true
                      text: "Bars"
                      color: root.selIdx === 1 ? M3.primaryOn : M3.surfaceOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                      font.weight: Font.DemiBold
                    }
                    Text {
                      text: String(VisualizerState.bars)
                      color: root.selIdx === 1 ? M3.primaryOn : M3.surfaceVariantOn
                      font.family: root.fontFamily
                      font.pixelSize: 11
                    }
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  visible: VisualizerState.visualizerAvailable
                  color: root.selIdx === 2 ? M3.primary
                       : (root.hoverIdx === -13 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                  border.color: root.selIdx === 2 ? M3.primary
                       : (root.hoverIdx === -13 ? M3.outline : M3.outlineVariant)
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -13
                    onExited: { if (root.hoverIdx === -13) root.hoverIdx = -1 }
                    onClicked: { root.selIdx = 2; VisualizerState.toggleTopbar() }
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 56
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "music"
                        size: 18
                        color: root.selIdx === 2 ? M3.primaryOn : M3.surfaceOn
                      }
                    }
                    Text {
                      Layout.fillWidth: true
                      text: "Show in top bar"
                      color: root.selIdx === 2 ? M3.primaryOn : M3.surfaceOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                      font.weight: Font.DemiBold
                    }
                  }
                  CToggle {
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    checked: VisualizerState.topbar
                    onToggled: v => VisualizerState.setTopbar(v)
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  visible: VisualizerState.visualizerAvailable
                  color: root.selIdx === 3 ? M3.primary
                       : (root.hoverIdx === -14 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                  border.color: root.selIdx === 3 ? M3.primary
                       : (root.hoverIdx === -14 ? M3.outline : M3.outlineVariant)
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -14
                    onExited: { if (root.hoverIdx === -14) root.hoverIdx = -1 }
                    onClicked: { root.selIdx = 3; VisualizerState.cycleThickness() }
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "chart-bar"
                        size: 18
                        color: root.selIdx === 3 ? M3.primaryOn : M3.surfaceOn
                      }
                    }
                    Text {
                      Layout.fillWidth: true
                      text: "Bar thickness"
                      color: root.selIdx === 3 ? M3.primaryOn : M3.surfaceOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                      font.weight: Font.DemiBold
                    }
                    Text {
                      text: VisualizerState.thickness + "px"
                      color: root.selIdx === 3 ? M3.primaryOn : M3.surfaceVariantOn
                      font.family: root.fontFamily
                      font.pixelSize: 11
                    }
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  visible: VisualizerState.visualizerAvailable
                  color: root.selIdx === 4 ? M3.primary
                       : (root.hoverIdx === -15 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                  border.color: root.selIdx === 4 ? M3.primary
                       : (root.hoverIdx === -15 ? M3.outline : M3.outlineVariant)
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -15
                    onExited: { if (root.hoverIdx === -15) root.hoverIdx = -1 }
                    onClicked: { root.selIdx = 4; VisualizerState.cycleFps() }
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "tune"
                        size: 18
                        color: root.selIdx === 4 ? M3.primaryOn : M3.surfaceOn
                      }
                    }
                    Text {
                      Layout.fillWidth: true
                      text: "Frame rate"
                      color: root.selIdx === 4 ? M3.primaryOn : M3.surfaceOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                      font.weight: Font.DemiBold
                    }
                    Text {
                      text: VisualizerState.fpsLabel()
                      color: root.selIdx === 4 ? M3.primaryOn : M3.surfaceVariantOn
                      font.family: root.fontFamily
                      font.pixelSize: 11
                    }
                  }
                }

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  visible: VisualizerState.visualizerAvailable
                  color: root.selIdx === 5 ? M3.primary
                       : (root.hoverIdx === -16 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                  border.color: root.selIdx === 5 ? M3.primary
                       : (root.hoverIdx === -16 ? M3.outline : M3.outlineVariant)
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -16
                    onExited: { if (root.hoverIdx === -16) root.hoverIdx = -1 }
                    onClicked: { root.selIdx = 5; VisualizerState.cycleWaveSmoothing() }
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "waves"
                        size: 18
                        color: root.selIdx === 5 ? M3.primaryOn : M3.surfaceOn
                      }
                    }
                    Text {
                      Layout.fillWidth: true
                      text: "Wave stabilizer"
                      color: root.selIdx === 5 ? M3.primaryOn : M3.surfaceOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                      font.weight: Font.DemiBold
                    }
                    Text {
                      text: VisualizerState.waveSmoothLabel()
                      color: root.selIdx === 5 ? M3.primaryOn : M3.surfaceVariantOn
                      font.family: root.fontFamily
                      font.pixelSize: 11
                    }
                  }
                }
                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  visible: VisualizerState.visualizerAvailable
                  color: root.selIdx === 6 ? M3.primary
                       : (root.hoverIdx === -17 ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                  border.color: root.selIdx === 6 ? M3.primary
                       : (root.hoverIdx === -17 ? M3.outline : M3.outlineVariant)
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.hoverIdx = -17
                    onExited: { if (root.hoverIdx === -17) root.hoverIdx = -1 }
                    onClicked: { root.selIdx = 6; VisualizerState.cycleWidth() }
                  }
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 10
                    Item {
                      Layout.preferredWidth: 20
                      Layout.preferredHeight: 20
                      QIcon {
                        anchors.centerIn: parent
                        name: "tune"
                        size: 18
                        color: root.selIdx === 6 ? M3.primaryOn : M3.surfaceOn
                      }
                    }
                    Text {
                      Layout.fillWidth: true
                      text: "Width"
                      color: root.selIdx === 6 ? M3.primaryOn : M3.surfaceOn
                      font.family: root.fontFamily
                      font.pixelSize: 12
                      font.weight: Font.DemiBold
                    }
                    Text {
                      text: VisualizerState.widthLabel()
                      color: root.selIdx === 6 ? M3.primaryOn : M3.surfaceVariantOn
                      font.family: root.fontFamily
                      font.pixelSize: 11
                    }
                  }
                }
              }

              ColumnLayout {
                id: tab4col
                width: pageFlick.width - 32
                spacing: 8

                Text {
                  text: "POWER PROFILE"
                  color: M3.surfaceVariantOn
                  font.family: root.fontFamily
                  font.pixelSize: 9
                  font.letterSpacing: 2
                }

                Repeater {
                  model: PerfMode.modes
                  delegate: Rectangle {
                    required property var modelData
                    required property int index
                    readonly property bool available: modelData !== "performance" || PerfMode.hasPerformance
                    Layout.fillWidth: true
                    Layout.preferredHeight: 44
                    opacity: available ? 1 : 0.4
                    color: PerfMode.mode === modelData ? M3.primary : (perfMa.containsMouse && available ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
                    border.color: PerfMode.mode === modelData ? M3.primary : (perfMa.containsMouse && available ? M3.outline : M3.outlineVariant)
                    border.width: 1 / root.dpr
                    RowLayout {
                      anchors.fill: parent
                      anchors.leftMargin: 12
                      anchors.rightMargin: 12
                      spacing: 10
                      QIcon {
                        name: PerfMode.modeIcons[index]
                        size: 18
                        color: PerfMode.mode === modelData ? M3.primaryOn : M3.surfaceOn
                      }
                      Text {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        text: PerfMode.modeNames[index]
                        color: PerfMode.mode === modelData ? M3.primaryOn : M3.surfaceOn
                        font.family: root.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.DemiBold
                      }
                    }
                    MouseArea {
                      id: perfMa
                      anchors.fill: parent
                      hoverEnabled: true
                      cursorShape: Qt.PointingHandCursor
                      onClicked: PerfMode.setMode(modelData)
                    }
                  }
                }

                Rectangle {
                  visible: PerfMode.degraded
                  Layout.fillWidth: true
                  Layout.preferredHeight: 32
                  color: M3.error
                  border.color: M3.error
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr
                  Text {
                    anchors.centerIn: parent
                    text: "System reports degraded performance"
                    color: M3.errorOn
                    font.family: root.fontFamily
                    font.pixelSize: 11
                  }
                }

                SettingSlider {
                  label: "Lock"
                  icon: "lock"
                  value: IdleManager.lockTimeout / 1800
                  text: root.fmtDur(IdleManager.lockTimeout)
                  onUserSet: v => IdleManager.setLockTimeout(v * 1800)
                  onReset: IdleManager.setLockTimeout(IdleManager.lockDef)
                }

                SettingSlider {
                  label: "Locked"
                  icon: "device-desktop"
                  value: IdleManager.lockedScreenOffDelay / 1800
                  text: root.fmtDur(IdleManager.lockedScreenOffDelay)
                  onUserSet: v => IdleManager.setLockedScreenOffDelay(v * 1800)
                  onReset: IdleManager.setLockedScreenOffDelay(IdleManager.lockedScreenOffDef)
                }

                SettingSlider {
                  label: "Monitor"
                  icon: "device-desktop"
                  value: IdleManager.screenOffDelay / 1800
                  text: root.fmtDur(IdleManager.screenOffDelay)
                  onUserSet: v => IdleManager.setScreenOffDelay(v * 1800)
                  onReset: IdleManager.setScreenOffDelay(IdleManager.screenOffDef)
                }

                SettingSlider {
                  label: "Sleep"
                  icon: "suspend"
                  value: IdleManager.suspendTimeout / 3600
                  text: root.fmtDur(IdleManager.suspendTimeout)
                  onUserSet: v => IdleManager.setSuspendTimeout(v * 3600)
                  onReset: IdleManager.setSuspendTimeout(IdleManager.suspendDef)
                }
              }

              ColumnLayout {
                id: tab5col
                width: pageFlick.width - 32
                spacing: 8
                Repeater {
                  model: root.appsItems
                  delegate: ColumnLayout {
                    required property var modelData
                    required property int index
                    property string rowCat: modelData.cat
                    property int rowIdx: index
                    Layout.fillWidth: true
                    spacing: 0
                    Rectangle {
                      Layout.fillWidth: true
                      Layout.preferredHeight: 44
                      color: root.hoverIdx === -30 - rowIdx ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"
                      border.color: root.hoverIdx === -30 - rowIdx ? M3.outline : M3.outlineVariant
                      border.width: 1 / root.dpr
                      RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 64
                        spacing: 10
                        QIcon { name: modelData.icon; size: 18; color: M3.surfaceVariantOn }
                        ColumnLayout {
                          Layout.fillWidth: true
                          Layout.alignment: Qt.AlignVCenter
                          spacing: 2
                          Text {
                            text: modelData.label
                            color: M3.surfaceOn
                            font.family: root.fontFamily
                            font.pixelSize: 11
                          }
                          Text {
                            text: modelData.current
                            color: M3.surfaceVariantOn
                            font.family: root.fontFamily
                            font.pixelSize: 9
                            elide: Text.ElideRight
                          }
                        }
                      }
                      Item {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        width: 48
                        height: 22
                        Rectangle {
                          anchors.fill: parent
                          color: root.hoverIdx === -30 - rowIdx ? M3.primary : "transparent"
                          border.color: M3.outlineVariant
                          border.width: 1 / root.dpr
                          Text {
                            anchors.centerIn: parent
                            text: root.expandedApp === rowIdx ? "Hide" : "Change"
                            color: root.hoverIdx === -30 - rowIdx ? M3.primaryOn : M3.surfaceOn
                            font.family: root.fontFamily
                            font.pixelSize: 10
                          }
                        }
                      }
                      MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onEntered: root.hoverIdx = -30 - rowIdx
                        onExited: { if (root.hoverIdx === -30 - rowIdx) root.hoverIdx = -1 }
                        onClicked: root.toggleApp(rowIdx)
                      }
                    }
                    ColumnLayout {
                      visible: root.expandedApp === rowIdx
                      Layout.fillWidth: true
                      Layout.topMargin: 4
                      spacing: 4
                      Repeater {
                        model: DefaultApps.optsFor(rowCat)
                        delegate: Rectangle {
                          required property var modelData
                          required property int index
                          Layout.fillWidth: true
                          Layout.preferredHeight: 30
                          color: root.hoverIdx === -40 - index ? M3.overlay(M3.surfaceOn, 0.08) : (DefaultApps.currentIdOf(rowCat) === modelData.id ? M3.surfaceContainerHighest : "transparent")
                          border.color: root.hoverIdx === -40 - index ? M3.outline : M3.outlineVariant
                          border.width: 1 / root.dpr
                          RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 12
                            anchors.rightMargin: 12
                            spacing: 10
                            QIcon {
                              name: "check"
                              size: 14
                              color: M3.surfaceOn
                              visible: DefaultApps.currentIdOf(rowCat) === modelData.id
                            }
                            Text {
                              Layout.fillWidth: true
                              text: modelData.name
                              color: M3.surfaceOn
                              font.family: root.fontFamily
                              font.pixelSize: 11
                              elide: Text.ElideRight
                            }
                          }
                          MouseArea {
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onEntered: root.hoverIdx = -40 - index
                            onExited: { if (root.hoverIdx === -40 - index) root.hoverIdx = -1 }
                            onClicked: root.chooseApp(rowCat, modelData.id)
                          }
                        }
                      }
                      Text {
                        visible: DefaultApps.optsFor(rowCat).length === 0
                        Layout.fillWidth: true
                        text: "None installed"
                        color: M3.surfaceVariantOn
                        font.family: root.fontFamily
                        font.pixelSize: 10
                      }
                    }
                  }
                }
              }

              ColumnLayout {
                id: tab6col
                width: pageFlick.width - 32
                spacing: 10

                Rectangle {
                  Layout.fillWidth: true
                  Layout.preferredHeight: infoCol.implicitHeight
                  color: "transparent"
                  border.color: M3.outlineVariant
                  radius: M3.shapeMedium
                  border.width: 1 / root.dpr

                  ColumnLayout {
                    id: infoCol
                    anchors.fill: parent
                    spacing: 0

                    Rectangle {
                      Layout.fillWidth: true
                      Layout.preferredHeight: root.snap(128)
                      color: "transparent"

                      Image {
                        id: logoImg
                        anchors.right: parent.right
                        anchors.rightMargin: 10
                        anchors.verticalCenter: parent.verticalCenter
                        width: 104
                        height: 104
                        source: Qt.resolvedUrl("assets/watchshark.png")
                        fillMode: Image.PreserveAspectFit
                        smooth: true
                        asynchronous: true
                        mipmap: true
                      }

                      Column {
                        id: logoCol
                        anchors.left: parent.left
                        anchors.leftMargin: 16
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 4

                        Text {
                          text: "SharkShell"
                          color: M3.surfaceOn
                          font.family: root.fontFamily
                          font.pixelSize: 20
                          font.bold: true
                        }
                        Text {
                          text: "v" + shellVersion
                          color: M3.surfaceVariantOn
                          font.family: root.fontFamily
                          font.pixelSize: 11
                        }
                      }
                    }

                    Rectangle {
                      Layout.fillWidth: true
                      Layout.leftMargin: 12
                      Layout.rightMargin: 12
                      Layout.preferredHeight: root.snap(1)
                      color: M3.outlineVariant
                    }

                    Repeater {
                      model: root.infoRows
                      delegate: ColumnLayout {
                        required property var modelData
                        required property int index
                        Layout.fillWidth: true
                        spacing: 0

                        Rectangle {
                          Layout.fillWidth: true
                          Layout.preferredHeight: root.snap(28)
                          color: "transparent"
                          RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 12
                            anchors.rightMargin: 12
                            spacing: 10
                            Text {
                              text: modelData.label
                              color: M3.surfaceOn
                              font.family: root.fontFamily
                              font.pixelSize: 9
                              font.letterSpacing: 2
                              Layout.preferredWidth: 100
                            }
                            Text {
                              Layout.fillWidth: true
                              text: modelData.value
                              color: M3.surfaceOn
                              font.family: root.fontFamily
                              font.pixelSize: 11
                              elide: Text.ElideRight
                              horizontalAlignment: Text.AlignRight
                            }
                          }
                        }

                        Rectangle {
                          visible: index < root.infoRows.length - 1
                          Layout.fillWidth: true
                          Layout.leftMargin: 12
                          Layout.rightMargin: 12
                          Layout.preferredHeight: index < root.infoRows.length - 1 ? root.snap(1) : 0
                          color: M3.outlineVariant
                        }
                      }
                    }
                  }
                }
              }
            }
            }
          }
        }
      }

      Item {
        id: kbFocus
        anchors.fill: parent
        focus: true
        Keys.onPressed: event => {
          if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab) {
            event.accepted = true
            if (event.isAutoRepeat)
              return
            const dir = (event.key === Qt.Key_Backtab || (event.modifiers & Qt.ShiftModifier)) ? -1 : 1
            root.beginTabRepeat(dir)
            return
          }
          if (event.key === Qt.Key_Escape) { SettingsState.close(); event.accepted = true; return }
          if (event.key === Qt.Key_Left || event.key === Qt.Key_Right) {
            root.activeTab = event.key === Qt.Key_Right
              ? (root.activeTab + 1) % root.tabs.length
              : (root.activeTab - 1 + root.tabs.length) % root.tabs.length
            root.selIdx = 0
            root.hoverIdx = -1
            root.skipHeader(1)
            event.accepted = true
            return
          }
          if (event.key === Qt.Key_Up) { root.selIdx = Math.max(0, root.selIdx - 1); root.skipHeader(-1); event.accepted = true }
          else if (event.key === Qt.Key_Down) { root.selIdx = Math.min(root.currentItems.length - 1, root.selIdx + 1); root.skipHeader(1); event.accepted = true }
          else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) { root.activate(root.selIdx); event.accepted = true }
        }
        Keys.onReleased: event => {
          if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab) {
            event.accepted = true
            if (!event.isAutoRepeat)
              root.endTabRepeat()
          }
        }
        onActiveFocusChanged: {
          if (!activeFocus)
            root.endTabRepeat()
        }
      }
    }

  Component {
    id: audioCardComp
    Item {
      Layout.fillWidth: true
      Layout.preferredHeight: modelData.header ? 18 : 32
      Rectangle {
        anchors.fill: parent
        visible: !modelData.header
        color: root.selIdx === index ? M3.primary
             : (root.hoverIdx === index ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
        border.color: root.selIdx === index ? M3.primary
             : (modelData.def ? M3.outline : (root.hoverIdx === index ? M3.outline : M3.outlineVariant))
        border.width: 1 / root.dpr
        opacity: modelData.header ? 0 : 1
      }
      MouseArea {
        anchors.fill: parent
        visible: !modelData.header
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onEntered: root.hoverIdx = index
        onExited: { if (root.hoverIdx === index) root.hoverIdx = -1 }
        onClicked: root.activate(index)
      }
      RowLayout {
        anchors.fill: parent
        visible: !modelData.header
        anchors.leftMargin: 12
        anchors.rightMargin: 12
        spacing: 10
        Item {
          Layout.preferredWidth: 20
          Layout.preferredHeight: 20
          QIcon {
            anchors.centerIn: parent
            name: modelData.type === "source" ? "mic" : "audio-volume-high"
            size: 18
            color: root.selIdx === index ? M3.primaryOn : M3.surfaceOn
          }
        }
        ColumnLayout {
          Layout.fillWidth: true
          Layout.fillHeight: true
          Layout.topMargin: 8
          Layout.bottomMargin: 8
          spacing: 2
          Text {
            Layout.fillWidth: true
            text: modelData.desc || ""
            color: root.selIdx === index ? M3.primaryOn : M3.surfaceOn
            font.family: root.fontFamily
            font.pixelSize: 12
            elide: Text.ElideRight
          }
        }
      }
      Text {
        visible: modelData.header
        anchors.left: parent.left
        anchors.leftMargin: 2
        anchors.verticalCenter: parent.verticalCenter
        text: modelData.label || ""
        color: M3.surfaceVariantOn
        font.family: root.fontFamily
        font.pixelSize: 9
        font.letterSpacing: 2
      }
    }
  }

  component SettingSlider: Rectangle {
    id: root

    property string label: ""
    property string icon: ""
    property real value: 0
    property string text: ""

    signal userSet(real v)
    signal reset()

    Layout.fillWidth: true
    Layout.preferredHeight: 32
    color: "transparent"
    radius: M3.shapeMedium
    border.color: M3.outlineVariant
    border.width: 1 / root.dpr

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 12
      anchors.rightMargin: 12
      spacing: 10

      Item {
        Layout.preferredWidth: 20
        Layout.preferredHeight: 20
        QIcon {
          anchors.centerIn: parent
          name: root.icon
          size: 18
          color: M3.surfaceOn
        }
      }

      Text {
        text: root.label
        color: M3.surfaceOn
        font.family: Theme.fontFamily
        font.pixelSize: 12
        font.weight: Font.DemiBold
      }

      CSlider {
        Layout.fillWidth: true
        value: root.value
        onUserSet: v => root.userSet(v)
      }

      Text {
        text: root.text
        color: M3.surfaceVariantOn
        font.family: Theme.fontFamily
        font.pixelSize: 11
        Layout.preferredWidth: 40
        horizontalAlignment: Text.AlignRight
      }

      Item {
        Layout.preferredWidth: 52
        Layout.preferredHeight: 24
        Rectangle {
          anchors.fill: parent
          radius: M3.shapeFull
          color: resetMa.containsPress ? M3.primary : (resetMa.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
        }
        Text {
          anchors.centerIn: parent
          text: "reset"
          color: resetMa.containsPress ? M3.primaryOn : (resetMa.containsMouse ? M3.surfaceOn : M3.surfaceVariantOn)
          font.family: Theme.fontFamily
          font.pixelSize: 10
        }
        MouseArea {
          id: resetMa
          anchors.fill: parent
          anchors.margins: -6
          hoverEnabled: true
          cursorShape: Qt.PointingHandCursor
          preventStealing: true
          onClicked: root.reset()
        }
      }
    }
  }
}
