use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color { r, g, b, a }
    }

    pub fn from_hex(text: &str, alpha: f32) -> Self {
        let s = text.trim().trim_start_matches('#');
        let parse = |slice: &str| u8::from_str_radix(slice, 16).unwrap_or(0);
        let (r, g, b) = if s.len() >= 6 {
            (parse(&s[0..2]), parse(&s[2..4]), parse(&s[4..6]))
        } else if s.len() == 3 {
            let r = parse(&s[0..1]);
            let g = parse(&s[1..2]);
            let b = parse(&s[2..3]);
            (r * 17, g * 17, b * 17)
        } else {
            (255, 255, 255)
        };
        Color {
            r,
            g,
            b,
            a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        }
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        Color {
            a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
            ..self
        }
    }
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub outline: Color,
    pub border: Color,
    pub border_strong: Color,
    pub muted: Color,
    pub muted2: Color,
    pub surface_container_low: Color,
    pub surface_container: Color,
    pub surface_container_high: Color,
    pub surface_container_highest: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline_role: Color,
    pub outline_variant_role: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub secondary: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,
    pub error: Color,
    pub error_container: Color,
    pub on_error_container: Color,
    pub tertiary: Color,
    pub dark: bool,
    pub icon_theme: String,
    pub transparent: bool,
    pub transparency_amount: f64,
    pub corner: f64,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            bg: Color::rgba(17, 17, 17, 255),
            fg: Color::rgba(255, 255, 255, 255),
            outline: Color::rgba(255, 255, 255, 255),
            border: Color::rgba(0x44, 0x44, 0x44, 255),
            border_strong: Color::rgba(0x88, 0x88, 0x88, 255),
            muted: Color::rgba(0x88, 0x88, 0x88, 255),
            muted2: Color::rgba(0x88, 0x88, 0x88, 255),
            surface_container_low: Color::rgba(0x1c, 0x1b, 0x1c, 255),
            surface_container: Color::rgba(0x20, 0x1f, 0x20, 255),
            surface_container_high: Color::rgba(0x2b, 0x2a, 0x2a, 255),
            surface_container_highest: Color::rgba(0x36, 0x34, 0x35, 255),
            on_surface: Color::rgba(0xe6, 0xe1, 0xe1, 255),
            on_surface_variant: Color::rgba(0xcb, 0xc5, 0xca, 255),
            outline_role: Color::rgba(0x94, 0x8f, 0x94, 255),
            outline_variant_role: Color::rgba(0x49, 0x46, 0x4a, 255),
            primary: Color::rgba(0xcb, 0xc4, 0xcb, 255),
            on_primary: Color::rgba(0x32, 0x2f, 0x34, 255),
            secondary: Color::rgba(0xca, 0xc5, 0xc8, 255),
            secondary_container: Color::rgba(0x4d, 0x4b, 0x4d, 255),
            on_secondary_container: Color::rgba(0xec, 0xe6, 0xe9, 255),
            error: Color::rgba(0xff, 0x55, 0x55, 255),
            error_container: Color::rgba(0x93, 0x00, 0x0a, 255),
            on_error_container: Color::rgba(0xff, 0xda, 0xd6, 255),
            tertiary: Color::rgba(0x7d, 0xd2, 0xc9, 255),
            dark: true,
            icon_theme: "sharkshell-material".to_string(),
            transparent: false,
            transparency_amount: 0.15,
            corner: 16.0,
        }
    }
}

impl Theme {
    pub fn surface_alpha(&self) -> f32 {
        if !self.transparent {
            return 1.0;
        }
        let alpha = 1.0 - self.transparency_amount;
        if self.dark {
            alpha as f32
        } else {
            alpha.max(0.9) as f32
        }
    }

    pub fn bar_bg(&self) -> Color {
        self.bg.with_alpha(self.surface_alpha())
    }

    pub fn shape_small(&self) -> f32 {
        (self.corner / 2.0).round() as f32
    }

    pub fn shape_medium(&self) -> f32 {
        (self.corner * 0.75).round() as f32
    }

    pub fn shape_large(&self) -> f32 {
        self.corner.round() as f32
    }

    pub fn shape_full(&self) -> f32 {
        (self.corner * 2.0).round() as f32
    }

    pub fn shape_extra_large(&self) -> f32 {
        (self.corner * 1.75).round() as f32
    }
}

#[derive(Clone, Debug)]
pub struct BarUi {
    pub bar_enabled: bool,
    pub bar_shown: bool,
    pub overview: bool,
    pub clock_open: bool,
    pub clock_tab: i64,
    pub clock_screen: Option<String>,
    pub control_open: bool,
    pub control_screen: Option<String>,
    pub settings_open: bool,
    pub settings_screen: Option<String>,
    pub menu_open: bool,
}

