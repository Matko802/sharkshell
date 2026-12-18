import QtQuick
import QtQuick.Window
import Quickshell
import Quickshell.Wayland
import QtQml.Models
import QtQuick.Layouts
import Quickshell.Widgets
import qs.components
import qs.services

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
    var y = Theme.barHeight + Theme.spacingL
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
      required property string time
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
      property int cardY: Theme.barHeight + Theme.spacingL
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
        item: TransparencyState.transparent && toastWin.blurReady ? card : null
        radius: card ? card.radius : 0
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
        time: toastWin.time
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

      Timer {
        id: dismissTimer
        interval: toastWin.lifetime
        repeat: false
        running: true
        onTriggered: toastWin.dismissCard()
      }
    }
  }

  component ActionButton: Rectangle {
    id: btn

    property var actionData: null

    signal triggered(string actionId)

    visible: !!actionData
    implicitWidth: Math.min(150, actMetrics.advanceWidth + 20)
    implicitHeight: 22
    radius: M3.shapeFull
    color: actMa.containsMouse ? M3.secondary : M3.secondaryContainer
    Behavior on color { CAnim {} }

    TextMetrics {
      id: actMetrics
      font.family: Theme.fontFamily
      font.pixelSize: 9
      text: btn.actionData ? btn.actionData.text : ""
    }

    Text {
      anchors.centerIn: parent
      width: Math.min(130, actMetrics.advanceWidth)
      text: btn.actionData ? btn.actionData.text : ""
      color: M3.secondaryContainerOn
      font.family: Theme.fontFamily
      font.pixelSize: 9
      elide: Text.ElideRight
    }

    MouseArea {
      id: actMa
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onClicked: if (btn.actionData) btn.triggered(btn.actionData.id)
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
    property string time: ""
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

    readonly property bool imageFile: {
      const im = root.image ? String(root.image) : ""
      return im !== "" && (im.startsWith("/") || im.startsWith("file://") || im.startsWith("image://"))
    }

    readonly property var visibleActions: {
      const a = root.actions
      if (!a)
        return []
      const n = a.count !== undefined ? a.count : (a.length || 0)
      const out = []
      for (let i = 0; i < Math.min(n, 3); i++) {
        const v = a.get ? a.get(i) : a[i]
        if (v)
          out.push(v)
      }
      return out
    }

    color: root.urgency === 2 ? M3.secondaryContainer : M3.overlay(M3.surfaceContainer, Theme.surfaceAlpha)
    radius: M3.shapeLarge
    implicitWidth: 340
    implicitHeight: content.implicitHeight + 20

    property bool entered: false
    property bool dismissing: false
    property bool expanded: false
    property bool dragging: false
    property real dragOff: 0

    Timer { id: enterTimer; interval: 16; running: true; repeat: false; onTriggered: root.entered = true }

    readonly property bool slidingOut: !entered || dismissing
    x: (slidingOut ? 360 : 0) + dragOff
    Behavior on x {
      enabled: !root.dragging
      NumberAnimation { duration: root.slidingOut ? 150 : 220; easing.type: root.slidingOut ? Easing.InCubic : Easing.OutCubic }
    }

    readonly property real dragFade: 1 - Math.min(0.8, Math.abs(root.dragOff) / root.width)
    opacity: TransparencyState.transparent ? 1 : (root.dismissing ? 0 : (root.entered ? root.dragFade : 0))
    Behavior on opacity {
      enabled: !TransparencyState.transparent
      NumberAnimation { duration: 130; easing.type: Easing.OutCubic }
    }

    onDismissingChanged: if (root.dismissing) dismissTimer.start()
    Timer { id: dismissTimer; interval: 200; repeat: false; onTriggered: root.dismissed() }

    function dismiss() { root.dragging = false; root.dragOff = 0; root.dismissing = true }
    readonly property bool hovered: ma.containsMouse

    property real pressX: 0
    property real pressY: 0
    property bool moved: false
    property bool verticalDrag: false

    MouseArea {
      id: ma
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
      onPressed: mouse => {
        root.pressX = mouse.x
        root.pressY = mouse.y
        root.moved = false
        root.verticalDrag = false
        root.dragging = true
        root.dragOff = 0
        if (mouse.button === Qt.MiddleButton) root.closeRequested()
      }
      onPositionChanged: mouse => {
        if (!pressed)
          return
        const dx = mouse.x - root.pressX
        const dy = mouse.y - root.pressY
        if (!root.moved && Math.abs(dy) > Math.abs(dx) && Math.abs(dy) > 8) {
          root.moved = true
          root.verticalDrag = true
        } else if (!root.moved && Math.abs(dx) > 8) {
          root.moved = true
          root.verticalDrag = false
        }
        if (!root.moved)
          return
        if (root.verticalDrag)
          root.expanded = dy > 0
        else
          root.dragOff = Math.max(-root.width, Math.min(root.width, dx))
      }
      onReleased: {
        root.dragging = false
        if (Math.abs(root.dragOff) > root.width * 0.3)
          root.closeRequested()
        else
          root.dragOff = 0
      }
      onCanceled: {
        root.dragging = false
        root.dragOff = 0
        root.moved = false
      }
      onClicked: mouse => {
        if (root.moved)
          return
        if (mouse.button === Qt.RightButton) root.closeRequested()
        else if (mouse.button === Qt.LeftButton) root.cardClicked()
      }
    }

    ColumnLayout {
      id: content
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.top: parent.top
      anchors.margins: 10
      spacing: 6

      RowLayout {
        Layout.fillWidth: true
        spacing: 10

        Rectangle {
          Layout.preferredWidth: 34
          Layout.preferredHeight: 34
          Layout.alignment: Qt.AlignTop
          radius: M3.shapeFull
          clip: true
          color: root.urgency === 2 ? M3.error : M3.secondaryContainer

          IconImage {
            anchors.fill: parent
            anchors.margins: 7
            visible: !root.imageFile
            source: root.iconSource
            implicitSize: 20
          }

          Image {
            anchors.fill: parent
            visible: root.imageFile
            source: root.image ? String(root.image) : ""
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            sourceSize.width: 68
            sourceSize.height: 68
          }
        }

        ColumnLayout {
          Layout.fillWidth: true
          spacing: 2

          RowLayout {
            Layout.fillWidth: true
            spacing: 4
            visible: root.expanded
            Text {
              Layout.fillWidth: true
              text: root.app
              color: M3.surfaceVariantOn
              font.family: Theme.fontFamily
              font.pixelSize: 10
              font.letterSpacing: 0.5
              elide: Text.ElideRight
            }
            Text {
              visible: root.time !== ""
              text: root.time
              color: M3.surfaceVariantOn
              font.family: Theme.fontFamily
              font.pixelSize: 9
            }
          }

          RowLayout {
            Layout.fillWidth: true
            spacing: 4
            Item {
              Layout.fillWidth: true
              Layout.preferredHeight: summaryText.implicitHeight
              Behavior on Layout.preferredHeight { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }

              Text {
                id: summaryText
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                text: root.summary
                color: M3.surfaceOn
                font.family: Theme.fontFamily
                font.pixelSize: 12
                font.weight: Font.DemiBold
                wrapMode: root.expanded ? Text.WordWrap : Text.NoWrap
                maximumLineCount: root.expanded ? 3 : 1
                elide: root.expanded ? Text.ElideNone : Text.ElideRight
              }
            }
            Text {
              Layout.alignment: Qt.AlignTop
              visible: !root.expanded && root.time !== ""
              text: root.time
              color: M3.surfaceVariantOn
              font.family: Theme.fontFamily
              font.pixelSize: 9
            }
          }

          Item {
            Layout.fillWidth: true
            Layout.preferredHeight: root.body !== "" ? bodyText.implicitHeight : 0
            visible: root.body !== ""
            clip: true
            Behavior on Layout.preferredHeight { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }

            Text {
              id: bodyText
              width: parent.width
              text: root.body
              color: M3.surfaceVariantOn
              font.family: Theme.fontFamily
              font.pixelSize: 10
              wrapMode: root.expanded ? Text.WordWrap : Text.NoWrap
              maximumLineCount: root.expanded ? 6 : 1
              elide: root.expanded ? Text.ElideNone : Text.ElideRight
            }
          }
        }

        IconBtn {
          Layout.alignment: Qt.AlignTop
          implicitWidth: 22
          implicitHeight: 22
          icon: "expand_more"
          iconSize: 15
          rotation: root.expanded ? 180 : 0
          onClicked: root.expanded = !root.expanded

          Behavior on rotation { Anim { type: Anim.FastEffects } }
        }
      }

      Item {
        id: actionBar
        Layout.fillWidth: true
        Layout.preferredHeight: root.expanded ? 22 : 0
        visible: root.expanded || Layout.preferredHeight > 0.5
        clip: true
        opacity: root.expanded ? 1 : 0
        Behavior on Layout.preferredHeight { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } }
        Behavior on opacity { NumberAnimation { duration: 140; easing.type: Easing.OutCubic } }

        RowLayout {
          id: actionRow
          anchors.left: parent.left
          anchors.right: parent.right
          anchors.top: parent.top
          spacing: 6

          IconBtn {
            implicitWidth: 22
            implicitHeight: 22
            icon: "close"
            iconSize: 13
            onClicked: root.closeRequested()
          }

          ActionButton {
            actionData: root.visibleActions.length > 0 ? root.visibleActions[0] : null
            onTriggered: actionId => root.actionClicked(actionId)
          }

          ActionButton {
            actionData: root.visibleActions.length > 1 ? root.visibleActions[1] : null
            onTriggered: actionId => root.actionClicked(actionId)
          }

          ActionButton {
            actionData: root.visibleActions.length > 2 ? root.visibleActions[2] : null
            onTriggered: actionId => root.actionClicked(actionId)
          }

          Item { Layout.fillWidth: true }

          IconBtn {
            implicitWidth: 22
            implicitHeight: 22
            icon: copyTimer.running ? "check" : "content-copy"
            iconSize: 14
            onClicked: {
              Quickshell.clipboardText = root.body !== "" ? root.body : root.summary
              copyTimer.restart()
            }
          }
        }
      }
    }

    Timer { id: copyTimer; interval: 3000; repeat: false }
  }
}
