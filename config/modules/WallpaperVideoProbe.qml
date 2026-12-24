import QtQuick
import QtMultimedia

Video {
  id: probe

  property string fileUrl: ""

  autoPlay: true
  muted: true
  loops: MediaPlayer.Infinite
  visible: false
  width: 0
  height: 0
  source: fileUrl
}
