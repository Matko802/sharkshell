import QtQuick
import QtQuick.Shapes
import qs.utils

Item {
  id: root

  property string name: ""
  property color color: M3.surfaceOn
  property int size: 16

  implicitWidth: size
  implicitHeight: size

  property string glyph: Material.resolve(root.name)
  property string glyphPath: Material.path(root.name)
  onNameChanged: {
    root.glyph = Material.resolve(root.name)
    root.glyphPath = Material.path(root.name)
  }
  readonly property bool useMaterialOutlined: Material.isOutlined(root.name)

  TextMetrics {
    id: glyphMetrics
    font: glyphText.font
    text: glyphText.text
  }

  Text {
    id: glyphText

    visible: root.glyphPath === ""
    width: glyphMetrics.advanceWidth
    height: root.height

    text: root.glyph
    color: root.color
    font.family: root.useMaterialOutlined ? Theme.outlinedFontFamily : Theme.materialFontFamily
    font.pixelSize: root.size
    font.hintingPreference: Font.PreferNoHinting
    renderType: Text.NativeRendering
    horizontalAlignment: Text.AlignLeft
    verticalAlignment: Text.AlignVCenter

    x: (root.width - glyphMetrics.tightBoundingRect.width) / 2 - glyphMetrics.tightBoundingRect.x
  }

  Shape {
    visible: root.glyphPath !== ""
    anchors.centerIn: parent
    width: 24
    height: 24
    scale: root.size / 24
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
      fillColor: root.color
      strokeColor: "transparent"
      strokeWidth: 0
      PathSvg {
        path: root.glyphPath
      }
    }
  }
}
