pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
  id: root

  readonly property string socketPath: {
    const dir = Quickshell.env("XDG_RUNTIME_DIR")
    return dir && dir.length > 0 ? dir + "/sharkshell.sock" : "/tmp/sharkshell.sock"
  }
  readonly property bool connected: socket.connected
  readonly property bool managed: Quickshell.env("SHARKSHELL_DAEMON_MANAGED") === "1"
  readonly property bool guardAvailable: Quickshell.env("SHARKSHELL_DAEMON") === "1" || root.daemonAvailable
  property bool daemonAvailable: false
  property int misses: 0

  function guarded(cmd) {
    return root.guardAvailable ? ["sharkshelld", "spawn", "--"].concat(cmd) : cmd
  }

  signal message(var data)

  Process {
    id: probe
    running: true
    command: ["sh", "-c", "command -v sharkshelld >/dev/null 2>&1"]
    onExited: exitCode => root.daemonAvailable = exitCode === 0
  }

  Process {
    id: daemonProc
    running: root.daemonAvailable && !root.managed
    command: ["sh", "-c", "pgrep -x sharkshelld >/dev/null 2>&1 || exec sharkshelld"]
  }

  Socket {
    id: socket
    path: root.socketPath
    connected: false
    parser: SplitParser {
      onRead: line => {
        if (!line || line.length < 2)
          return
        try {
          root.message(JSON.parse(line))
        } catch (e) {
        }
      }
    }
  }

  Timer {
    interval: 300
    repeat: false
    running: root.daemonAvailable
    onTriggered: socket.connected = true
  }

  Connections {
    target: socket
    function onConnectedChanged() {
      if (socket.connected)
        root.misses = 0
    }
  }

  Process {
    id: reviveProc
    running: false
    command: ["systemctl", "--user", "restart", "sharkshelld"]
  }

  Timer {
    interval: 1000
    repeat: true
    running: root.daemonAvailable && !socket.connected
    onTriggered: {
      if (root.managed) {
        root.misses++
        if (root.misses >= 5 && (root.misses - 5) % 30 === 0 && !reviveProc.running)
          reviveProc.running = true
      } else if (!daemonProc.running) {
        daemonProc.running = true
      }
      socket.connected = true
    }
  }
}
