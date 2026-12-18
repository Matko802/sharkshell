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
  readonly property bool guardAvailable: Quickshell.env("SHARKSHELL_DAEMON") === "1" || root.daemonAvailable
  property bool daemonAvailable: false
  property var pending: []

  function guarded(cmd) {
    return root.guardAvailable ? ["sharkshelld", "spawn", "--"].concat(cmd) : cmd
  }

  function send(data) {
    const line = JSON.stringify(data) + "\n"
    if (!socket.connected) {
      const q = root.pending.slice()
      q.push(line)
      if (q.length > 128)
        q.shift()
      root.pending = q
      return
    }
    socket.write(line)
    socket.flush()
  }

  function flushPending() {
    if (!socket.connected || root.pending.length === 0)
      return
    const q = root.pending
    root.pending = []
    for (let i = 0; i < q.length; i++)
      socket.write(q[i])
    socket.flush()
  }

  signal message(var data)

  Process {
    id: probe
    running: true
    command: ["sh", "-c", "command -v sharkshelld >/dev/null 2>&1"]
    onExited: exitCode => root.daemonAvailable = exitCode === 0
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
    onConnectionStateChanged: {
      if (socket.connected)
        root.flushPending()
    }
  }

  Timer {
    interval: 300
    repeat: false
    running: root.daemonAvailable
    onTriggered: socket.connected = true
  }

  Timer {
    interval: 1000
    repeat: true
    running: root.daemonAvailable && !socket.connected
    onTriggered: socket.connected = true
  }
}
