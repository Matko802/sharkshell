import QtQuick
import qs.utils

Item {
  id: root

  property string name: ""
  property color color: M3.surfaceOn
  property int size: 16

  implicitWidth: size
  implicitHeight: size

  property string glyph: Material.resolve(root.name)
  onNameChanged: root.glyph = Material.resolve(root.name)
  readonly property bool useMaterialOutlined: Material.isOutlined(root.name)

  TextMetrics {
    id: glyphMetrics
    font: glyphText.font
    text: glyphText.text
  }

  Text {
    id: glyphText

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
}
