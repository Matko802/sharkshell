use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub const THEME_VERSION: &str = "4";
pub(crate) const MATERIAL_ICON_THEME: &str = "sharkshell-material";
const MATERIAL_FONT: &[u8] = include_bytes!("../fonts/material-icons.ttf");

const MATERIAL_THEME_ICONS: &[(&str, &str, u32)] = &[
    ("actions", "system-run", 0xE037),
    ("actions", "system-search", 0xE8B6),
    ("actions", "edit-find", 0xE8B6),
    ("actions", "search", 0xE8B6),
    ("actions", "edit-clear", 0xE0B8),
    ("actions", "edit-clear-all", 0xE0B8),
    ("actions", "edit-delete", 0xE872),
    ("actions", "edit-copy", 0xE14D),
    ("actions", "edit-cut", 0xE14E),
    ("actions", "edit-paste", 0xE14F),
    ("actions", "document-save", 0xE161),
    ("actions", "document-save-as", 0xE161),
    ("actions", "document-open", 0xE2C8),
    ("actions", "document-open-recent", 0xE2C8),
    ("actions", "document-new", 0xE89C),
    ("actions", "document-create", 0xE89C),
    ("actions", "document-print", 0xE8AD),
    ("actions", "print", 0xE8AD),
    ("actions", "document-properties", 0xE873),
    ("actions", "document-preview", 0xE873),
    ("actions", "view-refresh", 0xE5D5),
    ("actions", "view-reload", 0xE5D5),
    ("actions", "go-next", 0xE5C8),
    ("actions", "go-previous", 0xE5C4),
    ("actions", "go-up", 0xE5D8),
    ("actions", "go-down", 0xE5DB),
    ("actions", "go-home", 0xE88A),
    ("actions", "go-jump", 0xE5C8),
    ("actions", "go-top", 0xE5D8),
    ("actions", "go-bottom", 0xE5DB),
    ("actions", "go-first", 0xE5DC),
    ("actions", "go-last", 0xE5DD),
    ("actions", "pan-up", 0xE5CE),
    ("actions", "pan-down", 0xE5CF),
    ("actions", "pan-start", 0xE5CB),
    ("actions", "pan-end", 0xE5CC),
    ("actions", "list-add", 0xE145),
    ("actions", "list-remove", 0xE15B),
    ("actions", "select-all", 0xE162),
    ("actions", "edit-select-all", 0xE162),
    ("actions", "deselect", 0xEBB6),
    ("actions", "edit-undo", 0xE166),
    ("actions", "undo", 0xE166),
    ("actions", "edit-redo", 0xE15A),
    ("actions", "redo", 0xE15A),
    ("actions", "edit-find-replace", 0xE881),
    ("actions", "edit", 0xE3C9),
    ("actions", "zoom-in", 0xE8FF),
    ("actions", "zoom-out", 0xE900),
    ("actions", "zoom-original", 0xE56B),
    ("actions", "zoom-fit-best", 0xE56B),
    ("actions", "zoom-select", 0xE56B),
    ("actions", "folder-new", 0xE2CC),
    ("actions", "window-close", 0xE5CD),
    ("actions", "close", 0xE5CD),
    ("actions", "window-maximize", 0xE5D0),
    ("actions", "view-fullscreen", 0xE5D0),
    ("actions", "window-restore", 0xE5D1),
    ("actions", "view-restore", 0xE5D1),
    ("actions", "window-minimize", 0xE931),
    ("actions", "window-new", 0xE89E),
    ("actions", "view-sort-ascending", 0xE164),
    ("actions", "view-sort-descending", 0xE164),
    ("actions", "sort", 0xE164),
    ("actions", "view-filter", 0xE152),
    ("actions", "view-grid", 0xE9B0),
    ("actions", "view-list", 0xE8EF),
    ("actions", "view-compact", 0xE8F0),
    ("actions", "view-module", 0xE8F0),
    ("actions", "bookmark-new", 0xE598),
    ("actions", "mark-location", 0xE55E),
    ("actions", "mail-mark-read", 0xF18C),
    ("actions", "mail-mark-unread", 0xF18A),
    ("actions", "mail-reply", 0xE15E),
    ("actions", "mail-reply-all", 0xE15F),
    ("actions", "mail-forward", 0xE154),
    ("actions", "mail-send", 0xE163),
    ("actions", "mail-archive", 0xE149),
    ("actions", "mail-delete", 0xE872),
    ("actions", "media-playback-start", 0xE037),
    ("actions", "media-playback-resume", 0xE037),
    ("actions", "media-playback-pause", 0xE034),
    ("actions", "media-playback-stop", 0xE047),
    ("actions", "media-skip-forward", 0xE044),
    ("actions", "media-skip-backward", 0xE045),
    ("actions", "media-seek-forward", 0xE01F),
    ("actions", "media-seek-backward", 0xE020),
    ("actions", "media-playlist-repeat", 0xE040),
    ("actions", "media-playlist-shuffle", 0xE043),
    ("actions", "media-playlist-play", 0xE05F),
    ("actions", "media-eject", 0xE8FB),
    ("actions", "media-record", 0xE061),
    ("actions", "media-playback-forward", 0xE01F),
    ("actions", "media-playback-rewind", 0xE020),
    ("actions", "process-stop", 0xE5C9),
    ("actions", "application-exit", 0xE9BA),
    ("actions", "system-log-out", 0xE9BA),
    ("actions", "system-shutdown", 0xE8AC),
    ("actions", "system-reboot", 0xF053),
    ("actions", "system-suspend", 0xEF44),
    ("actions", "system-hibernate", 0xF03D),
    ("actions", "system-lock-screen", 0xE897),
    ("actions", "system-switch-user", 0xE9ED),
    ("actions", "object-rotate-left", 0xE419),
    ("actions", "object-rotate-right", 0xE41A),
    ("actions", "object-flip-horizontal", 0xE3E8),
    ("actions", "object-flip-vertical", 0xE3E8),
    ("actions", "object-select", 0xE162),
    ("actions", "transform-crop", 0xE3BE),
    ("actions", "transform-scale", 0xE3C2),
    ("actions", "insert-image", 0xE3F4),
    ("actions", "insert-link", 0xE157),
    ("actions", "insert-object", 0xE574),
    ("actions", "insert-text", 0xE262),
    ("actions", "format-indent-more", 0xE23E),
    ("actions", "format-indent-less", 0xE23D),
    ("actions", "format-justify-fill", 0xE235),
    ("actions", "format-justify-left", 0xE236),
    ("actions", "format-justify-center", 0xE234),
    ("actions", "format-justify-right", 0xE237),
    ("actions", "format-text-bold", 0xE238),
    ("actions", "format-text-italic", 0xE23F),
    ("actions", "format-text-underline", 0xE249),
    ("actions", "format-text-strikethrough", 0xE246),
    ("actions", "draw-freehand", 0xE746),
    ("actions", "color-picker", 0xE3B8),
    ("actions", "help-about", 0xE88E),
    ("actions", "help-contents", 0xE887),
    ("actions", "help-hint", 0xE8FD),
    ("actions", "dialog-ok", 0xE86C),
    ("actions", "dialog-apply", 0xE86C),
    ("actions", "dialog-ok-apply", 0xE86C),
    ("actions", "dialog-cancel", 0xE5C9),
    ("actions", "dialog-close", 0xE5CD),
    ("actions", "dialog-save", 0xE161),
    ("actions", "dialog-open", 0xE2C8),
    ("actions", "find", 0xE8B6),
    ("actions", "replace", 0xE881),
    ("places", "folder", 0xE2C7),
    ("places", "inode-directory", 0xE2C7),
    ("places", "folder-open", 0xE2C8),
    ("places", "folder-documents", 0xE2C7),
    ("places", "folder-document", 0xE2C7),
    ("places", "folder-desktop", 0xE2C7),
    ("places", "folder-download", 0xE2C7),
    ("places", "folder-music", 0xE2C7),
    ("places", "folder-pictures", 0xE2C7),
    ("places", "folder-publicshare", 0xE2C7),
    ("places", "folder-remote", 0xE2C9),
    ("places", "folder-saved-search", 0xE2C7),
    ("places", "folder-templates", 0xE2C7),
    ("places", "folder-videos", 0xE2C7),
    ("places", "folder-network", 0xE2C9),
    ("places", "folder-recent", 0xE2C7),
    ("places", "folder-search", 0xE2C7),
    ("places", "folder-ssh", 0xE2C7),
    ("places", "folder-wine", 0xE2C7),
    ("places", "folder-playlist", 0xE2C7),
    ("places", "folder-smart", 0xE2C7),
    ("places", "user-home", 0xE88A),
    ("places", "home", 0xE88A),
    ("places", "desktop", 0xE30C),
    ("places", "user-desktop", 0xE30C),
    ("places", "user-trash", 0xE872),
    ("places", "trash", 0xE872),
    ("places", "user-trash-full", 0xE92B),
    ("places", "trash-full", 0xE92B),
    ("places", "trash-empty", 0xE872),
    ("places", "network-workgroup", 0xEB2F),
    ("places", "network", 0xEB2F),
    ("places", "network-server", 0xE875),
    ("places", "computer", 0xE30A),
    ("places", "drive-harddisk", 0xE1DB),
    ("places", "recent", 0xE889),
    ("places", "starred", 0xE838),
    ("places", "documents", 0xE873),
    ("places", "downloads", 0xE2C4),
    ("places", "pictures", 0xE3F4),
    ("places", "music", 0xE405),
    ("places", "videos", 0xE02C),
    ("places", "filesystem", 0xE1DB),
    ("places", "root", 0xE1DB),
    ("status", "dialog-information", 0xE88E),
    ("status", "dialog-warning", 0xE002),
    ("status", "dialog-error", 0xE000),
    ("status", "dialog-question", 0xE887),
    ("status", "dialog-password", 0xF042),
    ("status", "audio-volume-high", 0xE050),
    ("status", "audio-volume-medium", 0xE04D),
    ("status", "audio-volume-low", 0xE04E),
    ("status", "audio-volume-muted", 0xE04F),
    ("status", "audio-volume-off", 0xE04F),
    ("status", "microphone-sensitivity-high", 0xE029),
    ("status", "microphone-sensitivity-medium", 0xE029),
    ("status", "microphone-sensitivity-low", 0xE029),
    ("status", "microphone-sensitivity-muted", 0xE02B),
    ("status", "audio-input-microphone", 0xE029),
    ("status", "notifications", 0xE7F4),
    ("status", "notifications-disabled", 0xE7F6),
    ("status", "notifications-active", 0xE7F7),
    ("status", "notification-new", 0xE7F7),
    ("status", "network-wireless", 0xE63E),
    ("status", "network-wireless-signal-excellent", 0xE63E),
    ("status", "network-wireless-signal-good", 0xE63E),
    ("status", "network-wireless-signal-ok", 0xE4D9),
    ("status", "network-wireless-signal-weak", 0xE4CA),
    ("status", "network-wireless-signal-none", 0xE4CA),
    ("status", "network-wireless-offline", 0xE648),
    ("status", "network-wireless-encrypted", 0xE899),
    ("status", "network-wireless-lock", 0xE899),
    ("status", "network-wired", 0xE8BE),
    ("status", "network-wired-disconnected", 0xE648),
    ("status", "network-bluetooth", 0xE1A7),
    ("status", "bluetooth-active", 0xE1A7),
    ("status", "bluetooth-disabled", 0xE1A9),
    ("status", "bluetooth-paired", 0xE1A8),
    ("status", "network-vpn", 0xE0DA),
    ("status", "network-offline", 0xE648),
    ("status", "network-error", 0xE000),
    ("status", "network-idle", 0xE63E),
    ("status", "network-transmit-receive", 0xE8D5),
    ("status", "network-transmit", 0xE5D8),
    ("status", "network-receive", 0xE5DB),
    ("status", "battery", 0xE1A4),
    ("status", "battery-good", 0xE1A4),
    ("status", "battery-full", 0xE1A4),
    ("status", "battery-low", 0xEBE0),
    ("status", "battery-caution", 0xE19C),
    ("status", "battery-charging", 0xE1A3),
    ("status", "battery-full-charged", 0xE1A3),
    ("status", "battery-charging-100", 0xE1A3),
    ("status", "battery-empty", 0xEBDC),
    ("status", "user-available", 0xE86C),
    ("status", "user-away", 0xE8B5),
    ("status", "user-busy", 0xE644),
    ("status", "user-idle", 0xE8B5),
    ("status", "user-invisible", 0xE8F5),
    ("status", "user-status-pending", 0xE8B5),
    ("status", "avatar-default", 0xE853),
    ("status", "face-smile", 0xE813),
    ("status", "face-smile-big", 0xE7F2),
    ("status", "face-sad", 0xE811),
    ("status", "face-neutral", 0xE812),
    ("status", "face-wink", 0xE7F2),
    ("status", "weather-clear", 0xE430),
    ("status", "weather-clear-night", 0xE51C),
    ("status", "weather-few-clouds", 0xE42D),
    ("status", "weather-clouds", 0xE2BD),
    ("status", "weather-overcast", 0xE2BD),
    ("status", "weather-fog", 0xE818),
    ("status", "weather-showers", 0xE798),
    ("status", "weather-snow", 0xEB3B),
    ("status", "weather-storm", 0xF070),
    ("status", "weather-windy", 0xEFD8),
    ("status", "weather-severe-alert", 0xE002),
    ("status", "appointment-soon", 0xE855),
    ("status", "alarm", 0xE855),
    ("status", "mail-unread", 0xF18A),
    ("status", "mail-read", 0xF18C),
    ("status", "mail-attachment", 0xE226),
    ("status", "security-high", 0xE9E0),
    ("status", "security-medium", 0xE9E0),
    ("status", "security-low", 0xE9E0),
    ("status", "software-update-available", 0xE62A),
    ("status", "software-update-urgent", 0xE62A),
    ("status", "software-update-important", 0xE62A),
    ("status", "call-start", 0xE0B0),
    ("status", "call-stop", 0xE0B1),
    ("status", "call-missed", 0xE0B4),
    ("status", "call-incoming", 0xE0B5),
    ("status", "call-outgoing", 0xE0B2),
    ("status", "printer-error", 0xE9CF),
    ("status", "printer-printing", 0xE8AD),
    ("status", "printer-warning", 0xE002),
    ("devices", "computer", 0xE30A),
    ("devices", "drive-harddisk", 0xE1DB),
    ("devices", "drive-harddisk-solidstate", 0xE1DB),
    ("devices", "drive-multidisk", 0xE1DB),
    ("devices", "drive-removable-media", 0xE1E0),
    ("devices", "drive-removable-media-usb", 0xE1E0),
    ("devices", "drive-optical", 0xE019),
    ("devices", "media-optical", 0xE019),
    ("devices", "media-optical-cd", 0xE019),
    ("devices", "media-optical-dvd", 0xE019),
    ("devices", "media-optical-bd", 0xE019),
    ("devices", "media-tape", 0xE019),
    ("devices", "media-floppy", 0xE1C2),
    ("devices", "media-flash", 0xE623),
    ("devices", "media-removable", 0xE623),
    ("devices", "printer", 0xE8AD),
    ("devices", "scanner", 0xE329),
    ("devices", "camera-photo", 0xE3B0),
    ("devices", "camera-video", 0xE04B),
    ("devices", "camera-web", 0xE04B),
    ("devices", "audio-headphones", 0xF01F),
    ("devices", "audio-headset", 0xE310),
    ("devices", "audio-headset-mic", 0xE311),
    ("devices", "audio-speakers", 0xE32D),
    ("devices", "audio-card", 0xE32D),
    ("devices", "input-keyboard", 0xE312),
    ("devices", "input-mouse", 0xE323),
    ("devices", "input-tablet", 0xE32F),
    ("devices", "input-gaming", 0xEA28),
    ("devices", "input-touchpad", 0xE913),
    ("devices", "input-dialpad", 0xE0BC),
    ("devices", "phone", 0xE0CD),
    ("devices", "smartphone", 0xE32C),
    ("devices", "tablet", 0xE32F),
    ("devices", "laptop", 0xE31E),
    ("devices", "pda", 0xE32C),
    ("devices", "ipod", 0xE32C),
    ("devices", "audio-player", 0xE405),
    ("devices", "video-display", 0xEF5B),
    ("devices", "tv", 0xE333),
    ("devices", "modem", 0xE328),
    ("devices", "uninterruptible-power-supply", 0xE63C),
    ("devices", "joystick", 0xE30F),
    ("devices", "multimedia-player", 0xF06A),
    ("devices", "battery", 0xE1A4),
    ("devices", "battery-caution", 0xE19C),
    ("devices", "battery-charging", 0xE1A3),
    ("devices", "battery-low", 0xEBE0),
    ("devices", "battery-empty", 0xE1A5),
    ("mimetypes", "text-x-generic", 0xE873),
    ("mimetypes", "text-plain", 0xE873),
    ("mimetypes", "text-x-generic-template", 0xE873),
    ("mimetypes", "text-html", 0xE86F),
    ("mimetypes", "text-x-script", 0xE86F),
    ("mimetypes", "text-x-python", 0xE86F),
    ("mimetypes", "text-x-csrc", 0xE86F),
    ("mimetypes", "text-x-chdr", 0xE86F),
    ("mimetypes", "text-x-c++src", 0xE86F),
    ("mimetypes", "text-x-java", 0xE86F),
    ("mimetypes", "text-x-ruby", 0xE86F),
    ("mimetypes", "text-x-perl", 0xE86F),
    ("mimetypes", "text-x-shellscript", 0xE86F),
    ("mimetypes", "text-x-go", 0xE86F),
    ("mimetypes", "text-x-rust", 0xE86F),
    ("mimetypes", "application-x-executable", 0xEB8E),
    ("mimetypes", "application-octet-stream", 0xE873),
    ("mimetypes", "application-x-generic", 0xE873),
    ("mimetypes", "application-pdf", 0xE415),
    ("mimetypes", "application-x-pdf", 0xE415),
    ("mimetypes", "application-zip", 0xE149),
    ("mimetypes", "application-x-compressed-tar", 0xE149),
    ("mimetypes", "application-x-archive", 0xE149),
    ("mimetypes", "application-x-tar", 0xE149),
    ("mimetypes", "application-x-tarz", 0xE149),
    ("mimetypes", "application-x-gzip", 0xE149),
    ("mimetypes", "application-x-bzip", 0xE149),
    ("mimetypes", "application-x-bzip-compressed-tar", 0xE149),
    ("mimetypes", "application-x-xz-compressed-tar", 0xE149),
    ("mimetypes", "application-vnd.rar", 0xE149),
    ("mimetypes", "application-x-rar", 0xE149),
    ("mimetypes", "application-x-7z-compressed", 0xE149),
    ("mimetypes", "image-x-generic", 0xE3F4),
    ("mimetypes", "image-png", 0xE3F4),
    ("mimetypes", "image-jpeg", 0xE3F4),
    ("mimetypes", "image-bmp", 0xE3F4),
    ("mimetypes", "image-gif", 0xE3F4),
    ("mimetypes", "image-svg+xml", 0xE3F4),
    ("mimetypes", "image-tiff", 0xE3F4),
    ("mimetypes", "image-webp", 0xE3F4),
    ("mimetypes", "video-x-generic", 0xE02C),
    ("mimetypes", "video-mp4", 0xE02C),
    ("mimetypes", "video-x-matroska", 0xE02C),
    ("mimetypes", "video-x-msvideo", 0xE02C),
    ("mimetypes", "video-quicktime", 0xE02C),
    ("mimetypes", "video-webm", 0xE02C),
    ("mimetypes", "audio-x-generic", 0xEB82),
    ("mimetypes", "audio-mpeg", 0xEB82),
    ("mimetypes", "audio-x-mpeg", 0xEB82),
    ("mimetypes", "audio-x-wav", 0xEB82),
    ("mimetypes", "audio-x-flac", 0xEB82),
    ("mimetypes", "audio-ogg", 0xEB82),
    ("mimetypes", "audio-x-playlist", 0xEB82),
    ("mimetypes", "font-x-generic", 0xE167),
    ("mimetypes", "application-x-font", 0xE167),
    ("mimetypes", "application-x-font-ttf", 0xE167),
    ("mimetypes", "application-x-font-otf", 0xE167),
    ("mimetypes", "application-x-theme", 0xE40A),
    ("mimetypes", "application-x-addon", 0xE87B),
    ("mimetypes", "application-x-firmware", 0xE322),
    ("mimetypes", "application-x-desktop", 0xE8B9),
    ("mimetypes", "application-x-sharedlib", 0xE87B),
    ("mimetypes", "application-x-object", 0xE86F),
    ("mimetypes", "package-x-generic", 0xE1A1),
    ("mimetypes", "application-x-deb", 0xE1A1),
    ("mimetypes", "application-x-rpm", 0xE1A1),
    ("mimetypes", "application-x-nix", 0xE1A1),
    ("mimetypes", "x-office-document", 0xE873),
    ("mimetypes", "application-msword", 0xE873),
    ("mimetypes", "application-vnd.oasis.opendocument.text", 0xE873),
    ("mimetypes", "x-office-spreadsheet", 0xE265),
    ("mimetypes", "application-vnd.ms-excel", 0xE265),
    ("mimetypes", "application-vnd.oasis.opendocument.spreadsheet", 0xE265),
    ("mimetypes", "x-office-presentation", 0xE41B),
    ("mimetypes", "application-vnd.ms-powerpoint", 0xE41B),
    ("mimetypes", "application-vnd.oasis.opendocument.presentation", 0xE41B),
    ("mimetypes", "x-office-calendar", 0xE935),
    ("mimetypes", "text-calendar", 0xE935),
    ("categories", "applications-other", 0xE5C3),
    ("categories", "applications-system", 0xE5C3),
    ("categories", "applications-development", 0xE5C3),
    ("categories", "applications-engineering", 0xE5C3),
    ("categories", "applications-science", 0xE5C3),
    ("categories", "applications-education", 0xE5C3),
    ("categories", "applications-games", 0xE5C3),
    ("categories", "applications-graphics", 0xE5C3),
    ("categories", "applications-internet", 0xE5C3),
    ("categories", "applications-multimedia", 0xE5C3),
    ("categories", "applications-office", 0xE5C3),
    ("categories", "applications-utilities", 0xE5C3),
    ("categories", "applications-accessories", 0xE5C3),
    ("categories", "applications", 0xE5C3),
    ("categories", "system", 0xE8B8),
    ("categories", "utilities-terminal", 0xEB8E),
    ("categories", "utilities-system-monitor", 0xE6E1),
    ("categories", "utilities-file-management", 0xE2C7),
    ("categories", "utilities-text-editor", 0xE3C9),
    ("categories", "utilities-calculator", 0xEA5F),
    ("categories", "network-web", 0xE80B),
    ("categories", "network-chat", 0xE0B7),
    ("categories", "office-calendar", 0xE935),
    ("categories", "graphics", 0xE40A),
    ("categories", "multimedia", 0xE405),
    ("categories", "science", 0xEA4B),
    ("categories", "engineering", 0xEA3D),
    ("categories", "education", 0xE80C),
    ("categories", "games", 0xEA28),
    ("categories", "development", 0xE86F),
    ("categories", "system-help", 0xE887),
    ("categories", "preferences-desktop", 0xE8B8),
    ("preferences", "preferences-system", 0xE8B8),
    ("preferences", "preferences-desktop", 0xE8B8),
    ("preferences", "preferences-desktop-theme", 0xE40A),
    ("preferences", "preferences-desktop-wallpaper", 0xE1BC),
    ("preferences", "preferences-desktop-display", 0xE30C),
    ("preferences", "preferences-desktop-accessibility", 0xE84E),
    ("preferences", "preferences-desktop-keyboard", 0xE312),
    ("preferences", "preferences-desktop-keyboard-shortcuts", 0xE312),
    ("preferences", "preferences-desktop-multimedia", 0xE1B8),
    ("preferences", "preferences-desktop-peripherals", 0xE323),
    ("preferences", "preferences-desktop-locale", 0xE894),
    ("preferences", "preferences-desktop-font", 0xE167),
    ("preferences", "preferences-desktop-screensaver", 0xEF5B),
    ("preferences", "preferences-desktop-sound", 0xE050),
    ("preferences", "preferences-desktop-notification", 0xE7F4),
    ("preferences", "preferences-desktop-default-applications", 0xE5C3),
    ("preferences", "preferences-desktop-screen-lock", 0xE897),
    ("preferences", "preferences-desktop-personal", 0xE853),
    ("preferences", "preferences-desktop-remote-desktop", 0xE307),
    ("preferences", "preferences-desktop-sharing", 0xE80D),
    ("preferences", "preferences-desktop-apps", 0xE5C3),
    ("preferences", "preferences-desktop-cursors", 0xE323),
    ("preferences", "preferences-desktop-icons", 0xE9B0),
    ("preferences", "preferences-system-notifications", 0xE7F4),
    ("preferences", "preferences-system-privacy", 0xE9E0),
    ("preferences", "preferences-system-time", 0xE8B5),
    ("preferences", "preferences-system-power", 0xE8AC),
    ("preferences", "preferences-system-bluetooth", 0xE1A7),
    ("preferences", "preferences-system-network", 0xE8BE),
    ("preferences", "preferences-system-network-proxy", 0xEB2F),
    ("preferences", "preferences-system-network-wireless", 0xE63E),
    ("preferences", "preferences-system-network-vpn", 0xE0DA),
    ("preferences", "preferences-system-windows", 0xE30C),
    ("preferences", "preferences-system-session", 0xE9BA),
    ("preferences", "preferences-system-search", 0xE8B6),
    ("preferences", "preferences-system-details", 0xE88E),
    ("preferences", "preferences-other", 0xE429),
    ("preferences", "preferences", 0xE429),
    ("emblems", "emblem-favorite", 0xE838),
    ("emblems", "emblem-important", 0xE645),
    ("emblems", "emblem-new", 0xE031),
    ("emblems", "emblem-danger", 0xE002),
    ("emblems", "emblem-success", 0xE86C),
    ("emblems", "emblem-default", 0xE5CA),
    ("emblems", "emblem-downloads", 0xE2C4),
    ("emblems", "emblem-documents", 0xE873),
    ("emblems", "emblem-mail", 0xE158),
    ("emblems", "emblem-music", 0xE405),
    ("emblems", "emblem-photos", 0xE3F4),
    ("emblems", "emblem-shared", 0xE80D),
    ("emblems", "emblem-system", 0xE8B8),
    ("emblems", "emblem-videos", 0xE02C),
    ("emblems", "emblem-web", 0xE80B),
    ("emblems", "emblem-generic", 0xE892),
    ("emblems", "emblem-nowrite", 0xE897),
    ("emblems", "emblem-readonly", 0xE897),
    ("emblems", "emblem-unreadable", 0xE8F5),
    ("emblems", "emblem-ok", 0xE86C),
    ("emotes", "face-angel", 0xE813),
    ("emotes", "face-angry", 0xE7F3),
    ("emotes", "face-cool", 0xE7F2),
    ("emotes", "face-crying", 0xE811),
    ("emotes", "face-devilish", 0xE7F3),
    ("emotes", "face-embarrassed", 0xE812),
    ("emotes", "face-heart", 0xE87D),
    ("emotes", "face-kiss", 0xE813),
    ("emotes", "face-laugh", 0xE7F2),
    ("emotes", "face-monkey", 0xE7F2),
    ("emotes", "face-plain", 0xE812),
    ("emotes", "face-raspberry", 0xE7F3),
    ("emotes", "face-sad", 0xE811),
    ("emotes", "face-sick", 0xE811),
    ("emotes", "face-smile", 0xE813),
    ("emotes", "face-smile-big", 0xE7F2),
    ("emotes", "face-smirk", 0xE7F2),
    ("emotes", "face-surprise", 0xE7F2),
    ("emotes", "face-tired", 0xE811),
    ("emotes", "face-uncertain", 0xE812),
    ("emotes", "face-wink", 0xE7F2),
    ("emotes", "face-worried", 0xE811),
];

