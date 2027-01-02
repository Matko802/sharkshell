pragma Singleton
import QtQuick
import Quickshell

Singleton {
  id: root

  readonly property var codepoints: ({
    "arrow-up": 0xE5D8,
    "camera-photo": 0xE3B0,
    "content-copy": 0xE14D,
    "eye": 0xE8F4,
    "eye-off": 0xE8F5,
    "folder": 0xE2C7,
    "folder-open": 0xE2C8,
    "file": 0xE873,
    "file-image": 0xE3F4,
    "file-video": 0xE02C,
    "file-audio": 0xEB82,
    "file-archive": 0xE149,
    "go-next": 0xE5C8,
    "home": 0xE88A,
    "chevron-left": 0xE5CB,
    "chevron-right": 0xE5CC,
    "lock": 0xE897,
    "layers": 0xE53B,
    "settings": 0xE8B8,
    "preferences-system": 0xE8B8,
    "preferences-desktop-theme": 0xE40A,
    "player-skip-back": 0xE045,
    "player-skip-forward": 0xE044,
    "refresh": 0xE5D5,
    "search": 0xE8B6,
    "wallpaper": 0xE1BC,
    "cpu": 0xE322,
    "database": 0xE1DB,
    "device-desktop": 0xE30A,
    "user-circle": 0xE853,
    "pan-up": 0xE5CE,
    "pan-down": 0xE5CF,
    "drag-indicator": 0xE945,
    "expand_more": 0xE5CF,
    "plus": 0xE145,
    "remove": 0xE15B,
    "zoom_out_map": 0xE56B,
    "select-all": 0xE162,
    "terminal": 0xEB8E,
    "check": 0xE5CA,
    "coffee": 0xEFEF,
    "coffee-off": 0xEFEF,
    "notifications": 0xE7F4,
    "notifications-disabled": 0xE7F6,
    "player-play": 0xE037,
    "player-pause": 0xE034,
    "audio-volume-muted": 0xE04F,
    "audio-volume-low": 0xE04E,
    "audio-volume-medium": 0xE04D,
    "audio-volume-high": 0xE050,
    "mic": 0xE029,
    "music": 0xE063,
    "music-note": 0xE405,
    "mic-muted": 0xE02B,
    "wifi-none": 0xE4CA,
    "wifi-weak": 0xE4CA,
    "wifi-ok": 0xE4D9,
    "wifi-good": 0xE63E,
    "wifi-excellent": 0xE63E,
    "wifi-off": 0xE648,
    "wifi-lock": 0xE899,
    "bluetooth": 0xE1A7,
    "bluetooth-off": 0xE1A9,
    "cast": 0xE307,
    "do-not-disturb-on": 0xE644,
    "airplane": 0xE195,
    "screen-rotation": 0xE1C1,
    "add-box": 0xE146,
    "alarm": 0xE855,
    "my-location": 0xE55C,
    "new-releases": 0xE031,
    "edit": 0xE3C9,
    "expand-more": 0xE5CF,
    "more-vert": 0xE5D4,
    "network-wired": 0xE8BE,
    "trash": 0xE872,
    "clear_all": 0xE0B8,
    "brand-speedtest": 0xE9E4,
    "bat-0": 0xEBDC,
    "bat-0-chg": 0xE1A3,
    "bat-10": 0xEBD9,
    "bat-10-chg": 0xE1A3,
    "bat-20": 0xEBE0,
    "bat-20-chg": 0xE1A3,
    "bat-30": 0xEBDD,
    "bat-30-chg": 0xE1A3,
    "bat-40": 0xEBE2,
    "bat-40-chg": 0xE1A3,
    "bat-50": 0xEBD4,
    "bat-50-chg": 0xE1A3,
    "bat-60": 0xEBD2,
    "bat-60-chg": 0xE1A3,
    "bat-70": 0xEBD2,
    "bat-70-chg": 0xE1A3,
    "bat-80": 0xEBD2,
    "bat-80-chg": 0xE1A3,
    "bat-90": 0xEBD2,
    "bat-90-chg": 0xE1A3,
    "bat-100": 0xE1A4,
    "bat-100-chg": 0xE1A3,
    "bat-charged": 0xE1A3,
    "bat-caution": 0xE19C,
    "battery-caution": 0xE19C,
    "error": 0xE000,
    "logout": 0xE9BA,
    "opacity": 0xE91C,
    "rounded-corner": 0xE920,
    "reboot": 0xF053,
    "equalizer": 0xE01D,
    "waves": 0xE176,
    "tune": 0xE429,
    "shutdown": 0xE8AC,
    "suspend": 0xEF44,
    "hibernate": 0xF03D,
    "pin": 0xF045,
    "push_pin": 0xF10D,
    "push-pin": 0xF10D,
    "keep": 0xF10D,
    "pin-drop": 0xE55E,
    "brightness": 0xE812,
    "brightness-high": 0xE1AC,
    "brightness-low": 0xE1C6,
    "info": 0xE88E,
    "close": 0xE5CD,
    "check": 0xE5CA,
    "dark-mode": 0xE51C,
    "light-mode": 0xE518,
    "bar-chart": 0xE26B,
    "graphic-eq": 0xE1B8,
    "keyboard": 0xE312,
    "link-off": 0xE16F,
  })

  readonly property var outlined: ({
    "coffee-off": true,
    "new-releases": true
  })

  readonly property var symbolPaths: ({
    "remove": "M6 13q-0.425 0 -0.713 -0.287T5 12q0 -0.425 0.287 -0.713T6 11h12q0.425 0 0.713 0.287T19 12q0 0.425 -0.287 0.713T18 13H6Z",
    "collapse_content": "M9 15H6q-0.425 0 -0.713 -0.287T5 14q0 -0.425 0.287 -0.713T6 13h4q0.425 0 0.713 0.287T11 14v4q0 0.425 -0.287 0.713T10 19q-0.425 0 -0.713 -0.287T9 18v-3Zm6 -6h3q0.425 0 0.713 0.287T19 10q0 0.425 -0.287 0.713T18 11H14q-0.425 0 -0.713 -0.287T13 10v-4q0 -0.425 0.287 -0.713T14 5q0.425 0 0.713 0.287T15 6v3Z",
    "expand_content": "M7 17h3q0.425 0 0.713 0.287T11 18q0 0.425 -0.287 0.713T10 19H6q-0.425 0 -0.713 -0.287T5 18v-4q0 -0.425 0.287 -0.713T6 13q0.425 0 0.713 0.287T7 14v3Zm10 -10H14q-0.425 0 -0.713 -0.287T13 6q0 -0.425 0.287 -0.713T14 5h4q0.425 0 0.713 0.287T19 6v4q0 0.425 -0.287 0.713T18 11q-0.425 0 -0.713 -0.287T17 10v-3Z"
  })

  function resolve(name) {
    const cp = root.codepoints[String(name)]
    if (cp)
      return String.fromCodePoint(cp)
    return ""
  }

  function path(name) {
    return root.symbolPaths[String(name)] || ""
  }

  function isOutlined(name) {
    return !!root.outlined[String(name)]
  }
}
