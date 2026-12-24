import QtQuick
import Quickshell
import Quickshell.Services.SystemTray
import QtQuick.Layouts
import QtQuick.Window
import Quickshell.Wayland
import qs.components
import qs.services
import qs.utils

Row {
  id: trayRoot
  spacing: Theme.spacingS

  property var menuOwner: null

  Repeater {
    model: SystemTray.items

    delegate: Item {
      id: trayItem
      required property var modelData
      property bool wantMenu: false
      width: 18
      height: 18

      function toggleTrayMenu() {
        if (trayItem.wantMenu && trayRoot.menuOwner === trayItem.modelData) {
          trayItem.wantMenu = false
          trayRoot.menuOwner = null
        } else {
          trayItem.wantMenu = true
          trayRoot.menuOwner = trayItem.modelData
        }
      }

      Image {
        anchors.centerIn: parent
        source: trayItem.modelData.icon
        width: 16
        height: 16
        sourceSize.width: 16
        sourceSize.height: 16
        fillMode: Image.PreserveAspectFit
      }

      MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
        onClicked: mouse => {
          if (mouse.button === Qt.RightButton || (mouse.button === Qt.LeftButton && trayItem.modelData.onlyMenu)) {
            if (!trayItem.modelData.hasMenu)
              return
            trayItem.toggleTrayMenu()
          } else if (mouse.button === Qt.MiddleButton) {
            trayItem.modelData.secondaryActivate()
          } else {
            trayItem.modelData.activate()
          }
        }
        onWheel: wheel => trayItem.modelData.scroll(wheel.angleDelta.y > 0 ? 1 : -1, false)
      }

      Loader {
        id: trayMenuLoader
        active: trayItem.wantMenu && trayRoot.menuOwner === trayItem.modelData
        onLoaded: if (item && item.open) item.focusMenu()
        sourceComponent: Component {
          TrayMenu {
            trayData: trayItem.modelData
            anchorItem: trayItem
            anchorWindow: trayItem.QsWindow.window
            open: trayItem.wantMenu && trayRoot.menuOwner === trayItem.modelData
            onRequestClose: {
              trayItem.wantMenu = false
              if (trayRoot.menuOwner === trayItem.modelData)
                trayRoot.menuOwner = null
            }
          }
        }
      }
    }
  }

  component TrayMenuRowView: Rectangle {
    id: root

    required property var entry
    property bool showArrow: false

    signal clicked()

    function cleanLabel(t) {
      return String(t ?? "").replace(/_(?=[^_]|$)/g, "")
    }

    readonly property bool checkable: root.entry.buttonType === QsMenuButtonType.CheckBox
      || root.entry.buttonType === QsMenuButtonType.RadioButton
    readonly property bool checked: root.entry.checkState === Qt.Checked

    height: root.entry.isSeparator ? 9 : 28
    radius: M3.shapeSmall
    color: rowMa.containsMouse && !root.entry.isSeparator && root.entry.enabled ? M3.overlay(M3.surfaceOn, 0.08) : "transparent"

    Rectangle {
      visible: root.entry.isSeparator
      anchors.centerIn: parent
      width: parent.width - 16
      height: 1
      color: M3.surfaceVariantOn
      opacity: 0.4
    }

    RowLayout {
      visible: !root.entry.isSeparator
      anchors.fill: parent
      anchors.leftMargin: 10
      anchors.rightMargin: 10
      spacing: 8

      Item {
        Layout.preferredWidth: 16
        Layout.preferredHeight: 16
        Layout.alignment: Qt.AlignVCenter

        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          visible: root.checkable && root.checked
          name: "check"
          size: 14
          color: M3.surfaceOn
        }

        Rectangle {
          anchors.centerIn: parent
          visible: root.checkable && !root.checked
          width: 8
          height: 8
          color: "transparent"
          border.color: M3.outline
          border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
        }

        Image {
          anchors.centerIn: parent
          visible: !root.checkable && root.entry.icon !== ""
          source: root.entry.icon
          width: 16
          height: 16
          sourceSize.width: 16
          sourceSize.height: 16
          fillMode: Image.PreserveAspectFit
          smooth: true
        }
      }

      Text {
        Layout.fillWidth: true
        Layout.alignment: Qt.AlignVCenter
        text: root.cleanLabel(root.entry.text)
        color: !root.entry.enabled ? M3.surfaceVariantOn : M3.surfaceOn
        font.family: Theme.fontFamily
        font.pixelSize: 12
        elide: Text.ElideRight
      }

      Item {
        Layout.preferredWidth: 14
        Layout.preferredHeight: 14
        Layout.alignment: Qt.AlignVCenter
        visible: root.showArrow
        QIcon {
          x: (parent.width - width) / 2
          y: (parent.height - height) / 2
          name: "chevron-right"
          size: 14
          color: M3.surfaceOn
        }
      }
    }

    MouseArea {
      id: rowMa
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: root.entry.enabled && !root.entry.isSeparator ? Qt.PointingHandCursor : Qt.ArrowCursor
      onClicked: {
        if (root.entry.isSeparator || !root.entry.enabled)
          return
        root.clicked()
      }
    }
  }

  component TrayMenuSubRow: Item {
    id: root

    property var entry: ({ isSeparator: false, enabled: false, text: "", icon: "", buttonType: 0, checkState: 0, hasChildren: false })

    signal activate()

    height: view.height

    TrayMenuRowView {
      id: view
      anchors.fill: parent
      anchors.leftMargin: 12
      entry: root.entry
      showArrow: false
      onClicked: {
        root.entry.triggered()
        root.activate()
      }
    }
  }

  component TrayMenuRow: Column {
    id: root

    property var entry: ({ isSeparator: false, enabled: false, text: "", icon: "", buttonType: 0, checkState: 0, hasChildren: false })
    property bool expanded: false

    signal activate()

    spacing: 0

    function setShown(show) {
      try {
        if (root.entry && root.entry.hasChildren)
          root.entry.showChildren = show
      } catch (e) {
      }
    }

    onExpandedChanged: root.setShown(root.expanded)

    TrayMenuRowView {
      width: parent.width
      entry: root.entry
      showArrow: root.entry.hasChildren
      onClicked: {
        if (root.entry.hasChildren) {
          root.expanded = !root.expanded
        } else {
          root.entry.triggered()
          root.activate()
        }
      }
    }

    QsMenuOpener {
      id: subOpener
      menu: root.expanded && root.entry.hasChildren ? root.entry : null
    }

    Repeater {
      model: root.expanded ? subOpener.children : null
      delegate: TrayMenuSubRow {
        width: root.width
        Component.onCompleted: entry = modelData
        onActivate: root.activate()
      }
    }
  }

  component TrayMenu: Item {
    id: root

    required property var trayData
    required property var anchorItem
    required property var anchorWindow
    property bool open: false
    property bool appearReady: false

    signal requestClose()

    readonly property real cardW: Pixel.snap(240, Window.window ? Window.window.devicePixelRatio : 1)

    function scenePos(item) {
      let x = 0
      let y = 0
      let it = item
      while (it) {
        x += it.x
        y += it.y
        it = it.parent
      }
      return Qt.point(x, y)
    }

    readonly property point anchorPos: root.anchorItem ? root.scenePos(root.anchorItem) : Qt.point(0, 0)
    readonly property point iconPos: Qt.point(root.anchorPos.x + (root.anchorItem ? root.anchorItem.width / 2 : 0),
      root.anchorPos.y + (root.anchorItem ? root.anchorItem.height : 0))
    readonly property real cardX: Pixel.snap(Math.max(8, Math.min(root.anchorWindow.width - root.cardW - 8, root.iconPos.x - root.cardW / 2)), Window.window ? Window.window.devicePixelRatio : 1)
    readonly property real cardY: Pixel.snap(Theme.barHeight + 4, Window.window ? Window.window.devicePixelRatio : 1)

    property real showProg: root.open && root.appearReady ? 1 : 0
    Behavior on showProg { NumberAnimation { duration: 150; easing.type: Easing.OutExpo } }

    Component.onCompleted: {
      if (root.open)
        root.setShown(true)
      Qt.callLater(function() { root.appearReady = true })
    }

    function focusMenu() {
      if (menuWindow.visible)
        kbGrab.forceActiveFocus()
    }

    function setShown(show) {
      try {
        if (root.trayData.menu)
          root.trayData.menu.showChildren = show
      } catch (e) {
      }
    }

    QsMenuOpener {
      id: rootOpener
      menu: root.open ? root.trayData.menu : null
    }

    onOpenChanged: root.setShown(root.open)

    PanelWindow {
      id: menuWindow
      screen: root.anchorWindow.screen
      anchors.top: true
      anchors.bottom: true
      anchors.left: true
      anchors.right: true
      exclusionMode: ExclusionMode.Ignore
      color: "transparent"
      WlrLayershell.namespace: "quickshell-modal"
      BackgroundEffect.blurRegion: Region {
        item: TransparencyState.transparent && root.open ? cardBlur : null
        radius: cardBlur.radius
      }
      WlrLayershell.layer: WlrLayer.Overlay
      WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive
      visible: root.open && root.anchorWindow && root.anchorWindow.visible

      Component.onCompleted: if (visible) root.focusMenu()
      onVisibleChanged: {
        if (visible)
          root.focusMenu()
      }

      MouseArea {
        anchors.fill: parent
        onClicked: root.requestClose()
      }

      Item {
        id: kbGrab
        anchors.fill: parent
        focus: true
        Keys.onEscapePressed: {
          root.requestClose()
          event.accepted = true
        }
      }

      Rectangle {
        id: card
        x: root.cardX
        y: root.cardY - 8 * (1 - root.showProg)
        opacity: root.showProg
        width: root.cardW
        height: Pixel.snap(Math.min(380, flick.contentHeight + 16), Window.window ? Window.window.devicePixelRatio : 1)
        color: M3.overlay(M3.surfaceContainerLow, Theme.surfaceAlpha)
        border.color: M3.borderActive
        border.width: Pixel.hairline(Window.window ? Window.window.devicePixelRatio : 1)
        radius: M3.shapeLarge
        clip: true

        Rectangle {
          id: cardBlur
          anchors.fill: parent
          anchors.margins: 1
          color: "transparent"
          radius: Math.max(0, card.radius - 1)
        }

        Flickable {
          id: flick
          anchors.fill: parent
          anchors.margins: 8
          contentWidth: width
          contentHeight: col.implicitHeight
          clip: true
          interactive: contentHeight > height

          Column {
            id: col
            width: flick.width
            spacing: 0

            Repeater {
              model: rootOpener.children
              delegate: TrayMenuRow {
                width: col.width
                Component.onCompleted: entry = modelData
                onActivate: root.requestClose()
              }
            }

            Text {
              visible: rootOpener.children.values.length === 0
              width: col.width
              text: "No actions"
              color: M3.surfaceVariantOn
              font.family: Theme.fontFamily
              font.pixelSize: 12
              horizontalAlignment: Text.AlignHCenter
            }
          }
        }
      }
    }
  }
}