struct PathPoint {
    x: f64,
    y: f64,
    on: bool,
}

struct MaterialFont {
    data: &'static [u8],
    units: f64,
    loca: (usize, usize),
    glyf: (usize, usize),
    cmap: (usize, usize),
    loca_long: bool,
}

fn be_u16(data: &[u8], off: usize) -> Option<u16> {
    let bytes = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn be_i16(data: &[u8], off: usize) -> Option<i16> {
    be_u16(data, off).map(|value| value as i16)
}

fn be_u32(data: &[u8], off: usize) -> Option<u32> {
    let bytes = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn font_table(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let count = be_u16(data, 4)? as usize;
    for i in 0..count {
        let off = 12 + i * 16;
        if data.get(off..off + 4) == Some(tag.as_slice()) {
            let table_off = be_u32(data, off + 8)? as usize;
            let length = be_u32(data, off + 12)? as usize;
            return Some((table_off, length));
        }
    }
    None
}

fn cmap12(data: &[u8], sub: usize, codepoint: u32) -> Option<u16> {
    let groups = be_u32(data, sub + 12)? as usize;
    let mut low = 0usize;
    let mut high = groups;
    while low < high {
        let mid = (low + high) / 2;
        let rec = sub + 16 + mid * 12;
        let start = be_u32(data, rec)?;
        let end = be_u32(data, rec + 4)?;
        if codepoint < start {
            high = mid;
        } else if codepoint > end {
            low = mid + 1;
        } else {
            let gid = be_u32(data, rec + 8)? + (codepoint - start);
            if gid == 0 || gid > u16::MAX as u32 {
                return None;
            }
            return Some(gid as u16);
        }
    }
    None
}

fn cmap4(data: &[u8], sub: usize, codepoint: u32) -> Option<u16> {
    if codepoint > 0xFFFF {
        return None;
    }
    let cp = codepoint as u16;
    let seg_count = be_u16(data, sub + 6)? as usize / 2;
    let end_base = sub + 14;
    let start_base = end_base + seg_count * 2 + 2;
    let delta_base = start_base + seg_count * 2;
    let range_base = delta_base + seg_count * 2;
    for i in 0..seg_count {
        let end = be_u16(data, end_base + i * 2)?;
        if cp > end {
            continue;
        }
        let start = be_u16(data, start_base + i * 2)?;
        if cp < start {
            return None;
        }
        let delta = be_i16(data, delta_base + i * 2)? as i32;
        let range = be_u16(data, range_base + i * 2)? as usize;
        let gid = if range == 0 {
            ((cp as i32 + delta) & 0xFFFF) as u16
        } else {
            let addr = range_base + i * 2 + range + 2 * (cp - start) as usize;
            let raw = be_u16(data, addr)?;
            if raw == 0 {
                return None;
            }
            ((raw as i32 + delta) & 0xFFFF) as u16
        };
        return if gid == 0 { None } else { Some(gid) };
    }
    None
}

impl MaterialFont {
    fn new(data: &'static [u8]) -> Option<Self> {
        let head = font_table(data, b"head")?;
        let units = be_u16(data, head.0 + 18)? as f64;
        if units <= 0.0 {
            return None;
        }
        let loca_long = be_i16(data, head.0 + 50)? != 0;
        Some(Self {
            data,
            units,
            loca: font_table(data, b"loca")?,
            glyf: font_table(data, b"glyf")?,
            cmap: font_table(data, b"cmap")?,
            loca_long,
        })
    }

    fn glyph_index(&self, codepoint: u32) -> Option<u16> {
        let data = self.data;
        let base = self.cmap.0;
        let count = be_u16(data, base + 2)? as usize;
        let mut format4 = None;
        let mut format12 = None;
        for i in 0..count {
            let rec = base + 4 + i * 8;
            let platform = be_u16(data, rec)?;
            let encoding = be_u16(data, rec + 2)?;
            let offset = be_u32(data, rec + 4)? as usize;
            let sub = base + offset;
            let format = be_u16(data, sub)?;
            if format == 12 && (platform == 0 || (platform == 3 && encoding == 10)) {
                format12 = Some(sub);
            } else if format == 4 && (platform == 0 || (platform == 3 && encoding == 1)) {
                if format4.is_none() || (platform == 3 && encoding == 1) {
                    format4 = Some(sub);
                }
            }
        }
        if let Some(sub) = format12 {
            if let Some(gid) = cmap12(data, sub, codepoint) {
                return Some(gid);
            }
        }
        if let Some(sub) = format4 {
            return cmap4(data, sub, codepoint);
        }
        None
    }

    fn glyph_path(&self, glyph: u16) -> Option<String> {
        let data = self.data;
        let index = glyph as usize;
        let (start, end) = if self.loca_long {
            let start = be_u32(data, self.loca.0 + index * 4)? as usize;
            let end = be_u32(data, self.loca.0 + (index + 1) * 4)? as usize;
            (start, end)
        } else {
            let start = be_u16(data, self.loca.0 + index * 2)? as usize * 2;
            let end = be_u16(data, self.loca.0 + (index + 1) * 2)? as usize * 2;
            (start, end)
        };
        if end <= start || self.glyf.0.checked_add(end)? > data.len() {
            return None;
        }
        let mut p = self.glyf.0.checked_add(start)?;
        let contours = be_i16(data, p)?;
        if contours <= 0 {
            return None;
        }
        let contours = contours as usize;
        p += 10;
        let mut ends = Vec::with_capacity(contours);
        for _ in 0..contours {
            ends.push(be_u16(data, p)? as usize);
            p += 2;
        }
        let point_count = *ends.last()? + 1;
        let instruction_len = be_u16(data, p)? as usize;
        p += 2 + instruction_len;
        let mut flags = Vec::with_capacity(point_count);
        while flags.len() < point_count {
            let flag = *data.get(p)?;
            p += 1;
            flags.push(flag);
            if flag & 0x08 != 0 {
                let repeat = *data.get(p)? as usize;
                p += 1;
                for _ in 0..repeat {
                    if flags.len() < point_count {
                        flags.push(flag);
                    }
                }
            }
        }
        let mut xs = Vec::with_capacity(point_count);
        let mut current = 0i32;
        for i in 0..point_count {
            let flag = flags[i];
            let delta = if flag & 0x02 != 0 {
                let value = *data.get(p)? as i32;
                p += 1;
                if flag & 0x10 != 0 { value } else { -value }
            } else if flag & 0x10 != 0 {
                0
            } else {
                let value = be_i16(data, p)? as i32;
                p += 2;
                value
            };
            current += delta;
            xs.push(current);
        }
        let mut ys = Vec::with_capacity(point_count);
        current = 0;
        for i in 0..point_count {
            let flag = flags[i];
            let delta = if flag & 0x04 != 0 {
                let value = *data.get(p)? as i32;
                p += 1;
                if flag & 0x20 != 0 { value } else { -value }
            } else if flag & 0x20 != 0 {
                0
            } else {
                let value = be_i16(data, p)? as i32;
                p += 2;
                value
            };
            current += delta;
            ys.push(current);
        }
        let scale = 512.0 / self.units;
        let mut points = Vec::with_capacity(point_count);
        for i in 0..point_count {
            points.push(PathPoint {
                x: xs[i] as f64 * scale,
                y: 512.0 - ys[i] as f64 * scale,
                on: flags[i] & 0x01 != 0,
            });
        }
        let mut out = String::new();
        let mut first = 0usize;
        for end_pt in ends {
            if end_pt < first || end_pt >= points.len() {
                continue;
            }
            append_contour(&mut out, &points[first..=end_pt]);
            first = end_pt + 1;
        }
        if out.is_empty() { None } else { Some(out) }
    }
}

fn fmt_coord(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let mut text = format!("{:.2}", rounded);
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" {
        text = "0".to_string();
    }
    text
}

fn push_point(out: &mut String, x: f64, y: f64) {
    out.push_str(&fmt_coord(x));
    out.push(' ');
    out.push_str(&fmt_coord(y));
}

fn push_line(out: &mut String, x: f64, y: f64) {
    out.push('L');
    push_point(out, x, y);
}

fn push_quad(out: &mut String, cx: f64, cy: f64, x: f64, y: f64) {
    out.push('Q');
    push_point(out, cx, cy);
    out.push(' ');
    push_point(out, x, y);
}

fn midpoint(a: &PathPoint, b: &PathPoint) -> (f64, f64) {
    ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

fn append_contour(out: &mut String, pts: &[PathPoint]) {
    if pts.is_empty() {
        return;
    }
    let n = pts.len();
    if let Some(k) = pts.iter().position(|point| point.on) {
        let start = &pts[k];
        out.push('M');
        push_point(out, start.x, start.y);
        let mut cur_x = start.x;
        let mut cur_y = start.y;
        let mut i = (k + 1) % n;
        while i != k {
            let point = &pts[i];
            if point.on {
                push_line(out, point.x, point.y);
                cur_x = point.x;
                cur_y = point.y;
                i = (i + 1) % n;
            } else {
                let next_i = (i + 1) % n;
                let next = &pts[next_i];
                if next.on {
                    push_quad(out, point.x, point.y, next.x, next.y);
                    cur_x = next.x;
                    cur_y = next.y;
                    if next_i == k {
                        break;
                    }
                    i = (next_i + 1) % n;
                } else {
                    let (mx, my) = midpoint(point, next);
                    push_quad(out, point.x, point.y, mx, my);
                    cur_x = mx;
                    cur_y = my;
                    i = next_i;
                }
            }
        }
        if (cur_x - start.x).abs() > 1e-9 || (cur_y - start.y).abs() > 1e-9 {
            push_line(out, start.x, start.y);
        }
        out.push('Z');
    } else {
        let last = &pts[n - 1];
        let first = &pts[0];
        let (sx, sy) = midpoint(last, first);
        out.push('M');
        push_point(out, sx, sy);
        for i in 0..n {
            let point = &pts[i];
            let next = &pts[(i + 1) % n];
            let (ex, ey) = if i + 1 == n {
                (sx, sy)
            } else {
                midpoint(point, next)
            };
            push_quad(out, point.x, point.y, ex, ey);
        }
        out.push('Z');
    }
}

fn context_for(category: &str) -> &'static str {
    match category {
        "actions" => "Actions",
        "categories" => "Categories",
        "devices" => "Devices",
        "emblems" => "Emblems",
        "emotes" => "Emotes",
        "mimetypes" => "MimeTypes",
        "places" => "Places",
        "preferences" => "Preferences",
        "status" => "Status",
        _ => "Applications",
    }
}

fn write_text(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, text);
}