impl Default for BarUi {
    fn default() -> Self {
        BarUi {
            bar_enabled: true,
            bar_shown: true,
            overview: false,
            clock_open: false,
            clock_tab: 0,
            clock_screen: None,
            control_open: false,
            control_screen: None,
            settings_open: false,
            settings_screen: None,
            menu_open: false,
        }
    }
}

impl BarUi {
    pub fn menu_on_screen(&self, screen: Option<&str>) -> bool {
        let matches = |target: &Option<String>| match (target.as_deref(), screen) {
            (None, _) | (_, None) => true,
            (Some(a), Some(b)) => a == b,
        };
        (self.clock_open && matches(&self.clock_screen))
            || (self.control_open && matches(&self.control_screen))
            || (self.settings_open && matches(&self.settings_screen))
    }
}

#[derive(Clone, Debug)]
pub struct Workspace {
    pub idx: i64,
    pub id: i64,
    pub is_focused: bool,
    pub is_urgent: bool,
    pub active_window_id: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Window {
    pub id: i64,
    pub title: String,
    pub app_id: String,
    pub is_focused: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioState {
    pub vol: i32,
    pub muted: bool,
    pub has_streams: bool,
}

impl Default for AudioState {
    fn default() -> Self {
        AudioState {
            vol: -1,
            muted: false,
            has_streams: false,
        }
    }
}

impl AudioState {
    pub fn icon(&self) -> &'static str {
        if self.muted {
            "audio-volume-muted"
        } else if self.vol <= 30 {
            "audio-volume-low"
        } else if self.vol < 65 {
            "audio-volume-medium"
        } else {
            "audio-volume-high"
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatteryState {
    pub present: bool,
    pub percent: i32,
    pub status: String,
}

impl BatteryState {
    pub fn icon(&self) -> Option<String> {
        if !self.present {
            return None;
        }
        let p = self.percent.clamp(0, 100);
        let lv = (p / 10) * 10;
        if self.status.eq_ignore_ascii_case("Charging") && lv < 100 {
            return Some(format!("bat-{}-chg", lv));
        }
        if self.status.eq_ignore_ascii_case("Full") {
            return Some("bat-charged".to_string());
        }
        Some(format!("bat-{}", lv))
    }
}

#[derive(Clone, Debug, Default)]
pub struct NotificationItem {
    pub notif_id: i64,
    pub app: String,
    pub desktop_entry: String,
    pub app_name: String,
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    pub urgency: i64,
    pub image: String,
    pub time: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupAction {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupNotification {
    pub notif_id: i64,
    pub app: String,
    pub desktop_entry: String,
    pub app_name: String,
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    pub urgency: i64,
    pub expire_timeout: i64,
    pub image: String,
    pub time: String,
    pub actions: Vec<PopupAction>,
    pub leaving: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MediaPlayer {
    pub identity: String,
    pub track_title: String,
    pub track_artist: String,
    pub track_album: String,
    pub track_art_url: String,
    pub is_playing: bool,
    pub position: f64,
    pub length: f64,
    pub position_supported: bool,
    pub length_supported: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BluetoothState {
    pub available: bool,
    pub enabled: bool,
    pub adapter: String,
    pub address: String,
}

#[derive(Clone, Debug)]
pub struct DaemonState {
    pub bluetooth: BluetoothState,
    pub theme: Theme,
    pub ui: BarUi,
    pub locked: bool,
    pub control_slider_drags: i64,
    pub notif_count: i64,
    pub net_kind: String,
    pub net_sig: i32,
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
    pub layout_names: Vec<String>,
    pub layout_current: usize,
    pub overview_open: bool,
    pub niri_available: bool,
    pub notifications: Vec<NotificationItem>,
    pub notif_popups: Vec<PopupNotification>,
    pub notif_dnd: bool,
    pub notif_revision: i64,
    pub media_players: usize,
    pub media_index: usize,
    pub media_current: Option<MediaPlayer>,
    pub media_position: f64,
    pub media_length: f64,
    pub stats_cpu: i64,
    pub stats_mem: i64,
    pub stats_disk: i64,
    pub stats_gpu: i64,
    pub idle_stay_awake: bool,
    pub vis_mode: String,
    pub vis_bars: i64,
    pub vis_fps: i64,
    pub vis_wave_smoothing: f64,
    pub vis_available: bool,
}

impl Default for DaemonState {
    fn default() -> Self {
        DaemonState {
            bluetooth: BluetoothState::default(),
            theme: Theme::default(),
            ui: BarUi::default(),
            locked: false,
            control_slider_drags: 0,
            notif_count: 0,
            net_kind: "off".to_string(),
            net_sig: 0,
            workspaces: Vec::new(),
            windows: Vec::new(),
            layout_names: Vec::new(),
            layout_current: 0,
            overview_open: false,
            niri_available: false,
            notifications: Vec::new(),
            notif_popups: Vec::new(),
            notif_dnd: false,
            notif_revision: 0,
            media_players: 0,
            media_index: 0,
            media_current: None,
            media_position: 0.0,
            media_length: 0.0,
            stats_cpu: -1,
            stats_mem: -1,
            stats_disk: -1,
            stats_gpu: -1,
            idle_stay_awake: false,
            vis_mode: "bars".to_string(),
            vis_bars: 48,
            vis_fps: 15,
            vis_wave_smoothing: 0.5,
            vis_available: false,
        }
    }
}

impl DaemonState {
    pub fn focused_window(&self) -> Option<&Window> {
        self.windows.iter().find(|w| w.is_focused)
    }

    pub fn language_label(&self) -> String {
        let current = self
            .layout_names
            .get(self.layout_current)
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if current.starts_with("slovak") {
            return "sk".to_string();
        }
        if current.starts_with("english") {
            return "us".to_string();
        }
        if current.is_empty() {
            return "?".to_string();
        }
        let token = current
            .split(|c: char| c.is_whitespace() || c == '(')
            .next()
            .unwrap_or("");
        if token.is_empty() {
            "?".to_string()
        } else {
            token.to_string()
        }
    }

    pub fn network_icon(&self) -> &'static str {
        if self.net_kind == "eth" {
            return "network-wired";
        }
        if self.net_kind == "wifi" {
            return wifi_icon(self.net_sig);
        }
        "wifi-off"
    }

    pub fn network_online(&self) -> bool {
        self.net_kind == "eth" || self.net_kind == "wifi"
    }

    pub fn apply_message(&mut self, msg: &Value) -> bool {
        let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "snapshot" => {
                self.niri_available = true;
                self.workspaces = parse_workspaces(msg.get("workspaces"));
                self.windows = parse_windows(msg.get("windows"));
                let layouts = msg.get("keyboard_layouts");
                self.layout_names = layouts
                    .and_then(|l| l.get("names"))
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                self.layout_current = layouts
                    .and_then(|l| l.get("current_idx"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                self.overview_open = msg
                    .get("overview")
                    .and_then(|o| o.get("is_open"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                true
            }
            "niri_status" => {
                let connected = msg.get("connected").and_then(Value::as_bool).unwrap_or(false);
                self.niri_available = connected;
                if !connected {
                    self.workspaces.clear();
                    self.windows.clear();
                    self.overview_open = false;
                }
                true
            }
            "niri" => {
                if let Some(event) = msg.get("event") {
                    self.apply_niri_event(event);
                }
                true
            }
            "theme" => {
                self.apply_theme(msg);
                true
            }
            "transparency" => {
                self.theme.transparent = msg
                    .get("transparent")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.theme.transparent);
                if let Some(amount) = msg.get("amount").and_then(Value::as_f64) {
                    self.theme.transparency_amount = amount;
                }
                self.refresh_bg_alpha();
                true
            }
            "corner" => {
                if let Some(radius) = msg.get("radius").and_then(Value::as_f64) {
                    self.theme.corner = radius;
                }
                true
            }
            "net" => {
                self.net_kind = msg
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("off")
                    .to_string();
                self.net_sig = msg.get("sig").and_then(Value::as_i64).unwrap_or(0) as i32;
                true
            }
            "bar_ui" => {
                self.ui.bar_enabled = msg
                    .get("bar_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.bar_enabled);
                self.ui.bar_shown = msg
                    .get("bar_shown")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.bar_shown);
                self.ui.overview = msg
                    .get("overview")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.overview);
                self.ui.clock_open = msg
                    .get("clock_open")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.clock_open);
                self.ui.clock_tab = msg
                    .get("clock_tab")
                    .and_then(Value::as_i64)
                    .unwrap_or(self.ui.clock_tab);
                if msg.get("clock_screen").is_some() {
                    self.ui.clock_screen = parse_screen(msg.get("clock_screen"));
                }
                self.ui.control_open = msg
                    .get("control_open")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.control_open);
                if msg.get("control_screen").is_some() {
                    self.ui.control_screen = parse_screen(msg.get("control_screen"));
                }
                self.ui.settings_open = msg
                    .get("settings_open")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.settings_open);
                if msg.get("settings_screen").is_some() {
                    self.ui.settings_screen = parse_screen(msg.get("settings_screen"));
                }
                self.ui.menu_open = msg
                    .get("menu_open")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.menu_open);
                true
            }
            "bar_lock" => {
                self.locked = msg.get("locked").and_then(Value::as_bool).unwrap_or(false);
                true
            }
            "ui_state" => {
                let next = msg
                    .get("control_slider_drags")
                    .and_then(Value::as_i64)
                    .unwrap_or(self.control_slider_drags);
                let changed = next != self.control_slider_drags;
                self.control_slider_drags = next;
                changed
            }
            "bar_notif" => {
                self.notif_count = msg
                    .get("meaningful_count")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                true
            }
            "notifications" => {
                self.notif_dnd = msg
                    .get("dnd")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.notif_dnd);
                self.notif_revision = msg
                    .get("revision")
                    .and_then(Value::as_i64)
                    .unwrap_or(self.notif_revision);
                if let Some(meaningful) = msg.get("meaningful_count").and_then(Value::as_i64) {
                    self.notif_count = meaningful;
                }
                self.notifications = msg
                    .get("notifications")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .map(|item| {
                                let text = |key: &str| {
                                    item.get(key)
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string()
                                };
                                NotificationItem {
                                    notif_id: item
                                        .get("notifId")
                                        .and_then(Value::as_i64)
                                        .unwrap_or(0),
                                    app: text("app"),
                                    desktop_entry: text("desktopEntry"),
                                    app_name: text("appName"),
                                    app_icon: text("appIcon"),
                                    summary: text("summary"),
                                    body: text("body"),
                                    urgency: item
                                        .get("urgency")
                                        .and_then(Value::as_i64)
                                        .unwrap_or(0),
                                    image: text("image"),
                                    time: text("time"),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.notif_popups = msg
                    .get("popups")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .map(|item| {
                                let text = |key: &str| {
                                    item.get(key)
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string()
                                };
                                PopupNotification {
                                    notif_id: item
                                        .get("notifId")
                                        .and_then(Value::as_i64)
                                        .unwrap_or(0),
                                    app: text("app"),
                                    desktop_entry: text("desktopEntry"),
                                    app_name: text("appName"),
                                    app_icon: text("appIcon"),
                                    summary: text("summary"),
                                    body: text("body"),
                                    urgency: item
                                        .get("urgency")
                                        .and_then(Value::as_i64)
                                        .unwrap_or(0),
                                    expire_timeout: item
                                        .get("expireTimeout")
                                        .and_then(Value::as_i64)
                                        .unwrap_or(0),
                                    image: text("image"),
                                    time: text("time"),
                                    actions: item
                                        .get("actions")
                                        .and_then(Value::as_array)
                                        .map(|actions| {
                                            actions
                                                .iter()
                                                .filter_map(|action| {
                                                    let id = action
                                                        .get("id")
                                                        .and_then(Value::as_str)
                                                        .unwrap_or("");
                                                    if id.is_empty() {
                                                        return None;
                                                    }
                                                    Some(PopupAction {
                                                        id: id.to_string(),
                                                        text: action
                                                            .get("text")
                                                            .and_then(Value::as_str)
                                                            .unwrap_or("")
                                                            .to_string(),
                                                    })
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default(),
                                    leaving: item
                                        .get("leaving")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                true
            }
            "media" => {
                self.media_players = msg
                    .get("players")
                    .and_then(Value::as_array)
                    .map(|list| list.len())
                    .unwrap_or(0);
                self.media_index = msg
                    .get("index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                self.media_current = msg
                    .get("current")
                    .filter(|value| value.is_object())
                    .map(|item| {
                        let text = |key: &str| {
                            item.get(key)
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string()
                        };
                        MediaPlayer {
                            identity: text("identity"),
                            track_title: text("trackTitle"),
                            track_artist: text("trackArtist"),
                            track_album: text("trackAlbum"),
                            track_art_url: text("trackArtUrl"),
                            is_playing: item
                                .get("isPlaying")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            position: item
                                .get("position")
                                .and_then(Value::as_f64)
                                .unwrap_or(0.0),
                            length: item
                                .get("length")
                                .and_then(Value::as_f64)
                                .unwrap_or(0.0),
                            position_supported: item
                                .get("positionSupported")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            length_supported: item
                                .get("lengthSupported")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        }
                    });
                self.media_position = self
                    .media_current
                    .as_ref()
                    .filter(|cur| cur.position_supported)
                    .map(|cur| cur.position)
                    .unwrap_or(0.0);
                self.media_length = self
                    .media_current
                    .as_ref()
                    .filter(|cur| cur.length_supported)
                    .map(|cur| cur.length)
                    .unwrap_or(0.0);
                true
            }
            "stats" => {
                let field = |key: &str| msg.get(key).and_then(Value::as_i64).unwrap_or(-1);
                self.stats_cpu = field("cpu");
                self.stats_mem = field("mem");
                self.stats_disk = field("disk");
                self.stats_gpu = field("gpu");
                true
            }
            "idle" => {
                self.idle_stay_awake = msg
                    .get("stay_awake")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.idle_stay_awake);
                true
            }
            "bluetooth" => {
                self.bluetooth.available = msg
                    .get("available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.bluetooth.enabled = self.bluetooth.available
                    && msg
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                self.bluetooth.adapter = msg
                    .get("adapter")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.bluetooth.address = msg
                    .get("address")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                true
            }
            "visualizer" => {
                if let Some(mode) = msg.get("mode").and_then(Value::as_str) {
                    self.vis_mode = mode.to_string();
                }
                if let Some(bars) = msg.get("bars").and_then(Value::as_i64) {
                    self.vis_bars = bars;
                }
                if let Some(fps) = msg.get("fps").and_then(Value::as_i64) {
                    self.vis_fps = fps;
                }
                if let Some(smoothing) = msg.get("wave_smoothing").and_then(Value::as_f64) {
                    self.vis_wave_smoothing = smoothing;
                }
                self.vis_available = msg
                    .get("sharkvis_available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || msg
                        .get("cava_available")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                true
            }
            _ => false,
        }
    }

    fn apply_theme(&mut self, msg: &Value) {
        let roles = msg.get("roles");
        let role = |key: &str, fallback: &str| -> String {
            let lookup = |name: &str| {
                roles
                    .and_then(|r| r.get(name))
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
            };
            if let Some(value) = lookup(key) {
                return value.to_string();
            }
            for alias in [theme_camel(key), theme_snake(key)] {
                if let Some(value) = lookup(&alias) {
                    return value.to_string();
                }
            }
            fallback.to_string()
        };
        self.theme.dark = msg
            .get("darkMode")
            .and_then(Value::as_bool)
            .unwrap_or(self.theme.dark);
        let bg = role("background", "#111111");
        self.theme.bg = Color::from_hex(&bg, 1.0);
        self.theme.fg = Color::from_hex(&role("on_surface", "#ffffff"), 1.0);
        self.theme.outline = Color::from_hex(&role("primary", "#ffffff"), 1.0);
        self.theme.border = Color::from_hex(&role("outline_variant", "#444444"), 1.0);
        self.theme.border_strong = Color::from_hex(&role("outline", "#888888"), 1.0);
        self.theme.muted = Color::from_hex(&role("on_surface_variant", "#888888"), 1.0);
        self.theme.muted2 = Color::from_hex(&role("outline", "#888888"), 1.0);
        self.theme.surface_container_low =
            Color::from_hex(&role("surface_container_low", "#1c1b1c"), 1.0);
        self.theme.surface_container =
            Color::from_hex(&role("surface_container", "#201f20"), 1.0);
        self.theme.surface_container_high =
            Color::from_hex(&role("surface_container_high", "#2b2a2a"), 1.0);
        self.theme.surface_container_highest =
            Color::from_hex(&role("surface_container_highest", "#363435"), 1.0);
        self.theme.on_surface = Color::from_hex(&role("on_surface", "#e6e1e1"), 1.0);
        self.theme.on_surface_variant =
            Color::from_hex(&role("on_surface_variant", "#cbc5ca"), 1.0);
        self.theme.outline_role = Color::from_hex(&role("outline", "#948f94"), 1.0);
        self.theme.outline_variant_role =
            Color::from_hex(&role("outline_variant", "#49464a"), 1.0);
        self.theme.primary = Color::from_hex(&role("primary", "#cbc4cb"), 1.0);
        self.theme.on_primary = Color::from_hex(&role("on_primary", "#322f34"), 1.0);
        self.theme.secondary = Color::from_hex(&role("secondary", "#cac5c8"), 1.0);
        self.theme.secondary_container =
            Color::from_hex(&role("secondary_container", "#4d4b4d"), 1.0);
        self.theme.on_secondary_container =
            Color::from_hex(&role("on_secondary_container", "#ece6e9"), 1.0);
        self.theme.error = Color::from_hex("#ff5555", 1.0);
        self.theme.error_container =
            Color::from_hex(&role("error_container", "#93000a"), 1.0);
        self.theme.on_error_container =
            Color::from_hex(&role("on_error_container", "#ffdad6"), 1.0);
        self.theme.tertiary = Color::from_hex(&role("tertiary", "#7dd2c9"), 1.0);
        if let Some(theme) = msg.get("iconTheme").and_then(Value::as_str) {
            if !theme.is_empty() {
                self.theme.icon_theme = theme.to_string();
            }
        }
        self.refresh_bg_alpha();
    }

    fn refresh_bg_alpha(&mut self) {
        let alpha = self.theme.surface_alpha();
        let base = Color {
            a: 255,
            ..self.theme.bg
        };
        self.theme.bg = base.with_alpha(alpha);
    }

    fn apply_niri_event(&mut self, event: &Value) {
        self.niri_available = true;
        if let Some(changed) = event.get("WorkspacesChanged") {
            self.workspaces = parse_workspaces(changed.get("workspaces"));
            return;
        }
        if let Some(activated) = event.get("WorkspaceActivated") {
            let id = activated.get("id").and_then(Value::as_i64).unwrap_or(-1);
            let focused = activated
                .get("focused")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if focused {
                for ws in &mut self.workspaces {
                    ws.is_focused = ws.id == id;
                }
            }
            return;
        }
        if let Some(changed) = event.get("WorkspaceActiveWindowChanged") {
            let ws_id = changed
                .get("workspace_id")
                .and_then(Value::as_i64)
                .unwrap_or(-1);
            let active = changed.get("active_window_id").and_then(Value::as_i64);
            if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == ws_id) {
                ws.active_window_id = active;
            }
            return;
        }
        if let Some(urgency) = event.get("WorkspaceUrgencyChanged") {
            let id = urgency.get("id").and_then(Value::as_i64).unwrap_or(-1);
            let urgent = urgency
                .get("urgent")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == id) {
                ws.is_urgent = urgent;
            }
            return;
        }
        if let Some(changed) = event.get("WindowsChanged") {
            self.windows = parse_windows(changed.get("windows"));
            return;
        }
        if let Some(changed) = event.get("WindowOpenedOrChanged") {
            if let Some(window) = changed.get("window") {
                if let Some(parsed) = parse_window(window) {
                    if let Some(existing) = self.windows.iter_mut().find(|w| w.id == parsed.id) {
                        *existing = parsed.clone();
                    } else {
                        self.windows.push(parsed.clone());
                    }
                    if parsed.is_focused {
                        for w in &mut self.windows {
                            if w.id != parsed.id {
                                w.is_focused = false;
                            }
                        }
                    }
                }
            }
            return;
        }
        if let Some(changed) = event.get("WindowClosed") {
            let id = changed.get("id").and_then(Value::as_i64).unwrap_or(-1);
            self.windows.retain(|w| w.id != id);
            return;
        }
        if let Some(changed) = event.get("WindowFocusChanged") {
            let id = changed.get("id").and_then(Value::as_i64);
            for w in &mut self.windows {
                w.is_focused = Some(w.id) == id;
            }
            return;
        }
        if event.get("WindowUrgencyChanged").is_some() {
            return;
        }
        if let Some(changed) = event.get("KeyboardLayoutsChanged") {
            if let Some(layouts) = changed.get("keyboard_layouts") {
                self.layout_names = layouts
                    .get("names")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                self.layout_current = layouts
                    .get("current_idx")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
            }
            return;
        }
        if let Some(changed) = event.get("KeyboardLayoutSwitched") {
            self.layout_current = changed
                .get("idx")
                .and_then(Value::as_u64)
                .unwrap_or(self.layout_current as u64) as usize;
            return;
        }
        if let Some(changed) = event.get("OverviewOpenedOrClosed") {
            self.overview_open = changed
                .get("is_open")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
    }
}

fn theme_camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for (i, part) in name.split('_').enumerate() {
        if i == 0 {
            out.push_str(part);
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn theme_snake(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_uppercase() {
            out.push('_');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_screen(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn parse_workspaces(value: Option<&Value>) -> Vec<Workspace> {
    value
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    Some(Workspace {
                        idx: item.get("idx").and_then(Value::as_i64)?,
                        id: item.get("id").and_then(Value::as_i64)?,
                        is_focused: item
                            .get("is_focused")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        is_urgent: item
                            .get("is_urgent")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        active_window_id: item.get("active_window_id").and_then(Value::as_i64),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_windows(value: Option<&Value>) -> Vec<Window> {
    value
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(parse_window).collect())
        .unwrap_or_default()
}

fn parse_window(item: &Value) -> Option<Window> {
    Some(Window {
        id: item.get("id").and_then(Value::as_i64)?,
        title: item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        app_id: item
            .get("app_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        is_focused: item
            .get("is_focused")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub fn wifi_icon(sig: i32) -> &'static str {
    const NAMES: [&str; 5] = [
        "wifi-none",
        "wifi-weak",
        "wifi-ok",
        "wifi-good",
        "wifi-excellent",
    ];
    let mut idx = (sig / 20).clamp(0, 4) as usize;
    if sig >= 100 {
        idx = 4;
    } else if sig == 0 {
        idx = 0;
    }
    NAMES[idx]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisMode {
    Bars,
    Wave,
    Oscilloscope,
}

impl VisMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            VisMode::Bars => "bars",
            VisMode::Wave => "wave",
            VisMode::Oscilloscope => "oscilloscope",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "bars" => Some(VisMode::Bars),
            "wave" => Some(VisMode::Wave),
            "oscilloscope" => Some(VisMode::Oscilloscope),
            _ => None,
        }
    }

    pub fn next(&self) -> Self {
        match self {
            VisMode::Bars => VisMode::Wave,
            VisMode::Wave => VisMode::Oscilloscope,
            VisMode::Oscilloscope => VisMode::Bars,
        }
    }
}

#[derive(Clone, Debug)]
pub struct VisSettings {
    pub mode: VisMode,
    pub bars: i64,
    pub width: i64,
    pub thickness: i64,
    pub fps: i64,
    pub wave_smoothing: f64,
    pub topbar: bool,
    pub follow_music: bool,
}

impl Default for VisSettings {
    fn default() -> Self {
        VisSettings {
            mode: VisMode::Bars,
            bars: 48,
            width: 140,
            thickness: 1,
            fps: 15,
            wave_smoothing: 0.5,
            topbar: false,
            follow_music: false,
        }
    }
}

impl VisSettings {
    pub fn render_fps(&self) -> i64 {
        let effective = self.fps.clamp(1, 60);
        effective.min(30)
    }

    pub fn bar_pixel_width(&self) -> f32 {
        (self.bars * (self.thickness + 1) - 1) as f32
    }

    pub fn display_width(&self) -> f32 {
        match self.mode {
            VisMode::Bars => self.bar_pixel_width(),
            VisMode::Oscilloscope => 30.0,
            VisMode::Wave => self.width as f32,
        }
    }

    pub fn load_from_settings(&mut self) -> bool {
        let doc = crate::settings::load();
        let mut changed = false;
        if let Some(mode) = crate::settings::get_str(&doc, "visualizer", "mode") {
            if let Some(parsed) = VisMode::parse(mode) {
                if self.mode != parsed {
                    self.mode = parsed;
                    changed = true;
                }
            }
        }
        if let Some(bars) = crate::settings::get_i64(&doc, "visualizer", "bars") {
            if [24, 32, 48, 64].contains(&bars) && self.bars != bars {
                self.bars = bars;
                changed = true;
            }
        }
        if let Some(width) = crate::settings::get_i64(&doc, "visualizer", "width") {
            if [80, 100, 120, 140, 160, 180, 200, 240].contains(&width) && self.width != width {
                self.width = width;
                changed = true;
            }
        }
        if let Some(thickness) = crate::settings::get_i64(&doc, "visualizer", "thickness") {
            if [1, 2, 3, 4].contains(&thickness) && self.thickness != thickness {
                self.thickness = thickness;
                changed = true;
            }
        }
        if let Some(fps) = crate::settings::get_i64(&doc, "visualizer", "fps") {
            let clamped = fps.clamp(1, 60);
            if self.fps != clamped {
                self.fps = clamped;
                changed = true;
            }
        }
        if let Some(smoothing) = crate::settings::get_f64(&doc, "visualizer", "waveSmoothing") {
            if (0.0..=0.95).contains(&smoothing) && (self.wave_smoothing - smoothing).abs() > 1e-6 {
                self.wave_smoothing = smoothing;
                changed = true;
            }
        }
        if let Some(topbar) = crate::settings::get_bool(&doc, "visualizer", "topbar") {
            if self.topbar != topbar {
                self.topbar = topbar;
                changed = true;
            }
        }
        if let Some(follow) = crate::settings::get_bool(&doc, "visualizer", "followMusic") {
            if self.follow_music != follow {
                self.follow_music = follow;
                changed = true;
            }
        }
        changed
    }

    pub fn persist(&self, key: &str) {
        match key {
            "mode" => {
                crate::settings::set_str("visualizer", "mode", self.mode.as_str());
            }
            "bars" => {
                crate::settings::set_i64("visualizer", "bars", self.bars);
            }
            "width" => {
                crate::settings::set_i64("visualizer", "width", self.width);
            }
            "thickness" => {
                crate::settings::set_i64("visualizer", "thickness", self.thickness);
            }
            "fps" => {
                crate::settings::set_i64("visualizer", "fps", self.fps);
            }
            "waveSmoothing" => {
                crate::settings::set_f64("visualizer", "waveSmoothing", self.wave_smoothing);
            }
            "topbar" => {
                crate::settings::set_bool("visualizer", "topbar", self.topbar);
            }
            "followMusic" => {
                crate::settings::set_bool("visualizer", "followMusic", self.follow_music);
            }
            _ => {}
        }
    }

    pub fn cava_conf_text(&self) -> String {
        format!(
            "[general]\nbars = {}\nframerate = {}\n[input]\nmethod = pulse\nsource = auto\n[output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\nascii_max_range = 100\nbar_delimiter = 59\nframe_delimiter = 10\n",
            self.bars,
            self.render_fps()
        )
    }

    pub fn command(&self) -> String {
        let cfg = crate::cache_dir().join("sharkshell/cava.conf");
        let cfg = cfg.to_string_lossy();
        let mode = self.mode.as_str();
        let fps = self.render_fps();
        let bars = self.bars;
        format!(
            "if [ -x \"/mnt/ssd/My-Files/Projects/linux stuff/sharkvis/target/release/sharkvis\" ]; then exec \"/mnt/ssd/My-Files/Projects/linux stuff/sharkvis/target/release/sharkvis\" --raw --raw-mode \"{mode}\" --bars {bars} --fps {fps}; elif command -v sharkvis >/dev/null 2>&1; then exec sharkvis --raw --raw-mode \"{mode}\" --bars {bars} --fps {fps}; fi; if command -v cava >/dev/null 2>&1; then exec cava -p \"{cfg}\"; fi; exit 0"
        )
    }

    pub fn stabilize(&self, prev: &[f64], next: &[f64]) -> Vec<f64> {
        if next.is_empty() {
            return next.to_vec();
        }
        let s = self.wave_smoothing.clamp(0.0, 0.95);
        if s <= 0.0 {
            return next.to_vec();
        }
        let k = s.powf(60.0 / self.render_fps() as f64);
        let same = prev.len() == next.len();
        next.iter()
            .enumerate()
            .map(|(i, &target)| {
                let base = if same { prev[i] } else { target };
                base + (target - base) * (1.0 - k)
            })
            .collect()
    }

    pub fn cycle_mode(&mut self) {
        self.mode = self.mode.next();
        self.persist("mode");
    }
}

pub fn write_cava_conf(settings: &VisSettings) -> std::io::Result<()> {
    let dir = crate::cache_dir().join("sharkshell");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("cava.conf"), settings.cava_conf_text())
}

pub fn clamp_pct(value: i64) -> i64 {
    value.clamp(0, 100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn theme_parses_error_container_roles() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "theme",
            "roles": {
                "error_container": "#123456",
                "on_error_container": "#abcdef"
            }
        })));
        assert_eq!(state.theme.error_container, Color::from_hex("#123456", 1.0));
        assert_eq!(state.theme.on_error_container, Color::from_hex("#abcdef", 1.0));
    }

    #[test]
    fn bluetooth_snapshot_parses_availability_and_power() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "bluetooth",
            "available": true,
            "enabled": true,
            "adapter": "/org/bluez/hci0",
            "address": "AA:BB:CC:DD:EE:FF"
        })));
        assert!(state.bluetooth.available);
        assert!(state.bluetooth.enabled);
        assert_eq!(state.bluetooth.adapter, "/org/bluez/hci0");
        assert!(state.apply_message(&json!({
            "type": "bluetooth",
            "available": false,
            "enabled": true
        })));
        assert!(!state.bluetooth.available);
        assert!(!state.bluetooth.enabled);
    }

    #[test]
    fn ui_state_parses_slider_drag_count() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "control_slider_drags": 2
        })));
        assert_eq!(state.control_slider_drags, 2);
        assert!(!state.apply_message(&json!({
            "type": "ui_state",
            "control_slider_drags": 2
        })));
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "control_slider_drags": 0
        })));
        assert_eq!(state.control_slider_drags, 0);
    }
}
