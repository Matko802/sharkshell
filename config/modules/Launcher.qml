import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets
import qs.components
import qs.services
import qs.utils

Scope {
  id: root

  property bool open: false
  property string query: ""
  property string filterQuery: ""
  property int selIdx: 0
  property int hoverIdx: -1
  property bool mouseOverList: false
  readonly property string fontFamily: Theme.fontFamily
  readonly property color matchColor: M3.primary

  property var pinnedIds: []
  property var results: []
  property int holdIdx: -1
  property real holdProgress: 0
  property bool holdFired: false
  property string holdSource: ""
  property int holdDuration: 800
  property double holdStartMs: 0
  readonly property int pinHoldMsKbd: 1000
  readonly property int pinHoldMsMouse: 800
  property string pendingHoldId: ""
  property bool closePending: false

  function entryId(e) {
    if (!e)
      return ""
    if (e.id && e.id.length > 0)
      return e.id
    if (e.execString && e.execString.length > 0)
      return e.execString
    return e.name ?? ""
  }
  function isPinned(entry) {
    return root.pinnedIds.indexOf(root.entryId(entry)) >= 0
  }
  function togglePinAt(i) {
    const entry = root.results[i]
    if (!entry)
      return false
    const id = root.entryId(entry)
    if (id === "")
      return false
    let arr = root.pinnedIds.slice()
    const at = arr.indexOf(id)
    if (at >= 0)
      arr.splice(at, 1)
    else
      arr.push(id)
    root.pinnedIds = arr
    Daemon.send({ op: "launcher.togglePin", id: id })
    return at < 0
  }
  function startHold(idx, source, duration) {
    if (idx < 0 || idx >= root.results.length)
      return
    root.holdIdx = idx
    root.holdSource = source
    root.holdFired = false
    root.holdProgress = 0
    root.holdDuration = duration
    root.holdStartMs = Date.now()
    holdTimer.interval = duration
    holdTimer.restart()
  }
  function cancelHold() {
    holdTimer.stop()
    root.holdIdx = -1
    root.holdProgress = 0
    root.holdFired = false
    root.holdSource = ""
  }
  function activateIdx(i) {
    if (root.query.trim() !== "" && root.results.length === 0)
      root.runCommand()
    else
      root.launch(i)
  }

  Timer {
    id: holdTimer
    interval: root.holdDuration
    onTriggered: {
      if (root.holdIdx < 0 || root.holdIdx >= root.results.length) {
        root.cancelHold()
        return
      }
      const id = root.entryId(root.results[root.holdIdx])
      root.holdFired = true
      root.holdProgress = 1
      root.pendingHoldId = id
      root.togglePinAt(root.holdIdx)
    }
  }
  Timer {
    interval: 50
    repeat: true
    running: root.holdIdx >= 0 && !root.holdFired
    onTriggered: {
      const el = Date.now() - root.holdStartMs
      root.holdProgress = Math.min(1, Math.max(0, el / Math.max(1, root.holdDuration)))
    }
  }

  function applySnapshot(msg) {
    const pending = root.pendingHoldId
    root.pinnedIds = Array.isArray(msg.pinnedIds) ? msg.pinnedIds : []
    root.results = Array.isArray(msg.results) ? msg.results : []
    if (pending !== "") {
      root.pendingHoldId = ""
      for (let i = 0; i < root.results.length; i++) {
        if (root.entryId(root.results[i]) === pending) {
          root.holdIdx = i
          root.selIdx = i
          break
        }
      }
    }
  }

  Timer {
    id: searchTimer
    interval: 130
    onTriggered: root.filterQuery = root.query
  }

  onFilterQueryChanged: Daemon.send({ op: "launcher.search", query: root.filterQuery })

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (!msg || msg.type !== "launcher")
        return
      root.applySnapshot(msg)
    }
  }

  function requestClose() {
    if (!root.open || root.closePending)
      return
    root.cancelHold()
    root.closePending = true
    root.open = false
    closeTimer.restart()
  }

  function forceClose() {
    closeTimer.stop()
    root.cancelHold()
    root.closePending = false
    root.open = false
  }

  Timer {
    id: closeTimer
    interval: 560
    onTriggered: {
      root.closePending = false
    }
  }

  function toggle() {
    if (root.closePending) {
      closeTimer.stop()
      root.closePending = false
      root.open = false
    }
    if (root.open) {
      root.requestClose()
      return
    }
    closeTimer.stop()
    root.closePending = false
    root.query = ""
    root.filterQuery = ""
    searchTimer.stop()
    root.selIdx = 0
    root.hoverIdx = -1
    root.cancelHold()
    root.open = true
    Daemon.send({ op: "launcher.search", query: "" })
    root.focusView()
  }

  function focusView() {
    if (viewLoader.item)
      viewLoader.item.focusInput()
  }

  function launch(i) {
    const entry = root.results[i]
    if (!entry)
      return
    root.forceClose()
    Daemon.send({ op: "launcher.launch", id: root.entryId(entry) })
  }
  function runCommand() {
    const cmd = root.query.trim()
    if (cmd === "")
      return
    root.forceClose()
    Daemon.send({ op: "launcher.run", command: cmd })
  }
  function esc(s) {
    return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
  }

  readonly property int maxNameChars: Math.max(8, Math.floor((30 * tm.advanceWidth - 26) / tm.advanceWidth))

  function fit(name) {
    return name.length > root.maxNameChars ? name.slice(0, root.maxNameChars - 1) + "\u2026" : name
  }

  function hl(entry, selected) {
    const rawName = entry ? (entry.name || entry.id || "") : ""
    const name = root.fit(rawName)
    const rawPositions = entry && Array.isArray(entry.positions) ? entry.positions : []
    const positions = []
    for (let i = 0; i < rawPositions.length; i++) {
      const p = rawPositions[i]
      if (p >= 0 && p < name.length)
        positions.push(p)
    }
    if (positions.length === 0)
      return root.esc(name)
    positions.sort((a, b) => a - b)
    const ranges = []
    for (let i = 0; i < positions.length; i++) {
      const last = ranges.length - 1
      if (last >= 0 && ranges[last][1] === positions[i] - 1)
        ranges[last][1] = positions[i]
      else
        ranges.push([positions[i], positions[i]])
    }
    const c = selected ? M3.secondaryContainerOn : root.matchColor
    let out = ""
    let last = 0
    for (let i = 0; i < ranges.length; i++) {
      out += esc(name.slice(last, ranges[i][0])) + "<b><font color=\"" + c + "\">" + esc(name.slice(ranges[i][0], ranges[i][1] + 1)) + "</font></b>"
      last = ranges[i][1] + 1
    }
    return out + esc(name.slice(last))
  }

  IpcHandler {
    target: "launcher"
    function toggle() {
      root.toggle()
    }
    function close() {
      root.forceClose()
    }
  }

  onQueryChanged: {
    root.cancelHold()
    root.selIdx = 0
    root.hoverIdx = -1
    searchTimer.restart()
  }
  onResultsChanged: {
    if (root.selIdx >= root.results.length)
      root.selIdx = Math.max(0, root.results.length - 1)
    if (root.hoverIdx >= root.results.length)
      root.hoverIdx = -1
    if (root.holdIdx >= root.results.length && root.pendingHoldId === "")
      root.cancelHold()
  }
  onSelIdxChanged: {
    if (viewLoader.item && viewLoader.item.listView)
      viewLoader.item.listView.positionViewAtIndex(root.selIdx, ListView.Contain)
  }

  TextMetrics {
    id: tm
    font.family: root.fontFamily
    font.pointSize: 12
    text: "M"
  }
  readonly property int boxWidth: Math.round(30 * tm.advanceWidth) + 82

  Loader {
    id: viewLoader
    active: root.open || root.closePending
    sourceComponent: Component {
      PanelWindow {
        id: window
        property alias listView: list
        property bool appearReady: false
        function focusInput() { focusTimer.restart() }
        Component.onCompleted: {
          if (visible && root.open)
            focusTimer.restart()
          Qt.callLater(function() { window.appearReady = true })
        }
        anchors.top: true
    anchors.left: true
    anchors.right: true
    anchors.bottom: true
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.namespace: "quickshell-modal"
    BackgroundEffect.blurRegion: Region {
      item: TransparencyState.transparent && (root.open || root.closePending) ? cardBlur : null
      radius: cardBlur ? cardBlur.radius : 0
    }
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
    visible: root.open || root.closePending

    MouseArea {
      anchors.fill: parent
      onClicked: mouse => {
        if (mouse.x >= card.x && mouse.x < card.x + card.width && mouse.y >= card.y && mouse.y < card.y + card.height)
          return
        root.requestClose()
      }
    }

    onVisibleChanged: { if (visible && root.open) focusTimer.restart() }

    Timer {
      id: focusTimer
      interval: 50
      repeat: false
      onTriggered: { if (root.open && !search.activeFocus) search.forceActiveFocus() }
    }

    Rectangle {
      id: cardBlur
      x: card.x + 1
      y: card.y + 1
      width: Math.max(0, card.width - 2)
      height: Math.max(0, card.height - 2)
      radius: Math.max(0, card.radius - 1)
      color: "transparent"
    }

    Rectangle {
      id: card
      readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
      x: Pixel.snap((parent.width - width) / 2, card.dpr)
      y: Pixel.snap((parent.height - height) / 2, card.dpr) + (parent.height / 2 + height / 2 + 8) * offsetScale
      width: Pixel.snap(root.boxWidth, card.dpr)
      height: Pixel.snap(col.implicitHeight + 16, card.dpr)
      color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
      border.color: M3.borderActive
      radius: M3.shapeExtraLarge
      border.width: Pixel.hairline(card.dpr)
      property real offsetScale: root.open && window.appearReady ? 0 : 1
      Behavior on offsetScale {
        Anim {}
      }
      opacity: TransparencyState.transparent ? 1 : 1 - offsetScale

      ColumnLayout {
        id: col
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.leftMargin: 8
        anchors.rightMargin: 8
        anchors.topMargin: 8
        anchors.bottomMargin: 8
        spacing: 8

        Rectangle {
          Layout.fillWidth: true
          Layout.preferredHeight: 28
          color: M3.surfaceContainerHighest
          border.color: search.activeFocus ? M3.primary : M3.outline
          radius: M3.shapeFull
          border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 6
            anchors.rightMargin: 6
            spacing: 6
            Item {
              Layout.preferredWidth: 16
              Layout.preferredHeight: 16
              Layout.alignment: Qt.AlignVCenter
              QIcon {
                x: (parent.width - width) / 2
                y: (parent.height - height) / 2
                name: "search"
                size: 16
                color: M3.surfaceVariantOn
              }
            }
            Item {
              Layout.fillWidth: true
              Layout.fillHeight: true
              Text {
                anchors.fill: parent
                anchors.leftMargin: 0
                verticalAlignment: Text.AlignVCenter
                text: "Search"
                color: M3.surfaceVariantOn
                font.family: root.fontFamily
                font.pixelSize: 12
                visible: search.text === ""
                elide: Text.ElideRight
              }
              TextInput {
                id: search
                anchors.fill: parent
                verticalAlignment: TextInput.AlignVCenter
                font.family: root.fontFamily
                font.pixelSize: 12
                color: M3.surfaceOn
                selectionColor: M3.alpha(M3.primary, 0.4)
                selectedTextColor: M3.primaryOn
                clip: true
                focus: true
                onTextChanged: root.query = text
                onVisibleChanged: {
                  if (visible) {
                    text = ""
                    forceActiveFocus()
                  }
                }
                Keys.onEscapePressed: event => { root.cancelHold(); root.requestClose(); event.accepted = true }
                Keys.onUpPressed: { root.cancelHold(); root.mouseOverList = false; root.selIdx = Math.max(0, root.selIdx - 1) }
                Keys.onDownPressed: { root.cancelHold(); root.mouseOverList = false; root.selIdx = Math.min(root.results.length - 1, root.selIdx + 1) }
                Keys.onPressed: event => {
                  if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    if (event.isAutoRepeat) {
                      event.accepted = true
                      return
                    }
                    if (root.query.trim() !== "" && root.results.length === 0) {
                      root.holdIdx = -1
                      root.holdSource = "kbd-cmd"
                      root.holdFired = false
                      event.accepted = true
                      return
                    }
                    if (root.selIdx < 0 || root.selIdx >= root.results.length) {
                      event.accepted = true
                      return
                    }
                    root.startHold(root.selIdx, "kbd", root.pinHoldMsKbd)
                    event.accepted = true
                  } else if ((event.key === Qt.Key_N || event.key === Qt.Key_P) && (event.modifiers & Qt.ControlModifier)) {
                    root.cancelHold(); root.mouseOverList = false; root.selIdx = event.key === Qt.Key_N ? Math.min(root.results.length - 1, root.selIdx + 1) : Math.max(0, root.selIdx - 1)
                    event.accepted = true
                  } else if (event.key === Qt.Key_PageDown) {
                    root.cancelHold(); root.mouseOverList = false; root.selIdx = Math.min(root.results.length - 1, root.selIdx + 5)
                    event.accepted = true
                  } else if (event.key === Qt.Key_PageUp) {
                    root.cancelHold(); root.mouseOverList = false; root.selIdx = Math.max(0, root.selIdx - 5)
                    event.accepted = true
                  }
                }
                Keys.onReleased: event => {
                  if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    if (event.isAutoRepeat) {
                      event.accepted = true
                      return
                    }
                    if (root.holdSource === "kbd-cmd") {
                      root.holdSource = ""
                      root.runCommand()
                      event.accepted = true
                      return
                    }
                    if (root.holdSource !== "kbd")
                      return
                    const fired = root.holdFired
                    const idx = root.holdIdx
                    root.cancelHold()
                    if (!fired) {
                      root.activateIdx(idx >= 0 ? idx : root.selIdx)
                    }
                    event.accepted = true
                  }
                }
              }
            }
          }
        }

        ListView {
          id: list
          Layout.fillWidth: true
          Layout.preferredHeight: root.results.length === 0 ? 0 : Math.min(root.results.length * 28, 15 * 28)
          visible: root.results.length > 0
          Behavior on Layout.preferredHeight { NumberAnimation { duration: 70; easing.type: Easing.OutCubic } }
          clip: true
          interactive: true
          spacing: 0
          model: root.results
          currentIndex: root.selIdx
          highlight: Rectangle { color: M3.secondaryContainer; radius: M3.shapeSmall }
          highlightMoveDuration: 120

          delegate: Rectangle {
            required property var modelData
            required property int index
            width: list.width
            height: 28
            readonly property bool isKeyboardSelected: root.selIdx === index
            readonly property bool isHovered: root.hoverIdx === index
            readonly property bool pinned: root.isPinned(modelData)
            readonly property bool holding: root.holdIdx === index && (root.holdSource === "kbd" || root.holdSource === "mouse")
            radius: M3.shapeSmall
            color: isHovered ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"

            RowLayout {
              anchors.fill: parent
              anchors.leftMargin: 0
              anchors.rightMargin: 6
              spacing: 10
              IconImage {
                source: Quickshell.iconPath(modelData.icon !== "" ? modelData.icon : "application-x-executable", "application-x-executable")
                implicitSize: 16
                Layout.alignment: Qt.AlignVCenter
              }
              Text {
                textFormat: Text.RichText
                text: root.hl(modelData, isKeyboardSelected)
                color: isKeyboardSelected ? M3.secondaryContainerOn : M3.surfaceOn
                font.family: root.fontFamily
                font.pointSize: 12
                clip: true
                Layout.fillWidth: true
              }
              Item {
                Layout.preferredWidth: 16
                Layout.preferredHeight: 16
                Layout.alignment: Qt.AlignVCenter
                visible: pinned
                QIcon {
                  x: (parent.width - width) / 2
                  y: (parent.height - height) / 2
                  name: "push_pin"
                  size: 14
                  color: isKeyboardSelected ? M3.secondaryContainerOn : M3.surfaceOn
                }
              }
            }

            Rectangle {
              anchors.left: parent.left
              anchors.bottom: parent.bottom
              height: 2
              width: holding ? parent.width * root.holdProgress : 0
              visible: holding && (Date.now() - root.holdStartMs) > 150 && root.holdProgress > 0
              color: isKeyboardSelected ? M3.secondaryContainerOn : M3.primary
            }

            MouseArea {
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onEntered: { root.hoverIdx = index; root.mouseOverList = true }
              onExited: { if (root.hoverIdx === index) root.hoverIdx = -1; root.mouseOverList = false }
              onPressed: mouse => {
                if (mouse.button === Qt.LeftButton)
                  root.startHold(index, "mouse", root.pinHoldMsMouse)
              }
              onReleased: mouse => {
                if (mouse.button !== Qt.LeftButton)
                  return
                if (root.holdSource !== "mouse" || root.holdIdx !== index) {
                  if (root.holdSource === "mouse")
                    root.cancelHold()
                  return
                }
                const fired = root.holdFired
                root.cancelHold()
                if (!fired)
                  root.launch(index)
              }
              onClicked: mouse => {}
              onCanceled: root.cancelHold()
            }
          }
        }

        Rectangle {
          Layout.fillWidth: true
          Layout.preferredHeight: root.query.trim() !== "" && root.results.length === 0 ? 28 : 0
          visible: height > 0
          color: "transparent"
          border.color: M3.outlineVariant
          radius: M3.shapeMedium
          border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 6
            anchors.rightMargin: 6
            spacing: 8
            Text {
              text: "Run command"
              color: root.matchColor
              font.family: root.fontFamily
              font.pointSize: 12
              Layout.alignment: Qt.AlignVCenter
            }
            Text {
              Layout.fillWidth: true
              text: root.fit(root.query)
              color: M3.surfaceOn
              font.family: root.fontFamily
              font.pointSize: 12
              elide: Text.ElideRight
            }
          }
          MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runCommand()
          }
        }
      }
    }
  }
    }
    onLoaded: if (item && root.open) item.focusInput()
  }
}
