import QtQuick
import QtQuick.Window
import Quickshell
import Quickshell.Wayland
import QtQml.Models
import QtQuick.Layouts
import Quickshell.Widgets

Scope {
  id: toastScope

  property var popupWindows: []

  function syncWindows() {
    var a = []
    for (var i = 0; i < inst.count; i++) {
      var o = inst.objectAt(i)
      if (o) a.push(o)
    }
    toastScope.popupWindows = a
    toastScope.scheduleReposition()
  }

  function scheduleReposition() {
    repositionTimer.restart()
  }

  Timer {
    id: repositionTimer
    interval: 32
    repeat: false
    onTriggered: toastScope.repositionAll()
  }

  function repositionAll() {
    var y = 38
    for (var i = 0; i < toastScope.popupWindows.length; i++) {
      var w = toastScope.popupWindows[i]
      if (!w || !w.setStackPosition) continue
      w.setStackPosition(y)
      var h = w.cardHeight || 0
      y += (h > 0 ? h : 80) + 8
    }
  }

  function dismissAllPopups() {
    for (var i = 0; i < inst.count; i++) {
      var o = inst.objectAt(i)
      if (o && o.dismissCard) o.dismissCard()
    }
  }

  Connections {
    target: ControlState
    function onOpenChanged() {
      if (ControlState.open) NotificationServer.hideAllPopups()
    }
  }
  Connections {
    target: ClockState
    function onOpenChanged() {
      if (ClockState.open) NotificationServer.hideAllPopups()
    }
  }
  Connections {
    target: SettingsState
    function onOpenChanged() {
      if (SettingsState.open) NotificationServer.hideAllPopups()
    }
  }

  Instantiator {
    id: inst
    model: NotificationServer.popupModel
    onObjectAdded: (index, obj) => toastScope.syncWindows()
    onObjectRemoved: (index, obj) => toastScope.syncWindows()

    delegate: PanelWindow {
      id: toastWin
      required property int notifId
      required property string app
      required property string appIcon
      required property string summary
      required property string body
      required property int urgency
      required property string image
      required property string desktopEntry
      required property string appName
      required property var actions
      required property double expireTimeout
      required property bool leaving
      onLeavingChanged: { if (leaving) toastWin.dismissCard() }

      anchors.top: true
      anchors.right: true
      anchors.bottom: true
      margins.top: 0
      margins.right: 8
      margins.bottom: 0
      property int cardY: 38
      property int lastCardY: 0
      property real yOff: 0
      onCardYChanged: {
        if (lastCardY > 0 && cardY !== lastCardY) {
          yOff = yOff + (lastCardY - cardY)
          yGlide.restart()
        }
        lastCardY = cardY
      }
      function setStackPosition(y) { toastWin.cardY = y }
      NumberAnimation { id: yGlide; target: toastWin; property: "yOff"; to: 0; duration: 200; easing.type: Easing.OutCubic }
      implicitWidth: card.implicitWidth
      implicitHeight: card.implicitHeight
      color: "transparent"
      WlrLayershell.namespace: "quickshell-modal"
      BackgroundEffect.blurRegion: Region {
        item: TransparencyState.transparent && toastWin.blurReady ? toastBlur : null
        radius: toastBlur ? toastBlur.radius : 0
      }
      WlrLayershell.layer: WlrLayer.Overlay
      WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
      exclusionMode: ExclusionMode.Ignore

      visible: NotificationServer.popupModel.count > 0 && !ControlState.open && !ClockState.open && !SettingsState.open

      mask: Region { item: card }

      readonly property bool blurReady: card.entered
      readonly property int cardHeight: card.implicitHeight
      onCardHeightChanged: toastScope.scheduleReposition()

      property double lifetime: 5000
      property double deadline: 0
      property bool paused: false
      property double pauseTime: 0

      Component.onCompleted: {
        toastWin.lifetime = toastWin.expireTimeout > 0 ? toastWin.expireTimeout : (toastWin.urgency === 2 ? 10000 : 5000)
        dismissTimer.interval = toastWin.lifetime
        toastWin.deadline = Date.now() + toastWin.lifetime
        toastWin.lastCardY = toastWin.cardY
      }
      function pause() {
        if (!toastWin.paused) {
          toastWin.paused = true
          toastWin.pauseTime = Date.now()
          dismissTimer.stop()
        }
      }
      function resume() {
        if (toastWin.paused) {
          toastWin.paused = false
          toastWin.deadline += Date.now() - toastWin.pauseTime
          dismissTimer.interval = Math.max(200, toastWin.deadline - Date.now())
          dismissTimer.restart()
        }
      }
      function dismissCard() { if (!card.dismissing) card.dismiss() }

      NotificationPopup {
        id: card
        y: toastWin.cardY + toastWin.yOff
        width: parent.width
        height: implicitHeight
        notifId: toastWin.notifId
        app: toastWin.app
        appIcon: toastWin.appIcon
        summary: toastWin.summary
        body: toastWin.body
        urgency: toastWin.urgency
        image: toastWin.image
        desktopEntry: toastWin.desktopEntry
        appName: toastWin.appName
        actions: toastWin.actions
        onHoveredChanged: {
          if (card.hovered) toastWin.pause()
          else toastWin.resume()
        }
        onDismissed: NotificationServer.removePopup(toastWin.notifId)
        onCloseRequested: toastWin.dismissCard()
        onActionClicked: actId => NotificationServer.invokeAction(toastWin.notifId, actId)
        onCardClicked: NotificationServer.focusPopup(toastWin.notifId)
      }

      Rectangle {
        id: toastBlur
        x: card.x + 1
        y: card.y + 1
        width: Math.max(0, card.width - 2)
        height: Math.max(0, card.height - 2)
        radius: Math.max(0, card.radius - 1)
        color: "transparent"
      }

      Timer {
        id: dismissTimer
        interval: toastWin.lifetime
        repeat: false
        running: true
        onTriggered: toastWin.dismissCard()
      }
    }
  }

  component NotificationPopup: Rectangle {
    id: root
    property int notifId: -1
    property string app: ""
    property string appIcon: ""
    property string summary: ""
    property string body: ""
    property int urgency: 1
    property string image: ""
    property string desktopEntry: ""
    property string appName: ""
    property string fontFamily: Theme.fontFamily
    property var actions: []

    signal closeRequested()
    signal cardClicked()
    signal actionClicked(string actId)
    signal dismissed()

    readonly property string iconSource: {
      const ic = root.appIcon || ""
      if (ic !== "") return Quickshell.iconPath(ic, "dialog-information")
      const de = root.desktopEntry || ""
      if (de !== "") {
        const e = DesktopEntries.heuristicLookup(de)
        if (e && e.icon) return Quickshell.iconPath(e.icon, "dialog-information")
        return Quickshell.iconPath(de, "dialog-information")
      }
      return Quickshell.iconPath("dialog-information", "dialog-information")
    }

    color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
    radius: M3.shapeLarge
    border.color: root.urgency === 2 ? M3.error : M3.borderInactive
    border.width: (root.urgency === 2 ? 2 : 1) / (Window.window ? Window.window.devicePixelRatio : 1)
    implicitWidth: 340
    implicitHeight: col.implicitHeight + Theme.paddingS * 2 + 4

    property bool entered: false
    property bool dismissing: false
    property real dragOff: 0

    Timer { id: enterTimer; interval: 16; running: true; repeat: false; onTriggered: root.entered = true }

    readonly property bool slidingOut: !entered || dismissing
    x: (slidingOut ? 360 : 0) + dragOff
    Behavior on x { NumberAnimation { duration: root.slidingOut ? 150 : 220; easing.type: root.slidingOut ? Easing.InCubic : Easing.OutCubic } }

    readonly property real dragFade: 1 - Math.min(0.8, Math.abs(root.dragOff) / root.width)
    opacity: TransparencyState.transparent ? 1 : (root.dismissing ? 0 : (root.entered ? root.dragFade : 0))
    Behavior on opacity {
      enabled: !TransparencyState.transparent
      NumberAnimation { duration: 130; easing.type: Easing.OutCubic }
    }

    onDismissingChanged: if (root.dismissing) dismissTimer.start()
    Timer { id: dismissTimer; interval: 200; repeat: false; onTriggered: root.dismissed() }

    function dismiss() { root.dragOff = 0; root.dismissing = true }
    readonly property bool hovered: ma.containsMouse

    property real pressX: 0
    MouseArea {
      id: ma
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      acceptedButtons: Qt.LeftButton | Qt.RightButton
      onPressed: mouse => { root.pressX = mouse.x; root.dragOff = 0 }
      onPositionChanged: mouse => {
        if (pressed) {
          const dx = mouse.x - root.pressX
          root.dragOff = Math.max(-width, Math.min(width, dx))
        }
      }
      onReleased: {
        if (Math.abs(root.dragOff) > width * 0.3) root.closeRequested()
        else root.dragOff = 0
      }
      onClicked: mouse => {
        if (closeMa.containsMouse) return
        if (Math.abs(root.dragOff) > 10) return
        if (mouse.button === Qt.RightButton) root.closeRequested()
        else root.cardClicked()
      }
    }

    Rectangle {
      id: urgentBar
      anchors.left: parent.left
      anchors.leftMargin: root.urgency === 2 ? 0 : root.border.width
      anchors.top: parent.top
      anchors.bottom: parent.bottom
      width: root.urgency === 2 ? 3 : 0
      color: M3.error
      visible: root.urgency === 2
    }

    Column {
      id: col
      spacing: 6
      anchors {
        left: parent.left
        right: parent.right
        top: parent.top
        leftMargin: 10
        rightMargin: 10
        topMargin: Theme.paddingS + 2
      }

      RowLayout {
        width: parent.width
        spacing: 10

        Item {
          id: iconBox
          Layout.preferredWidth: 34
          Layout.preferredHeight: 34
          Layout.alignment: Qt.AlignTop
          visible: {
            const im = root.image ? String(root.image) : ""
            return im !== "" || root.appIcon !== "" || root.desktopEntry !== ""
          }

          IconImage {
            id: iconImg
            anchors.fill: parent
            anchors.margins: 5
            visible: {
              const im = root.image ? String(root.image) : ""
              return !(im !== "" && (im.startsWith("/") || im.startsWith("file://") || im.startsWith("image://")))
            }
            source: root.iconSource
            implicitSize: 24
            onStatusChanged: if (status === Image.Error) console.log("[toast] icon failed:", root.iconSource, "appIcon:", root.appIcon, "entry:", root.desktopEntry)
          }

          Image {
            anchors.fill: parent
            anchors.margins: 5
            visible: {
              const im = root.image ? String(root.image) : ""
              return im !== "" && (im.startsWith("/") || im.startsWith("file://") || im.startsWith("image://"))
            }
            source: root.image ? String(root.image) : ""
            fillMode: Image.PreserveAspectFit
            smooth: true
          }
        }

        ColumnLayout {
          Layout.fillWidth: true
          spacing: 3

          RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Text {
              Layout.fillWidth: true
              text: root.app.toUpperCase()
              color: M3.surfaceVariantOn
              font.pixelSize: 9
              font.letterSpacing: 1.5
              elide: Text.ElideRight
            }
            Text {
              visible: root.urgency === 2
              text: "!"
              color: M3.error
              font.pixelSize: 10
              font.bold: true
            }
            Rectangle {
              implicitWidth: 20
              implicitHeight: 20
              radius: M3.shapeFull
              color: closeMa.containsMouse || closeMa.pressed ? M3.overlay(M3.surfaceOn, 0.12) : "transparent"
              Text {
                anchors.centerIn: parent
                text: "✕"
                color: M3.surfaceOn
                font.pixelSize: 10
              }
              MouseArea {
                id: closeMa
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.closeRequested()
              }
            }
          }

          Text {
            Layout.fillWidth: true
            text: root.summary
            color: M3.surfaceOn
            font.pixelSize: 12
            font.bold: true
            wrapMode: Text.WordWrap
            visible: root.summary.length > 0
          }

          Text {
            Layout.fillWidth: true
            text: root.body
            color: M3.surfaceVariantOn
            font.pixelSize: 10
            wrapMode: Text.WordWrap
            maximumLineCount: 5
            elide: Text.ElideRight
            visible: root.body.length > 0
          }
        }
      }

      Row {
        id: actionRow
        spacing: 6
        visible: root.actions.length > 0

        Repeater {
          model: root.actions.slice(0, 3)

          delegate: Rectangle {
            required property var modelData
            implicitWidth: Math.min(150, actMetrics.implicitWidth + 20)
            implicitHeight: 22
            radius: M3.shapeFull
            color: actMa.containsMouse ? M3.secondary : M3.secondaryContainer

            TextMetrics {
              id: actMetrics
              font.pixelSize: 9
              text: modelData.text
            }

            Text {
              id: actText
              anchors.centerIn: parent
              width: Math.min(130, actMetrics.implicitWidth)
              text: modelData.text
              color: actMa.containsMouse ? M3.secondaryOn : M3.secondaryContainerOn
              font.pixelSize: 9
              elide: Text.ElideRight
            }
            MouseArea {
              id: actMa
              width: parent.width
              height: parent.height
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onClicked: root.actionClicked(modelData.id)
            }
          }
        }
      }
    }
  }
}
