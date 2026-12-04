pragma Singleton
import QtQuick
import Quickshell

Singleton {
  readonly property bool open: NiriState.overviewOpen
}
