import QtQuick
import QtQuick.Layouts
import QtQuick.Controls
import QtQuick.Window
import Quickshell
import Quickshell.Io
import Quickshell.Widgets
import Quickshell.Services.Mpris
import qs.components
import qs.daemons
import qs.services
import qs.utils

Item {
  id: root

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  property var targetScreen: null
  property bool shown: false
  property int activeTab: ClockState.tab
  onActiveTabChanged: ClockState.tab = activeTab
  property date calDate: new Date()
  property bool numericMonth: false
  property int tabRepeatInterval: 200
  property int tabRepeatDir: 1
  property int swipeDuration: Theme.animSwipe
  property real lastTabSwitch: 0
  property var expandedGroups: []
  property bool clearingAll: false

  readonly property var notifGroups: {
    NotificationServer.revision
    const model = NotificationServer.centerModel
    const map = {}
    const order = []
    for (let i = 0; i < model.count; i++) {
      const n = model.get(i)
      const app = n.appName || n.desktopEntry || n.app || "Notification"
      let g = map[app]
      if (!g) {
        g = { app: app, appIcon: "", desktopEntry: "", image: "", urgency: 0, notifs: [] }
        map[app] = g
        order.push(app)
      }
      if (!g.appIcon && n.appIcon)
        g.appIcon = n.appIcon
      if (!g.desktopEntry && n.desktopEntry)
        g.desktopEntry = n.desktopEntry
      if (!g.image && root.fileArt(n))
        g.image = root.fileArt(n)
      if ((n.urgency || 0) > g.urgency)
        g.urgency = n.urgency || 0
      g.notifs.push({
        notifId: n.notifId,
        summary: n.summary || "",
        body: n.body || "",
        time: n.time || "",
        urgency: n.urgency || 0
      })
    }
    return order.map(a => map[a])
  }

  function groupExpanded(app) {
    return root.expandedGroups.indexOf(app) >= 0
  }

  function toggleGroup(app) {
    const list = root.expandedGroups.slice()
    const i = list.indexOf(app)
    if (i >= 0)
      list.splice(i, 1)
    else
      list.push(app)
    root.expandedGroups = list
  }

  function clearNotifications() {
    if (root.clearingAll)
      return
    root.clearingAll = true
    clearAllTimer.start()
  }

  Timer {
    id: clearAllTimer
    interval: 230
    repeat: false
    onTriggered: {
      root.expandedGroups = []
      root.clearingAll = false
      NotificationServer.clearAll()
    }
  }

  property var sysVals: ["--", "--", "--", "--"]
  property var cpuHist: []
  property var memHist: []
  property var diskHist: []
  property var gpuHist: []

  function pushHist(arr, v) {
    let a = arr.slice()
    a.push(Util.clampPct(v))
    if (a.length > 30) a.shift()
    return a
  }

  property var _iconCache: ({})
  function fileArt(n) {
    const im = n && n.image ? String(n.image) : ""
    return (im !== "" && (im.startsWith("/") || im.startsWith("file://") || im.startsWith("image://"))) ? im : ""
  }
  function iconSrc(n) {
    const key = "i|" + ((n && n.appIcon) || "") + "|" + ((n && n.desktopEntry) || "")
    const hit = root._iconCache[key]
    if (hit !== undefined) return hit
    let s = Quickshell.iconPath("dialog-information", "dialog-information")
    const ic = (n && n.appIcon) || ""
    if (ic !== "") {
      s = Quickshell.iconPath(ic, "dialog-information")
    } else {
      const de = (n && n.desktopEntry) || ""
      if (de !== "") {
        const e = DesktopEntries.heuristicLookup(de)
        if (e && e.icon) s = Quickshell.iconPath(e.icon, "dialog-information")
        else s = Quickshell.iconPath(de, "dialog-information")
      }
    }
    if (Object.keys(root._iconCache).length < 200) root._iconCache[key] = s
    return s
  }
  function statValue(value) {
    return value === undefined || value === null || value < 0 ? "--" : String(value)
  }

  Connections {
    target: SystemStats
    function onUpdated() {
      if (!root.visible || root.activeTab !== 1)
        return
      const cur = root.sysVals.slice()
      while (cur.length < 4) cur.push("--")
      cur[0] = root.statValue(SystemStats.cpu)
      cur[1] = root.statValue(SystemStats.mem)
      cur[2] = root.statValue(SystemStats.disk)
      cur[3] = root.statValue(SystemStats.gpu)
      root.sysVals = cur
      if (SystemStats.cpu >= 0) root.cpuHist = root.pushHist(root.cpuHist, SystemStats.cpu)
      if (SystemStats.mem >= 0) root.memHist = root.pushHist(root.memHist, SystemStats.mem)
      if (SystemStats.disk >= 0) root.diskHist = root.pushHist(root.diskHist, SystemStats.disk)
      if (SystemStats.gpu >= 0) root.gpuHist = root.pushHist(root.gpuHist, SystemStats.gpu)
    }
  }

  function switchTab(dir) {
    const now = Date.now()
    if (now - root.lastTabSwitch > 350)
      root.tabRepeatInterval = 200
    root.lastTabSwitch = now
    root.swipeDuration = root.tabRepeatInterval < 200 ? Math.max(80, root.tabRepeatInterval) : Theme.animSwipe
    root.activeTab = (root.activeTab + dir + 3) % 3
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
      if (root.shown && !card.activeFocus)
        card.forceActiveFocus()
    }
  }

  Item {
    id: card
    anchors.fill: parent
    clip: true
    focus: true
    Keys.onPressed: event => {
      if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab) {
        event.accepted = true
        if (event.isAutoRepeat)
          return
        const dir = (event.key === Qt.Key_Backtab || (event.modifiers & Qt.ShiftModifier)) ? -1 : 1
        root.beginTabRepeat(dir)
      }
    }
    Keys.onReleased: event => {
      if (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab) {
        event.accepted = true
        if (!event.isAutoRepeat)
          root.endTabRepeat()
      }
    }
    Keys.onEscapePressed: ClockState.close()
    onActiveFocusChanged: {
      if (!activeFocus)
        root.endTabRepeat()
    }

    MouseArea { anchors.fill: parent }

    ColumnLayout {
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.top: parent.top
      anchors.topMargin: 12
      height: 400
      spacing: 0

      RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: 12
        Layout.rightMargin: 12
        Layout.preferredHeight: Pixel.snap(34, root.dpr)
        spacing: 0
        Repeater {
          model: [
            { label: "Calendar", idx: 0 },
            { label: "System",   idx: 1 },
            { label: "Media",    idx: 2 }
          ]
          delegate: Item {
            required property var modelData
            Layout.preferredWidth: 80
            Layout.preferredHeight: 28
            property bool active: root.activeTab === modelData.idx
            Rectangle {
              anchors.fill: parent
              anchors.margins: 2
              radius: M3.shapeFull
              color: parent.active ? M3.secondaryContainer : (tabArea.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
              Behavior on color { CAnim {} }
            }
            Text {
              anchors.centerIn: parent
              text: modelData.label
              color: parent.active ? M3.secondaryContainerOn : M3.surfaceVariantOn
              font.family: Theme.fontFamily
              font.pixelSize: 12
            }
            MouseArea {
              id: tabArea
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onClicked: root.activeTab = modelData.idx
            }
          }
        }
        Item { Layout.fillWidth: true }
      }

      Item {
        id: swipeContainer
        Layout.fillWidth: true
        Layout.fillHeight: true
        clip: true

        Row {
          id: tabsRow
          x: root.activeTab * -(swipeContainer.width)
          Behavior on x {
            Anim { type: Anim.DefaultSpatial }
          }

          Loader {
            property int tabIndex: 0
            width: swipeContainer.width
            height: swipeContainer.height
            active: tabIndex === root.activeTab
              || (tabsRow.x + tabIndex * swipeContainer.width < swipeContainer.width
                  && tabsRow.x + (tabIndex + 1) * swipeContainer.width > 0)
            sourceComponent: Component {
              Item {
                width: swipeContainer.width
                height: swipeContainer.height

                Group {
                  anchors.left: parent.left
                  anchors.leftMargin: 12
                  anchors.right: parent.horizontalCenter
                  anchors.rightMargin: 8
                  anchors.top: parent.top
                  anchors.topMargin: 8
                  anchors.bottom: parent.bottom
                  anchors.bottomMargin: 8

                  WheelHandler {
                    acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                    onWheel: event => {
                      const d = root.calDate
                      if (event.angleDelta.y > 0)
                        root.calDate = new Date(d.getFullYear(), d.getMonth() - 1, 1)
                      else if (event.angleDelta.y < 0)
                        root.calDate = new Date(d.getFullYear(), d.getMonth() + 1, 1)
                      event.accepted = true
                    }
                  }

                  ColumnLayout {
                    anchors.fill: parent
                    spacing: 4

                    RowLayout {
                      Layout.fillWidth: true
                      spacing: 4

                      IconBtn {
                        Layout.preferredWidth: 28
                        Layout.preferredHeight: 28
                        icon: "chevron-left"
                        iconSize: 16
                        onClicked: {
                          const d = root.calDate
                          root.calDate = new Date(d.getFullYear(), d.getMonth() - 1, 1)
                        }
                      }

                      Item {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 28

                        Text {
                          anchors.centerIn: parent
                          text: root.numericMonth ? root.calDate.toLocaleDateString(Qt.locale(), "MM yyyy") : grid.title
                          color: M3.primary
                          font.family: Theme.fontFamily
                          font.pixelSize: 12
                          font.weight: Font.Medium
                          font.capitalization: root.numericMonth ? Font.MixedCase : Font.Capitalize
                        }

                        MouseArea {
                          anchors.fill: parent
                          acceptedButtons: Qt.LeftButton | Qt.RightButton
                          cursorShape: Qt.PointingHandCursor
                          onClicked: mouse => {
                            if (mouse.button === Qt.RightButton)
                              root.calDate = new Date()
                            else
                              root.numericMonth = !root.numericMonth
                          }
                        }
                      }

                      IconBtn {
                        Layout.preferredWidth: 28
                        Layout.preferredHeight: 28
                        icon: "chevron-right"
                        iconSize: 16
                        onClicked: {
                          const d = root.calDate
                          root.calDate = new Date(d.getFullYear(), d.getMonth() + 1, 1)
                        }
                      }
                    }

                    DayOfWeekRow {
                      Layout.fillWidth: true
                      locale: grid.locale

                      delegate: Text {
                        required property var model
                        text: model.shortName.charAt(0).toUpperCase() + model.shortName.slice(1)
                        color: model.day === 0 || model.day === 6 ? M3.tertiary : M3.surfaceOn
                        font.family: Theme.fontFamily
                        font.pixelSize: 10
                        font.weight: Font.Medium
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                      }
                    }

                    Item {
                      Layout.fillWidth: true
                      Layout.fillHeight: true

                      MonthGrid {
                        id: grid
                        anchors.fill: parent

                        month: root.calDate.getMonth()
                        year: root.calDate.getFullYear()
                        locale: Qt.locale()
                        spacing: 3

                        delegate: Item {
                          id: dayItem
                          required property var model
                          implicitWidth: implicitHeight
                          implicitHeight: dayText.implicitHeight + M3.paddingSmall

                          Rectangle {
                            anchors.centerIn: parent
                            width: 24
                            height: 24
                            radius: M3.shapeFull
                            color: M3.primary
                            visible: dayItem.model.today
                          }

                          Text {
                            id: dayText
                            anchors.centerIn: parent
                            text: dayItem.model.day
                            color: dayItem.model.today ? M3.primaryOn : ((dayItem.model.date.getDay() === 0 || dayItem.model.date.getDay() === 6) ? M3.tertiary : M3.surfaceVariantOn)
                            opacity: dayItem.model.today || dayItem.model.month === grid.month ? 1 : 0.4
                            font.family: Theme.fontFamily
                            font.pixelSize: 11
                          }
                        }
                      }
                    }

                  }
                }

                  Group {
                    anchors.left: parent.horizontalCenter
                    anchors.leftMargin: 8
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.top: parent.top
                    anchors.topMargin: 8
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: 8

                    ColumnLayout {
                      anchors.fill: parent
                      spacing: 8

                      Item {
                        Layout.fillWidth: true
                        implicitHeight: notifCount.implicitHeight

                        Text {
                          id: notifCount

                          anchors.verticalCenter: parent.verticalCenter
                          anchors.left: parent.left
                          anchors.leftMargin: NotificationServer.centerModel.count > 0 ? 0 : -width - 4
                          opacity: NotificationServer.centerModel.count > 0 ? 1 : 0
                          text: NotificationServer.centerModel.count > 0 ? String(NotificationServer.centerModel.count) : ""
                          color: M3.outline
                          font.family: Theme.fontFamily
                          font.pixelSize: 12

                          Behavior on anchors.leftMargin { Anim { type: Anim.FastSpatial } }
                          Behavior on opacity { Anim { type: Anim.DefaultEffects } }
                        }

                        IconBtn {
                          id: clearAll

                          anchors.right: parent.right
                          anchors.verticalCenter: parent.verticalCenter
                          implicitWidth: 22
                          implicitHeight: 22
                          icon: "clear_all"
                          iconSize: 15
                          opacity: NotificationServer.centerModel.count > 0 ? 1 : 0
                          enabled: opacity > 0
                          onClicked: root.clearNotifications()

                          Behavior on opacity { Anim { type: Anim.DefaultEffects } }
                        }
                      }

                      Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true

                        Flickable {
                          id: notifView
                          anchors.fill: parent
                          clip: true
                          contentWidth: width
                          contentHeight: notifColumn.implicitHeight
                          boundsBehavior: Flickable.StopAtBounds

                          Column {
                            id: notifColumn
                            width: notifView.width
                            spacing: 6

                            Repeater {
                              model: root.notifGroups

                              delegate: Item {
                                id: groupItem
                                required property var modelData

                                width: notifColumn.width
                                height: implicitHeight
                                implicitHeight: groupCol.implicitHeight + 16

                                readonly property bool expanded: root.groupExpanded(groupItem.modelData.app)

                                clip: true
                                opacity: root.clearingAll ? 0 : 1
                                transform: Translate {
                                  x: root.clearingAll ? groupItem.width : 0
                                  Behavior on x { NumberAnimation { duration: 220; easing.type: Easing.OutCubic } }
                                }
                                Behavior on opacity { NumberAnimation { duration: 200; easing.type: Easing.OutCubic } }

                                Rectangle {
                                  anchors.fill: parent
                                  radius: M3.shapeLarge
                                  color: groupItem.modelData.urgency === 2 ? M3.alpha(M3.error, 0.14) : M3.surfaceContainerHigh
                                }

                                ColumnLayout {
                                  id: groupCol
                                  anchors.left: parent.left
                                  anchors.right: parent.right
                                  anchors.top: parent.top
                                  anchors.margins: 8
                                  spacing: 6

                                  RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Rectangle {
                                      Layout.preferredWidth: 34
                                      Layout.preferredHeight: 34
                                      radius: M3.shapeFull
                                      clip: true
                                      color: groupItem.modelData.urgency === 2 ? M3.error : M3.secondaryContainer

                                      IconImage {
                                        anchors.fill: parent
                                        anchors.margins: 7
                                        visible: !groupItem.modelData.image
                                        source: root.iconSrc(groupItem.modelData)
                                        implicitSize: 20
                                      }

                                      Image {
                                        anchors.fill: parent
                                        visible: !!groupItem.modelData.image
                                        source: groupItem.modelData.image || ""
                                        fillMode: Image.PreserveAspectCrop
                                        asynchronous: true
                                        sourceSize.width: 68
                                        sourceSize.height: 68
                                      }
                                    }

                                    ColumnLayout {
                                      Layout.fillWidth: true
                                      spacing: 1

                                      Text {
                                        Layout.fillWidth: true
                                        text: groupItem.modelData.app
                                        color: M3.surfaceVariantOn
                                        font.family: Theme.fontFamily
                                        font.pixelSize: 11
                                        elide: Text.ElideRight
                                      }

                                      Text {
                                        Layout.fillWidth: true
                                        text: groupItem.modelData.notifs.length > 0 ? groupItem.modelData.notifs[0].summary : ""
                                        color: M3.surfaceOn
                                        font.family: Theme.fontFamily
                                        font.pixelSize: 11
                                        elide: Text.ElideRight
                                      }

                                      Text {
                                        Layout.fillWidth: true
                                        visible: !groupItem.expanded && text !== ""
                                        text: groupItem.modelData.notifs.length > 0 ? groupItem.modelData.notifs[0].body : ""
                                        color: M3.outline
                                        font.family: Theme.fontFamily
                                        font.pixelSize: 9
                                        elide: Text.ElideRight
                                        maximumLineCount: 1
                                      }
                                    }

                                    Text {
                                      Layout.alignment: Qt.AlignTop
                                      Layout.topMargin: 2
                                      text: groupItem.modelData.notifs.length > 0 ? groupItem.modelData.notifs[0].time : ""
                                      color: M3.outline
                                      font.family: Theme.fontFamily
                                      font.pixelSize: 9
                                    }

                                    Rectangle {
                                      Layout.alignment: Qt.AlignTop
                                      implicitWidth: countPill.implicitWidth + 14
                                      implicitHeight: 22
                                      radius: M3.shapeFull
                                      color: countMa.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : M3.surfaceContainerHighest

                                      Behavior on color { CAnim {} }

                                      RowLayout {
                                        id: countPill
                                        anchors.centerIn: parent
                                        spacing: 1

                                        Text {
                                          text: groupItem.modelData.notifs.length
                                          color: M3.surfaceVariantOn
                                          font.family: Theme.fontFamily
                                          font.pixelSize: 10
                                        }

                                        QIcon {
                                          name: "expand_more"
                                          size: 14
                                          color: M3.surfaceVariantOn
                                          rotation: groupItem.expanded ? 180 : 0
                                          Behavior on rotation { Anim { type: Anim.FastEffects } }
                                        }
                                      }

                                      MouseArea {
                                        id: countMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: root.toggleGroup(groupItem.modelData.app)
                                      }
                                    }
                                  }

                                  Item {
                                    Layout.fillWidth: true
                                    Layout.topMargin: -2
                                    implicitHeight: groupItem.expanded ? expandedCol.implicitHeight : 0
                                    clip: true
                                    opacity: groupItem.expanded ? 1 : 0
                                    visible: opacity > 0.001

                                    Behavior on implicitHeight { Anim { type: Anim.DefaultSpatial } }
                                    Behavior on opacity { Anim { type: Anim.FastEffects } }

                                    ColumnLayout {
                                      id: expandedCol
                                      anchors.left: parent.left
                                      anchors.right: parent.right
                                      anchors.top: parent.top
                                      spacing: 6

                                      Repeater {
                                        model: groupItem.modelData.notifs

                                        delegate: Rectangle {
                                          id: rowCard
                                          required property var modelData

                                          Layout.fillWidth: true
                                          implicitHeight: rowCard.leaving ? 0 : rowCol.implicitHeight + 16
                                          radius: M3.shapeMedium
                                          color: M3.surfaceContainerHighest
                                          clip: true
                                          property bool leaving: false
                                          property bool dragging: false
                                          property real shift: 0
                                          readonly property real dragFade: 1 - Math.min(0.8, Math.abs(rowCard.shift) / Math.max(1, rowCard.width))
                                          opacity: rowCard.leaving ? 0 : rowCard.dragFade
                                          scale: rowCard.leaving ? 0.92 : 1
                                          transform: Translate { x: rowCard.shift }

                                          function dismiss(dir) {
                                            if (rowCard.leaving)
                                              return
                                            rowCard.leaving = true
                                            rowCard.shift = (dir === undefined || dir >= 0) ? rowCard.width + 24 : -rowCard.width - 24
                                            dismissTimer.start()
                                          }

                                          Timer {
                                            id: dismissTimer
                                            interval: 240
                                            repeat: false
                                            onTriggered: NotificationServer.dismissById(rowCard.modelData.notifId)
                                          }

                                          Behavior on implicitHeight { enabled: rowCard.leaving; NumberAnimation { duration: 240; easing.type: Easing.OutCubic } }
                                          Behavior on shift { enabled: !rowCard.dragging; NumberAnimation { duration: rowCard.leaving ? 220 : 200; easing.type: Easing.OutCubic } }
                                          Behavior on opacity { enabled: rowCard.leaving; NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }
                                          Behavior on scale { enabled: rowCard.leaving; NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }

                                          ColumnLayout {
                                            id: rowCol
                                            anchors.left: parent.left
                                            anchors.right: parent.right
                                            anchors.top: parent.top
                                            anchors.margins: 8
                                            spacing: 2

                                            Text {
                                              Layout.fillWidth: true
                                              Layout.rightMargin: 18
                                              text: rowCard.modelData.summary
                                              color: M3.surfaceOn
                                              font.family: Theme.fontFamily
                                              font.pixelSize: 11
                                              wrapMode: Text.WordWrap
                                              maximumLineCount: 2
                                              elide: Text.ElideRight
                                            }

                                            Text {
                                              Layout.fillWidth: true
                                              visible: text !== ""
                                              text: rowCard.modelData.body
                                              color: M3.outline
                                              font.family: Theme.fontFamily
                                              font.pixelSize: 10
                                              wrapMode: Text.WordWrap
                                              maximumLineCount: 5
                                              elide: Text.ElideRight
                                            }

                                            Text {
                                              text: rowCard.modelData.time
                                              color: M3.outline
                                              font.family: Theme.fontFamily
                                              font.pixelSize: 9
                                            }
                                          }

                                          Rectangle {
                                            anchors.right: parent.right
                                            anchors.top: parent.top
                                            anchors.margins: 6
                                            width: 16
                                            height: 16
                                            radius: M3.shapeFull
                                            color: rowClose.containsMouse ? M3.overlay(M3.surfaceOn, 0.12) : "transparent"

                                            Text {
                                              anchors.centerIn: parent
                                              text: "✕"
                                              color: M3.surfaceVariantOn
                                              font.pixelSize: 8
                                            }

                                            MouseArea {
                                              id: rowClose
                                              anchors.fill: parent
                                              hoverEnabled: true
                                              cursorShape: Qt.PointingHandCursor
                                              onClicked: rowCard.dismiss()
                                            }
                                          }

                                          MouseArea {
                                            id: rowDrag
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            z: -1
                                            property real pressX: 0
                                            property bool moved: false

                                            onPressed: mouse => {
                                              rowDrag.pressX = mouse.x
                                              rowDrag.moved = false
                                              rowCard.dragging = true
                                              rowCard.shift = 0
                                            }
                                            onPositionChanged: mouse => {
                                              if (!pressed)
                                                return
                                              const dx = mouse.x - rowDrag.pressX
                                              if (!rowDrag.moved && Math.abs(dx) > 6) {
                                                rowDrag.moved = true
                                                notifView.interactive = false
                                              }
                                              if (rowDrag.moved)
                                                rowCard.shift = Math.max(-rowCard.width, Math.min(rowCard.width, dx))
                                            }
                                            onReleased: {
                                              notifView.interactive = true
                                              rowCard.dragging = false
                                              if (rowDrag.moved && Math.abs(rowCard.shift) > rowCard.width * 0.3)
                                                rowCard.dismiss(rowCard.shift)
                                              else
                                                rowCard.shift = 0
                                              if (!rowDrag.moved) {
                                                NotificationServer.activate(rowCard.modelData.notifId)
                                                ClockState.close()
                                                rowCard.dismiss()
                                              }
                                              rowDrag.moved = false
                                            }
                                            onCanceled: {
                                              notifView.interactive = true
                                              rowCard.dragging = false
                                              rowCard.shift = 0
                                              rowDrag.moved = false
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

                        Column {
                          anchors.centerIn: parent
                          spacing: 8
                          visible: NotificationServer.centerModel.count === 0

                          QIcon {
                            anchors.horizontalCenter: parent.horizontalCenter
                            name: "notifications-disabled"
                            size: 34
                            color: M3.outlineVariant
                          }

                          Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: "All up to date!"
                            color: M3.outlineVariant
                            font.family: Theme.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.Medium
                          }
                        }
                      }
                    }
                  }
              }
            }
          }

          Loader {
            property int tabIndex: 1
            width: swipeContainer.width
            height: swipeContainer.height
            active: tabIndex === root.activeTab
              || (tabsRow.x + tabIndex * swipeContainer.width < swipeContainer.width
                  && tabsRow.x + (tabIndex + 1) * swipeContainer.width > 0)
            sourceComponent: Component {
              Item {
                width: swipeContainer.width
                height: swipeContainer.height

                GridLayout {
                  anchors.fill: parent
                  anchors.margins: 8
                  anchors.leftMargin: 20
                  anchors.rightMargin: 20
                  columns: 2
                  rowSpacing: 8
                  columnSpacing: 8

                  Repeater {
                    model: [
                      { label: "Cpu",  icon: "brand-speedtest", idx: 0 },
                      { label: "Mem",  icon: "cpu", idx: 1 },
                      { label: "Disk", icon: "database", idx: 2 },
                      { label: "Gpu",  icon: "device-desktop", idx: 3 }
                    ]
                    delegate: Rectangle {
                      required property var modelData
                      Layout.fillWidth: true
                      Layout.fillHeight: true
                      color: "transparent"
                      border.color: M3.outlineVariant
                      radius: M3.shapeMedium
                      border.width: 1 / root.dpr
                      ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 8
                        spacing: 4

                        RowLayout {
                          Layout.fillWidth: true
                          spacing: 0
                          Item { Layout.preferredWidth: 14; Layout.preferredHeight: 14; QIcon { anchors.centerIn: parent; name: modelData.icon; size: 14; color: M3.surfaceOn } }
                          Text { text: "  " + modelData.label; color: M3.surfaceOn; font.family: Theme.fontFamily; font.pixelSize: 10 }
                          Item { Layout.fillWidth: true; height: 1 }
                          Text {
                            text: { const v = root.sysVals[modelData.idx]; return v !== undefined && v !== "--" ? v + "%" : "--" }
                            color: M3.surfaceOn; font.family: Theme.fontFamily; font.pixelSize: 11
                          }
                        }

                        Item {
                          Layout.fillWidth: true; Layout.fillHeight: true
                          Canvas {
                            anchors.centerIn: parent; width: 72; height: 72
                            property real pct: { const v = parseInt(root.sysVals[modelData.idx] || "0"); return Util.clampPct(isNaN(v) ? 0 : v) / 100 }
                            onPctChanged: requestPaint()
                            onPaint: {
                              const ctx = getContext("2d"); ctx.clearRect(0, 0, width, height)
                              const cx = width/2, cy = height/2, r = 28, lw = 3
                              ctx.lineWidth = lw; ctx.lineCap = "round"
                              ctx.beginPath(); ctx.strokeStyle = M3.outlineVariant; ctx.arc(cx, cy, r, 0, Math.PI*2); ctx.stroke()
                              if (pct > 0) { ctx.beginPath(); ctx.strokeStyle = M3.surfaceOn; ctx.arc(cx, cy, r, -Math.PI/2, -Math.PI/2 + Math.PI*2*pct); ctx.stroke() }
                            }
                          }
                        }

                        Canvas {
                          Layout.fillWidth: true; Layout.preferredHeight: 20
                          property var hist: { if (modelData.idx === 0) return root.cpuHist; if (modelData.idx === 1) return root.memHist; if (modelData.idx === 2) return root.diskHist; return root.gpuHist }
                          onHistChanged: requestPaint()
                          onPaint: {
                            const ctx = getContext("2d"); ctx.clearRect(0, 0, width, height)
                            if (!hist || hist.length < 2) return
                            ctx.strokeStyle = M3.surfaceOn; ctx.lineWidth = 1; ctx.beginPath()
                            for (let i = 0; i < hist.length; i++) {
                              const x = i / Math.max(1, hist.length - 1) * width; const y = height - (hist[i] / 100 * height)
                              if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y)
                            }
                            ctx.stroke()
                          }
                        }
                      }
                    }
                  }
                }
              }
            }
          }

          Loader {
            property int tabIndex: 2
            width: swipeContainer.width
            height: swipeContainer.height
            active: tabIndex === root.activeTab
              || (tabsRow.x + tabIndex * swipeContainer.width < swipeContainer.width
                  && tabsRow.x + (tabIndex + 1) * swipeContainer.width > 0)
            sourceComponent: Component {
              Item {
                width: swipeContainer.width
                height: swipeContainer.height

                ColumnLayout {
                  anchors.fill: parent
                  spacing: 0



                    Item {
                      id: mediaSingle
                      Layout.fillWidth: true
                      Layout.fillHeight: true
                      visible: true
                      property var levels: []
                      property var waveLevels: []
                      property var waveHistory: []
                      readonly property int historyCap: 2048
                      readonly property int visBars: VisualizerState.bars
                     property var cur: MediaState.current
                     property string rawArt: cur && cur.trackArtUrl ? String(cur.trackArtUrl) : ""
                     property bool artFallback: false
                     onRawArtChanged: artFallback = false
                     property string hiResArt: {
                       let u = rawArt
                       if (u === "") return ""
                       if (u.indexOf("googleusercontent.com") !== -1 || u.indexOf("ggpht.com") !== -1) {
                         u = u.replace(/=s\d+/, "=s544")
                         u = u.replace(/=w\d+-h\d+/, "=w544-h544")
                       }
                       if (u.indexOf("ytimg.com") !== -1) {
                         u = u.replace(/\/(hqdefault|mqdefault|sddefault)\./, "/maxresdefault.")
                         u = u.replace(/\/default\./, "/maxresdefault.")
                       }
                       return u
                     }
                      property string artUrl: (artFallback || hiResArt === "") ? rawArt : hiResArt
                      property string displayArt: artUrl
                     ColumnLayout {
                        anchors.fill: parent
                        spacing: 0

                        RowLayout {
                          Layout.fillWidth: true
                          Layout.fillHeight: true
                          spacing: 0

                           ColumnLayout {
                              Layout.fillWidth: true
                              Layout.fillHeight: true
                              Layout.leftMargin: 12
                              Layout.rightMargin: 12
                              Layout.topMargin: 8
                              Layout.bottomMargin: 8
                              spacing: 6

                            ColumnLayout {
                              visible: true
                              spacing: 2
                              Text {
                                Layout.fillWidth: true
                                maximumLineCount: 2
                                elide: Text.ElideRight
                                text: mediaSingle.cur ? (mediaSingle.cur.trackTitle || "Unknown") : "no songs playing"
                                color: M3.surfaceOn
                                font.family: Theme.fontFamily
                                font.pixelSize: 15
                                font.bold: true
                                wrapMode: Text.Wrap
                              }
                              Text {
                                Layout.fillWidth: true
                                text: {
                                  if (!mediaSingle.cur) return ""
                                  const a = mediaSingle.cur.trackArtist || ""
                                  const b = mediaSingle.cur.trackAlbum || ""
                                  if (a && b) return a + " — " + b
                                  return a || b || (mediaSingle.cur.identity || "")
                                }
                                color: M3.surfaceVariantOn
                                font.family: Theme.fontFamily
                                font.pixelSize: 11
                                elide: Text.ElideRight
                              }
                            }

                            Rectangle {
                              Layout.fillWidth: true
                              Layout.fillHeight: true
                              Layout.preferredHeight: 150
                              color: "transparent"
                              clip: true
                              Process {
                                id: visProc
                                running: root.shown && root.activeTab === 2 && VisualizerState.visualizerAvailable && Audio.hasStreams && !LockState.locked
                                command: Daemon.guarded(["sh", "-c", VisualizerState.command(VisualizerState.mode, VisualizerState.bars)])
                                stdout: SplitParser {
                                  onRead: data => {
                                    const parts = String(data).split(";")
                                    const arr = []
                                    for (let i = 0; i < parts.length; i++) {
                                      const v = parseInt(parts[i], 10)
                                      if (!isNaN(v)) arr.push(Util.clampPct(v))
                                    }
                                    if (arr.length > 0) {
                                      if (VisualizerState.mode === "wave") {
                                        mediaSingle.waveLevels = VisualizerState.stabilize(mediaSingle.waveLevels, arr)
                                        var history = mediaSingle.waveHistory.concat(mediaSingle.waveLevels)
                                        if (history.length > mediaSingle.historyCap)
                                          history = history.slice(history.length - mediaSingle.historyCap)
                                        mediaSingle.waveHistory = history
                                      } else {
                                        mediaSingle.levels = arr
                                      }
                                    }
                                  }
                                }
                              }
                              Row {
                                id: barRow
                                anchors.fill: parent
                                anchors.margins: 8
                                spacing: 2
                                visible: VisualizerState.mode === "bars"
                                Repeater {
                                  model: mediaSingle.visBars
                                  delegate: Item {
                                    required property int index
                                    width: Math.max(1, (barRow.width - (mediaSingle.visBars - 1) * barRow.spacing) / mediaSingle.visBars)
                                    height: barRow.height
                                    Rectangle {
                                      anchors.bottom: parent.bottom
                                      anchors.left: parent.left
                                      anchors.right: parent.right
                                      height: Math.max(2, parent.height * ((mediaSingle.levels[index] || 0) / 100))
                                      color: M3.surfaceOn
                                    }
                                  }
                                }
                              }
                              Canvas {
                                anchors.centerIn: parent
                                readonly property bool square: VisualizerState.mode === "oscilloscope"
                                width: Math.max(0, (square ? Math.min(parent.width, parent.height) : parent.width) - 16)
                                height: square ? width : Math.max(0, parent.height - 16)
                                visible: VisualizerState.mode !== "bars"
                                property var pts: VisualizerState.mode === "oscilloscope" ? mediaSingle.levels : mediaSingle.waveHistory
                                onPtsChanged: if (visible) requestPaint()
                                onVisibleChanged: if (visible) requestPaint()
                                onWidthChanged: if (visible) requestPaint()
                                onHeightChanged: if (visible) requestPaint()
                                function strokePath(ctx, w, a) {
                                  ctx.strokeStyle = M3.surfaceOn
                                  ctx.lineWidth = w
                                  ctx.globalAlpha = a
                                  ctx.beginPath()
                                  const n = pts ? pts.length : 0
                                  const count = Math.max(2, Math.min(n, Math.floor(width)))
                                  const start = n - count
                                  for (var i = 0; i < count; i++) {
                                    var v = Util.clampPct(pts[start + i] || 0)
                                    var x = (i / (count - 1)) * width
                                    var y = height - (v / 100) * height
                                    if (i === 0) ctx.moveTo(x, y)
                                    else ctx.lineTo(x, y)
                                  }
                                  ctx.stroke()
                                  ctx.globalAlpha = 1
                                }
                                function scopePath(ctx, w, a) {
                                  ctx.strokeStyle = M3.surfaceOn
                                  ctx.lineWidth = w
                                  ctx.globalAlpha = a
                                  ctx.beginPath()
                                  const n = Math.floor((pts ? pts.length : 0) / 2)
                                  for (var i = 0; i < n; i++) {
                                    var x = Util.clampPct(pts[2 * i] || 0) / 100 * width
                                    var y = height - Util.clampPct(pts[2 * i + 1] || 0) / 100 * height
                                    if (i === 0) ctx.moveTo(x, y)
                                    else ctx.lineTo(x, y)
                                  }
                                  ctx.stroke()
                                  ctx.globalAlpha = 1
                                }
                                onPaint: {
                                  var ctx = getContext("2d")
                                  var n = pts ? pts.length : 0
                                  if (width <= 0 || height <= 0) return
                                  ctx.lineJoin = "round"
                                  if (VisualizerState.mode === "oscilloscope") {
                                    if (n < 4) return
                                    ctx.clearRect(0, 0, width, height)
                                    scopePath(ctx, 2, 1)
                                  } else {
                                    if (n < 2) return
                                    ctx.clearRect(0, 0, width, height)
                                    strokePath(ctx, 2, 1)
                                  }
                                }
                              }
                              Connections {
                                target: VisualizerState
                                function onModeChanged() { mediaSingle.waveLevels = []; mediaSingle.waveHistory = []; if (visProc.running) { visProc.running = false; visProc.running = true } }
                                function onBarsChanged() { mediaSingle.waveLevels = []; mediaSingle.waveHistory = []; if (visProc.running) { visProc.running = false; visProc.running = true } }
                                function onFpsChanged() { mediaSingle.waveLevels = []; mediaSingle.waveHistory = []; if (visProc.running) { visProc.running = false; visProc.running = true } }
                              }
                            }

                            Rectangle {
                              Layout.alignment: Qt.AlignHCenter
                              implicitWidth: 148
                              implicitHeight: 36
                              color: M3.surfaceContainerHighest
                              border.color: M3.outlineVariant
                              radius: M3.shapeMedium
                              border.width: 1 / root.dpr
                              RowLayout {
                                anchors.fill: parent
                                spacing: 0
                                Item {
                                  Layout.preferredWidth: 44
                                  Layout.fillHeight: true
                                  Rectangle {
                                    anchors.fill: parent
                                    topLeftRadius: M3.shapeMedium
                                    bottomLeftRadius: M3.shapeMedium
                                    topRightRadius: 0
                                    bottomRightRadius: 0
                                    color: mPrevMa.pressed ? M3.primary : "transparent"
                                  }
                                  QIcon {
                                    x: (parent.width - width) / 2
                                    y: (parent.height - height) / 2
                                    name: "player-skip-back"
                                    size: 18
                                    color: mPrevMa.pressed ? M3.primaryOn : M3.surfaceOn
                                  }
                                  MouseArea {
                                    id: mPrevMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onPressed: MediaState.previousTrack()
                                  }
                                }
                                Rectangle { Layout.preferredWidth: 1; Layout.fillHeight: true; color: M3.outlineVariant }
                                Item {
                                  Layout.preferredWidth: 56
                                  Layout.fillHeight: true
                                  Rectangle {
                                    anchors.fill: parent
                                    color: mPlayMa.pressed ? M3.primary : "transparent"
                                  }
                                  QIcon {
                                    x: (parent.width - width) / 2
                                    y: (parent.height - height) / 2
                                    name: mediaSingle.cur && mediaSingle.cur.isPlaying ? "player-pause" : "player-play"
                                    size: 22
                                    color: mPlayMa.pressed ? M3.primaryOn : M3.surfaceOn
                                  }
                                  MouseArea {
                                    id: mPlayMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onPressed: MediaState.playPause()
                                  }
                                }
                                Rectangle { Layout.preferredWidth: 1; Layout.fillHeight: true; color: M3.outlineVariant }
                                Item {
                                  Layout.preferredWidth: 44
                                  Layout.fillHeight: true
                                  Rectangle {
                                    anchors.fill: parent
                                    topLeftRadius: 0
                                    bottomLeftRadius: 0
                                    topRightRadius: M3.shapeMedium
                                    bottomRightRadius: M3.shapeMedium
                                    color: mNextMa.pressed ? M3.primary : "transparent"
                                  }
                                  QIcon {
                                    x: (parent.width - width) / 2
                                    y: (parent.height - height) / 2
                                    name: "player-skip-forward"
                                    size: 18
                                    color: mNextMa.pressed ? M3.primaryOn : M3.surfaceOn
                                  }
                                  MouseArea {
                                    id: mNextMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onPressed: MediaState.nextTrack()
                                  }
                                }
                              }
                            }

                            Rectangle {
                              id: progressBar
                              Layout.alignment: Qt.AlignHCenter
                              implicitWidth: 220
                              Layout.preferredHeight: 18
                              color: "transparent"
                              visible: mediaSingle.cur && mediaSingle.cur.lengthSupported
                              property bool hovered: false
                              property bool scrubbing: false
                              function fmtTime(t) {
                                if (!t || t < 0) t = 0
                                const m = Math.floor(t / 60)
                                const s = Math.floor(t % 60)
                                return m + ":" + (s < 10 ? "0" : "") + s
                              }
                              function seek(x) {
                                if (mediaSingle.cur && mediaSingle.cur.positionSupported)
                                  mediaSingle.cur.position = (x / width) * mediaSingle.cur.length
                              }
                              Rectangle {
                                id: progBox
                                anchors.horizontalCenter: parent.horizontalCenter
                                anchors.verticalCenter: parent.verticalCenter
                                width: progressBar.hovered ? parent.width : 200
                                height: progressBar.hovered ? 14 : 8
                                radius: M3.shapeFull
                                color: progressBar.hovered ? M3.surfaceContainerHighest : M3.outlineVariant
                                border.color: M3.outlineVariant
                                border.width: progressBar.hovered ? 1 / root.dpr : 0
                                clip: true
                                property real fillW: width * Math.max(0, Math.min(1, MediaState.position / Math.max(1, MediaState.length)))
                                Behavior on width { NumberAnimation { duration: 120; easing.type: Easing.OutCubic } }
                                Behavior on height { NumberAnimation { duration: 120; easing.type: Easing.OutCubic } }
                                Rectangle {
                                  z: 0
                                  anchors.left: parent.left
                                  anchors.verticalCenter: parent.verticalCenter
                                  height: progressBar.hovered ? 8 : 6
                                  radius: M3.shapeFull
                                  width: parent.width * Math.max(0, Math.min(1, MediaState.position / Math.max(1, MediaState.length)))
                                  color: M3.primary
                                }
                              }
                              Text {
                                z: 1
                                anchors.left: parent.left
                                anchors.leftMargin: 6
                                anchors.verticalCenter: parent.verticalCenter
                                text: progressBar.fmtTime(MediaState.position)
                                color: M3.surfaceVariantOn
                                font.family: Theme.fontFamily
                                font.pixelSize: 9
                                visible: progressBar.hovered
                              }
                              Item {
                                z: 2
                                anchors.left: parent.left
                                anchors.top: parent.top
                                anchors.bottom: parent.bottom
                                width: progBox.fillW
                                clip: true
                                visible: progressBar.hovered
                                Text {
                                  anchors.left: parent.left
                                  anchors.leftMargin: 6
                                  anchors.verticalCenter: parent.verticalCenter
                                  text: progressBar.fmtTime(MediaState.position)
                                  color: M3.primaryOn
                                  font.family: Theme.fontFamily
                                  font.pixelSize: 9
                                }
                              }
                              Text {
                                z: 1
                                anchors.right: parent.right
                                anchors.rightMargin: 6
                                anchors.verticalCenter: parent.verticalCenter
                                text: progressBar.fmtTime(MediaState.length)
                                color: M3.surfaceVariantOn
                                font.family: Theme.fontFamily
                                font.pixelSize: 9
                                visible: progressBar.hovered
                              }
                              Item {
                                z: 2
                                anchors.left: parent.left
                                anchors.top: parent.top
                                anchors.bottom: parent.bottom
                                width: progBox.fillW
                                clip: true
                                visible: progressBar.hovered
                                Text {
                                  x: progBox.width - 6 - width
                                  anchors.verticalCenter: parent.verticalCenter
                                  text: progressBar.fmtTime(MediaState.length)
                                  color: M3.primaryOn
                                  font.family: Theme.fontFamily
                                  font.pixelSize: 9
                                }
                              }
                              MouseArea {
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onEntered: progressBar.hovered = true
                                onExited: progressBar.hovered = false
                                onPressed: mouse => { progressBar.scrubbing = true; progressBar.seek(mouse.x) }
                                onReleased: progressBar.scrubbing = false
                                onPositionChanged: mouse => { if (progressBar.scrubbing) progressBar.seek(mouse.x) }
                              }
                            }
                          }

                            Item {
                              id: msRight
                              visible: true
                              Layout.fillHeight: true
                              Layout.preferredWidth: msRight.height
                              Layout.fillWidth: false
                              Layout.topMargin: 8
                              Layout.bottomMargin: 8
                              Layout.rightMargin: 12
                              clip: true
                            Image {
                              id: artImg
                              anchors.fill: parent
                              source: mediaSingle.displayArt
                              onStatusChanged: {
                                if (status !== Image.Error) return
                                if (!mediaSingle.artFallback && mediaSingle.hiResArt !== "" && mediaSingle.hiResArt !== mediaSingle.rawArt) {
                                  mediaSingle.artFallback = true
                                }
                              }
                              fillMode: Image.PreserveAspectCrop
                              asynchronous: true
                              cache: false
                              smooth: true
                              autoTransform: true
                              sourceSize: {
                                const dpr = Window.window ? Window.window.devicePixelRatio : 1
                                return Qt.size(Math.max(1, Math.ceil(width * dpr)), Math.max(1, Math.ceil(height * dpr)))
                              }
                              visible: mediaSingle.displayArt !== "" && artImg.status !== Image.Error
                            }
                            Rectangle {
                              anchors.fill: parent
                              color: M3.surfaceContainerHighest
                              visible: !artImg.visible
                              QIcon {
                                x: (parent.width - width) / 2
                                y: (parent.height - height) / 2
                                name: "music"
                                size: 48
                                color: M3.surfaceVariantOn
                              }
                            }
                            Item {
                              anchors.bottom: parent.bottom
                              anchors.horizontalCenter: parent.horizontalCenter
                              anchors.bottomMargin: 6
                              width: tabRow.implicitWidth + 12
                              height: (tabHover.containsMouse) ? 16 : 10
                              visible: Mpris.players.values && Mpris.players.values.length > 1
                              Behavior on height { NumberAnimation { duration: 120; easing.type: Easing.OutCubic } }
                              Rectangle {
                                anchors.fill: parent
                                color: (tabHover.containsMouse) ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"
                                border.color: M3.outlineVariant
                                border.width: (tabHover.containsMouse) ? 1 / root.dpr : 0
                                radius: M3.shapeFull
                              }
                              RowLayout {
                                id: tabRow
                                anchors.centerIn: parent
                                spacing: (tabHover.containsMouse) ? 2 : 4
                                Repeater {
                                  model: Mpris.players.values ? Mpris.players.values.length : 0
                                  delegate: Rectangle {
                                    required property int index
                                    implicitWidth: (tabHover.containsMouse) ? (index === MediaState.index ? 18 : 10) : 6
                                    implicitHeight: (tabHover.containsMouse) ? 8 : 6
                                    radius: M3.shapeFull
                                    color: index === MediaState.index ? M3.primary : M3.surfaceVariantOn
                                    Behavior on implicitWidth { NumberAnimation { duration: 120 } }
                                    Behavior on implicitHeight { NumberAnimation { duration: 120 } }
                                    MouseArea {
                                      anchors.fill: parent
                                      cursorShape: Qt.PointingHandCursor
                                      onClicked: MediaState.select(index)
                                    }
                                  }
                                }
                              }
                              MouseArea {
                                id: tabHover
                                anchors.fill: parent
                                hoverEnabled: true
                                acceptedButtons: Qt.NoButton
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

    Row {
      anchors.top: parent.top
      anchors.topMargin: 12
      anchors.right: parent.right
      anchors.rightMargin: root.width - Pixel.snap(root.width - 12, root.dpr)
      width: 3 * Pixel.snap(34, root.dpr) + 2 * spacing
      height: Pixel.snap(34, root.dpr)
      spacing: Pixel.snap(4, root.dpr)

      IconBtn {
        width: Pixel.snap(34, root.dpr)
        height: width
        type: IconButton.Tonal
        radiusMorph: false
        radius: M3.shapeFull
        icon: NotificationServer.dnd ? "notifications-disabled" : "notifications"
        iconSize: 18
        onClicked: NotificationServer.setDnd(!NotificationServer.dnd)
      }
      IconBtn {
        width: Pixel.snap(34, root.dpr)
        height: width
        type: IconButton.Tonal
        radiusMorph: false
        radius: M3.shapeFull
        icon: IdleManager.stayAwake ? "coffee" : "coffee-off"
        iconSize: 18
        onClicked: IdleManager.stayAwake = !IdleManager.stayAwake
      }
      IconBtn {
        width: Pixel.snap(34, root.dpr)
        height: width
        type: IconButton.Tonal
        radiusMorph: false
        radius: M3.shapeFull
        icon: "settings"
        iconSize: 18
        onClicked: SettingsState.openFromClock({ screen: root.targetScreen })
      }
    }
  }

  component Group: Rectangle {

    default property alias contentData: content.data

    color: "transparent"
    radius: M3.shapeLarge
    border.width: 1 / root.dpr
    border.color: M3.outlineVariant
    clip: true

    Item {
      id: content
      anchors.fill: parent
      anchors.margins: 10
    }
  }
}
