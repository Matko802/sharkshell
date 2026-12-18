import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import QtMultimedia
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import qs.components
import qs.services
import qs.utils

Scope {
  id: root

  property bool opened: false
  property bool closePending: false
  property bool editingDir: false
  property string filterText: ""
  property string rootDir: ""
  property string navDir: ""
  property var navHistory: []
  property int navPos: -1
  property var folderArray: []
  property var imageArray: []
  property string selectedImage: ""
  property int browseSel: 0
  property int activeTab: 0
  readonly property bool isLockTab: activeTab === 1
  readonly property string previewPath: root.isLockTab ? WallpaperState.effectiveLockPath : WallpaperState.path
  readonly property string previewKind: Util.mediaKind(root.previewPath)
  property bool panning: false
  property bool panDragging: false
  property bool panMoved: false
  property real panStartX: 0
  property real panStartY: 0
  property real panStartPx: 0.5
  property real panStartPy: 0.5

  readonly property string fontFamily: Theme.fontFamily
  readonly property int browseRowH: 34
  readonly property int thumbSpacing: 6
  readonly property int visibleCount: 9

  function requestClose() {
    if (!root.opened || root.closePending)
      return
    root.panning = false
    root.panDragging = false
    root.closePending = true
    closeTimer.restart()
  }

  function forceClose() {
    closeTimer.stop()
    root.closePending = false
    root.opened = false
  }

  Timer {
    id: closeTimer
    interval: 250
    onTriggered: {
      root.opened = false
      closeCleanTimer.restart()
    }
  }

  Timer {
    id: closeCleanTimer
    interval: 250
    onTriggered: {
      root.closePending = false
    }
  }

  function toggle() {
    if (root.opened) {
      root.requestClose()
      return
    }
    root.openPicker()
  }

  function openPicker() {
    root.openPickerWithTab(0)
  }

  function resolveImageDirs() {
    dirsFile.reload()
    const custom = dirsFile.text().trim()
    const home = Quickshell.env("HOME")
    const all = custom || waypaperIni.text().match(/^folder\s*=\s*(.+)$/m)?.[1]?.trim()
        || home + "/Pictures/Wallpapers"
    return all.split("\n")[0].trim() || home + "/Pictures/Wallpapers"
  }

  function openPickerWithTab(tab) {
    closeTimer.stop()
    root.closePending = false
    root.panning = false
    root.panDragging = false
    root.editingDir = false
    root.filterText = ""
    root.activeTab = tab === 1 ? 1 : 0
    root.selectedImage = root.isLockTab ? WallpaperState.effectiveLockPath : WallpaperState.path
    if (root.rootDir === "")
      root.rootDir = root.resolveImageDirs()
    if (root.navDir === "")
      root.navigate(root.rootDir)
    root.opened = true
    panel.forceActiveFocus()
  }

  function prewarm() {
    if (root.opened || root.closePending)
      return
    if (root.navDir !== "")
      return
    if (foldersProc.running || thumbProc.running)
      return
    root.rootDir = root.resolveImageDirs()
    root.selectedImage = WallpaperState.path
    root.navigate(root.rootDir)
  }

  function switchTab(idx) {
    idx = idx === 1 ? 1 : 0
    if (root.activeTab === idx)
      return
    root.activeTab = idx
    root.selectedImage = idx === 1 ? WallpaperState.effectiveLockPath : WallpaperState.path
    panel.forceActiveFocus()
  }


  function currentPosX() {
    return root.isLockTab ? WallpaperState.lockPositionX : WallpaperState.positionX
  }

  function currentPosY() {
    return root.isLockTab ? WallpaperState.lockPositionY : WallpaperState.positionY
  }

  function setCurrentPosition(x, y) {
    if (root.isLockTab)
      WallpaperState.setLockPosition(x, y)
    else
      WallpaperState.setPosition(x, y)
  }

  IpcHandler {
    target: "wallpaper"
    function toggle() {
      root.toggle()
    }
    function close() {
      root.forceClose()
    }
    function openDesktop() {
      if (root.opened)
        root.switchTab(0)
      else
        root.openPickerWithTab(0)
    }
    function openLock() {
      if (root.opened)
        root.switchTab(1)
      else
        root.openPickerWithTab(1)
    }
  }

  FileView {
    id: dirsFile
    path: Quickshell.env("HOME") + "/.config/quickshell-wallpaper-dirs"
    watchChanges: false
    printErrors: false
  }

  FileView {
    id: waypaperIni
    path: Quickshell.env("HOME") + "/.config/waypaper/config.ini"
    watchChanges: false
    printErrors: false
  }

  function nameForPath(path) {
    return path.split("/").pop().replace(/\.[^/.]+$/, "")
  }

  function labelForPath(path) {
    return nameForPath(path).replace(/[-_]+/g, " ").replace(/\b\w/g, m => m.toUpperCase())
  }

  function imageMatches(entry) {
    if (!root.filterText)
      return true
    const needle = root.filterText.toLowerCase()
    return nameForPath(entry.filePath).toLowerCase().indexOf(needle) !== -1
        || labelForPath(entry.filePath).toLowerCase().indexOf(needle) !== -1
  }

  function folderMatches(entry) {
    if (!root.filterText)
      return true
    return entry.name.toLowerCase().indexOf(root.filterText.toLowerCase()) !== -1
  }

  readonly property var folderResults: {    const out = []
    for (let i = 0; i < folderArray.length; i++)
      if (root.folderMatches(folderArray[i]))
        out.push(folderArray[i])
    return out
  }

  readonly property var imageResults: {
    const out = []
    for (let i = 0; i < imageArray.length; i++)
      if (root.imageMatches(imageArray[i]))
        out.push(imageArray[i])
    return out
  }

  onFilterTextChanged: { root.browseSel = 0 }
  onFolderResultsChanged: {
    if (root.browseSel >= root.folderResults.length)
      root.browseSel = Math.max(0, root.folderResults.length - 1)
  }
  function loadDir(dir) {
    root.editingDir = false
    root.filterText = ""
    root.browseSel = 0
    root.navDir = dir
    root.folderArray = []
    root.imageArray = []
    foldersProc.requestDir = dir
    thumbProc.requestDir = dir
    foldersProc.output = ""
    thumbProc.output = ""
    foldersProc.running = true
    thumbProc.running = true
  }

  function navigate(dir) {
    root.navHistory = root.navHistory.slice(0, root.navPos + 1)
    root.navHistory.push(dir)
    root.navPos = root.navHistory.length - 1
    root.loadDir(dir)
  }

  function navBack() {
    if (root.navPos <= 0)
      return
    root.navPos = root.navPos - 1
    root.loadDir(root.navHistory[root.navPos])
  }

  function navFwd() {
    if (root.navPos >= root.navHistory.length - 1)
      return
    root.navPos = root.navPos + 1
    root.loadDir(root.navHistory[root.navPos])
  }

  function ascend() {
    if (root.navDir === root.rootDir)
      return
    const parts = root.navDir.split("/").filter(p => p !== "")
    parts.pop()
    root.navigate("/" + parts.join("/"))
  }

  function goHome() {
    root.navigate(Quickshell.env("HOME") || "/home/matko")
  }

  function descend(i) {
    const entry = root.folderResults[i]
    if (!entry)
      return
    root.navigate(entry.fullPath)
  }

  function moveSel(step) {
    root.browseSel = Math.max(0, Math.min(root.folderResults.length - 1, root.browseSel + step))
  }

  function applyImage(i) {
    root.chooseImage(root.activeTab, i)
  }

  function chooseImage(tab, i) {
    const entry = root.imageResults[i]
    if (!entry)
      return
    root.selectedImage = entry.filePath
    if (tab === 1) {
      WallpaperState.resetLockPosition()
      WallpaperState.setLock(entry.filePath)
    } else {
      WallpaperState.resetPosition()
      WallpaperState.set(entry.filePath)
    }
  }

  function startPanDrag(tab, i, scenePos) {
    const entry = root.imageResults[i]
    if (!entry)
      return
    root.selectedImage = entry.filePath
    if (tab === 1)
      WallpaperState.setLock(entry.filePath)
    else
      WallpaperState.set(entry.filePath)
    root.panning = true
    root.panDragging = true
    root.panStartX = scenePos.x
    root.panStartY = scenePos.y
    root.panStartPx = root.currentPosX()
    root.panStartPy = root.currentPosY()
  }

  function endPanDrag() {
    root.panDragging = false
    root.panning = false
  }

  function panOverflow() {
    const s = pickWindow.screen
    const mw = (s && s.width) || 1920
    const mh = (s && s.height) || 1080
    var iw = 0
    var ih = 0
    if (root.previewKind === "video") {
      iw = panVideoProbe.implicitWidth
      ih = panVideoProbe.implicitHeight
    } else if (root.previewKind === "animated") {
      iw = panAnimProbe.implicitWidth
      ih = panAnimProbe.implicitHeight
    } else {
      iw = panProbe.implicitWidth
      ih = panProbe.implicitHeight
    }
    if (iw <= 0 || ih <= 0)
      return null
    const scale = Math.max(mw / iw, mh / ih)
    return { "ow": Math.max(1, iw * scale - mw), "oh": Math.max(1, ih * scale - mh) }
  }

  function panMoveTo(scenePos) {
    if (!root.panDragging)
      return
    const o = root.panOverflow()
    if (!o)
      return
    const dx = scenePos.x - root.panStartX
    const dy = scenePos.y - root.panStartY
    root.setCurrentPosition(root.panStartPx - dx / o.ow, root.panStartPy - dy / o.oh)
  }

  function posXFor(tab) {
    return tab === 1 ? WallpaperState.lockPositionX : WallpaperState.positionX
  }

  function posYFor(tab) {
    return tab === 1 ? WallpaperState.lockPositionY : WallpaperState.positionY
  }

  function setPosFor(tab, x, y) {
    if (tab === 1)
      WallpaperState.setLockPosition(x, y)
    else
      WallpaperState.setPosition(x, y)
  }

  function grabFocus() {
    panel.forceActiveFocus()
  }

  readonly property bool loadingDirs: foldersProc.running || thumbProc.running

  Process {
    id: foldersProc
    property string requestDir: ""
    property string output: ""
    command: ["bash", "-c",
      "dir=" + Util.shellQuote(root.navDir) + ";"
      + " [[ -d \"$dir\" ]] || exit 0;"
      + " find -L \"$dir\" -maxdepth 1 -mindepth 1 -type d -printf '%f\\n' 2>/dev/null | sort"]
    stdout: SplitParser {
      onRead: function(data) {
        foldersProc.output += data + "\n"
      }
    }
    onExited: {
      if (foldersProc.requestDir !== root.navDir)
        return
      const entries = []
      for (const row of foldersProc.output.split("\n")) {
        if (!row || row.startsWith("."))
          continue
        const full = root.navDir + (root.navDir.endsWith("/") ? "" : "/") + row
        entries.push({ name: row, fullPath: full })
      }
      entries.sort((a, b) => a.name.toLowerCase() < b.name.toLowerCase() ? -1 : 1)
      root.folderArray = entries
    }
  }

  Process {
    id: thumbProc
    property string requestDir: ""
    property string output: ""
    command: ["bash", "-c",
      "cache_dir=\"$HOME/.cache/quickshell/image-selector\"; mkdir -p \"$cache_dir\";"
      + " dir=" + Util.shellQuote(root.navDir) + "; [[ -d \"$dir\" ]] || exit 0;"
      + " find -L \"$dir\" -maxdepth 1 -type f"
      + " \\( -iname '*.jpg' -o -iname '*.jpeg' -o -iname '*.png' -o -iname '*.bmp' -o -iname '*.webp'"
      + " -o -iname '*.gif' -o -iname '*.apng'"
      + " -o -iname '*.mp4' -o -iname '*.m4v' -o -iname '*.mkv' -o -iname '*.webm' -o -iname '*.mov' -o -iname '*.avi'"
      + " -o -iname '*.ogv' -o -iname '*.mpg' -o -iname '*.mpeg' -o -iname '*.m2ts' -o -iname '*.mts' -o -iname '*.ts'"
      + " -o -iname '*.3gp' -o -iname '*.3g2' -o -iname '*.flv' -o -iname '*.wmv' -o -iname '*.asf' -o -iname '*.vob' -o -iname '*.divx'"
      + " -o -iname '*.f4v' -o -iname '*.rm' -o -iname '*.rmvb' -o -iname '*.mxf' -o -iname '*.m2v' -o -iname '*.m1v' \\) -print0"
      + " | sort -z | while IFS= read -r -d '' image; do"
      + " lower=${image,,};"
      + " case \"$lower\" in"
      + " *.mp4|*.m4v|*.mkv|*.webm|*.mov|*.avi|*.ogv|*.mpg|*.mpeg|*.m2ts|*.mts|*.ts|*.3gp|*.3g2|*.flv|*.wmv|*.asf|*.vob|*.divx|*.f4v|*.rm|*.rmvb|*.mxf|*.m2v|*.m1v|*.apng) kind=video ;;"
      + " *.gif) kind=animated ;;"
      + " *) kind=image ;;"
      + " esac;"
      + " hash=$(md5sum \"$image\" | cut -d ' ' -f 1); thumb=\"$cache_dir/$hash.jpg\";"
      + " if [[ ! -f $thumb ]]; then"
      + " if [[ \"$kind\" == \"video\" ]]; then"
      + " tmp=\"$cache_dir/.$hash.tmp.$$.jpg\"; rm -f \"$tmp\";"
      + " ffmpeg -v error -y -ss 1 -i \"$image\" -frames:v 1 -vf \"scale=768:475:force_original_aspect_ratio=increase,crop=768:475\" \"$tmp\" 2>/dev/null"
      + " || ffmpeg -v error -y -i \"$image\" -frames:v 1 -vf \"scale=768:475:force_original_aspect_ratio=increase,crop=768:475\" \"$tmp\" 2>/dev/null"
      + " || true;"
      + " if [[ -s \"$tmp\" ]]; then mv -f \"$tmp\" \"$thumb\"; else rm -f \"$tmp\"; thumb=$image; fi;"
      + " else"
      + " magick \"$image\"[0] -auto-orient -thumbnail '768x475^' -gravity center -extent 768x475 \"$thumb\" 2>/dev/null || thumb=$image;"
      + " fi;"
      + " fi; printf '%s\\t%s\\t%s\\n' \"$image\" \"$thumb\" \"$kind\"; done"]
    stdout: SplitParser {
      onRead: function(data) {
        thumbProc.output += data + "\n"
      }
    }
    onExited: {
      if (thumbProc.requestDir !== root.navDir)
        return
      const rows = thumbProc.output
      const newImages = []
      const seen = {}
      for (const row of rows.split("\n")) {
        if (!row)
          continue
        const columns = row.split("\t")
        const path = columns[0]
        if (!path)
          continue
        const fileName = path.split("/").pop()
        if (seen[fileName])
          continue
        seen[fileName] = true
        newImages.push({ filePath: path, fileName: fileName, thumbnailPath: columns[1] || path, kind: columns[2] || "image" })
      }
      root.imageArray = newImages
    }
  }

  PanelWindow {
    id: pickWindow

    visible: root.opened || root.closePending
    anchors.top: true
    anchors.bottom: true
    anchors.left: true
    anchors.right: true
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"
    WlrLayershell.namespace: "quickshell-modal"
    BackgroundEffect.blurRegion: Region {
      item: TransparencyState.transparent ? panelBlur : null
      radius: panelBlur.radius
      Region {
        item: TransparencyState.transparent ? tabsPillBlur : null
        radius: tabsPillBlur.radius
      }
    }
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive

    MouseArea {
      anchors.fill: parent
      onClicked: mouse => {
        const inPanel = mouse.x >= panel.x && mouse.x < panel.x + panel.width && mouse.y >= panel.y && mouse.y < panel.y + panel.height
        const inTabs = mouse.x >= tabsPill.x && mouse.x < tabsPill.x + tabsPill.width && mouse.y >= tabsPill.y && mouse.y < tabsPill.y + tabsPill.height
        if (inPanel || inTabs)
          return
        root.requestClose()
      }
    }

    Rectangle {
      id: tabsPill
      readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
      x: Pixel.snap(panel.x, tabsPill.dpr)
      y: Pixel.snap(panel.y - height - Pixel.snap(8, tabsPill.dpr), tabsPill.dpr)
      width: Pixel.snap(panel.width, tabsPill.dpr)
      height: Pixel.snap(28, tabsPill.dpr)
      color: M3.overlay(M3.surfaceContainer, Theme.surfaceAlpha)
      border.color: M3.borderActive
      border.width: Pixel.hairline(tabsPill.dpr)
      radius: M3.shapeFull
      opacity: panel.opacity
      scale: panel.slideProg

      Rectangle {
        id: tabsPillBlur
        anchors.fill: parent
        anchors.margins: 1
        color: "transparent"
        radius: Math.max(0, tabsPill.radius - 1)
      }

      RowLayout {
        anchors.fill: parent
        spacing: 0
        Repeater {
          model: [
            { label: "Desktop", idx: 0 },
            { label: "Lockscreen", idx: 1 }
          ]
          delegate: Item {
            required property var modelData
            Layout.fillWidth: true
            Layout.fillHeight: true
            property bool active: root.activeTab === modelData.idx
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
              onClicked: root.switchTab(modelData.idx)
            }
          }
        }
      }
    }

    Rectangle {
      id: panel
      readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
      anchors.left: parent.left
      anchors.top: parent.top
      anchors.topMargin: 80
      anchors.leftMargin: root.panning ? -width : (root.opened ? 20 : -width)
      anchors.bottom: parent.bottom
      anchors.bottomMargin: 10
      width: Pixel.snap(176, panel.dpr)
      readonly property real slideProg: (panel.anchors.leftMargin + panel.width) / (20 + panel.width)
      color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
      opacity: (panel.anchors.leftMargin + panel.width) / (20 + panel.width)
      border.color: M3.borderActive
      radius: M3.shapeExtraLarge

      MouseArea {
        anchors.fill: parent
        hoverEnabled: false
      }
      border.width: Pixel.hairline(panel.dpr)
      clip: true
      Behavior on anchors.leftMargin { NumberAnimation { duration: 170; easing.type: Easing.OutExpo } }
      Behavior on scale { NumberAnimation { duration: 170; easing.type: Easing.OutExpo } }

      Rectangle {
        id: panelBlur
        anchors.fill: parent
        anchors.margins: 1
        color: "transparent"
        radius: Math.max(0, panel.radius - 1)
      }

      focus: true

      Keys.priority: Keys.BeforeItem
      Keys.onPressed: function(event) {
        if (root.panning) {
          if (event.key === Qt.Key_Left) {
            root.setCurrentPosition(root.currentPosX() - 0.05, root.currentPosY())
          } else if (event.key === Qt.Key_Right) {
            root.setCurrentPosition(root.currentPosX() + 0.05, root.currentPosY())
          } else if (event.key === Qt.Key_Up) {
            root.setCurrentPosition(root.currentPosX(), root.currentPosY() - 0.05)
          } else if (event.key === Qt.Key_Down) {
            root.setCurrentPosition(root.currentPosX(), root.currentPosY() + 0.05)
          } else {
            event.accepted = false
            return
          }
          event.accepted = true
          return
        }
        if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Left) {
          root.setCurrentPosition(root.currentPosX() - 0.05, root.currentPosY())
          event.accepted = true
        } else if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Right) {
          root.setCurrentPosition(root.currentPosX() + 0.05, root.currentPosY())
          event.accepted = true
        } else if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Up) {
          root.setCurrentPosition(root.currentPosX(), root.currentPosY() - 0.05)
          event.accepted = true
        } else if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Down) {
          root.setCurrentPosition(root.currentPosX(), root.currentPosY() + 0.05)
          event.accepted = true
        } else if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_Tab) {
          root.switchTab(root.activeTab === 0 ? 1 : 0)
          event.accepted = true
        } else if ((event.modifiers & Qt.ControlModifier) && (event.key === Qt.Key_1 || event.key === Qt.Key_2)) {
          root.switchTab(event.key === Qt.Key_1 ? 0 : 1)
          event.accepted = true
        } else if (event.key === Qt.Key_Tab && root.filterText === "") {
          root.switchTab(root.activeTab === 0 ? 1 : 0)
          event.accepted = true
        } else if (event.key === Qt.Key_Escape) {
          if (root.editingDir) {
            root.editingDir = false
            panel.forceActiveFocus()
          } else {
            root.requestClose()
          }
          event.accepted = true
        } else if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !root.editingDir) {
          root.descend(root.browseSel)
          event.accepted = true
        } else if (event.key === Qt.Key_Right && !root.editingDir) {
          root.navFwd()
          event.accepted = true
        } else if (event.key === Qt.Key_Left && !root.editingDir) {
          root.navBack()
          event.accepted = true
        } else if (event.key === Qt.Key_Backspace) {
          if (root.editingDir)
            event.accepted = false
          else if (root.filterText.length > 0)
            root.filterText = root.filterText.slice(0, -1)
          else
            root.ascend()
          event.accepted = true
        } else if (event.key === Qt.Key_Up && !root.editingDir) {
          root.moveSel(-1)
          event.accepted = true
        } else if (event.key === Qt.Key_Down && !root.editingDir) {
          root.moveSel(1)
          event.accepted = true
        } else if (event.key === Qt.Key_PageUp && !root.editingDir) {
          root.moveSel(-root.visibleCount)
          event.accepted = true
        } else if (event.key === Qt.Key_PageDown && !root.editingDir) {
          root.moveSel(root.visibleCount)
          event.accepted = true
        } else if (!root.editingDir && event.text && event.text.length === 1 && event.text.charCodeAt(0) >= 32 && event.text.charCodeAt(0) !== 127 && (event.modifiers === Qt.NoModifier || event.modifiers === Qt.ShiftModifier)) {
          root.filterText += event.text
          event.accepted = true
        }
      }

    Column {
      id: topCol
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.top: parent.top
      anchors.margins: 8
      spacing: 6

      Row {
        width: parent.width
        spacing: 6

        Rectangle {
          width: 30
          height: 26
          radius: M3.shapeMedium
          readonly property bool backEnabled: root.navPos > 0
          color: backMa.containsMouse ? M3.primary : "transparent"
          border.color: M3.outlineVariant
          border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
          Text {
            anchors.centerIn: parent
            text: "<"
            color: backMa.containsMouse ? M3.primaryOn : (parent.backEnabled ? M3.surfaceOn : M3.surfaceVariantOn)
            font.family: root.fontFamily
            font.pixelSize: 13
            font.bold: true
          }
          MouseArea {
            id: backMa
            anchors.fill: parent
            enabled: parent.backEnabled
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.navBack()
          }
        }
        Rectangle {
          width: 30
          height: 26
          radius: M3.shapeMedium
          readonly property bool fwdEnabled: root.navPos < root.navHistory.length - 1
          color: fwdMa.containsMouse ? M3.primary : "transparent"
          border.color: M3.outlineVariant
          border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
          Text {
            anchors.centerIn: parent
            text: ">"
            color: fwdMa.containsMouse ? M3.primaryOn : (parent.fwdEnabled ? M3.surfaceOn : M3.surfaceVariantOn)
            font.family: root.fontFamily
            font.pixelSize: 13
            font.bold: true
          }
          MouseArea {
            id: fwdMa
            anchors.fill: parent
            enabled: parent.fwdEnabled
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.navFwd()
          }
        }
        Rectangle {
          width: 30
          height: 26
          radius: M3.shapeMedium
          color: homeMa.containsMouse ? M3.primary : "transparent"
          border.color: M3.outlineVariant
          border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
          QIcon { anchors.centerIn: parent; name: "home"; size: 16; color: homeMa.containsMouse ? M3.primaryOn : M3.surfaceOn }
          MouseArea { id: homeMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.goHome() }
        }
      }

      Rectangle {
        width: parent.width
        height: 22
        color: root.editingDir ? M3.primary : "transparent"
        border.color: M3.outlineVariant
        border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)

        TextInput {
          id: dirInput
          anchors.fill: parent
          anchors.margins: 4
          clip: true
          verticalAlignment: TextInput.AlignVCenter
          font.family: root.fontFamily
          font.pixelSize: 9
          color: root.editingDir ? M3.primaryOn : M3.surfaceOn
          text: root.navDir
          readOnly: !root.editingDir

          function open() {
            root.editingDir = true
            text = root.navDir
            forceActiveFocus()
            cursorPosition = text.length
          }

          function commit() {
            root.editingDir = false
            root.grabFocus()
            const next = text.trim().replace(/^~(?=\/|$)/, Quickshell.env("HOME") || "")
            if (next !== "" && next !== root.navDir) {
              root.navigate(next)
            } else {
              text = root.navDir
            }
          }

          Keys.onReturnPressed: commit()
          Keys.onEnterPressed: commit()
          Keys.onEscapePressed: {
            root.editingDir = false
            text = root.navDir
            root.grabFocus()
          }
        }

        MouseArea {
          anchors.fill: parent
          enabled: !root.editingDir
          cursorShape: Qt.PointingHandCursor
          onClicked: dirInput.open()
        }
      }

      ListView {
        id: folderView
        width: parent.width
        visible: root.folderResults.length > 0
        height: visible ? Math.min(root.visibleCount, root.folderResults.length) * (root.browseRowH + root.thumbSpacing) : 0
        clip: true
        spacing: root.thumbSpacing
        model: root.folderResults
        highlightMoveDuration: 120
        highlightMoveVelocity: -1

        delegate: Rectangle {
          required property var modelData
          required property int index
          width: folderView.width
          height: root.browseRowH
          color: root.browseSel === index ? M3.primary : (folderMa.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")

          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 8
            anchors.rightMargin: 8
            spacing: 10
            Item {
              Layout.preferredWidth: 26
              Layout.preferredHeight: 26
              QIcon {
                x: (parent.width - width) / 2
                y: (parent.height - height) / 2
                name: "folder"
                size: 20
                color: root.browseSel === index ? M3.primaryOn : M3.surfaceOn
              }
            }
            Text {
              Layout.fillWidth: true
              text: modelData.name
              color: root.browseSel === index ? M3.primaryOn : M3.surfaceOn
              font.family: root.fontFamily
              font.pixelSize: 11
              elide: Text.ElideRight
            }
          }

          MouseArea {
            id: folderMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: { root.browseSel = index; root.descend(index) }
          }
        }
      }

      Text {
        visible: root.filterText !== "" && !root.editingDir
        width: parent.width
        text: "filter: " + root.filterText
        color: M3.surfaceOn
        opacity: 0.6
        font.family: root.fontFamily
        font.pixelSize: 10
        elide: Text.ElideRight
      }
    }

    Flickable {
      id: pageFlick
      anchors.top: topCol.bottom
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.bottom: parent.bottom
      anchors.topMargin: 4
      clip: true
      interactive: false
      contentWidth: panel.width * 2
      contentHeight: height
      contentX: root.activeTab * panel.width
      Behavior on contentX { NumberAnimation { duration: Theme.animSwipe; easing.type: Theme.easingSwipe } }

      Row {
        spacing: 0

        WallpaperBrowsePage {
          width: panel.width
          height: pageFlick.height
          tab: 0
          picker: root
        }

        WallpaperBrowsePage {
          width: panel.width
          height: pageFlick.height
          tab: 1
          picker: root
        }
      }
    }
    }

    Item {
      id: panLayer
      anchors.fill: parent
      z: -1

      Image {
        id: panProbe
        asynchronous: true
        cache: false
        visible: false
        width: 0
        height: 0
        source: root.opened && root.previewKind === "image" ? Util.fileUrl(root.previewPath) : ""
      }

      AnimatedImage {
        id: panAnimProbe
        asynchronous: true
        cache: false
        playing: false
        visible: false
        width: 0
        height: 0
        source: root.opened && root.previewKind === "animated" ? Util.fileUrl(root.previewPath) : ""
      }

      Video {
        id: panVideoProbe
        autoPlay: true
        muted: true
        loops: MediaPlayer.Infinite
        visible: false
        width: 0
        height: 0
        source: root.opened && root.previewKind === "video" ? Util.fileUrl(root.previewPath) : ""
      }

      MouseArea {
        id: panDrag
        anchors.fill: parent
        enabled: root.opened && !root.closePending
        hoverEnabled: false
        cursorShape: Qt.OpenHandCursor
        onPressed: mouse => {
          root.panDragging = true
          root.panMoved = false
          root.panStartX = mouse.x
          root.panStartY = mouse.y
          root.panStartPx = root.currentPosX()
          root.panStartPy = root.currentPosY()
        }
        onPositionChanged: mouse => {
          if (!pressed)
            return
          const dx = mouse.x - root.panStartX
          const dy = mouse.y - root.panStartY
          if (!root.panMoved && Math.abs(dx) < 6 && Math.abs(dy) < 6)
            return
          root.panMoved = true
          root.panning = true
          root.panMoveTo({ "x": mouse.x, "y": mouse.y })
        }
        onReleased: {
          root.panDragging = false
          root.panning = false
          if (!root.panMoved)
            root.requestClose()
        }
        onCanceled: {
          root.panDragging = false
          root.panning = false
        }
      }
    }
  }

  component WallpaperBrowsePage: Item {
    id: page

    property var picker
    property int tab: 0
    readonly property string fontFamily: Theme.fontFamily

    GridView {
      id: navGrid
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.top: parent.top
      anchors.bottom: parent.bottom
      anchors.bottomMargin: 6
      clip: true
      cellWidth: width
      cellHeight: 118
      model: page.picker.imageResults
      interactive: true

      delegate: Item {
        required property var modelData
        required property int index
        width: navGrid.cellWidth
        height: navGrid.cellHeight

        Image {
          anchors.fill: parent
          anchors.margins: 3
          source: Util.fileUrl(modelData.thumbnailPath)
          fillMode: Image.PreserveAspectCrop
          asynchronous: true
          cache: false
          smooth: true
        }

        Rectangle {
          anchors.fill: parent
          anchors.margins: 3
          radius: M3.shapeMedium
          color: modelData.filePath === page.picker.selectedImage ? M3.overlay(M3.primary, 0.16) : (gridMa.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent")
          border.width: gridMa.containsMouse || modelData.filePath === page.picker.selectedImage ? 2 / (Window.window ? Window.window.devicePixelRatio : 1) : 0
          border.color: modelData.filePath === page.picker.selectedImage ? M3.primary : M3.outline
        }

        QIcon {
          visible: modelData.kind !== undefined && modelData.kind !== "image"
          anchors.right: parent.right
          anchors.top: parent.top
          anchors.margins: 8
          name: "file-video"
          size: 12
          color: "white"
        }

        MouseArea {
          id: gridMa
          anchors.fill: parent
          hoverEnabled: true
          cursorShape: Qt.PointingHandCursor
          property bool dragStarted: false
          property point pressPos
          onPressed: mouse => {
            dragStarted = false
            pressPos = Qt.point(mouse.x, mouse.y)
          }
          onPositionChanged: mouse => {
            if (!pressed || dragStarted)
              return
            if (Math.abs(mouse.x - pressPos.x) > 6 || Math.abs(mouse.y - pressPos.y) > 6) {
              dragStarted = true
              page.picker.startPanDrag(page.tab, index, gridMa.mapToItem(null, mouse.x, mouse.y))
            }
          }
          onReleased: mouse => {
            if (dragStarted) {
              page.picker.endPanDrag()
            } else {
              page.picker.chooseImage(page.tab, index)
            }
          }
          onCanceled: page.picker.endPanDrag()
        }

        Rectangle {
          anchors.left: parent.left
          anchors.right: parent.right
          anchors.bottom: parent.bottom
          height: 1
          opacity: 0.55
          gradient: Gradient {
            orientation: Gradient.Horizontal
            stops: [
              GradientStop { position: 0.0; color: Qt.rgba(M3.outlineVariant.r, M3.outlineVariant.g, M3.outlineVariant.b, 0) },
              GradientStop { position: 0.12; color: M3.outlineVariant },
              GradientStop { position: 0.88; color: M3.outlineVariant },
              GradientStop { position: 1.0; color: Qt.rgba(M3.outlineVariant.r, M3.outlineVariant.g, M3.outlineVariant.b, 0) }
            ]
          }
        }
      }

      Text {
        visible: page.picker.imageArray.length === 0
        anchors.centerIn: parent
        text: page.picker.loadingDirs ? "loading..." : "no wallpapers in this folder"
        color: M3.surfaceVariantOn
        font.family: page.fontFamily
        font.pointSize: 11
      }
    }

  }
}
