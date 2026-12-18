import QtQuick
import QtQuick.Window
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets
import qs.components
import qs.services
import qs.utils

Item {
  id: root
  anchors.fill: parent

  readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1

  readonly property string desktopDir: Quickshell.env("HOME") + "/Plocha"
  readonly property int cellW: 128
  readonly property int cellH: 108
  readonly property int iconSize: 68
  readonly property int leftMargin: 16
  readonly property int topMargin: 46
  readonly property int bottomMargin: 16
  readonly property int gapX: 8
  readonly property int gapY: 4
  readonly property int rows: Math.max(1, Math.floor((height - topMargin - bottomMargin + gapY) / (cellH + gapY)))
  readonly property int cols: Math.max(1, Math.floor((width - leftMargin * 2 + gapX) / (cellW + gapX)))
  readonly property bool desktopClear: NiriState.focusedWindow === null && !OverviewState.open
  readonly property bool iconsShown: !root.iconsHidden && root.desktopClear

  property var entries: []
  property var selectedPaths: []
  property var iconPositions: ({})
  property var layout: ({})
  property bool positionsLoaded: false
  property bool iconDragging: false
  property var dragOrigins: ({})
  property var dragPositions: ({})
  property string lastRows: ""
  property string lastEntriesJson: ""
  property string pendingSelectPath: ""
  property bool iconsHidden: false
  property bool menuOpen: false
  property int menuIndex: -1
  property real menuX: 0
  property real menuY: 0
  property bool banding: false
  property bool bandMoved: false
  property real bandStartX: 0
  property real bandStartY: 0
  property real bandEndX: 0
  property real bandEndY: 0
  property var bandBase: []

  onEntriesChanged: root.rebuildLayout()
  onIconPositionsChanged: root.rebuildLayout()
  onWidthChanged: root.rebuildLayout()
  onHeightChanged: root.rebuildLayout()

  readonly property var menuItems: {
    if (root.menuIndex >= 0) {
      return [
        { label: root.selectedPaths.length > 1 ? "Open Selected" : "Open", icon: "go-next", action: "open" },
        { label: "Open Containing Folder", icon: "folder-open", action: "folder" },
        { label: "Copy Path", icon: "content-copy", action: "copy" }
      ]
    }
    return [
      { label: "New Folder", icon: "plus", action: "newfolder" },
      { label: "Open Desktop Folder", icon: "folder-open", action: "folder" },
      { label: "Open Terminal Here", icon: "terminal", action: "terminal" },
      { label: "Change Wallpaper", icon: "wallpaper", action: "wallpaper" },
      {
        label: root.iconsHidden ? "Show Icons" : "Hide Icons",
        icon: root.iconsHidden ? "eye" : "eye-off",
        action: "toggleicons"
      }
    ]
  }

  function withAlpha(color, alpha) {
    return Qt.rgba(color.r, color.g, color.b, alpha)
  }

  function isSelected(path) {
    return root.selectedPaths.indexOf(path) >= 0
  }

  function selectOnly(path) {
    root.selectedPaths = [path]
  }

  function toggleSelected(path) {
    const list = root.selectedPaths.slice()
    const idx = list.indexOf(path)
    if (idx >= 0)
      list.splice(idx, 1)
    else
      list.push(path)
    root.selectedPaths = list
  }

  function clearSelection() {
    root.selectedPaths = []
  }

  function cellKey(col, row) {
    return col + "," + row
  }

  function clampCell(col, row) {
    return {
      col: Math.max(0, Math.min(root.cols - 1, col)),
      row: Math.max(0, Math.min(root.rows - 1, row))
    }
  }

  function nearestCell(x, y) {
    const col = Math.round((x - root.leftMargin) / (root.cellW + root.gapX))
    const row = Math.round((y - root.topMargin) / (root.cellH + root.gapY))
    return root.clampCell(col, row)
  }

  function cellPosition(col, row) {
    return {
      x: root.leftMargin + col * (root.cellW + root.gapX),
      y: root.topMargin + row * (root.cellH + root.gapY)
    }
  }

  function freeCellFrom(col, row, occupied) {
    const total = Math.max(1, root.cols * root.rows)
    let slot = col * root.rows + row
    for (let i = 0; i < total; i++) {
      const nextCol = Math.floor(slot / root.rows) % root.cols
      const nextRow = slot % root.rows
      if (!occupied[root.cellKey(nextCol, nextRow)])
        return { col: nextCol, row: nextRow }
      slot = (slot + 1) % total
    }
    return root.clampCell(col, row)
  }

  function rebuildLayout() {
    const out = {}
    const used = {}
    for (let i = 0; i < root.entries.length; i++) {
      const path = root.entries[i].path
      const saved = root.iconPositions[path]
      if (!saved || typeof saved.col !== "number" || typeof saved.row !== "number")
        continue
      const cell = root.clampCell(Math.floor(saved.col), Math.floor(saved.row))
      const key = root.cellKey(cell.col, cell.row)
      if (used[key])
        continue
      used[key] = path
      const pos = root.cellPosition(cell.col, cell.row)
      out[path] = { x: pos.x, y: pos.y, col: cell.col, row: cell.row }
    }
    let slot = 0
    for (let i = 0; i < root.entries.length; i++) {
      const path = root.entries[i].path
      if (out[path])
        continue
      let col = Math.floor(slot / root.rows)
      let row = slot % root.rows
      while (used[root.cellKey(col, row)]) {
        slot++
        col = Math.floor(slot / root.rows)
        row = slot % root.rows
      }
      used[root.cellKey(col, row)] = path
      const pos = root.cellPosition(col, row)
      out[path] = { x: pos.x, y: pos.y, col: col, row: row }
      slot++
    }
    root.layout = out
  }

  function loadPositions(raw) {
    let parsed = null
    try {
      parsed = JSON.parse(raw)
    } catch (e) {
      return
    }
    if (!parsed || typeof parsed !== "object")
      return
    const clean = {}
    for (const key in parsed) {
      const v = parsed[key]
      if (v && typeof v.col === "number" && typeof v.row === "number" && isFinite(v.col) && isFinite(v.row))
        clean[key] = { col: Math.floor(v.col), row: Math.floor(v.row) }
    }
    if (JSON.stringify(clean) === JSON.stringify(root.iconPositions))
      return
    root.iconPositions = clean
  }

  function savePositions() {
    if (!root.positionsLoaded)
      return
    positionsFile.setText(JSON.stringify(root.iconPositions))
  }

  function positionFor(path) {
    const dragged = root.dragPositions[path]
    if (dragged)
      return dragged
    return root.layout[path] || { x: 0, y: 0 }
  }

  function beginIconDrag(path) {
    const origins = {}
    const list = root.isSelected(path) ? root.selectedPaths.slice() : [path]
    if (!root.isSelected(path))
      root.selectOnly(path)
    for (let i = 0; i < list.length; i++) {
      const pos = root.layout[list[i]]
      if (pos)
        origins[list[i]] = { x: pos.x, y: pos.y }
    }
    root.dragOrigins = origins
    root.dragPositions = origins
    root.iconDragging = true
  }

  function moveIconDrag(dx, dy) {
    let minX = Infinity
    let maxX = -Infinity
    let minY = Infinity
    let maxY = -Infinity
    for (const path in root.dragOrigins) {
      const pos = root.dragOrigins[path]
      minX = Math.min(minX, pos.x)
      maxX = Math.max(maxX, pos.x)
      minY = Math.min(minY, pos.y)
      maxY = Math.max(maxY, pos.y)
    }
    if (minX === Infinity)
      return
    dx = Math.max(-minX, Math.min(root.width - root.cellW - maxX, dx))
    dy = Math.max(-minY, Math.min(root.height - root.cellH - maxY, dy))
    const next = {}
    for (const path in root.dragOrigins)
      next[path] = { x: root.dragOrigins[path].x + dx, y: root.dragOrigins[path].y + dy }
    root.dragPositions = next
  }

  function endIconDrag() {
    if (!root.iconDragging)
      return
    const map = {}
    const occupied = {}
    const original = {}
    for (let i = 0; i < root.entries.length; i++) {
      const path = root.entries[i].path
      const pos = root.layout[path]
      if (!pos || typeof pos.col !== "number" || typeof pos.row !== "number")
        continue
      const cell = root.clampCell(pos.col, pos.row)
      const key = root.cellKey(cell.col, cell.row)
      if (occupied[key])
        continue
      original[path] = cell
      map[path] = { col: cell.col, row: cell.row }
      occupied[key] = path
    }
    const moved = []
    for (let i = 0; i < root.entries.length; i++) {
      const path = root.entries[i].path
      if (root.dragPositions[path] && original[path])
        moved.push(path)
    }
    if (moved.length === 0) {
      root.cancelIconDrag()
      return
    }
    const vacated = []
    for (let i = 0; i < moved.length; i++) {
      const path = moved[i]
      const cell = original[path]
      vacated.push(cell)
      const key = root.cellKey(cell.col, cell.row)
      if (occupied[key] === path)
        delete occupied[key]
      delete map[path]
    }
    const evicted = []
    for (let i = 0; i < moved.length; i++) {
      const path = moved[i]
      const dragPos = root.dragPositions[path]
      let cell = root.nearestCell(dragPos.x, dragPos.y)
      let key = root.cellKey(cell.col, cell.row)
      if (occupied[key]) {
        const other = occupied[key]
        evicted.push({ path: other, cell: original[other] || cell })
        delete occupied[key]
        delete map[other]
      }
      if (occupied[key]) {
        cell = root.freeCellFrom(cell.col, cell.row, occupied)
        key = root.cellKey(cell.col, cell.row)
      }
      map[path] = { col: cell.col, row: cell.row }
      occupied[key] = path
    }
    for (let i = 0; i < evicted.length; i++) {
      const item = evicted[i]
      let cell = null
      for (let j = 0; j < vacated.length; j++) {
        const key = root.cellKey(vacated[j].col, vacated[j].row)
        if (!occupied[key]) {
          cell = root.clampCell(vacated[j].col, vacated[j].row)
          break
        }
      }
      if (!cell)
        cell = root.freeCellFrom(item.cell.col, item.cell.row, occupied)
      const key = root.cellKey(cell.col, cell.row)
      map[item.path] = { col: cell.col, row: cell.row }
      occupied[key] = item.path
    }
    root.dragPositions = ({})
    root.dragOrigins = ({})
    root.iconDragging = false
    root.iconPositions = map
    root.savePositions()
  }

  function cancelIconDrag() {
    root.dragPositions = ({})
    root.dragOrigins = ({})
    root.iconDragging = false
  }

  function updateBandSelection() {
    if (!root.bandMoved)
      return
    const x1 = Math.min(root.bandStartX, root.bandEndX)
    const x2 = Math.max(root.bandStartX, root.bandEndX)
    const y1 = Math.min(root.bandStartY, root.bandEndY)
    const y2 = Math.max(root.bandStartY, root.bandEndY)
    const list = root.bandBase.slice()
    for (let i = 0; i < root.entries.length; i++) {
      const pos = root.layout[root.entries[i].path]
      if (!pos)
        continue
      if (pos.x < x2 && pos.x + root.cellW > x1 && pos.y < y2 && pos.y + root.cellH > y1) {
        const path = root.entries[i].path
        if (list.indexOf(path) < 0)
          list.push(path)
      }
    }
    root.selectedPaths = list
  }

  function setIconsHidden(hidden) {
    root.iconsHidden = hidden
    root.clearSelection()
    hiddenFile.setText(hidden ? "1" : "0")
  }

  function scan() {
    if (root.iconDragging || scanProc.running)
      return
    scanProc.output = ""
    scanProc.running = true
  }

  function applyScan(rows) {
    if (rows === root.lastRows)
      return
    root.lastRows = rows
    const prevSel = root.selectedPaths.slice()
    const list = []
    const lines = rows.split("\n")
    for (let i = 0; i < lines.length; i++) {
      if (lines[i] === "")
        continue
      const cols = lines[i].split("\t")
      if (cols.length < 6)
        continue
      list.push({
        isDir: cols[0] === "d",
        display: cols[1],
        path: cols[2],
        thumb: cols[3],
        icon: cols[4],
        kind: cols[5],
        exec: cols[6] || ""
      })
    }
    list.sort(function(a, b) {
      if (a.isDir !== b.isDir)
        return a.isDir ? -1 : 1
      const an = a.display.toLowerCase()
      const bn = b.display.toLowerCase()
      return an < bn ? -1 : an > bn ? 1 : 0
    })
    root.entries = list
    if (root.pendingSelectPath !== "") {
      const target = root.pendingSelectPath
      root.pendingSelectPath = ""
      root.selectedPaths = list.some(entry => entry.path === target) ? [target] : []
    } else {
      const sel = []
      for (let i = 0; i < list.length; i++) {
        if (prevSel.indexOf(list[i].path) >= 0)
          sel.push(list[i].path)
      }
      root.selectedPaths = sel
    }
    if (root.menuOpen)
      root.menuOpen = false
    root.rebuildLayout()
  }

  function applyEntries(entries) {
    const prevSel = root.selectedPaths.slice()
    const list = []
    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i]
      if (!entry || !entry.path)
        continue
      list.push({
        isDir: !!entry.is_dir,
        display: String(entry.display || ""),
        path: String(entry.path),
        thumb: String(entry.thumb || ""),
        icon: String(entry.icon || ""),
        kind: String(entry.kind || "file"),
        exec: String(entry.exec || "")
      })
    }
    list.sort(function(a, b) {
      if (a.isDir !== b.isDir)
        return a.isDir ? -1 : 1
      const an = a.display.toLowerCase()
      const bn = b.display.toLowerCase()
      return an < bn ? -1 : an > bn ? 1 : 0
    })
    const json = JSON.stringify(list)
    if (json === root.lastEntriesJson)
      return
    root.lastEntriesJson = json
    root.entries = list
    if (root.pendingSelectPath !== "") {
      const target = root.pendingSelectPath
      root.pendingSelectPath = ""
      root.selectedPaths = list.some(entry => entry.path === target) ? [target] : []
    } else {
      const sel = []
      for (let i = 0; i < list.length; i++) {
        if (prevSel.indexOf(list[i].path) >= 0)
          sel.push(list[i].path)
      }
      root.selectedPaths = sel
    }
    if (root.menuOpen)
      root.menuOpen = false
    root.rebuildLayout()
  }

  function iconFor(entry) {
    if (!entry)
      return "text-x-generic"
    if (entry.kind === "folder")
      return "folder"
    if (entry.kind === "audio")
      return "audio-x-generic"
    if (entry.kind === "pdf")
      return "application-pdf"
    if (entry.kind === "archive")
      return "package-x-generic"
    if (entry.kind === "text")
      return "text-x-generic"
    if (entry.kind === "image")
      return "image-x-generic"
    if (entry.kind === "video")
      return "video-x-generic"
    if (entry.kind === "desktop")
      return entry.icon !== "" ? entry.icon : "application-x-executable"
    return "text-x-generic"
  }

  function iconSource(entry) {
    if (entry && entry.kind === "desktop" && entry.icon.startsWith("/"))
      return Util.fileUrl(entry.icon)
    return Quickshell.iconPath(root.iconFor(entry), "text-x-generic")
  }

  function desktopExec(entry) {
    let cmd = String(entry.exec || "")
    cmd = cmd.replace(/%%/g, "\u0000")
    cmd = cmd.replace(/%c/g, Util.shellQuote(entry.display))
    cmd = cmd.replace(/%k/g, Util.shellQuote(entry.path))
    cmd = cmd.replace(/%i/g, entry.icon !== "" ? "--icon " + Util.shellQuote(entry.icon) : "")
    cmd = cmd.replace(/%[fFuUdDnNickvm]/g, "")
    cmd = cmd.replace(/\u0000/g, "%")
    return cmd.trim()
  }

  function openEntryPath(entry) {
    if (!entry)
      return
    if (entry.kind === "desktop") {
      const cmd = root.desktopExec(entry)
      if (cmd !== "")
        Quickshell.execDetached(["bash", "-c", cmd])
      else
        Quickshell.execDetached(["xdg-open", entry.path])
      return
    }
    Quickshell.execDetached(["xdg-open", entry.path])
  }

  function openEntry(index) {
    root.openEntryPath(root.entries[index])
  }

  function openSelected(fallback) {
    const list = []
    for (let i = 0; i < root.entries.length; i++) {
      if (root.isSelected(root.entries[i].path))
        list.push(root.entries[i])
    }
    if (list.length === 0 && fallback)
      list.push(fallback)
    for (let i = 0; i < list.length; i++)
      root.openEntryPath(list[i])
  }

  function createFolder() {
    newFolderProc.command = ["bash", "-c",
      "dir=" + Util.shellQuote(root.desktopDir) + "; "
      + "name='New Folder'; n=2; "
      + "while [ -e \"$dir/$name\" ]; do name=\"New Folder $n\"; n=$((n+1)); done; "
      + "mkdir -- \"$dir/$name\" && printf '%s' \"$dir/$name\""]
    newFolderProc.running = true
  }

  function openTerminal() {
    const term = DefaultApps.hasTerminalChoice && DefaultApps.terminalCmd.length > 0 ? DefaultApps.terminalCmd[0] : "kitty"
    Quickshell.execDetached(["bash", "-c",
      "cd " + Util.shellQuote(root.desktopDir) + " && exec " + Util.shellQuote(term)])
  }

  function copySelection() {
    if (root.selectedPaths.length === 0)
      return
    copyProc.command = ["wl-copy", root.selectedPaths.join("\n")]
    copyProc.running = true
  }

  function openMenu(index, x, y) {
    root.menuIndex = index
    root.menuX = x
    root.menuY = y
    root.menuOpen = true
  }

  function runMenu(action) {
    const entry = root.entries[root.menuIndex]
    root.menuOpen = false
    if (action === "folder") {
      Quickshell.execDetached(["xdg-open", root.desktopDir])
      return
    }
    if (action === "newfolder") {
      root.createFolder()
      return
    }
    if (action === "terminal") {
      root.openTerminal()
      return
    }
    if (action === "wallpaper") {
      Quickshell.execDetached(["sharkshell", "ipc", "call", "wallpaper", "openDesktop"])
      return
    }
    if (action === "toggleicons") {
      root.setIconsHidden(!root.iconsHidden)
      return
    }
    if (action === "copy") {
      root.copySelection()
      return
    }
    if (!entry)
      return
    if (action === "open")
      root.openSelected(entry)
  }

  Process {
    id: scanProc
    property string output: ""
    command: ["bash", "-c",
      "dir=" + Util.shellQuote(root.desktopDir) + "; "
      + "cache=\"$HOME/.cache/quickshell/desktop-icons\"; "
      + "[[ -d \"$dir\" ]] || exit 0; "
      + "mkdir -p \"$cache\"; "
      + "find -L \"$dir\" -mindepth 1 -maxdepth 1 \\( -type f -o -type d \\) ! -name '.*' ! -name '*~' -printf '%y\\t%s\\t%T@\\t%f\\t%p\\n' | "
      + "while IFS=$'\\t' read -r type size mtime name path; do "
      + "kind=file; thumb=\"\"; icon=\"\"; cmd=\"\"; display=\"$name\"; lower=${name,,}; "
      + "case \"$lower\" in "
      + "*.png|*.jpg|*.jpeg|*.gif|*.bmp|*.webp|*.avif) kind=image ;; "
      + "*.mp4|*.mkv|*.webm|*.mov|*.avi|*.m4v) kind=video ;; "
      + "*.mp3|*.wav|*.flac|*.ogg|*.m4a|*.opus) kind=audio ;; "
      + "*.pdf) kind=pdf ;; "
      + "*.zip|*.tar|*.tgz|*.gz|*.xz|*.zst|*.7z|*.rar) kind=archive ;; "
      + "*.txt|*.md|*.log|*.conf|*.json|*.js|*.ts|*.py|*.sh|*.c|*.cpp|*.h|*.html|*.css|*.yml|*.yaml|*.toml|*.kdl) kind=text ;; "
      + "*.desktop) kind=desktop; "
      + "icon=$(sed -n 's/^Icon=//p' \"$path\" | head -n 1); "
      + "cmd=$(sed -n 's/^Exec=//p' \"$path\" | head -n 1); "
      + "n=$(sed -n 's/^Name=//p' \"$path\" | head -n 1); [[ -n \"$n\" ]] && display=\"$n\" ;; "
      + "esac; "
      + "[[ \"$type\" == \"d\" ]] && kind=folder; "
      + "if [[ \"$kind\" == \"image\" || \"$kind\" == \"video\" ]]; then "
      + "key=$(printf '%s|%s|%s' \"$path\" \"$mtime\" \"$size\" | md5sum | cut -d ' ' -f 1); "
      + "thumb=\"$cache/$key.jpg\"; "
      + "if [[ ! -f \"$thumb\" ]]; then "
      + "tmp=\"$cache/$key.tmp.$$.jpg\"; rm -f \"$tmp\"; "
      + "if [[ \"$kind\" == \"image\" ]]; then "
      + "magick \"$path\"[0] -auto-orient -thumbnail '192x192^' -gravity center -extent 192x192 \"$tmp\" 2>/dev/null || true; "
      + "else "
      + "ffmpeg -v error -y -ss 1 -i \"$path\" -frames:v 1 -vf \"scale=192:192:force_original_aspect_ratio=increase,crop=192:192\" \"$tmp\" 2>/dev/null || ffmpeg -v error -y -i \"$path\" -frames:v 1 -vf \"scale=192:192:force_original_aspect_ratio=increase,crop=192:192\" \"$tmp\" 2>/dev/null || true; "
      + "fi; "
      + "if [[ -s \"$tmp\" ]]; then mv -f \"$tmp\" \"$thumb\"; else rm -f \"$tmp\"; thumb=\"\"; fi; "
      + "fi; fi; "
      + "printf '%s\\t%s\\t%s\\t%s\\t%s\\t%s\\t%s\\n' \"$type\" \"$display\" \"$path\" \"$thumb\" \"$icon\" \"$kind\" \"$cmd\"; "
      + "done"]
    stdout: SplitParser {
      onRead: function(data) {
        scanProc.output += data + "\n"
      }
    }
    onExited: root.applyScan(scanProc.output)
  }

  Process {
    id: newFolderProc
    stdout: StdioCollector {
      id: newFolderOut
      waitForEnd: true
    }
    onExited: {
      root.pendingSelectPath = newFolderOut.text.trim()
      root.scan()
    }
  }

  Process {
    id: copyProc
  }

  FileView {
    id: hiddenFile
    path: Quickshell.env("HOME") + "/.cache/quickshell-desktop-icons-hidden"
    watchChanges: true
    printErrors: false
    onLoaded: root.iconsHidden = text().trim() === "1"
    onFileChanged: reload()
  }

  FileView {
    id: positionsFile
    path: Quickshell.env("HOME") + "/.cache/quickshell-desktop-grid-cells.json"
    watchChanges: true
    printErrors: false
    onLoaded: {
      root.loadPositions(text())
      root.positionsLoaded = true
      root.rebuildLayout()
    }
    onLoadFailed: {
      root.positionsLoaded = true
      root.rebuildLayout()
    }
    onFileChanged: reload()
  }

  Timer {
    interval: 5000
    repeat: true
    running: !Daemon.connected
    triggeredOnStart: true
    onTriggered: root.scan()
  }

  Connections {
    target: Daemon
    function onMessage(msg) {
      if (msg && msg.type === "desktop")
        root.applyEntries(msg.entries || [])
    }
  }

  MouseArea {
    anchors.fill: parent
    acceptedButtons: Qt.LeftButton | Qt.RightButton
    onPressed: function(mouse) {
      if (root.menuOpen)
        root.menuOpen = false
      if (mouse.button === Qt.LeftButton && root.iconsShown) {
        root.bandBase = mouse.modifiers & Qt.ControlModifier ? root.selectedPaths.slice() : []
        if (!(mouse.modifiers & Qt.ControlModifier))
          root.clearSelection()
        root.bandStartX = mouse.x
        root.bandStartY = mouse.y
        root.bandEndX = mouse.x
        root.bandEndY = mouse.y
        root.bandMoved = false
        root.banding = true
      }
    }
    onPositionChanged: function(mouse) {
      if (!root.banding)
        return
      root.bandEndX = mouse.x
      root.bandEndY = mouse.y
      if (!root.bandMoved && (Math.abs(root.bandEndX - root.bandStartX) > 3 || Math.abs(root.bandEndY - root.bandStartY) > 3))
        root.bandMoved = true
      root.updateBandSelection()
    }
    onReleased: function(mouse) {
      if (mouse.button === Qt.LeftButton && root.banding)
        root.banding = false
    }
    onClicked: function(mouse) {
      if (mouse.button === Qt.RightButton)
        root.openMenu(-1, mouse.x, mouse.y)
      else if (root.bandMoved)
        root.bandMoved = false
    }
  }

  Repeater {
    model: root.iconsShown ? root.entries : []
    delegate: Item {
      id: cell

      required property var modelData
      required property int index

      readonly property bool isSelected: root.isSelected(cell.modelData.path)
      property bool hovered: false

      width: root.cellW
      height: root.cellH
      x: root.positionFor(cell.modelData.path).x
      y: root.positionFor(cell.modelData.path).y
      z: root.dragPositions[cell.modelData.path] ? 10 : 0

      Rectangle {
        anchors.fill: parent
        anchors.margins: 2
        radius: M3.shapeSmall
        color: cell.isSelected ? root.withAlpha(M3.primary, 0.18) : (cell.hovered ? root.withAlpha(M3.surfaceOn, 0.08) : "transparent")
        border.width: cell.isSelected ? Pixel.hairline(root.dpr) : 0
        border.color: M3.primary
        Behavior on color {
          ColorAnimation { duration: Theme.animFast }
        }
      }

      Item {
        id: thumbBox
        width: root.iconSize
        height: root.iconSize
        anchors.top: parent.top
        anchors.topMargin: 4
        anchors.horizontalCenter: parent.horizontalCenter

        Image {
          id: thumb
          anchors.fill: parent
          source: cell.modelData.thumb !== "" ? Util.fileUrl(cell.modelData.thumb) : ""
          visible: cell.modelData.thumb !== "" && status === Image.Ready
          fillMode: Image.PreserveAspectCrop
          sourceSize.width: 192
          sourceSize.height: 192
          asynchronous: true
          cache: false
          smooth: true
        }

        IconImage {
          anchors.centerIn: parent
          visible: cell.modelData.thumb === "" || thumb.status !== Image.Ready
          source: root.iconSource(cell.modelData)
          implicitSize: 56
          asynchronous: true
        }

        Rectangle {
          anchors.fill: parent
          color: "transparent"
          border.width: cell.modelData.thumb !== "" && thumb.status === Image.Ready ? Pixel.hairline(root.dpr) : 0
          border.color: cell.hovered || cell.isSelected ? root.withAlpha(M3.primary, 0.9) : root.withAlpha(M3.surfaceOn, 0.35)
          Behavior on border.color {
            ColorAnimation { duration: Theme.animFast }
          }
        }

        Rectangle {
          visible: cell.modelData.kind === "video"
          width: 20
          height: 20
          anchors.right: parent.right
          anchors.bottom: parent.bottom
          anchors.margins: 3
          color: root.withAlpha(M3.surfaceContainer, 0.85)
          border.width: Pixel.hairline(root.dpr)
          border.color: root.withAlpha(M3.surfaceOn, 0.5)

          QIcon {
            x: (parent.width - width) / 2
            y: (parent.height - height) / 2
            name: "player-play"
            size: 11
            color: M3.surfaceOn
          }
        }
      }

      Text {
        anchors.top: thumbBox.bottom
        anchors.topMargin: 6
        anchors.horizontalCenter: parent.horizontalCenter
        width: parent.width
        text: cell.modelData.display
        color: M3.surfaceOn
        style: Text.Outline
        styleColor: M3.surfaceContainer
        font.family: Theme.fontFamily
        font.pixelSize: 11
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        maximumLineCount: 2
        elide: Text.ElideRight
      }

      MouseArea {
        id: cellMouse

        property bool holding: false
        property bool moved: false
        property real pressSceneX: 0
        property real pressSceneY: 0

        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        cursorShape: root.dragPositions[cell.modelData.path] ? Qt.ClosedHandCursor : Qt.PointingHandCursor
        onEntered: cell.hovered = true
        onExited: cell.hovered = false
        onPressed: function(mouse) {
          if (mouse.button !== Qt.LeftButton)
            return
          holding = true
          moved = false
          pressSceneX = mouse.x + cell.x
          pressSceneY = mouse.y + cell.y
          if (root.menuOpen)
            root.menuOpen = false
          if (mouse.modifiers & Qt.ControlModifier)
            root.toggleSelected(cell.modelData.path)
          else if (!cell.isSelected)
            root.selectOnly(cell.modelData.path)
        }
        onPositionChanged: function(mouse) {
          if (!holding)
            return
          const dx = mouse.x + cell.x - pressSceneX
          const dy = mouse.y + cell.y - pressSceneY
          if (!moved && (Math.abs(dx) > 4 || Math.abs(dy) > 4)) {
            moved = true
            root.beginIconDrag(cell.modelData.path)
          }
          if (moved)
            root.moveIconDrag(dx, dy)
        }
        onReleased: function(mouse) {
          if (mouse.button !== Qt.LeftButton)
            return
          holding = false
          if (moved) {
            moved = false
            root.endIconDrag()
          }
        }
        onCanceled: {
          holding = false
          moved = false
          if (root.iconDragging)
            root.cancelIconDrag()
        }
        onClicked: function(mouse) {
          if (mouse.button === Qt.RightButton) {
            if (!cell.isSelected)
              root.selectOnly(cell.modelData.path)
            root.openMenu(index, mouse.x + cell.x, mouse.y + cell.y)
          }
        }
        onDoubleClicked: function(mouse) {
          if (mouse.button === Qt.LeftButton)
            root.openEntry(index)
        }
      }
    }
  }

  Rectangle {
    id: band

    visible: root.banding && root.bandMoved
    x: Math.min(root.bandStartX, root.bandEndX)
    y: Math.min(root.bandStartY, root.bandEndY)
    width: Math.abs(root.bandEndX - root.bandStartX)
    height: Math.abs(root.bandEndY - root.bandStartY)
    color: root.withAlpha(M3.primary, 0.12)
    border.width: Pixel.hairline(root.dpr)
    border.color: root.withAlpha(M3.primary, 0.85)
    z: 50
  }

  Rectangle {
    id: menu

    visible: root.menuOpen
    width: Pixel.snap(210, root.dpr)
    height: Pixel.snap(menuCol.implicitHeight + 8, root.dpr)
    x: Pixel.snap(Math.max(8, Math.min(root.menuX, root.width - width - 8)), root.dpr)
    y: Pixel.snap(Math.max(8, Math.min(root.menuY, root.height - height - 8)), root.dpr)
    color: root.withAlpha(M3.surfaceContainer, Math.min(Theme.surfaceAlpha, 0.95))
    radius: M3.shapeMedium
    border.width: Pixel.hairline(root.dpr)
    border.color: M3.borderActive
    z: 100

    MouseArea {
      anchors.fill: parent
      acceptedButtons: Qt.AllButtons
    }

    Column {
      id: menuCol
      anchors.fill: parent
      anchors.margins: 4
      spacing: 0

      Repeater {
        model: root.menuItems
        delegate: Rectangle {
          required property var modelData

          width: menuCol.width
          height: 30
          radius: M3.shapeSmall
          color: rowMa.containsMouse ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"
          Behavior on color {
            ColorAnimation { duration: Theme.animFast }
          }

          Row {
            anchors.left: parent.left
            anchors.leftMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            QIcon {
              anchors.verticalCenter: parent.verticalCenter
              name: modelData.icon
              size: 14
              color: M3.surfaceOn
            }

            Text {
              anchors.verticalCenter: parent.verticalCenter
              text: modelData.label
              color: M3.surfaceOn
              font.family: Theme.fontFamily
              font.pixelSize: 11
            }
          }

          MouseArea {
            id: rowMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.runMenu(modelData.action)
          }
        }
      }
    }
  }
}
