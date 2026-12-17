import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

Scope {
  id: root

  property bool open: false
  property string query: ""
  property int selIdx: 0
  property int hoverIdx: -1
  property bool mouseOverList: false
  property string tab: "text"
  property int swipeIdx: 0
  property var allEntries: []
  property var thumbs: ({})
  readonly property string thumbDir: Quickshell.env("HOME") + "/.cache/quickshell/clipboard"
  readonly property string fontFamily: Theme.fontFamily
  readonly property string gcbScript: {
    const u = Qt.resolvedUrl("gamescope-clipboard.sh").toString()
    return u.startsWith("file://") ? decodeURIComponent(u.slice(7)) : u
  }
  readonly property color matchColor: M3.primary

  property bool closePending: false

  function requestClose() {
    if (!root.open || root.closePending)
      return
    root.closePending = true
    root.open = false
    closeTimer.restart()
  }

  function forceClose() {
    closeTimer.stop()
    root.closePending = false
    root.open = false
  }

  Timer {
    id: closeTimer
    interval: 240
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
    root.selIdx = 0
    root.hoverIdx = -1
    root.open = true
    listProc.running = true
  }

  function preview(line) {
    const i = line.indexOf("\t")
    return i >= 0 ? line.slice(i + 1) : line
  }

  function decodeEntities(s) {
    return s.replace(/&amp;/g, "&").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, "\"").replace(/&#39;|&apos;/g, "'")
  }

  function isHtmlText(s) {
    return /<\s*(html|head|body|meta|link|img|div|span|p\b|a\b|table|ul|ol|li|h[1-6]|br|hr|iframe|figure|figcaption|picture|source|video)[\s/>]/i.test(s)
  }

  function stripHtml(s) {
    return s.replace(/<script[\s\S]*?<\/script>/gi, " ").replace(/<style[\s\S]*?<\/style>/gi, " ").replace(/<[^<>]+>/g, " ")
  }

  function viewText(line) {
    const p = root.preview(line)
    if (!root.isHtmlText(p))
      return p
    const labels = []
    const re = /\b(?:alt|title)="([^"]*)"/gi
    let m = null
    while ((m = re.exec(p)) !== null) {
      const v = root.decodeEntities(m[1]).replace(/\s+/g, " ").trim()
      if (v !== "" && !labels.includes(v))
        labels.push(v)
    }
    const body = root.decodeEntities(root.stripHtml(p)).replace(/\s+/g, " ").trim()
    if (body !== "" && !labels.includes(body))
      labels.unshift(body)
    const t = labels.join(" · ")
    if (t === "")
      return "[HTML content]"
    return t.length > 160 ? t.slice(0, 159) + "…" : t
  }

  function esc(s) {
    return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
  }

  function hl(raw) {
    const p = root.viewText(raw)
    const q = root.query.toLowerCase()
    if (q === "")
      return root.esc(p)
    const i = p.toLowerCase().indexOf(q)
    if (i < 0)
      return root.esc(p)
    return root.esc(p.slice(0, i)) + "<font color=\"" + root.matchColor + "\">" + root.esc(p.slice(i, i + q.length)) + "</font>" + root.esc(p.slice(i + q.length))
  }

  function shellEscape(s) {
    return "'" + s.replace(/'/g, "'\\''") + "'"
  }

  function idOf(line) {
    return line.slice(0, line.indexOf("\t"))
  }

  function isImage(line) {
    const p = root.preview(line)
    return p.startsWith("[[ binary data") && / (?:png|jpe?g|gif|bmp|webp)\b/i.test(p)
  }

  function paste(i) {
    const entry = root.currentList[i]
    if (!entry)
      return
    root.forceClose()
    pasteDelay.restart()
    pasteProc.command = ["sh", "-c",
      "printf '%s\\n' " + root.shellEscape(entry) + " | cliphist decode | wl-copy && " + root.gcbScript + " --push"]
  }

  function remove(i) {
    const entry = root.currentList[i]
    if (!entry)
      return
    delProc.command = ["sh", "-c", "printf '%s\\n' " + root.shellEscape(entry) + " | cliphist delete"]
    delProc.running = true
  }

  function switchTab() {
    root.tab = root.tab === "text" ? "images" : "text"
  }

  function pageStep() {
    const g = imgGrid
    if (!g)
      return 1
    const cols = Math.max(1, Math.floor(g.width / g.cellWidth))
    const rows = Math.max(1, Math.floor(g.height / g.cellHeight))
    return cols * rows
  }

  Timer {
    id: pasteDelay
    interval: 100
    onTriggered: pasteProc.running = true
  }

  Process {
    id: pasteProc
  }
  Process {
    id: gcbProc
    running: true
    command: Daemon.guarded(["bash", root.gcbScript, "--start"])
  }
  Process {
    id: delProc
    onExited: listProc.running = true
  }

  Process {
    id: listProc
    command: ["cliphist", "list"]
    stdout: StdioCollector {
      onStreamFinished: {
        root.allEntries = this.text.split("\n").filter(l => l.trim() !== "" && !root.isEmojiOnly(root.preview(l)))
        thumbProc.running = root.allEntries.some(l => root.isImage(l))
      }
    }
  }

  Process {
    id: thumbProc
    onStarted: root.thumbs = ({})
    command: ["stdbuf", "-oL", "sh", "-c",
      "mkdir -p \"$HOME/.cache/quickshell/clipboard\"\n"
      + "tmp=$(mktemp)\n"
      + "cliphist list | while IFS= read -r line; do\n"
      + "  prev=${line#*$'\\t'}\n"
      + "  case $prev in \"[[ binary data\"*) ;; *) continue ;; esac\n"
      + "  case $prev in *png*|*jpeg*|*jpg*|*gif*|*bmp*|*webp*) ;; *) continue ;; esac\n"
      + "  id=${line%%$'\\t'*}\n"
      + "  f=\"$HOME/.cache/quickshell/clipboard/$id.png\"\n"
      + "  if [ -f \"$f\" ]; then echo \"$id\"; continue; fi\n"
      + "  echo \"$line\" >> \"$tmp\"\n"
      + "done\n"
      + "xargs -P 6 -I {} sh -c 'id=$(printf \"%s\" \"{}\" | cut -f1); f=\"$HOME/.cache/quickshell/clipboard/$id.png\"; [ -f \"$f\" ] && { echo \"$id\"; exit 0; }; printf \"%s\\n\" \"{}\" | cliphist decode | magick - -resize \"256x256>\" \"$f\" 2>/dev/null && echo \"$id\"' < \"$tmp\"\n"
      + "rm -f \"$tmp\"\n"
    ]
    stdout: SplitParser {
      onRead: line => {
        const l = String(line).trim()
        if (l === "")
          return
        const t = Object.assign({}, root.thumbs)
        t[l] = true
        root.thumbs = t
      }
    }
  }

  function isEmojiOnly(s) {
    const t = s.replace(/\s+/g, "")
    if (t === "")
      return false
    const re = /^(?:[\u2600-\u27BF\u2B00-\u2BFF\u{1F000}-\u{1FAFF}\u{1F1E6}-\u{1F1FF}\uFE0F\u200D\u2122\u203C\u2049]|(?:[#*0-9]\uFE0F?\u20E3))+$/
    return re.test(t)
  }

  IpcHandler {
    target: "clipboard"
    function toggle() {
      root.toggle()
    }
    function close() {
      root.forceClose()
    }
  }

  readonly property var lcPreviews: root.allEntries.map(l => root.viewText(l).toLowerCase())

  readonly property var results: {
    const q = root.query.toLowerCase()
    if (q === "") {
      return root.allEntries.length > 200 ? root.allEntries.slice(0, 200) : root.allEntries
    }
    const out = []
    for (let i = 0; i < root.allEntries.length && out.length < 200; i++) {
      if (root.lcPreviews[i].includes(q))
        out.push(root.allEntries[i])
    }
    return out
  }
  readonly property var textEntries: root.results.filter(l => !root.isImage(l))
  readonly property var imageEntries: root.results.filter(l => root.isImage(l))

  readonly property var currentList: root.tab === "images" ? root.imageEntries : root.textEntries

  onTabChanged: {
    root.selIdx = 0
    root.hoverIdx = -1
    root.swipeIdx = root.tab === "images" ? 1 : 0
  }

  onQueryChanged: {
    root.selIdx = 0
    root.hoverIdx = -1
  }
  onResultsChanged: {
    const cl = root.currentList || []
    if (root.selIdx >= cl.length)
      root.selIdx = Math.max(0, cl.length - 1)
    if (root.hoverIdx >= cl.length)
      root.hoverIdx = -1
  }
  onSelIdxChanged: {
    let g = null, top = 0, itemH = 0
    if (root.tab === "images") {
      g = imgGrid
      if (!g) return
      const cols = Math.max(1, Math.floor(g.width / g.cellWidth))
      top = Math.floor(root.selIdx / cols) * g.cellHeight
      itemH = g.cellHeight
    } else {
      g = list
      if (!g) return
      top = root.selIdx * 28
      itemH = 28
    }
    const visH = g.height
    if (visH <= 0) return
    let y = g.contentY
    if (top < y) y = top
    else if (top + itemH > y + visH) y = top + itemH - visH
    const maxY = Math.max(0, g.contentHeight - visH)
    g.contentY = Math.max(0, Math.min(maxY, y))
  }

  TextMetrics {
    id: tm
    font.family: root.fontFamily
    font.pointSize: 12
    text: "M"
  }
  readonly property int boxWidth: Math.round(60 * tm.advanceWidth) + 24
  readonly property int imgCellH: 96

  PanelWindow {
    id: panel
    anchors.top: true
    anchors.left: true
    anchors.right: true
    anchors.bottom: true
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.namespace: "quickshell-modal"
    BackgroundEffect.blurRegion: Region {
      item: TransparencyState.transparent && card.cardProg > 0 ? cardBlur : null
      radius: cardBlur.radius
      Region {
        item: TransparencyState.transparent && card.cardProg > 0 ? pillBlur : null
        radius: pillBlur.radius
      }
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
      id: tabsPill
      readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
      x: Pixel.snap(card.x + (card.width - width) / 2, tabsPill.dpr)
      y: Pixel.snap(card.y - height - Pixel.snap(8, tabsPill.dpr), tabsPill.dpr)
      width: Pixel.snap(240, tabsPill.dpr)
      height: Pixel.snap(28, tabsPill.dpr)
      color: M3.overlay(M3.surfaceContainer, Theme.surfaceAlpha)
      border.color: M3.borderActive
      border.width: Pixel.hairline(tabsPill.dpr)
      radius: M3.shapeFull
      opacity: root.open ? Math.min(1, card.cardProg * 1.6) : 1
      scale: card.cardProg

      RowLayout {
        anchors.fill: parent
        spacing: 0
        Repeater {
          model: [
            { label: "Text", idx: 0 },
            { label: "Images", idx: 1 }
          ]
          delegate: Item {
            required property var modelData
            Layout.fillWidth: true
            Layout.fillHeight: true
            property bool active: root.tab === (modelData.idx === 0 ? "text" : "images")
            Rectangle {
              anchors.fill: parent
              anchors.margins: 2
              radius: M3.shapeFull
              color: parent.active ? M3.secondaryContainer : "transparent"
            }
            Text {
              anchors.centerIn: parent
              text: modelData.label
              color: parent.active ? M3.secondaryContainerOn : M3.surfaceVariantOn
              font.family: root.fontFamily
              font.pixelSize: 11
            }
            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.tab = modelData.idx === 0 ? "text" : "images"
            }
          }
        }
      }
    }

    Rectangle {
      id: cardBlur
      anchors.centerIn: parent
      width: Math.max(0, Math.ceil(root.boxWidth * card.cardProg) - 2)
      height: Math.max(0, Math.ceil(card.height * card.cardProg) - 2)
      radius: Math.max(0, card.radius - 1)
      color: "transparent"
    }

    Rectangle {
      id: pillBlur
      anchors.horizontalCenter: card.horizontalCenter
      anchors.bottom: card.top
      anchors.bottomMargin: 22 - 14 * card.cardProg
      width: Math.max(0, Math.ceil(240 * card.cardProg) - 2)
      height: Math.max(0, Math.ceil(28 * card.cardProg) - 2)
      radius: Math.max(0, Math.round(pillBlur.height / 2) - 1)
      color: "transparent"
    }

    Rectangle {
      id: card
      readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
      property real cardProg: root.open ? 1 : 0
      scale: cardProg
      x: Pixel.snap((parent.width - width) / 2, card.dpr)
      y: Pixel.snap((parent.height - height) / 2, card.dpr)
      width: Pixel.snap(root.boxWidth, card.dpr)
      height: Pixel.snap(col.implicitHeight + 16, card.dpr)
      color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
      border.color: M3.borderActive
      border.width: Pixel.hairline(card.dpr)
      radius: M3.shapeExtraLarge
      clip: true
      opacity: root.open ? Math.min(1, cardProg * 1.6) : 1
      Behavior on cardProg { NumberAnimation { duration: 220; easing.type: Easing.OutCubic } }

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
          border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
          radius: M3.shapeFull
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
                clip: true
                focus: true
                onTextChanged: root.query = text
                onVisibleChanged: {
                  if (visible) {
                    text = ""
                    forceActiveFocus()
                  }
                }
                Keys.onEscapePressed: event => { root.requestClose(); event.accepted = true }
                Keys.onTabPressed: { root.switchTab(); event.accepted = true }
                Keys.onBacktabPressed: { root.switchTab(); event.accepted = true }
                Keys.onUpPressed: { root.mouseOverList = false; root.selIdx = Math.max(0, root.selIdx - (root.tab === "images" ? 3 : 1)) }
                Keys.onDownPressed: { root.mouseOverList = false; root.selIdx = Math.min(root.currentList.length - 1, root.selIdx + (root.tab === "images" ? 3 : 1)) }
                Keys.onLeftPressed: if (root.tab === "images") { root.mouseOverList = false; root.selIdx = Math.max(0, root.selIdx - 1); event.accepted = true }
                Keys.onRightPressed: if (root.tab === "images") { root.mouseOverList = false; root.selIdx = Math.min(root.currentList.length - 1, root.selIdx + 1); event.accepted = true }
                Keys.onReturnPressed: root.paste(root.selIdx)
                Keys.onEnterPressed: root.paste(root.selIdx)
                Keys.onDeletePressed: root.remove(root.selIdx)
                Keys.onPressed: event => {
                  if ((event.key === Qt.Key_N || event.key === Qt.Key_P) && (event.modifiers & Qt.ControlModifier)) {
                    root.mouseOverList = false; root.selIdx = event.key === Qt.Key_N ? Math.min(root.currentList.length - 1, root.selIdx + 1) : Math.max(0, root.selIdx - 1)
                    event.accepted = true
                  } else if ((event.key === Qt.Key_D) && (event.modifiers & Qt.ControlModifier)) {
                    root.remove(root.selIdx)
                    event.accepted = true
                  } else if (event.key === Qt.Key_PageDown) {
                    root.mouseOverList = false
                    if (root.tab === "images")
                      root.selIdx = Math.min(root.currentList.length - 1, root.selIdx + root.pageStep())
                    else
                      root.selIdx = Math.min(root.currentList.length - 1, root.selIdx + 5)
                    event.accepted = true
                  } else if (event.key === Qt.Key_PageUp) {
                    root.mouseOverList = false
                    if (root.tab === "images")
                      root.selIdx = Math.max(0, root.selIdx - root.pageStep())
                    else
                      root.selIdx = Math.max(0, root.selIdx - 5)
                    event.accepted = true
                  }
                }
              }
            }
          }
        }

        Item {
          id: swipeContainer
          Layout.fillWidth: true
          Layout.preferredHeight: {
            const n = (root.currentList || []).length
            if (n === 0) return 0
            if (root.tab === "images") return Math.min(Math.ceil(n / 3) * root.imgCellH, 15 * 28)
            return Math.min(n * 28, 15 * 28)
          }
          visible: (root.currentList || []).length > 0
          Behavior on Layout.preferredHeight { NumberAnimation { duration: 70; easing.type: Theme.easingOut } }
          clip: true

          Row {
            id: swipeRow
            x: -root.swipeIdx * swipeContainer.width
            Behavior on x { enabled: root.open && !root.closePending; NumberAnimation { duration: Theme.animSwipe; easing.type: Theme.easingSwipe } }
            height: swipeContainer.height

            Item {
              width: swipeContainer.width
              height: swipeContainer.height

              ListView {
                id: list
                anchors.fill: parent
                clip: true
                interactive: true
                flickableDirection: Flickable.VerticalFlick
                spacing: 0
                model: root.textEntries
                currentIndex: root.selIdx
                highlight: Rectangle { color: M3.primary; radius: M3.shapeSmall }
                highlightMoveDuration: 120

                delegate: Rectangle {
                  required property var modelData
                  required property int index
                  width: list.width
                  height: 28
                  readonly property bool isKeyboardSelected: root.selIdx === index
                  readonly property bool isHovered: root.hoverIdx === index
                  radius: M3.shapeSmall
                  color: isHovered ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"

                  Text {
                    anchors.fill: parent
                    anchors.leftMargin: 6
                    anchors.rightMargin: 6
                    verticalAlignment: Text.AlignVCenter
                    textFormat: Text.RichText
                    text: root.hl(modelData)
                    color: isKeyboardSelected ? M3.primaryOn : M3.surfaceOn
                    font.family: root.fontFamily
                    font.pointSize: 12
                    elide: Text.ElideRight
                    clip: true
                  }

                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: { root.hoverIdx = index; root.mouseOverList = true }
                    onExited: { if (root.hoverIdx === index) root.hoverIdx = -1; root.mouseOverList = false }
                    onClicked: root.paste(index)
                  }
                }
              }
            }

            Item {
              width: swipeContainer.width
              height: swipeContainer.height

              GridView {
                id: imgGrid
                anchors.fill: parent
                clip: true
                interactive: true
                flickableDirection: Flickable.VerticalFlick
                cellWidth: Math.floor(imgGrid.width / 3)
                cellHeight: root.imgCellH
                model: root.imageEntries
                currentIndex: root.selIdx
                highlight: Rectangle { color: "transparent"; border.color: M3.primary; border.width: 2 / (Window.window ? Window.window.devicePixelRatio : 1); radius: M3.shapeMedium }
                highlightMoveDuration: 120

                delegate: Rectangle {
                  required property var modelData
                  required property int index
                  width: imgGrid.cellWidth
                  height: imgGrid.cellHeight
                  readonly property bool isSel: root.selIdx === index
                  readonly property bool isHover: root.hoverIdx === index
                  color: "transparent"

                  Image {
                    anchors.fill: parent
                    anchors.margins: 4
                    readonly property string _src: root.thumbs[root.idOf(modelData)] !== undefined ? "file://" + root.thumbDir + "/" + root.idOf(modelData) + ".png" : ""
                    source: _src
                    sourceSize.width: imgGrid.cellWidth - 8
                    sourceSize.height: imgGrid.cellHeight - 8
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                    cache: false
                    smooth: true
                  }

                  Rectangle {
                    anchors.fill: parent
                    anchors.margins: 4
                    radius: M3.shapeMedium
                    color: isHover ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"
                    border.width: 0
                    border.color: M3.outline
                  }

                  MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: { root.hoverIdx = index }
                    onExited: { if (root.hoverIdx === index) root.hoverIdx = -1; root.mouseOverList = false }
                    onClicked: root.paste(index)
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
