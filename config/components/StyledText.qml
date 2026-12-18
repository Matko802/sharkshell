import QtQuick

Text {
  id: root

  property bool animate: false

  renderType: Text.NativeRendering
  textFormat: Text.PlainText
  color: M3.surfaceOn
  font: M3.fontBodySmall

  Behavior on color {
    CAnim {}
  }

  Behavior on text {
    enabled: root.animate

    SequentialAnimation {
      Anim {
        target: root
        property: "opacity"
        to: 0
        type: Anim.FastEffects
      }
      PropertyAction {}
      Anim {
        target: root
        property: "opacity"
        to: 1
        type: Anim.DefaultEffects
      }
    }
  }
}