fn meta_text(fill: &str) -> String {
    format!(
        "version={}\nkind=material-font\nfill={}\nfont={}\n",
        THEME_VERSION,
        fill,
        MATERIAL_FONT.len()
    )
}

pub fn theme_ready(dest: &Path, fill: &str) -> bool {
    let meta = meta_text(fill);
    fs::read_to_string(dest.join(".sharkshell-material"))
        .map(|existing| existing.trim() == meta.trim())
        .unwrap_or(false)
        && dest.join("index.theme").is_file()
}

pub fn ensure_theme(dest: &Path, fill: &str) -> Option<bool> {
    let meta = meta_text(fill);
    let meta_path = dest.join(".sharkshell-material");
    if theme_ready(dest, fill) {
        return Some(false);
    }
    let font = MaterialFont::new(MATERIAL_FONT)?;
    if dest.exists() {
        let _ = fs::remove_dir_all(dest);
    }
    if fs::create_dir_all(dest).is_err() {
        return None;
    }
    let mut cache: HashMap<u32, Option<String>> = HashMap::new();
    let mut dirs: Vec<&str> = Vec::new();
    for &(category, name, codepoint) in MATERIAL_THEME_ICONS {
        if !dirs.contains(&category) {
            dirs.push(category);
        }
        let path = cache
            .entry(codepoint)
            .or_insert_with(|| {
                font.glyph_index(codepoint)
                    .and_then(|glyph| font.glyph_path(glyph))
            })
            .as_deref();
        let Some(path) = path else {
            continue;
        };
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"512\" height=\"512\" viewBox=\"0 0 512 512\"><path fill=\"{}\" d=\"{}\"/></svg>\n",
            fill, path
        );
        let dir = dest.join(category).join("scalable");
        write_text(&dir.join(format!("{}.svg", name)), &svg);
        write_text(&dir.join(format!("{}-symbolic.svg", name)), &svg);
    }
    let directories = dirs
        .iter()
        .map(|category| format!("{}/scalable", category))
        .collect::<Vec<_>>()
        .join(",");
    let mut index = format!(
        "[Icon Theme]\nName=Sharkshell Material\nComment=Material system icons matching the Sharkshell palette\nInherits=Adwaita,hicolor\nDisplayDepth=32\nFollowsColorScheme=true\nDirectories={}\n",
        directories
    );
    for category in &dirs {
        index.push_str(&format!(
            "\n[{}/scalable]\nContext={}\nSize=64\nMinSize=8\nMaxSize=512\nType=Scalable\n",
            category,
            context_for(category)
        ));
    }
    write_text(&dest.join("index.theme"), &index);
    write_text(&meta_path, &meta);
    Some(true)
}
