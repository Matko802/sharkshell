import QtQuick
import QtQuick.Window
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets
import qs.components
import qs.services
import qs.utils

Scope {
  id: root

  signal picked(color value)
  signal cancelled()
  signal preparing()

  property string stage: ""
  property var captures: ({})
  readonly property bool running: root.stage !== ""

  readonly property var focusedScreen: {
    const list = Quickshell.screens
    const spaces = Daemon.niriWorkspaces || []
    for (let i = 0; i < spaces.length; i++) {
      if (!spaces[i] || !spaces[i].is_focused || !spaces[i].output)
        continue
      for (let j = 0; j < list.length; j++) {
        if (list[j] && list[j].name === spaces[i].output)
          return list[j]
      }
    }
    return list.length > 0 ? list[0] : null
  }

  function pick() {
    if (root.running || Daemon.locked)
      return
    root.preparing()
    root.stage = "waiting"
    settle.restart()
  }

  function cancel() {
    if (!root.running)
      return
    root.finish()
    root.cancelled()
  }

  function finish() {
    settle.stop()
    if (capture.running)
      capture.running = false
    if (reader.running)
      reader.running = false
    root.stage = ""
    root.captures = ({})
    cleanup.running = true
  }

  function toggle() {
    if (root.running)
      root.cancel()
    else
      root.pick()
  }

  function read(file, x, y) {
    root.stage = "reading"
    reader.command = ["bash", "-c", "{ read -r m; read -r w h; read -r mx; } < \"$1\" && od -An -tu1 -j $(( ${#m} + ${#w} + ${#h} + ${#mx} + 4 + ($3 * w + $2) * 3 )) -N 3 \"$1\"", "_", file, String(x), String(y)]
    reader.running = true
  }

  IpcHandler {
    target: "colorpicker"
    function toggle() {
      root.toggle()
    }
    function close() {
      root.cancel()
    }
  }

  Timer {
    id: settle
    interval: 300
    onTriggered: {
      root.stage = "capturing"
      capture.command = ["bash", "-c", "dir=\"${XDG_RUNTIME_DIR:-/tmp}/sharkshell-colorpicker\"; rm -rf \"$dir\"; mkdir -p \"$dir\" || exit 1; stamp=$(date +%s%N); for o in \"$@\"; do grim -t ppm -o \"$o\" \"$dir/$o-$stamp.ppm\" && printf '%s\\t%s\\n' \"$o\" \"$dir/$o-$stamp.ppm\"; done", "_"].concat(Quickshell.screens.map(screen => screen.name))
      capture.running = true
    }
  }

  Process {
    id: capture
    stdout: StdioCollector {
      id: captureOut
      onStreamFinished: {
        if (root.stage !== "capturing")
          return
        const found = {}
        captureOut.text.split("\n").forEach(line => {
          const parts = line.split("\t")
          if (parts.length === 2)
            found[parts[0]] = parts[1]
        })
        root.captures = found
        if (Object.keys(found).length > 0) {
          root.stage = "showing"
        } else {
          console.warn("[ColorPicker] grim captured nothing")
          root.cancel()
        }
      }
    }
  }

  Process {
    id: reader
    stdout: StdioCollector {
      id: readerOut
      onStreamFinished: {
        if (root.stage !== "reading")
          return
        const rgb = readerOut.text.trim().split(/\s+/).map(Number)
        if (rgb.length === 3 && rgb.every(n => isFinite(n))) {
          const value = Qt.rgba(rgb[0] / 255, rgb[1] / 255, rgb[2] / 255, 1)
          const hex = "#" + rgb.map(n => Math.round(n).toString(16).padStart(2, "0")).join("")
          root.finish()
          Quickshell.clipboardText = hex
          root.picked(value)
        } else {
          root.cancel()
        }
      }
    }
  }

  Process {
    id: cleanup
    command: ["bash", "-c", "rm -rf \"${XDG_RUNTIME_DIR:-/tmp}/sharkshell-colorpicker\""]
  }

  Variants {
    model: root.stage === "showing" || root.stage === "reading" ? Quickshell.screens : []

    delegate: Component {
      PanelWindow {
        id: window
        required property var modelData

        readonly property string file: root.captures[window.modelData.name] ?? ""
        readonly property real dpr: Window.window ? Window.window.devicePixelRatio : 1
        readonly property bool focusedHere: root.focusedScreen !== null && root.focusedScreen.name === window.modelData.name
        readonly property bool ready: still.status === Image.Ready
        readonly property real ratio: still.sourceSize.width > 0 ? still.sourceSize.width / Math.max(1, window.width) : 1
        readonly property int px: Math.max(0, Math.min(still.sourceSize.width - 1, Math.floor(area.mouseX * window.ratio)))
        readonly property int py: Math.max(0, Math.min(still.sourceSize.height - 1, Math.floor(area.mouseY * window.ratio)))

        screen: window.modelData
        color: "black"
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "quickshell-colorpicker"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: window.focusedHere ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
        anchors.top: true
        anchors.bottom: true
        anchors.left: true
        anchors.right: true

        onVisibleChanged: if (visible && window.focusedHere) area.forceActiveFocus()

        Image {
          id: still
          anchors.fill: parent
          source: window.file.length > 0 ? Util.fileUrl(window.file) : ""
          asynchronous: false
          smooth: true
          cache: false
        }

        MouseArea {
          id: area
          anchors.fill: parent
          hoverEnabled: true
          cursorShape: Qt.BlankCursor
          focus: true
          acceptedButtons: Qt.LeftButton | Qt.RightButton

          Component.onCompleted: if (window.focusedHere) area.forceActiveFocus()

          onClicked: mouse => {
            if (root.stage !== "showing" || !window.ready)
              return
            if (mouse.button === Qt.RightButton)
              root.cancel()
            else
              root.read(window.file, window.px, window.py)
          }

          Keys.onPressed: event => {
            if (event.key === Qt.Key_Escape) {
              root.cancel()
              event.accepted = true
            } else if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && area.containsMouse && root.stage === "showing" && window.ready) {
              root.read(window.file, window.px, window.py)
              event.accepted = true
            }
          }
        }

        Item {
          id: loupe
          readonly property int cells: 11
          readonly property real cell: 12
          visible: area.containsMouse && window.ready
          width: loupe.cells * loupe.cell
          height: width
          x: Math.round(area.mouseX - width / 2)
          y: Math.round(area.mouseY - height / 2)

          Rectangle {
            anchors.fill: parent
            anchors.margins: -4
            radius: width / 2
            color: "transparent"
            border.width: Pixel.hairline(window.dpr)
            border.color: "#66000000"
          }

          ClippingRectangle {
            anchors.fill: parent
            radius: width / 2
            color: "black"
            border.width: Pixel.snap(3, window.dpr)
            border.color: "#ffffff"

            ShaderEffectSource {
              anchors.fill: parent
              sourceItem: still
              sourceRect: Qt.rect((window.px - (loupe.cells - 1) / 2) / window.ratio, (window.py - (loupe.cells - 1) / 2) / window.ratio,
                loupe.cells / window.ratio, loupe.cells / window.ratio)
              textureSize: Qt.size(loupe.cells, loupe.cells)
              smooth: false
            }

            Rectangle {
              anchors.centerIn: parent
              width: loupe.cell + 2
              height: width
              color: "transparent"
              border.width: Pixel.hairline(window.dpr)
              border.color: "#ffffff"

              Rectangle {
                anchors.fill: parent
                anchors.margins: -1
                color: "transparent"
                border.width: Pixel.hairline(window.dpr)
                border.color: "#99000000"
              }
            }
          }
        }

        Rectangle {
          anchors.horizontalCenter: parent.horizontalCenter
          anchors.bottom: parent.bottom
          anchors.bottomMargin: 48
          visible: window.focusedHere
          opacity: area.containsMouse && area.mouseY > y - loupe.height ? 0 : 1
          Behavior on opacity { NumberAnimation { duration: Theme.animDefault; easing.type: Theme.easingOut } }
          width: hint.implicitWidth + 28
          height: 36
          radius: height / 2
          color: M3.overlay(M3.surfaceContainer, 0.96)
          border.width: Pixel.hairline(window.dpr)
          border.color: M3.borderActive

          Text {
            id: hint
            anchors.centerIn: parent
            text: "Click to pick a color  ·  Esc or right-click to cancel"
            color: M3.surfaceOn
            font.family: Theme.fontFamily
            font.pixelSize: 11
          }
        }
      }
    }
  }
}
