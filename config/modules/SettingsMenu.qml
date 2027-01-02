import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import Quickshell.Io
import Quickshell.Widgets
import Quickshell.Services.Pipewire
import qs.components
import qs.daemons
import qs.services
import qs.utils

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

  readonly property int navWidth: 208
  readonly property int pagePadding: 20

  readonly property var tabs: [
    { name: "Appearance", glyph: "wallpaper" },
    { name: "Sound", glyph: "audio-volume-high" },
    { name: "Account", glyph: "user-circle" },
    { name: "Visualizer", glyph: "equalizer" },
    { name: "Power", glyph: "suspend", },
    { name: "Apps", glyph: "settings", },
    { name: "About", glyph: "info", }
  ]

  function fmtDur(s) {
    if (s <= 0) return "off"
    if (s < 60) return s + "s"
    const m = Math.round(s / 6) / 10
    return (m % 1 === 0 ? String(m) : m.toFixed(1)) + "m"
  }

  readonly property var themeItems: [
    { name: "Wallpaper", glyph: "wallpaper", action: "wallpaper", hint: "Set desktop wallpaper" },
    { name: "Icon theme", glyph: "apps", kind: "iconTheme" },
    { name: "Pause wallpaper", glyph: "player-pause", kind: "pauseWallpaper" },
    { name: "Static colors", glyph: "brightness", kind: "staticRgb" },
    { name: "Renderer", glyph: "cpu", kind: "renderer" }
  ]
  readonly property string rendererSetting: String(SettingsStore.value("system", "renderer", "auto") || "auto")
  readonly property string rendererLabel: root.rendererModeLabel(root.rendererSetting)

  function rendererModeLabel(value) {
    const v = String(value || "").trim().toLowerCase()
    if (v === "vulkan" || v === "vk")
      return "Vulkan"
    if (v === "opengl" || v === "gl" || v === "egl" || v === "gles")
      return "OpenGL"
    if (v === "software" || v === "cpu" || v === "skia")
      return "Software"
    return "Auto"
  }

  function cycleRenderer() {
    const current = root.rendererLabel
    const next = current === "Auto" ? "vulkan" : (current === "Vulkan" ? "opengl" : (current === "OpenGL" ? "software" : "auto"))
    SettingsStore.set("system", "renderer", next)
  }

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

  readonly property var visualItems: !VisualizerState.visualizerAvailable ? [] : [{ kind: "mode" }, { kind: "bars" }, { kind: "topbar" }, { kind: "thickness" }, { kind: "fps" }, { kind: "smoothing" }, { kind: "width" }, { kind: "followMusic" }]
  readonly property var currentItems: root.activeTab === 0 ? root.themeItems : (root.activeTab === 5 ? root.appsItems : (root.activeTab === 3 ? root.visualItems : (root.activeTab === 2 || root.activeTab === 4 || root.activeTab === 6 ? [] : root.audioModel)))

  property int expandedApp: -1
  property bool iconThemeExpanded: false
  property string appSearch: ""
  readonly property var appsItems: DefaultApps.rows
  function toggleApp(i) {
    root.appSearch = ""
    root.expandedApp = root.expandedApp === i ? -1 : i
  }
  function chooseApp(cat, id) {
    DefaultApps.setApp(cat, id)
    root.appSearch = ""
    root.expandedApp = -1
  }
  function resetApp(cat) {
    DefaultApps.resetApp(cat)
    root.appSearch = ""
    root.expandedApp = -1
  }
  function appOptions(cat) {
    const all = DefaultApps.allOptsFor(cat)
    const q = root.appSearch.trim().toLowerCase()
    if (q === "")
      return all
    return all.filter(e => String(e.name || "").toLowerCase().indexOf(q) >= 0 || String(e.id || "").toLowerCase().indexOf(q) >= 0)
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
    running: false
    onStarted: infoProc.lines = []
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
      if (item.kind === "iconTheme") {
        root.selIdx = i
        root.iconThemeExpanded = !root.iconThemeExpanded
      } else if (item.kind === "staticRgb") {
        root.selIdx = i
        StaticRgbState.setEnabled(!StaticRgbState.enabled)
      } else if (item.kind === "pauseWallpaper") {
        root.selIdx = i
        WallpaperState.cyclePauseMode()
      } else if (item.kind === "renderer") {
        root.selIdx = i
        root.cycleRenderer()
      } else {
        SettingsState.close()
        root.choose(item.action)
      }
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
      else if (i === 6) VisualizerState.cycleWidth()
      else VisualizerState.toggleFollowMusic()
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
    root.iconThemeExpanded = false
    root.appSearch = ""
    root.skipHeader(1)
    pageFlick.contentY = 0
    if (activeTab === 6 && !infoProc.running)
      infoProc.running = true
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
    if (shown) {
      IconThemeState.rescan()
      focusTimer.restart()
    } else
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

  Row {
    anchors.fill: parent

    Item {

      width: root.navWidth
      height: parent.height

      Rectangle {
        anchors.right: parent.right
        width: 1 / root.dpr
        height: parent.height
        color: M3.outlineVariant
        opacity: 0.6
      }

      ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: 12
        anchors.rightMargin: 12
        anchors.topMargin: 14
        anchors.bottomMargin: 12
        spacing: 2

        RowLayout {
          Layout.fillWidth: true
          Layout.leftMargin: 4
          Layout.bottomMargin: 12
          spacing: 10

          Rectangle {
            Layout.preferredWidth: 34
            Layout.preferredHeight: 34
            radius: M3.shapeFull
            color: M3.secondaryContainer
            QIcon {
              x: (parent.width - width) / 2
              y: (parent.height - height) / 2
              name: "settings"
              size: 20
              color: M3.secondaryContainerOn
            }
          }

          ColumnLayout {
            Layout.fillWidth: true
            spacing: 0
            NativeText {
              text: "Settings"
              color: M3.surfaceOn
              font.family: root.fontFamily
              font.pixelSize: 15
              font.weight: Font.DemiBold
            }
            NativeText {
              text: "SharkShell"
              color: M3.surfaceVariantOn
              font.family: root.fontFamily
              font.pixelSize: 10
            }
          }
        }

        Repeater {
          model: root.tabs
          delegate: NavItem {
            required property var modelData
            required property int index
            icon: modelData.glyph
            label: modelData.name
            navIndex: index
          }
        }

        Item { Layout.fillHeight: true }
      }
    }

    Item {

      width: parent.width - root.navWidth
      height: parent.height

      ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Item {
          Layout.fillWidth: true
          Layout.preferredHeight: 64

          NativeText {
            id: headerTitle

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: root.pagePadding
            anchors.rightMargin: 56
            anchors.verticalCenter: parent.verticalCenter
            text: root.tabs[root.activeTab].name
            color: M3.surfaceOn
            font.family: root.fontFamily
            font.pixelSize: 21
            font.weight: Font.DemiBold
            elide: Text.ElideRight
          }

          NativeText {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: root.pagePadding
            anchors.rightMargin: 56
            anchors.top: headerTitle.bottom
            anchors.topMargin: 1
            text: root.tabs[root.activeTab].desc
            color: M3.surfaceVariantOn
            font.family: root.fontFamily
            font.pixelSize: 11
            elide: Text.ElideRight
          }

          IconBtn {
            anchors.right: parent.right
            anchors.rightMargin: 14
            anchors.verticalCenter: parent.verticalCenter
            implicitWidth: 34
            implicitHeight: 34
            icon: "close"
            iconSize: 18
            onClicked: SettingsState.close()
          }
        }

        ClippingRectangle {
          Layout.fillWidth: true
          Layout.fillHeight: true
          color: "transparent"
          bottomRightRadius: M3.shapeExtraLarge

          Flickable {
            id: pageFlick
            anchors.fill: parent
            anchors.bottomMargin: 10
            contentWidth: swipeContent.width
            contentHeight: {
              const page = swipeRow.children[root.activeTab]
              return page ? page.height : swipeContent.height
            }
            contentX: root.activeTab * pageFlick.width
            Behavior on contentX {
              Anim { type: Anim.DefaultSpatial }
            }
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            flickableDirection: Flickable.VerticalFlick

            ScrollBar.vertical: ScrollBar {
              id: pageScroll
              width: 12
              policy: pageFlick.contentHeight > pageFlick.height + 1 ? ScrollBar.AsNeeded : ScrollBar.AlwaysOff
              contentItem: Item {
                implicitWidth: 12

                Rectangle {
                  width: 4
                  height: parent.height
                  anchors.right: parent.right
                  anchors.rightMargin: 7
                  radius: M3.shapeFull
                  color: M3.surfaceVariantOn
                  opacity: pageScroll.pressed ? 1 : (pageScroll.active ? 0.8 : 0)
                  Behavior on opacity { NumberAnimation { duration: 150; easing.type: Easing.OutCubic } }
                }
              }
            }

            Item {
              id: swipeContent
              width: swipeRow.width
              height: swipeRow.height

              Row {
                id: swipeRow
                spacing: 0

                PageSlot {
                  pageIndex: 0
                  sourceComponent: Component {
                    Page {
                      width: pageFlick.width
                      viewHeight: pageFlick.height

                      SectionTitle { text: "Appearance" }

                      Group {
                        ActionRow {
                          icon: "wallpaper"
                          label: "Wallpaper"
                          subtitle: "Set the desktop background"
                          active: root.selIdx === 0
                          onActivated: root.activate(0)
                        }

                        Divider {}

                        ValueRow {
                          icon: "apps"
                          label: "Icon theme"
                          valueText: IconThemeState.currentLabel
                          active: root.selIdx === 1
                          onActivated: root.activate(1)
                        }

                        ColumnLayout {
                          Layout.fillWidth: true
                          Layout.leftMargin: 60
                          Layout.rightMargin: 14
                          Layout.bottomMargin: 10
                          visible: root.iconThemeExpanded
                          spacing: 2

                          Repeater {
                            model: IconThemeState.themes
                            delegate: OptionRow {
                              required property var modelData
                              label: modelData.name
                              selected: modelData.id === IconThemeState.current
                              onActivated: {
                                IconThemeState.setTheme(modelData.id)
                                root.iconThemeExpanded = false
                              }
                            }
                          }

                          NativeText {
                            Layout.fillWidth: true
                            Layout.topMargin: 4
                            Layout.bottomMargin: 4
                            visible: IconThemeState.themes.length === 0
                            text: "No icon themes found"
                            color: M3.surfaceVariantOn
                            font.family: root.fontFamily
                            font.pixelSize: 10
                          }
                        }

                        Divider {}

                        ValueRow {
                          icon: "player-pause"
                          label: "Pause wallpaper"
                          valueText: WallpaperState.pauseModeLabel()
                          active: root.selIdx === 2
                          onActivated: root.activate(2)
                        }

                        Divider {}

                        SwitchRow {
                          icon: DynamicTheme.darkMode ? "dark-mode" : "light-mode"
                          label: "Dark mode"
                          subtitle: DynamicTheme.darkMode ? "Dark colors are active" : "Light colors are active"
                          checked: DynamicTheme.darkMode
                          onToggled: v => DynamicTheme.setDarkMode(v)
                        }

                        Divider {}

                        SwitchRow {
                          icon: "brightness"
                          label: "Static colors"
                          subtitle: StaticRgbState.available
                            ? "Override RGB with wallpaper colors"
                            : "OpenRGB server not detected"
                          checked: StaticRgbState.enabled
                          active: root.selIdx === 3
                          onToggled: v => {
                            root.selIdx = 3
                            StaticRgbState.setEnabled(v)
                          }
                        }
                      }

                      SectionTitle { text: "Effects" }

                      Group {
                        SliderRow {
                          icon: "opacity"
                          label: "Blur"
                          value: BlurState.radius / BlurState.max
                          text: String(Math.round(BlurState.radius))
                          onUserSet: v => BlurState.setRadius(v * BlurState.max)
                          onReset: BlurState.reset()
                        }

                        Divider {}

                        SliderRow {
                          icon: "rounded-corner"
                          label: "Corners"
                          value: CornerState.radius / CornerState.max
                          text: String(Math.round(CornerState.radius))
                          onUserSet: v => CornerState.setRadius(v * CornerState.max)
                          onReset: CornerState.reset()
                        }

                        Divider {}

                        SliderRow {
                          icon: "layers"
                          label: "Transparency"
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

                      SectionTitle { text: "Graphics" }

                      Group {
                        ValueRow {
                          icon: "cpu"
                          label: "Renderer"
                          valueText: root.rendererLabel
                          active: root.selIdx === 4
                          onActivated: root.activate(4)
                        }
                      }
                    }
                  }
                }

                PageSlot {
                  pageIndex: 1
                  sourceComponent: Component {
                    Page {
                      width: pageFlick.width
                      viewHeight: pageFlick.height

                      SectionTitle { text: "Output" }

                      Group {
                        Repeater {
                          model: root.sinks
                          delegate: ChoiceRow {
                            required property var modelData
                            required property int index
                            readonly property int modelIndex: root.sources.length + 2 + index
                            icon: "audio-volume-high"
                            label: modelData.desc
                            subtitle: "Audio output"
                            selected: root.isDefaultSink(modelData.id)
                            active: root.selIdx === modelIndex
                            onActivated: root.activate(modelIndex)
                          }
                        }

                        NativeText {
                          Layout.fillWidth: true
                          Layout.leftMargin: 16
                          Layout.rightMargin: 16
                          Layout.topMargin: 14
                          Layout.bottomMargin: 14
                          visible: root.sinks.length === 0
                          text: "No output devices found"
                          color: M3.surfaceVariantOn
                          font.family: root.fontFamily
                          font.pixelSize: 11
                        }
                      }

                      SectionTitle { text: "Input" }

                      Group {
                        Repeater {
                          model: root.sources
                          delegate: ChoiceRow {
                            required property var modelData
                            required property int index
                            readonly property int modelIndex: 1 + index
                            icon: "mic"
                            label: modelData.desc
                            subtitle: "Audio input"
                            selected: root.isDefaultSource(modelData.id)
                            active: root.selIdx === modelIndex
                            onActivated: root.activate(modelIndex)
                          }
                        }

                        NativeText {
                          Layout.fillWidth: true
                          Layout.leftMargin: 16
                          Layout.rightMargin: 16
                          Layout.topMargin: 14
                          Layout.bottomMargin: 14
                          visible: root.sources.length === 0
                          text: "No input devices found"
                          color: M3.surfaceVariantOn
                          font.family: root.fontFamily
                          font.pixelSize: 11
                        }
                      }
                    }
                  }
                }

                PageSlot {
                  pageIndex: 2
                  sourceComponent: Component {
                    Page {
                      width: pageFlick.width
                      viewHeight: pageFlick.height

                      SectionTitle { text: "Profile" }

                      Group {
                        Item {
                          Layout.fillWidth: true
                          Layout.preferredHeight: 82

                          RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 14
                            anchors.rightMargin: 14
                            spacing: 14

                            Rectangle {
                              Layout.preferredWidth: 50
                              Layout.preferredHeight: 50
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

                              NativeText {
                                anchors.centerIn: parent
                                visible: AvatarState.path === ""
                                text: "?"
                                color: M3.surfaceVariantOn
                                font.family: root.fontFamily
                                font.pixelSize: 20
                              }
                            }

                            ColumnLayout {
                              Layout.fillWidth: true
                              spacing: 1

                              NativeText {
                                Layout.fillWidth: true
                                text: AvatarState.path !== "" ? AvatarState.path.split("/").pop() : "No profile picture"
                                color: M3.surfaceOn
                                font.family: root.fontFamily
                                font.pixelSize: 13
                                font.weight: Font.DemiBold
                                elide: Text.ElideMiddle
                              }

                              NativeText {
                                Layout.fillWidth: true
                                text: AvatarState.path !== "" ? "Custom avatar" : "Add a picture for your account"
                                color: M3.surfaceVariantOn
                                font.family: root.fontFamily
                                font.pixelSize: 11
                                elide: Text.ElideRight
                              }
                            }

                            Rectangle {
                              Layout.preferredWidth: 70
                              Layout.preferredHeight: 30
                              radius: M3.shapeFull
                              color: chooseMa.containsMouse ? M3.primary : "transparent"
                              border.color: M3.outlineVariant
                              border.width: 1 / root.dpr
                              Behavior on color { CAnim {} }

                              NativeText {
                                anchors.centerIn: parent
                                text: "Choose"
                                color: chooseMa.containsMouse ? M3.primaryOn : M3.surfaceOn
                                font.family: root.fontFamily
                                font.pixelSize: 10
                                font.weight: Font.DemiBold
                              }

                              MouseArea {
                                id: chooseMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.choose("avatar")
                              }
                            }
                          }
                        }

                        Divider {}

                        Item {
                          Layout.fillWidth: true
                          Layout.preferredHeight: 62

                          RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 14
                            anchors.rightMargin: 14
                            spacing: 14

                            Rectangle {
                              Layout.preferredWidth: 34
                              Layout.preferredHeight: 34
                              radius: M3.shapeFull
                              color: M3.surfaceContainerHighest

                              QIcon {
                                x: (parent.width - width) / 2
                                y: (parent.height - height) / 2
                                name: "camera-photo"
                                size: 18
                                color: M3.surfaceVariantOn
                              }
                            }

                            ColumnLayout {
                              Layout.fillWidth: true
                              spacing: 1

                              NativeText {
                                Layout.fillWidth: true
                                text: "Avatar file"
                                color: M3.surfaceOn
                                font.family: root.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.DemiBold
                              }

                              NativeText {
                                Layout.fillWidth: true
                                text: AvatarState.path !== "" ? AvatarState.path : "No file selected"
                                color: M3.surfaceVariantOn
                                font.family: root.fontFamily
                                font.pixelSize: 10
                                elide: Text.ElideMiddle
                              }
                            }

                            Rectangle {
                              Layout.preferredWidth: 66
                              Layout.preferredHeight: 28
                              visible: AvatarState.path !== ""
                              radius: M3.shapeFull
                              color: clearMa.containsMouse ? M3.primary : "transparent"
                              border.color: M3.outlineVariant
                              border.width: 1 / root.dpr
                              Behavior on color { CAnim {} }

                              NativeText {
                                anchors.centerIn: parent
                                text: "Remove"
                                color: clearMa.containsMouse ? M3.primaryOn : M3.surfaceVariantOn
                                font.family: root.fontFamily
                                font.pixelSize: 10
                                font.weight: Font.DemiBold
                              }

                              MouseArea {
                                id: clearMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: AvatarState.clear()
                              }
                            }
                          }
                        }
                      }
                    }
                  }
                }

                PageSlot {
                  pageIndex: 3
                  sourceComponent: Component {
                    Page {
                      width: pageFlick.width
                      viewHeight: pageFlick.height

                      Item {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 220
                        visible: !VisualizerState.visualizerAvailable

                        ColumnLayout {
                          anchors.centerIn: parent
                          spacing: 10

                          Rectangle {
                            Layout.preferredWidth: 54
                            Layout.preferredHeight: 54
                            Layout.alignment: Qt.AlignHCenter
                            radius: M3.shapeFull
                            color: M3.surfaceContainerHighest

                            QIcon {
                              x: (parent.width - width) / 2
                              y: (parent.height - height) / 2
                              name: "error"
                              size: 26
                              color: M3.surfaceVariantOn
                            }
                          }

                          NativeText {
                            Layout.alignment: Qt.AlignHCenter
                            text: "Install sharkvis or cava to use this feature"
                            color: M3.surfaceVariantOn
                            font.family: root.fontFamily
                            font.pixelSize: 12
                          }
                        }
                      }

                      SectionTitle {
                        visible: VisualizerState.visualizerAvailable
                        text: "VISUALIZER"
                      }

                      Group {
                        visible: VisualizerState.visualizerAvailable

                        ValueRow {
                          icon: "equalizer"
                          label: "Mode"
                          valueText: VisualizerState.modeLabel()
                          active: root.selIdx === 0
                          onActivated: root.activate(0)
                        }

                        Divider {}

                        ValueRow {
                          icon: "tune"
                          label: "Bars"
                          valueText: String(VisualizerState.bars)
                          active: root.selIdx === 1
                          onActivated: root.activate(1)
                        }

                        Divider {}

                        SwitchRow {
                          icon: "music"
                          label: "Show in top bar"
                          subtitle: "Audio bars in the bar"
                          checked: VisualizerState.topbar
                          active: root.selIdx === 2
                          onToggled: v => {
                            root.selIdx = 2
                            VisualizerState.setTopbar(v)
                          }
                        }

                        Divider {}

                        ValueRow {
                          icon: "bar-chart"
                          label: "Bar thickness"
                          valueText: VisualizerState.thickness + "px"
                          active: root.selIdx === 3
                          onActivated: root.activate(3)
                        }

                        Divider {}

                        ValueRow {
                          icon: "tune"
                          label: "Frame rate"
                          valueText: VisualizerState.fpsLabel()
                          active: root.selIdx === 4
                          onActivated: root.activate(4)
                        }

                        Divider {}

                        ValueRow {
                          icon: "waves"
                          label: "Wave stabilizer"
                          valueText: VisualizerState.waveSmoothLabel()
                          active: root.selIdx === 5
                          onActivated: root.activate(5)
                        }

                        Divider {}

                        ValueRow {
                          icon: "graphic-eq"
                          label: "Width"
                          valueText: VisualizerState.widthLabel()
                          active: root.selIdx === 6
                          onActivated: root.activate(6)
                        }

                        Divider {}

                        SwitchRow {
                          icon: "music"
                          label: "Follow music"
                          subtitle: "Use album cover colors for the shell and RGB, and the cover as a Liquid wallpaper"
                          checked: VisualizerState.followMusic
                          active: root.selIdx === 7
                          onToggled: v => {
                            root.selIdx = 7
                            VisualizerState.setFollowMusic(v)
                          }
                        }
                      }
                    }
                  }
                }

                PageSlot {
                  pageIndex: 4
                  sourceComponent: Component {
                    Page {
                      width: pageFlick.width
                      viewHeight: pageFlick.height

                      SectionTitle { text: "Performance" }

                      Group {
                        Repeater {
                          model: PerfMode.modes
                          delegate: ChoiceRow {
                            required property var modelData
                            required property int index
                            readonly property bool available: modelData !== "performance" || PerfMode.hasPerformance
                            icon: PerfMode.modeIcons[index]
                            label: PerfMode.modeNames[index]
                            subtitle: index === 0 && !PerfMode.hasPerformance ? "Not available on this system" : ""
                            selected: PerfMode.mode === modelData
                            dimmed: !available
                            onActivated: {
                              if (available)
                                PerfMode.setMode(modelData)
                            }
                          }
                        }
                      }

                      Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 42
                        visible: PerfMode.degraded
                        radius: M3.shapeMedium
                        color: M3.error

                        RowLayout {
                          anchors.fill: parent
                          anchors.leftMargin: 14
                          anchors.rightMargin: 14
                          spacing: 10

                          QIcon {
                            name: "error"
                            size: 18
                            color: M3.errorOn
                          }

                          NativeText {
                            Layout.fillWidth: true
                            text: "System reports degraded performance"
                            color: M3.errorOn
                            font.family: root.fontFamily
                            font.pixelSize: 11
                            elide: Text.ElideRight
                          }
                        }
                      }

                      SectionTitle {
                        visible: BrightnessState.keyboardAvailable
                        text: "Keyboard"
                      }

                      Group {
                        visible: BrightnessState.keyboardAvailable

                        SliderRow {
                          icon: "keyboard"
                          label: "Keyboard brightness"
                          value: BrightnessState.keyboardBright < 0 ? 0 : Math.max(0, Math.min(1, BrightnessState.keyboardBright))
                          text: Math.round((BrightnessState.keyboardBright < 0 ? 0 : Math.max(0, Math.min(1, BrightnessState.keyboardBright))) * 100) + "%"
                          onUserSet: v => BrightnessState.setKeyboard(v)
                          onReset: BrightnessState.resetKeyboard()
                        }
                      }

                      SectionTitle {
                        visible: SystemStats.chargeLimit >= 0
                        text: "Battery"
                      }

                      Group {
                        visible: SystemStats.chargeLimit >= 0

                        SliderRow {
                          icon: "bat-100-chg"
                          label: "Charge limit"
                          value: Math.max(0, Math.min(1, (SystemStats.chargeLimit - 40) / 60))
                          text: SystemStats.chargeLimit + "%"
                          onUserSet: v => Daemon.send({ op: "charge.set", value: Math.round(40 + Math.max(0, Math.min(1, v)) * 60) })
                          onReset: Daemon.send({ op: "charge.set", value: 100 })
                        }
                      }

                      SectionTitle { text: "Screen Behavior" }

                      Group {
                        SliderRow {
                          icon: "lock"
                          label: "Lock the screen after"
                          value: IdleManager.lockTimeout / 1800
                          text: root.fmtDur(IdleManager.lockTimeout)
                          onUserSet: v => IdleManager.setLockTimeout(v * 1800)
                          onReset: IdleManager.setLockTimeout(IdleManager.lockDef)
                        }

                        Divider {}

                        SliderRow {
                          icon: "device-desktop"
                          label: "Turn off the screen after"
                          value: IdleManager.screenOffDelay / 1800
                          text: root.fmtDur(IdleManager.screenOffDelay)
                          onUserSet: v => IdleManager.setScreenOffDelay(v * 1800)
                          onReset: IdleManager.setScreenOffDelay(IdleManager.screenOffDef)
                        }

                        Divider {}

                        SliderRow {
                          icon: "suspend"
                          label: "Automatic suspend"
                          value: IdleManager.suspendTimeout / 3600
                          text: root.fmtDur(IdleManager.suspendTimeout)
                          onUserSet: v => IdleManager.setSuspendTimeout(v * 3600)
                          onReset: IdleManager.setSuspendTimeout(IdleManager.suspendDef)
                        }
                      }
                    }
                  }
                }

                PageSlot {
                  pageIndex: 5
                  sourceComponent: Component {
                    Page {
                      width: pageFlick.width
                      viewHeight: pageFlick.height

                      SectionTitle { text: "Default Applications" }

                      Group {
                        Repeater {
                          model: root.appsItems
                          delegate: ColumnLayout {
                            required property var modelData
                            required property int index
                            readonly property string rowCat: modelData.cat
                            readonly property int rowIdx: index

                            Layout.fillWidth: true
                            spacing: 0

                            Item {
                              Layout.fillWidth: true
                              Layout.preferredHeight: 64

                              Rectangle {
                                anchors.fill: parent
                                color: appMa.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"
                                Behavior on color { CAnim {} }
                              }

                              RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 14
                                anchors.rightMargin: 14
                                spacing: 14

                                Rectangle {
                                  Layout.preferredWidth: 34
                                  Layout.preferredHeight: 34
                                  radius: M3.shapeFull
                                  color: M3.surfaceContainerHighest

                                  QIcon {
                                    x: (parent.width - width) / 2
                                    y: (parent.height - height) / 2
                                    name: modelData.icon
                                    size: 18
                                    color: M3.surfaceVariantOn
                                  }
                                }

                                ColumnLayout {
                                  Layout.fillWidth: true
                                  spacing: 1

                                  NativeText {
                                    Layout.fillWidth: true
                                    text: modelData.label
                                    color: M3.surfaceOn
                                    font.family: root.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.DemiBold
                                  }

                                  NativeText {
                                    Layout.fillWidth: true
                                    text: modelData.current
                                    color: M3.surfaceVariantOn
                                    font.family: root.fontFamily
                                    font.pixelSize: 10
                                    elide: Text.ElideRight
                                  }
                                }

                                Rectangle {
                                  Layout.preferredWidth: 72
                                  Layout.preferredHeight: 28
                                  radius: M3.shapeFull
                                  color: root.expandedApp === rowIdx || appMa.containsMouse ? M3.primary : "transparent"
                                  border.color: M3.outlineVariant
                                  border.width: 1 / root.dpr
                                  Behavior on color { CAnim {} }

                                  NativeText {
                                    anchors.centerIn: parent
                                    text: root.expandedApp === rowIdx ? "Hide" : "Change"
                                    color: root.expandedApp === rowIdx || appMa.containsMouse ? M3.primaryOn : M3.surfaceOn
                                    font.family: root.fontFamily
                                    font.pixelSize: 10
                                    font.weight: Font.DemiBold
                                  }
                                }
                              }

                              MouseArea {
                                id: appMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.toggleApp(rowIdx)
                              }
                            }

                            ColumnLayout {
                              Layout.fillWidth: true
                              Layout.leftMargin: 64
                              Layout.rightMargin: 14
                              Layout.bottomMargin: 10
                              visible: root.expandedApp === rowIdx
                              spacing: 4
                              onVisibleChanged: {
                                if (visible) {
                                  root.appSearch = ""
                                  appSearchInput.text = ""
                                }
                              }

                              OptionRow {
                                Layout.topMargin: 4
                                label: DefaultApps.resetLabel(rowCat)
                                selected: DefaultApps.isDefault(rowCat)
                                onActivated: root.resetApp(rowCat)
                              }

                              Rectangle {
                                Layout.fillWidth: true
                                Layout.topMargin: 4
                                Layout.preferredHeight: 34
                                radius: M3.shapeFull
                                color: M3.surfaceContainerHigh
                                border.color: appSearchInput.activeFocus ? M3.primary : M3.outlineVariant
                                border.width: 1 / root.dpr

                                QIcon {
                                  id: appSearchIcon
                                  anchors.left: parent.left
                                  anchors.leftMargin: 12
                                  anchors.verticalCenter: parent.verticalCenter
                                  name: "search"
                                  size: 15
                                  color: M3.surfaceVariantOn
                                }

                                NativeText {
                                  anchors.left: appSearchIcon.right
                                  anchors.leftMargin: 8
                                  anchors.right: parent.right
                                  anchors.rightMargin: 12
                                  anchors.verticalCenter: parent.verticalCenter
                                  text: "Search applications"
                                  visible: appSearchInput.text === ""
                                  color: M3.surfaceVariantOn
                                  font.family: root.fontFamily
                                  font.pixelSize: 11
                                }

                                TextInput {
                                  id: appSearchInput
                                  anchors.left: appSearchIcon.right
                                  anchors.leftMargin: 8
                                  anchors.right: parent.right
                                  anchors.rightMargin: 12
                                  anchors.verticalCenter: parent.verticalCenter
                                  color: M3.surfaceOn
                                  selectionColor: M3.primary
                                  selectedTextColor: M3.primaryOn
                                  font.family: root.fontFamily
                                  font.pixelSize: 11
                                  clip: true
                                  onTextChanged: root.appSearch = text
                                  Keys.onEscapePressed: event => {
                                    if (text !== "") {
                                      text = ""
                                      root.appSearch = ""
                                    } else {
                                      kbFocus.forceActiveFocus()
                                    }
                                    event.accepted = true
                                  }
                                  Keys.onReturnPressed: event => {
                                    const opts = root.appOptions(rowCat)
                                    if (opts.length > 0)
                                      root.chooseApp(rowCat, opts[0].id)
                                    event.accepted = true
                                  }
                                  Keys.onEnterPressed: event => {
                                    const opts = root.appOptions(rowCat)
                                    if (opts.length > 0)
                                      root.chooseApp(rowCat, opts[0].id)
                                    event.accepted = true
                                  }
                                }
                              }

                              ListView {
                                id: appList
                                Layout.fillWidth: true
                                Layout.topMargin: 2
                                Layout.preferredHeight: Math.min(contentHeight, 232)
                                height: Layout.preferredHeight
                                clip: true
                                spacing: 2
                                boundsBehavior: Flickable.StopAtBounds
                                model: root.appOptions(rowCat)

                                delegate: OptionRow {
                                  required property var modelData
                                  width: appList.width
                                  height: 36
                                  label: modelData.name
                                  selected: DefaultApps.currentIdOf(rowCat) === modelData.id
                                  onActivated: root.chooseApp(rowCat, modelData.id)
                                }

                                ScrollBar.vertical: ScrollBar {
                                  id: appListScroll
                                  width: 10
                                  policy: appList.contentHeight > appList.height + 1 ? ScrollBar.AsNeeded : ScrollBar.AlwaysOff
                                  contentItem: Item {
                                    implicitWidth: 10
                                    Rectangle {
                                      width: 4
                                      height: parent.height
                                      anchors.right: parent.right
                                      anchors.rightMargin: 5
                                      radius: M3.shapeFull
                                      color: M3.surfaceVariantOn
                                      opacity: appListScroll.pressed ? 1 : (appListScroll.active ? 0.8 : 0)
                                      Behavior on opacity { NumberAnimation { duration: 150; easing.type: Easing.OutCubic } }
                                    }
                                  }
                                }
                              }

                              NativeText {
                                Layout.fillWidth: true
                                Layout.topMargin: 4
                                Layout.bottomMargin: 4
                                visible: root.appOptions(rowCat).length === 0
                                text: "No applications found"
                                color: M3.surfaceVariantOn
                                font.family: root.fontFamily
                                font.pixelSize: 10
                              }
                            }

                            Divider {
                              visible: index < root.appsItems.length - 1
                            }
                          }
                        }
                      }
                    }
                  }
                }

                PageSlot {
                  pageIndex: 6
                  sourceComponent: Component {
                    Page {
                      width: pageFlick.width
                      viewHeight: pageFlick.height

                      Group {
                        Item {
                          Layout.fillWidth: true
                          Layout.preferredHeight: 124

                          Image {
                            anchors.right: parent.right
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            width: 100
                            height: 100
                            source: Qt.resolvedUrl("../assets/watchshark.png")
                            fillMode: Image.PreserveAspectFit
                            smooth: true
                            asynchronous: true
                          }

                          Column {
                            anchors.left: parent.left
                            anchors.leftMargin: 18
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 3

                            NativeText {
                              text: "SharkShell"
                              color: M3.surfaceOn
                              font.family: root.fontFamily
                              font.pixelSize: 21
                              font.weight: Font.DemiBold
                            }

                            NativeText {
                              text: "v" + shellVersion
                              color: M3.surfaceVariantOn
                              font.family: root.fontFamily
                              font.pixelSize: 11
                            }
                          }
                        }

                        Divider { Layout.leftMargin: 14 }

                        Repeater {
                          model: root.infoRows
                          delegate: ColumnLayout {
                            required property var modelData
                            required property int index
                            Layout.fillWidth: true
                            spacing: 0

                            InfoRow {
                              label: modelData.label
                              value: modelData.value
                            }

                            Divider {
                              Layout.leftMargin: 16
                              visible: index < root.infoRows.length - 1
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

  component NavItem: Item {
    id: nav

    property string icon: ""
    property string label: ""
    property int navIndex: 0
    readonly property bool active: root.activeTab === nav.navIndex

    Layout.fillWidth: true
    Layout.preferredHeight: 41

    Rectangle {
      anchors.fill: parent
      radius: M3.shapeFull
      color: nav.active ? M3.secondaryContainer : (navState.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
      Behavior on color { CAnim {} }
    }

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 14
      anchors.rightMargin: 12
      spacing: 12

      QIcon {
        name: nav.icon
        size: 19
        color: nav.active ? M3.secondaryContainerOn : M3.surfaceVariantOn
      }

      NativeText {
        Layout.fillWidth: true
        text: nav.label
        color: nav.active ? M3.secondaryContainerOn : M3.surfaceVariantOn
        font.family: root.fontFamily
        font.pixelSize: 12
        font.weight: nav.active ? Font.DemiBold : Font.Medium
        elide: Text.ElideRight
      }
    }

    StateLayer {
      id: navState
      showHoverBackground: false
      radius: M3.shapeFull
      onClicked: root.activeTab = nav.navIndex
    }
  }

  component NativeText: Text {
    renderType: Text.NativeRendering
  }

  component SectionTitle: NativeText {
    Layout.fillWidth: true
    Layout.topMargin: 2
    color: M3.surfaceVariantOn
    font.family: root.fontFamily
    font.pixelSize: 10
    font.weight: Font.DemiBold
    font.letterSpacing: 1.4
  }

  component Group: Rectangle {
    id: group

    default property alias contentData: groupCol.data

    readonly property real borderW: 1 / root.dpr

    Layout.fillWidth: true
    implicitHeight: groupCol.implicitHeight + group.borderW * 2
    color: "transparent"
    radius: M3.shapeLarge
    border.width: group.borderW
    border.color: M3.outlineVariant

    ClippingRectangle {
      anchors.fill: parent
      anchors.margins: group.borderW
      color: "transparent"
      radius: Math.max(0, group.radius - group.borderW)

      ColumnLayout {
        id: groupCol
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        spacing: 0
      }
    }
  }

  component PageSlot: Item {
    id: slot

    property int pageIndex: 0
    property alias sourceComponent: pageLoader.sourceComponent

    width: pageFlick.width
    height: pageLoader.item ? pageLoader.item.height : pageFlick.height

    Loader {
      id: pageLoader
      width: pageFlick.width
      height: item ? item.implicitHeight : 0
      active: slot.pageIndex === root.activeTab
        || (pageFlick.contentX < (slot.pageIndex + 1) * pageFlick.width
            && pageFlick.contentX + pageFlick.width > slot.pageIndex * pageFlick.width)
    }
  }

  component Page: Item {
    id: page

    property real viewHeight: 0

    default property alias contentData: pageCol.data

    implicitHeight: Math.max(pageCol.implicitHeight, page.viewHeight)
    height: implicitHeight

    ColumnLayout {
      id: pageCol
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.top: parent.top
      anchors.leftMargin: root.pagePadding
      anchors.rightMargin: root.pagePadding
      spacing: 13
    }
  }

  component Divider: Rectangle {
    Layout.fillWidth: true
    Layout.leftMargin: 62
    Layout.rightMargin: 14
    Layout.preferredHeight: 1 / root.dpr
    color: M3.outlineVariant
    opacity: 0.6
  }

  component ActionRow: Item {
    id: row

    property string icon: ""
    property string label: ""
    property string subtitle: ""
    property bool active: false
    signal activated()

    Layout.fillWidth: true
    Layout.preferredHeight: 58

    Rectangle {
      anchors.fill: parent
      color: row.active ? M3.primary : (rowState.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
      Behavior on color { CAnim {} }
    }

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 14
      anchors.rightMargin: 14
      spacing: 14

      Rectangle {
        Layout.preferredWidth: 34
        Layout.preferredHeight: 34
        radius: M3.shapeFull
        color: row.active ? M3.primaryOn : M3.surfaceContainerHighest
        Behavior on color { CAnim {} }

        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: row.icon
          size: 19
          color: row.active ? M3.primary : M3.surfaceVariantOn
        }
      }

      ColumnLayout {
        Layout.fillWidth: true
        spacing: 1

        NativeText {
          Layout.fillWidth: true
          text: row.label
          color: row.active ? M3.primaryOn : M3.surfaceOn
          font.family: root.fontFamily
          font.pixelSize: 13
          font.weight: Font.DemiBold
          elide: Text.ElideRight
        }

        NativeText {
          Layout.fillWidth: true
          visible: row.subtitle !== ""
          text: row.subtitle
          color: row.active ? M3.primaryOn : M3.surfaceVariantOn
          opacity: row.active ? 0.85 : 1
          font.family: root.fontFamily
          font.pixelSize: 11
          elide: Text.ElideRight
        }
      }

      QIcon {
        name: "chevron-right"
        size: 18
        color: row.active ? M3.primaryOn : M3.surfaceVariantOn
      }
    }

    StateLayer {
      id: rowState
      showHoverBackground: false
      radius: M3.shapeMedium
      onClicked: row.activated()
    }
  }

  component SwitchRow: Item {
    id: row

    property string icon: ""
    property string label: ""
    property string subtitle: ""
    property bool checked: false
    property bool active: false
    signal toggled(bool checked)

    Layout.fillWidth: true
    Layout.preferredHeight: 58

    Rectangle {
      anchors.fill: parent
      color: row.active ? M3.primary : (rowHover.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
      Behavior on color { CAnim {} }
    }

    MouseArea {
      id: rowHover
      anchors.fill: parent
      anchors.rightMargin: 76
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onClicked: row.toggled(!row.checked)
    }

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 14
      anchors.rightMargin: 14
      spacing: 14

      Rectangle {
        Layout.preferredWidth: 34
        Layout.preferredHeight: 34
        radius: M3.shapeFull
        color: row.active ? M3.primaryOn : M3.surfaceContainerHighest

        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: row.icon
          size: 19
          color: row.active ? M3.primary : M3.surfaceVariantOn
        }
      }

      ColumnLayout {
        Layout.fillWidth: true
        spacing: 1

        NativeText {
          Layout.fillWidth: true
          text: row.label
          color: row.active ? M3.primaryOn : M3.surfaceOn
          font.family: root.fontFamily
          font.pixelSize: 13
          font.weight: Font.DemiBold
          elide: Text.ElideRight
        }

        NativeText {
          Layout.fillWidth: true
          visible: row.subtitle !== ""
          text: row.subtitle
          color: row.active ? M3.primaryOn : M3.surfaceVariantOn
          opacity: row.active ? 0.85 : 1
          font.family: root.fontFamily
          font.pixelSize: 11
          elide: Text.ElideRight
        }
      }

      CToggle {
        id: toggle

        checked: row.checked
        onToggled: row.toggled(toggle.checked)
      }
    }
  }

  component SliderRow: Item {
    id: row

    property string icon: ""
    property string label: ""
    property string text: ""
    property real value: 0
    signal userSet(real v)
    signal reset()

    Layout.fillWidth: true
    Layout.preferredHeight: 70

    ColumnLayout {
      anchors.fill: parent
      anchors.leftMargin: 14
      anchors.rightMargin: 14
      anchors.topMargin: 9
      anchors.bottomMargin: 9
      spacing: 1

      RowLayout {
        Layout.fillWidth: true
        spacing: 12

        QIcon {
          name: row.icon
          size: 19
          color: M3.surfaceVariantOn
        }

        NativeText {
          Layout.fillWidth: true
          text: row.label
          color: M3.surfaceOn
          font.family: root.fontFamily
          font.pixelSize: 12
          font.weight: Font.DemiBold
          elide: Text.ElideRight
        }

        NativeText {
          text: row.text
          color: M3.surfaceVariantOn
          font.family: root.fontFamily
          font.pixelSize: 11
          horizontalAlignment: Text.AlignRight
        }

        IconBtn {
          implicitWidth: 22
          implicitHeight: 22
          icon: "refresh"
          iconSize: 14
          onClicked: row.reset()
        }
      }

      CSlider {
        Layout.fillWidth: true
        Layout.leftMargin: 31
        Layout.preferredHeight: 26
        wheelEnabled: false
        value: row.value
        onUserSet: v => row.userSet(v)
      }
    }
  }

  component ChoiceRow: Item {
    id: row

    property string icon: ""
    property string label: ""
    property string subtitle: ""
    property bool selected: false
    property bool active: false
    property bool dimmed: false
    signal activated()

    Layout.fillWidth: true
    Layout.preferredHeight: 58
    opacity: row.dimmed ? 0.45 : 1

    Rectangle {
      anchors.fill: parent
      color: row.active || row.selected ? M3.primary
           : rowState.containsMouse ? M3.overlay(M3.surfaceOn, 0.08)
           : "transparent"
      Behavior on color { CAnim {} }
    }

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 14
      anchors.rightMargin: 14
      spacing: 14

      Rectangle {
        Layout.preferredWidth: 34
        Layout.preferredHeight: 34
        radius: M3.shapeFull
        color: row.active || row.selected ? M3.primaryOn : M3.surfaceContainerHighest
        Behavior on color { CAnim {} }

        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: row.icon
          size: 19
          color: row.active || row.selected ? M3.primary : M3.surfaceVariantOn
        }
      }

      ColumnLayout {
        Layout.fillWidth: true
        spacing: 1

        NativeText {
          Layout.fillWidth: true
          text: row.label
          color: row.active || row.selected ? M3.primaryOn : M3.surfaceOn
          font.family: root.fontFamily
          font.pixelSize: 13
          font.weight: Font.DemiBold
          elide: Text.ElideRight
        }

        NativeText {
          Layout.fillWidth: true
          visible: row.subtitle !== ""
          text: row.subtitle
          color: row.active || row.selected ? M3.primaryOn : M3.surfaceVariantOn
          opacity: row.active || row.selected ? 0.85 : 1
          font.family: root.fontFamily
          font.pixelSize: 11
          elide: Text.ElideRight
        }
      }

      QIcon {
        visible: row.selected
        name: "check"
        size: 18
        color: M3.primaryOn
      }
    }

    StateLayer {
      id: rowState
      showHoverBackground: false
      radius: M3.shapeMedium
      disabled: row.dimmed
      onClicked: row.activated()
    }
  }

  component ValueRow: Item {
    id: row

    property string icon: ""
    property string label: ""
    property string valueText: ""
    property bool active: false
    signal activated()

    Layout.fillWidth: true
    Layout.preferredHeight: 56

    Rectangle {
      anchors.fill: parent
      color: row.active ? M3.primary : (rowState.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
      Behavior on color { CAnim {} }
    }

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 14
      anchors.rightMargin: 14
      spacing: 14

      Rectangle {
        Layout.preferredWidth: 34
        Layout.preferredHeight: 34
        radius: M3.shapeFull
        color: row.active ? M3.primaryOn : M3.surfaceContainerHighest
        Behavior on color { CAnim {} }

        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: row.icon
          size: 19
          color: row.active ? M3.primary : M3.surfaceVariantOn
        }
      }

      NativeText {
        Layout.fillWidth: true
        text: row.label
        color: row.active ? M3.primaryOn : M3.surfaceOn
        font.family: root.fontFamily
        font.pixelSize: 13
        font.weight: Font.DemiBold
        elide: Text.ElideRight
      }

      NativeText {
        text: row.valueText
        color: row.active ? M3.primaryOn : M3.surfaceVariantOn
        font.family: root.fontFamily
        font.pixelSize: 11
      }

      QIcon {
        name: "chevron-right"
        size: 18
        color: row.active ? M3.primaryOn : M3.surfaceVariantOn
      }
    }

    StateLayer {
      id: rowState
      showHoverBackground: false
      radius: M3.shapeMedium
      onClicked: row.activated()
    }
  }

  component OptionRow: Item {
    id: row

    property string label: ""
    property bool selected: false
    signal activated()

    Layout.fillWidth: true
    Layout.preferredHeight: 36

    Rectangle {
      anchors.fill: parent
      radius: M3.shapeFull
      color: row.selected ? M3.surfaceContainerHighest : (rowState.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
      Behavior on color { CAnim {} }
    }

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 12
      anchors.rightMargin: 12
      spacing: 10

      QIcon {
        visible: row.selected
        name: "check"
        size: 15
        color: M3.primary
      }

      NativeText {
        Layout.fillWidth: true
        text: row.label
        color: M3.surfaceOn
        font.family: root.fontFamily
        font.pixelSize: 11
        elide: Text.ElideRight
      }
    }

    StateLayer {
      id: rowState
      showHoverBackground: false
      radius: M3.shapeFull
      onClicked: row.activated()
    }
  }

  component InfoRow: Item {
    id: row

    property string label: ""
    property string value: ""

    Layout.fillWidth: true
    Layout.preferredHeight: 36

    RowLayout {
      anchors.fill: parent
      anchors.leftMargin: 18
      anchors.rightMargin: 18
      spacing: 12

      NativeText {
        Layout.preferredWidth: 110
        text: row.label
        color: M3.surfaceVariantOn
        font.family: root.fontFamily
        font.pixelSize: 11
      }

      NativeText {
        Layout.fillWidth: true
        text: row.value
        color: M3.surfaceOn
        font.family: root.fontFamily
        font.pixelSize: 12
        elide: Text.ElideRight
        horizontalAlignment: Text.AlignRight
      }
    }
  }
}
