use std::borrow::Cow;
use std::collections::HashMap;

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

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub outline: Color,
    pub border: Color,
    pub border_strong: Color,
    pub muted: Color,
    pub muted2: Color,
    pub surface: Color,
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
    pub cover_path: String,
    pub cover_ratio: f64,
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
            surface: Color::rgba(0x14, 0x13, 0x13, 255),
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
            error: Color::rgba(0xff, 0xb4, 0xab, 255),
            error_container: Color::rgba(0x93, 0x00, 0x0a, 255),
            on_error_container: Color::rgba(0xff, 0xda, 0xd6, 255),
            tertiary: Color::rgba(0x7d, 0xd2, 0xc9, 255),
            dark: true,
            icon_theme: "sharkshell-material".to_string(),
            transparent: false,
            transparency_amount: 0.15,
            corner: 16.0,
            cover_path: String::new(),
            cover_ratio: 1.0,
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LauncherResult {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec_string: String,
    pub positions: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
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
    pub power_open: bool,
    pub power_close_pending: bool,
    pub launcher_open: bool,
    pub launcher_close_pending: bool,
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
            power_open: false,
            power_close_pending: false,
            launcher_open: false,
            launcher_close_pending: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub idx: i64,
    pub id: i64,
    pub is_focused: bool,
    pub is_urgent: bool,
    pub active_window_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub id: i64,
    pub title: String,
    pub app_id: String,
    pub is_focused: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioStream {
    pub id: i64,
    pub name: String,
    pub level: f64,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioState {
    pub vol: i32,
    pub muted: bool,
    pub mic_vol: i32,
    pub mic_muted: bool,
    pub streams: Vec<AudioStream>,
    pub has_streams: bool,
}

impl Default for AudioState {
    fn default() -> Self {
        AudioState {
            vol: -1,
            muted: false,
            mic_vol: -1,
            mic_muted: false,
            streams: Vec::new(),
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

#[derive(Clone, Debug, Default, PartialEq)]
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

impl MediaPlayer {
    pub fn same_content(&self, other: &Self) -> bool {
        self.identity == other.identity
            && self.track_title == other.track_title
            && self.track_artist == other.track_artist
            && self.track_album == other.track_album
            && self.track_art_url == other.track_art_url
            && self.is_playing == other.is_playing
            && self.length == other.length
            && self.position_supported == other.position_supported
            && self.length_supported == other.length_supported
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BluetoothState {
    pub available: bool,
    pub enabled: bool,
    pub adapter: String,
    pub address: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub sig: i32,
    pub secure: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EthDevice {
    pub name: String,
    pub state: String,
}

#[derive(Clone, Debug)]
pub struct DaemonState {
    pub bluetooth: BluetoothState,
    pub audio: AudioState,
    pub theme: Theme,
    pub ui: BarUi,
    pub locked: bool,
    pub control_slider_drags: i64,
    pub notif_count: i64,
    pub net_kind: String,
    pub net_sig: i32,
    pub net_ssid: String,
    pub net_active_ssid: String,
    pub net_radio: String,
    pub net_wifi_present: bool,
    pub net_eth: Vec<EthDevice>,
    pub net_networks: Vec<WifiNetwork>,
    pub net_known_ssids: Vec<String>,
    pub net_scanning: bool,
    pub net_connecting: String,
    pub net_last_error: String,
    pub net_failed_ssid: String,
    pub net_wifi_pending: String,
    pub net_eth_pending: HashMap<String, bool>,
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
    pub brightness_available: bool,
    pub brightness: f32,
    pub keyboard_brightness_available: bool,
    pub keyboard_brightness: f32,
    pub perf_mode: String,
    pub perf_has_performance: bool,
    pub perf_degraded: bool,
    pub rgb_enabled: bool,
    pub rgb_available: bool,
    pub wallpaper_pause_mode: String,
    pub wallpaper_path: String,
    pub wallpaper_lock_path: String,
    pub wallpaper_pos_x: f64,
    pub wallpaper_pos_y: f64,
    pub wallpaper_lock_pos_x: f64,
    pub wallpaper_lock_pos_y: f64,
    pub avatar_path: String,
    pub blur_radius: f32,
    pub lock_blur_enabled: bool,
    pub idle_dimmed: bool,
    pub idle_dim_ratio: f64,
    pub idle_screen_is_off: bool,
    pub idle_wake_held: bool,
    pub idle_wake_guard: bool,
    pub idle_stay_awake: bool,
    pub vis_mode: String,
    pub vis_bars: i64,
    pub vis_width: i64,
    pub vis_thickness: i64,
    pub vis_fps: i64,
    pub vis_effective_fps: i64,
    pub vis_render_fps: i64,
    pub vis_wave_smoothing: f64,
    pub vis_topbar: bool,
    pub vis_follow_music: bool,
    pub vis_sharkvis_available: bool,
    pub vis_cava_available: bool,
    pub vis_available: bool,
    pub settings_ready: bool,
    pub settings_invalid: bool,
    pub settings_revision: i64,
    pub settings_data: Value,
    pub launcher_pinned_ids: Vec<String>,
    pub launcher_query: String,
    pub launcher_results: Vec<LauncherResult>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NetFingerprint {
    pub kind: String,
    pub sig: i32,
    pub ssid: String,
    pub active_ssid: String,
    pub radio: String,
    pub wifi_present: bool,
    pub eth: Vec<EthDevice>,
    pub networks: Vec<WifiNetwork>,
    pub known_ssids: Vec<String>,
    pub scanning: bool,
    pub connecting: String,
    pub last_error: String,
    pub failed_ssid: String,
    pub wifi_pending: String,
    pub eth_pending: HashMap<String, bool>,
}

impl DaemonState {
    pub fn net_fingerprint(&self) -> NetFingerprint {
        NetFingerprint {
            kind: self.net_kind.clone(),
            sig: self.net_sig,
            ssid: self.net_ssid.clone(),
            active_ssid: self.net_active_ssid.clone(),
            radio: self.net_radio.clone(),
            wifi_present: self.net_wifi_present,
            eth: self.net_eth.clone(),
            networks: self.net_networks.clone(),
            known_ssids: self.net_known_ssids.clone(),
            scanning: self.net_scanning,
            connecting: self.net_connecting.clone(),
            last_error: self.net_last_error.clone(),
            failed_ssid: self.net_failed_ssid.clone(),
            wifi_pending: self.net_wifi_pending.clone(),
            eth_pending: self.net_eth_pending.clone(),
        }
    }
}

impl Default for DaemonState {
    fn default() -> Self {
        DaemonState {
            bluetooth: BluetoothState::default(),
            audio: AudioState::default(),
            theme: Theme::default(),
            ui: BarUi::default(),
            locked: false,
            control_slider_drags: 0,
            notif_count: 0,
            net_kind: "off".to_string(),
            net_sig: 0,
            net_ssid: String::new(),
            net_active_ssid: String::new(),
            net_radio: String::new(),
            net_wifi_present: false,
            net_eth: Vec::new(),
            net_networks: Vec::new(),
            net_known_ssids: Vec::new(),
            net_scanning: false,
            net_connecting: String::new(),
            net_last_error: String::new(),
            net_failed_ssid: String::new(),
            net_wifi_pending: String::new(),
            net_eth_pending: HashMap::new(),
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
            brightness_available: false,
            brightness: -1.0,
            keyboard_brightness_available: false,
            keyboard_brightness: -1.0,
            perf_mode: "balanced".to_string(),
            perf_has_performance: false,
            perf_degraded: false,
            rgb_enabled: false,
            rgb_available: false,
            wallpaper_pause_mode: "off".to_string(),
            wallpaper_path: String::new(),
            wallpaper_lock_path: String::new(),
            wallpaper_pos_x: 0.5,
            wallpaper_pos_y: 0.5,
            wallpaper_lock_pos_x: 0.5,
            wallpaper_lock_pos_y: 0.5,
            avatar_path: String::new(),
            blur_radius: 16.0,
            lock_blur_enabled: true,
            idle_dimmed: false,
            idle_dim_ratio: 0.3,
            idle_screen_is_off: false,
            idle_wake_held: false,
            idle_wake_guard: false,
            idle_stay_awake: false,
            vis_mode: "bars".to_string(),
            vis_bars: 48,
            vis_width: 140,
            vis_thickness: 1,
            vis_fps: 15,
            vis_effective_fps: 15,
            vis_render_fps: 15,
            vis_wave_smoothing: 0.5,
            vis_topbar: false,
            vis_follow_music: false,
            vis_sharkvis_available: false,
            vis_cava_available: false,
            vis_available: false,
            settings_ready: false,
            settings_invalid: false,
            settings_revision: 0,
            settings_data: Value::Object(serde_json::Map::new()),
            launcher_pinned_ids: Vec::new(),
            launcher_query: String::new(),
            launcher_results: Vec::new(),
        }
    }
}

impl DaemonState {
    pub fn focused_window(&self) -> Option<&Window> {
        self.windows.iter().find(|w| w.is_focused)
    }

    pub fn language_label(&self) -> String {
        self.language_label_cow().into_owned()
    }

    pub fn language_label_cow(&self) -> Cow<'_, str> {
        let raw = self
            .layout_names
            .get(self.layout_current)
            .map(String::as_str)
            .unwrap_or("");
        let token = raw
            .split(|c: char| c.is_whitespace() || c == '(')
            .next()
            .unwrap_or("");
        if token.is_empty() {
            return Cow::Borrowed("?");
        }
        if token
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("slovak"))
        {
            return Cow::Borrowed("sk");
        }
        if token
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("english"))
        {
            return Cow::Borrowed("us");
        }
        if token.chars().any(char::is_uppercase) {
            Cow::Owned(token.to_lowercase())
        } else {
            Cow::Borrowed(token)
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

    fn settings_state_snapshot(&self) -> (bool, bool, i64, Value) {
        (
            self.settings_ready,
            self.settings_invalid,
            self.settings_revision,
            self.settings_data.clone(),
        )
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
            "niri" => msg
                .get("event")
                .map(|event| self.apply_niri_event(event))
                .unwrap_or(false),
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
                self.net_ssid = msg
                    .get("ssid")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let active_ssid = msg
                    .get("active_ssid")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                self.net_active_ssid = if active_ssid.is_empty() {
                    self.net_ssid.clone()
                } else {
                    active_ssid.to_string()
                };
                self.net_radio = msg
                    .get("radio")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.net_wifi_present = msg
                    .get("wifi_present")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.net_eth = msg
                    .get("eth")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(|item| {
                                let name = item.get("name").and_then(Value::as_str)?;
                                Some(EthDevice {
                                    name: name.to_string(),
                                    state: item
                                        .get("state")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.net_networks = msg
                    .get("networks")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(|item| {
                                let ssid = item.get("ssid").and_then(Value::as_str)?;
                                Some(WifiNetwork {
                                    ssid: ssid.to_string(),
                                    sig: item.get("sig").and_then(Value::as_i64).unwrap_or(0)
                                        as i32,
                                    secure: item
                                        .get("secure")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                    active: item
                                        .get("active")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.net_known_ssids = msg
                    .get("known_ssids")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                self.net_scanning = msg
                    .get("scanning")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.net_connecting = msg
                    .get("connecting")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.net_last_error = msg
                    .get("last_error")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.net_failed_ssid = msg
                    .get("failed_ssid")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.net_wifi_pending = msg
                    .get("wifi_pending")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.net_eth_pending = msg
                    .get("eth_pending")
                    .and_then(Value::as_object)
                    .map(|object| {
                        object
                            .iter()
                            .filter_map(|(key, value)| {
                                value.as_bool().map(|on| (key.clone(), on))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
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
                self.ui.launcher_open = msg
                    .get("launcher_open")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.launcher_open);
                self.ui.launcher_close_pending = msg
                    .get("launcher_close_pending")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.launcher_close_pending);
                true
            }
            "bar_lock" => {
                self.locked = msg.get("locked").and_then(Value::as_bool).unwrap_or(false);
                true
            }
            "ui_state" => {
                let old_slider = self.control_slider_drags;
                let old_locked = self.locked;
                let old_power_open = self.ui.power_open;
                let old_power_pending = self.ui.power_close_pending;
                let old_launcher_open = self.ui.launcher_open;
                let old_launcher_pending = self.ui.launcher_close_pending;
                if let Some(next) = msg.get("control_slider_drags").and_then(Value::as_i64) {
                    self.control_slider_drags = next;
                }
                if let Some(locked) = msg.get("locked").and_then(Value::as_bool) {
                    self.locked = locked;
                }
                if let Some(open) = msg.get("power_open").and_then(Value::as_bool) {
                    self.ui.power_open = open;
                }
                if let Some(pending) = msg.get("power_close_pending").and_then(Value::as_bool) {
                    self.ui.power_close_pending = pending;
                }
                if let Some(open) = msg.get("launcher_open").and_then(Value::as_bool) {
                    self.ui.launcher_open = open;
                }
                if let Some(pending) = msg.get("launcher_close_pending").and_then(Value::as_bool) {
                    self.ui.launcher_close_pending = pending;
                }
                self.control_slider_drags != old_slider
                    || self.locked != old_locked
                    || self.ui.power_open != old_power_open
                    || self.ui.power_close_pending != old_power_pending
                    || self.ui.launcher_open != old_launcher_open
                    || self.ui.launcher_close_pending != old_launcher_pending
            }
            "launcher" => {
                let old_pins = std::mem::take(&mut self.launcher_pinned_ids);
                let old_query = std::mem::take(&mut self.launcher_query);
                let old_results = std::mem::take(&mut self.launcher_results);
                self.launcher_pinned_ids = msg
                    .get("pinnedIds")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                self.launcher_query = msg
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.launcher_results = msg
                    .get("results")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter(|item| item.is_object())
                            .map(|item| {
                                let text = |key: &str| {
                                    item.get(key)
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string()
                                };
                                let positions = item
                                    .get("positions")
                                    .and_then(Value::as_array)
                                    .map(|values| {
                                        values
                                            .iter()
                                            .filter_map(Value::as_u64)
                                            .filter_map(|value| usize::try_from(value).ok())
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                LauncherResult {
                                    id: text("id"),
                                    name: text("name"),
                                    icon: text("icon"),
                                    exec_string: text("execString"),
                                    positions,
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                old_pins != self.launcher_pinned_ids
                    || old_query != self.launcher_query
                    || old_results != self.launcher_results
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
                self.brightness_available = msg
                    .get("backlight_available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.brightness = msg
                    .get("backlight_bright")
                    .and_then(Value::as_f64)
                    .unwrap_or(-1.0) as f32;
                self.keyboard_brightness_available = msg
                    .get("keyboard_backlight_available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.keyboard_brightness = msg
                    .get("keyboard_backlight_bright")
                    .and_then(Value::as_f64)
                    .unwrap_or(-1.0) as f32;
                true
            }
            "brightness" => {
                let available = msg
                    .get("available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.brightness_available = available;
                self.brightness = if available {
                    msg.get("bright")
                        .and_then(Value::as_f64)
                        .unwrap_or(-1.0) as f32
                } else {
                    -1.0
                };
                true
            }
            "keyboard_brightness" => {
                let available = msg
                    .get("available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.keyboard_brightness_available = available;
                self.keyboard_brightness = if available {
                    msg.get("bright")
                        .and_then(Value::as_f64)
                        .unwrap_or(-1.0) as f32
                } else {
                    -1.0
                };
                true
            }
            "audio" => {
                if let Some(vol) = msg.get("vol").and_then(Value::as_i64) {
                    self.audio.vol = if vol < 0 { -1 } else { vol.clamp(0, 100) as i32 };
                }
                if let Some(muted) = msg.get("muted").and_then(Value::as_bool) {
                    self.audio.muted = muted;
                }
                if let Some(mic_vol) = msg.get("mic_vol").and_then(Value::as_i64) {
                    self.audio.mic_vol = if mic_vol < 0 {
                        -1
                    } else {
                        mic_vol.clamp(0, 100) as i32
                    };
                }
                if let Some(mic_muted) = msg.get("mic_muted").and_then(Value::as_bool) {
                    self.audio.mic_muted = mic_muted;
                }
                if let Some(streams) = msg.get("streams").and_then(Value::as_array) {
                    self.audio.streams = streams
                        .iter()
                        .filter_map(|item| {
                            let id = item.get("id").and_then(Value::as_i64)?;
                            Some(AudioStream {
                                id,
                                name: item
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                level: item
                                    .get("level")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.0)
                                    .clamp(0.0, 1.0),
                                muted: item
                                    .get("muted")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                            })
                        })
                        .collect();
                    self.audio.has_streams = !self.audio.streams.is_empty();
                }
                true
            }
            "perf" => {
                self.perf_mode = msg
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("balanced")
                    .to_string();
                self.perf_has_performance = msg
                    .get("has_performance")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.perf_degraded = msg
                    .get("degraded")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                true
            }
            "rgb" => {
                if let Some(enabled) = msg.get("enabled").and_then(Value::as_bool) {
                    self.rgb_enabled = enabled;
                }
                if let Some(available) = msg.get("available").and_then(Value::as_bool) {
                    self.rgb_available = available;
                }
                true
            }
            "wallpaper_state" => {
                if let Some(mode) = msg.get("pause_mode").and_then(Value::as_str) {
                    self.wallpaper_pause_mode = mode.to_string();
                }
                if let Some(path) = msg.get("path").and_then(Value::as_str) {
                    self.wallpaper_path = path.to_string();
                }
                if let Some(path) = msg.get("lock_path").and_then(Value::as_str) {
                    self.wallpaper_lock_path = path.to_string();
                }
                self.wallpaper_pos_x = parse_coord(msg.get("pos_x"), self.wallpaper_pos_x);
                self.wallpaper_pos_y = parse_coord(msg.get("pos_y"), self.wallpaper_pos_y);
                self.wallpaper_lock_pos_x =
                    parse_coord(msg.get("lock_pos_x"), self.wallpaper_lock_pos_x);
                self.wallpaper_lock_pos_y =
                    parse_coord(msg.get("lock_pos_y"), self.wallpaper_lock_pos_y);
                true
            }
            "avatar" => {
                let path = msg.get("path").and_then(Value::as_str);
                match path {
                    Some(path) if path != self.avatar_path => {
                        self.avatar_path = path.to_string();
                        true
                    }
                    _ => false,
                }
            }
            "blur" => {
                let radius = msg
                    .get("radius")
                    .and_then(Value::as_f64)
                    .filter(|value| value.is_finite());
                match radius {
                    Some(radius) => {
                        let next = radius.clamp(0.0, 32.0) as f32;
                        if (next - self.blur_radius).abs() > f32::EPSILON {
                            self.blur_radius = next;
                            true
                        } else {
                            false
                        }
                    }
                    None => false,
                }
            }
            "idle" => {
                if let Some(value) = msg.get("dimmed").and_then(Value::as_bool) {
                    self.idle_dimmed = value;
                }
                if let Some(value) = msg
                    .get("dim_ratio")
                    .and_then(Value::as_f64)
                    .filter(|value| value.is_finite())
                {
                    self.idle_dim_ratio = value;
                }
                if let Some(value) = msg.get("screen_is_off").and_then(Value::as_bool) {
                    self.idle_screen_is_off = value;
                }
                if let Some(value) = msg.get("wake_held").and_then(Value::as_bool) {
                    self.idle_wake_held = value;
                }
                if let Some(value) = msg.get("wake_guard").and_then(Value::as_bool) {
                    self.idle_wake_guard = value;
                }
                self.idle_stay_awake = msg
                    .get("stay_awake")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.idle_stay_awake);
                true
            }
            "ipc" => {
                let target = msg.get("target").and_then(Value::as_str).unwrap_or("");
                if target != "lock" {
                    return false;
                }
                match msg.get("action").and_then(Value::as_str).unwrap_or("") {
                    "toggleBlur" => {
                        self.lock_blur_enabled = !self.lock_blur_enabled;
                        true
                    }
                    "setBlur" => {
                        let next = msg
                            .get("args")
                            .and_then(Value::as_array)
                            .and_then(|args| args.first())
                            .and_then(Value::as_bool);
                        match next {
                            Some(value) if value != self.lock_blur_enabled => {
                                self.lock_blur_enabled = value;
                                true
                            }
                            _ => false,
                        }
                    }
                    _ => false,
                }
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
                if let Some(width) = msg.get("width").and_then(Value::as_i64) {
                    self.vis_width = width;
                }
                if let Some(thickness) = msg.get("thickness").and_then(Value::as_i64) {
                    self.vis_thickness = thickness;
                }
                if let Some(fps) = msg.get("fps").and_then(Value::as_i64) {
                    self.vis_fps = fps;
                }
                if let Some(fps) = msg.get("effective_fps").and_then(Value::as_i64) {
                    self.vis_effective_fps = fps;
                }
                if let Some(fps) = msg.get("render_fps").and_then(Value::as_i64) {
                    self.vis_render_fps = fps;
                }
                if let Some(smoothing) = msg.get("wave_smoothing").and_then(Value::as_f64) {
                    self.vis_wave_smoothing = smoothing;
                }
                if let Some(topbar) = msg.get("topbar").and_then(Value::as_bool) {
                    self.vis_topbar = topbar;
                }
                if let Some(follow) = msg.get("follow_music").and_then(Value::as_bool) {
                    self.vis_follow_music = follow;
                }
                if let Some(available) = msg.get("sharkvis_available").and_then(Value::as_bool) {
                    self.vis_sharkvis_available = available;
                }
                if let Some(available) = msg.get("cava_available").and_then(Value::as_bool) {
                    self.vis_cava_available = available;
                }
                self.vis_available = self.vis_sharkvis_available || self.vis_cava_available;
                true
            }
            "settings_state" => {
                let old = self.settings_state_snapshot();
                if let Some(ready) = msg.get("ready").and_then(Value::as_bool) {
                    self.settings_ready = ready;
                }
                if let Some(invalid) = msg.get("invalid").and_then(Value::as_bool) {
                    self.settings_invalid = invalid;
                }
                if let Some(revision) = msg.get("revision").and_then(Value::as_i64) {
                    self.settings_revision = revision;
                }
                if let Some(data) = msg.get("data") {
                    if data.is_object() {
                        self.settings_data = data.clone();
                    }
                }
                old != self.settings_state_snapshot()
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
        self.theme.surface = Color::from_hex(&role("surface", "#141313"), 1.0);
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
        self.theme.error = Color::from_hex(&role("error", "#ffb4ab"), 1.0);
        self.theme.error_container =
            Color::from_hex(&role("error_container", "#93000a"), 1.0);
        self.theme.on_error_container =
            Color::from_hex(&role("on_error_container", "#ffdad6"), 1.0);
        self.theme.tertiary = Color::from_hex(&role("tertiary", "#7dd2c9"), 1.0);
        if let Some(path) = msg.get("coverPath").and_then(Value::as_str) {
            self.theme.cover_path = path.to_string();
        }
        if let Some(ratio) = msg.get("coverRatio") {
            let parsed = ratio.as_f64().filter(|value| value.is_finite()).unwrap_or(0.0);
            self.theme.cover_ratio = if parsed > 0.0 { parsed } else { 1.0 };
        }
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

    fn apply_niri_event(&mut self, event: &Value) -> bool {
        let was_available = self.niri_available;
        self.niri_available = true;
        let mut changed = !was_available;
        if let Some(workspaces) = event.get("WorkspacesChanged") {
            let next = parse_workspaces(workspaces.get("workspaces"));
            changed |= next != self.workspaces;
            self.workspaces = next;
            return changed;
        }
        if let Some(activated) = event.get("WorkspaceActivated") {
            let id = activated.get("id").and_then(Value::as_i64).unwrap_or(-1);
            let focused = activated
                .get("focused")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if focused {
                for ws in &mut self.workspaces {
                    let next = ws.id == id;
                    if ws.is_focused != next {
                        ws.is_focused = next;
                        changed = true;
                    }
                }
            }
            return changed;
        }
        if let Some(active_changed) = event.get("WorkspaceActiveWindowChanged") {
            let ws_id = active_changed
                .get("workspace_id")
                .and_then(Value::as_i64)
                .unwrap_or(-1);
            let active = active_changed
                .get("active_window_id")
                .and_then(Value::as_i64);
            if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == ws_id) {
                if ws.active_window_id != active {
                    ws.active_window_id = active;
                    changed = true;
                }
            }
            return changed;
        }
        if let Some(urgency) = event.get("WorkspaceUrgencyChanged") {
            let id = urgency.get("id").and_then(Value::as_i64).unwrap_or(-1);
            let urgent = urgency
                .get("urgent")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == id) {
                if ws.is_urgent != urgent {
                    ws.is_urgent = urgent;
                    changed = true;
                }
            }
            return changed;
        }
        if let Some(windows) = event.get("WindowsChanged") {
            let next = parse_windows(windows.get("windows"));
            changed |= next != self.windows;
            self.windows = next;
            return changed;
        }
        if let Some(window_changed) = event.get("WindowOpenedOrChanged") {
            if let Some(window) = window_changed.get("window") {
                if let Some(parsed) = parse_window(window) {
                    if let Some(existing) = self.windows.iter_mut().find(|w| w.id == parsed.id) {
                        if *existing != parsed {
                            *existing = parsed.clone();
                            changed = true;
                        }
                    } else {
                        self.windows.push(parsed.clone());
                        changed = true;
                    }
                    if parsed.is_focused {
                        for w in &mut self.windows {
                            if w.id != parsed.id && w.is_focused {
                                w.is_focused = false;
                                changed = true;
                            }
                        }
                    }
                }
            }
            return changed;
        }
        if let Some(closed) = event.get("WindowClosed") {
            let id = closed.get("id").and_then(Value::as_i64).unwrap_or(-1);
            let before = self.windows.len();
            self.windows.retain(|w| w.id != id);
            return changed || self.windows.len() != before;
        }
        if let Some(focused) = event.get("WindowFocusChanged") {
            let id = focused.get("id").and_then(Value::as_i64);
            for w in &mut self.windows {
                let next = Some(w.id) == id;
                if w.is_focused != next {
                    w.is_focused = next;
                    changed = true;
                }
            }
            return changed;
        }
        if event.get("WindowUrgencyChanged").is_some() {
            return changed;
        }
        if let Some(layouts_changed) = event.get("KeyboardLayoutsChanged") {
            if let Some(layouts) = layouts_changed.get("keyboard_layouts") {
                let names: Vec<String> = layouts
                    .get("names")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let current = layouts
                    .get("current_idx")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                if names != self.layout_names || current != self.layout_current {
                    self.layout_names = names;
                    self.layout_current = current;
                    changed = true;
                }
            }
            return changed;
        }
        if let Some(switched) = event.get("KeyboardLayoutSwitched") {
            let next = switched
                .get("idx")
                .and_then(Value::as_u64)
                .unwrap_or(self.layout_current as u64) as usize;
            if next != self.layout_current {
                self.layout_current = next;
                changed = true;
            }
            return changed;
        }
        if let Some(overview) = event.get("OverviewOpenedOrClosed") {
            let next = overview
                .get("is_open")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if next != self.overview_open {
                self.overview_open = next;
                changed = true;
            }
        }
        changed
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

fn parse_coord(value: Option<&Value>, current: f64) -> f64 {
    value
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0))
        .unwrap_or(current)
}

fn parse_workspaces(value: Option<&Value>) -> Vec<Workspace> {
    let mut workspaces: Vec<Workspace> = value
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
        .unwrap_or_default();
    workspaces.sort_by_key(|ws| ws.idx);
    workspaces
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

pub const MAX_VIS_WAVE_HISTORY: usize = 2048;

pub fn wave_sample_count(width: f32) -> usize {
    width.floor().max(2.0) as usize
}

pub fn wave_window(history: &[f64], width: f32) -> &[f64] {
    let count = wave_sample_count(width);
    if history.len() > count {
        &history[history.len() - count..]
    } else {
        history
    }
}

pub fn trim_wave_history(history: &mut Vec<f64>) {
    if history.len() > MAX_VIS_WAVE_HISTORY {
        let len = history.len();
        history.drain(0..len - MAX_VIS_WAVE_HISTORY);
    }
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

    pub fn stabilize_into(&self, prev: &[f64], next: &[f64], out: &mut Vec<f64>) {
        out.clear();
        if next.is_empty() {
            return;
        }
        let s = self.wave_smoothing.clamp(0.0, 0.95);
        if s <= 0.0 {
            out.extend_from_slice(next);
            return;
        }
        let k = s.powf(60.0 / self.render_fps() as f64);
        let same = prev.len() == next.len();
        out.extend(next.iter().enumerate().map(|(i, &target)| {
            let base = if same { prev[i] } else { target };
            base + (target - base) * (1.0 - k)
        }));
    }

    pub fn cycle_mode(&mut self) {
        self.mode = self.mode.next();
        self.persist("mode");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn theme_parses_error_container_roles() {
        let mut state = DaemonState::default();
        assert_eq!(state.theme.surface, Color::from_hex("#141313", 1.0));
        assert_eq!(state.theme.error, Color::from_hex("#ffb4ab", 1.0));
        assert!(state.apply_message(&json!({
            "type": "theme",
            "roles": {
                "surface": "#010203",
                "error": "#112233",
                "error_container": "#123456",
                "on_error_container": "#abcdef"
            }
        })));
        assert_eq!(state.theme.surface, Color::from_hex("#010203", 1.0));
        assert_eq!(state.theme.error, Color::from_hex("#112233", 1.0));
        assert_eq!(state.theme.error_container, Color::from_hex("#123456", 1.0));
        assert_eq!(state.theme.on_error_container, Color::from_hex("#abcdef", 1.0));
        state.apply_message(&json!({
            "type": "theme",
            "roles": {}
        }));
        assert_eq!(state.theme.surface, Color::from_hex("#141313", 1.0));
        assert_eq!(state.theme.error, Color::from_hex("#ffb4ab", 1.0));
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

    #[test]
    fn audio_snapshot_clamps_volume_to_100() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "audio",
            "vol": 120,
            "mic_vol": 150,
            "streams": [
                {"id": 3, "name": "Firefox", "level": 1.7, "muted": false}
            ]
        })));
        assert_eq!(state.audio.vol, 100);
        assert_eq!(state.audio.mic_vol, 100);
        assert_eq!(state.audio.streams[0].level, 1.0);

        assert!(state.apply_message(&json!({
            "type": "audio",
            "vol": -1,
            "mic_vol": -1
        })));
        assert_eq!(state.audio.vol, -1);
        assert_eq!(state.audio.mic_vol, -1);
    }

    #[test]
    fn audio_snapshot_updates_volume_mic_and_streams() {
        let mut state = DaemonState::default();
        assert_eq!(state.audio.vol, -1);
        assert_eq!(state.audio.mic_vol, -1);
        assert!(!state.audio.has_streams);
        assert!(state.apply_message(&json!({
            "type": "audio",
            "vol": 55,
            "muted": true,
            "mic_vol": 70,
            "mic_muted": true,
            "streams": [
                {"id": 3, "name": "Firefox", "level": 0.42, "muted": false},
                {"id": 4, "name": "Music", "level": "bad", "muted": true}
            ]
        })));
        assert_eq!(state.audio.vol, 55);
        assert!(state.audio.muted);
        assert_eq!(state.audio.mic_vol, 70);
        assert!(state.audio.mic_muted);
        assert!(state.audio.has_streams);
        assert_eq!(state.audio.streams.len(), 2);
        assert_eq!(
            state.audio.streams[0],
            AudioStream {
                id: 3,
                name: "Firefox".to_string(),
                level: 0.42,
                muted: false,
            }
        );
        assert_eq!(state.audio.streams[1].id, 4);
        assert_eq!(state.audio.streams[1].level, 0.0);

        assert!(state.apply_message(&json!({
            "type": "audio",
            "vol": 10
        })));
        assert_eq!(state.audio.vol, 10);
        assert!(state.audio.muted);
        assert_eq!(state.audio.streams.len(), 2);
        assert!(state.audio.has_streams);

        assert!(state.apply_message(&json!({
            "type": "audio",
            "streams": [{"id": "bad"}]
        })));
        assert!(state.audio.streams.is_empty());
        assert!(!state.audio.has_streams);
        assert_eq!(state.audio.vol, 10);
    }

    #[test]
    fn net_snapshot_parses_full_state() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "net",
            "kind": "wifi",
            "sig": 62,
            "ssid": "Home",
            "radio": "enabled",
            "wifi_present": true,
            "eth": [
                {"name": "eth0", "state": "connected"},
                {"state": "weird"},
                {"name": "eth1"}
            ],
            "networks": [
                {"ssid": "Home", "sig": 60, "secure": true, "active": true},
                {"sig": 1},
                {"ssid": "Cafe"}
            ],
            "known_ssids": ["Home", "Cafe", 5],
            "scanning": true,
            "connecting": "Home",
            "last_error": "bad password",
            "failed_ssid": "Bad",
            "wifi_pending": "on",
            "eth_pending": {"eth0": true, "eth1": false, "eth2": "yes"}
        })));
        assert_eq!(state.net_kind, "wifi");
        assert_eq!(state.net_sig, 62);
        assert_eq!(state.net_ssid, "Home");
        assert_eq!(state.net_active_ssid, "Home");
        assert_eq!(state.net_radio, "enabled");
        assert!(state.net_wifi_present);
        assert_eq!(
            state.net_eth,
            vec![
                EthDevice {
                    name: "eth0".to_string(),
                    state: "connected".to_string(),
                },
                EthDevice {
                    name: "eth1".to_string(),
                    state: String::new(),
                },
            ]
        );
        assert_eq!(state.net_networks.len(), 2);
        assert_eq!(state.net_networks[0].ssid, "Home");
        assert_eq!(state.net_networks[0].sig, 60);
        assert!(state.net_networks[0].secure);
        assert!(state.net_networks[0].active);
        assert_eq!(state.net_networks[1].ssid, "Cafe");
        assert_eq!(state.net_networks[1].sig, 0);
        assert!(!state.net_networks[1].secure);
        assert!(!state.net_networks[1].active);
        assert_eq!(state.net_known_ssids, vec!["Home", "Cafe"]);
        assert!(state.net_scanning);
        assert_eq!(state.net_connecting, "Home");
        assert_eq!(state.net_last_error, "bad password");
        assert_eq!(state.net_failed_ssid, "Bad");
        assert_eq!(state.net_wifi_pending, "on");
        assert_eq!(state.net_eth_pending.len(), 2);
        assert_eq!(state.net_eth_pending.get("eth0"), Some(&true));
        assert_eq!(state.net_eth_pending.get("eth1"), Some(&false));
        assert_eq!(state.net_eth_pending.get("eth2"), None);

        assert!(state.apply_message(&json!({
            "type": "net",
            "ssid": "Fallback",
            "active_ssid": "Explicit"
        })));
        assert_eq!(state.net_kind, "off");
        assert_eq!(state.net_sig, 0);
        assert_eq!(state.net_active_ssid, "Explicit");
        assert_eq!(state.net_radio, "");
        assert!(!state.net_wifi_present);
        assert!(state.net_eth.is_empty());
        assert!(state.net_networks.is_empty());
        assert!(state.net_known_ssids.is_empty());
        assert!(!state.net_scanning);
        assert_eq!(state.net_connecting, "");
        assert_eq!(state.net_wifi_pending, "");
        assert!(state.net_eth_pending.is_empty());
    }

    #[test]
    fn stats_snapshot_parses_backlight_and_resets_when_absent() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "stats",
            "cpu": 12,
            "mem": 34,
            "disk": 56,
            "gpu": 78,
            "backlight_available": true,
            "backlight_bright": 0.625
        })));
        assert_eq!(state.stats_cpu, 12);
        assert_eq!(state.stats_mem, 34);
        assert_eq!(state.stats_disk, 56);
        assert_eq!(state.stats_gpu, 78);
        assert!(state.brightness_available);
        assert!((state.brightness - 0.625).abs() < 0.001);

        assert!(state.apply_message(&json!({
            "type": "stats",
            "backlight_available": false
        })));
        assert!(!state.brightness_available);
        assert_eq!(state.brightness, -1.0);
        assert_eq!(state.stats_cpu, -1);
        assert_eq!(state.stats_mem, -1);
        assert_eq!(state.stats_disk, -1);
        assert_eq!(state.stats_gpu, -1);

        assert!(state.apply_message(&json!({
            "type": "stats",
            "backlight_bright": 0.5
        })));
        assert!(!state.brightness_available);
        assert_eq!(state.brightness, 0.5);
    }

    #[test]
    fn keyboard_brightness_messages_update_stats_and_state() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "stats",
            "keyboard_backlight_available": true,
            "keyboard_backlight_bright": 0.5
        })));
        assert!(state.keyboard_brightness_available);
        assert!((state.keyboard_brightness - 0.5).abs() < 0.001);
        assert!(state.apply_message(&json!({
            "type": "stats",
            "keyboard_backlight_available": false
        })));
        assert!(!state.keyboard_brightness_available);
        assert_eq!(state.keyboard_brightness, -1.0);
        assert!(state.apply_message(&json!({
            "type": "keyboard_brightness",
            "available": true,
            "bright": 1.0
        })));
        assert!(state.keyboard_brightness_available);
        assert!((state.keyboard_brightness - 1.0).abs() < 0.001);
        assert!(state.apply_message(&json!({
            "type": "keyboard_brightness",
            "available": false
        })));
        assert!(!state.keyboard_brightness_available);
        assert_eq!(state.keyboard_brightness, -1.0);
    }

    #[test]
    fn brightness_message_updates_state_and_resets_when_unavailable() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "brightness",
            "available": true,
            "bright": 0.4
        })));
        assert!(state.brightness_available);
        assert!((state.brightness - 0.4).abs() < 0.001);
        assert!(state.apply_message(&json!({
            "type": "brightness",
            "available": false
        })));
        assert!(!state.brightness_available);
        assert_eq!(state.brightness, -1.0);
    }

    #[test]
    fn perf_rgb_wallpaper_and_idle_snapshots() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "perf",
            "mode": "performance",
            "has_performance": true,
            "degraded": true
        })));
        assert_eq!(state.perf_mode, "performance");
        assert!(state.perf_has_performance);
        assert!(state.perf_degraded);
        assert!(state.apply_message(&json!({"type": "perf"})));
        assert_eq!(state.perf_mode, "balanced");
        assert!(!state.perf_has_performance);
        assert!(!state.perf_degraded);

        assert!(state.apply_message(&json!({
            "type": "rgb",
            "enabled": true,
            "available": true
        })));
        assert!(state.rgb_enabled);
        assert!(state.rgb_available);
        assert!(state.apply_message(&json!({
            "type": "rgb",
            "enabled": false
        })));
        assert!(!state.rgb_enabled);
        assert!(state.rgb_available);
        assert!(state.apply_message(&json!({"type": "rgb"})));
        assert!(!state.rgb_enabled);
        assert!(state.rgb_available);

        assert!(state.apply_message(&json!({
            "type": "wallpaper_state",
            "pause_mode": "fullscreen"
        })));
        assert_eq!(state.wallpaper_pause_mode, "fullscreen");
        assert!(state.apply_message(&json!({"type": "wallpaper_state"})));
        assert_eq!(state.wallpaper_pause_mode, "fullscreen");
        assert!(state.apply_message(&json!({
            "type": "wallpaper_state",
            "pause_mode": ""
        })));
        assert_eq!(state.wallpaper_pause_mode, "");

        assert!(state.apply_message(&json!({
            "type": "idle",
            "stay_awake": true
        })));
        assert!(state.idle_stay_awake);
        assert!(state.apply_message(&json!({"type": "idle"})));
        assert!(state.idle_stay_awake);
        assert!(state.apply_message(&json!({
            "type": "idle",
            "stay_awake": false
        })));
        assert!(!state.idle_stay_awake);
    }

    #[test]
    fn visualizer_snapshot_parses_fields_and_availability() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "visualizer",
            "mode": "wave",
            "bars": 64,
            "width": 200,
            "thickness": 3,
            "fps": 30,
            "effective_fps": 12,
            "render_fps": 24,
            "wave_smoothing": 0.25,
            "topbar": true,
            "follow_music": true,
            "sharkvis_available": false,
            "cava_available": true
        })));
        assert_eq!(state.vis_mode, "wave");
        assert_eq!(state.vis_bars, 64);
        assert_eq!(state.vis_width, 200);
        assert_eq!(state.vis_thickness, 3);
        assert_eq!(state.vis_fps, 30);
        assert_eq!(state.vis_effective_fps, 12);
        assert_eq!(state.vis_render_fps, 24);
        assert_eq!(state.vis_wave_smoothing, 0.25);
        assert!(state.vis_topbar);
        assert!(state.vis_follow_music);
        assert!(!state.vis_sharkvis_available);
        assert!(state.vis_cava_available);
        assert!(state.vis_available);

        assert!(state.apply_message(&json!({
            "type": "visualizer",
            "sharkvis_available": true,
            "cava_available": false
        })));
        assert!(state.vis_available);
        assert_eq!(state.vis_mode, "wave");
        assert_eq!(state.vis_bars, 64);
        assert!(state.vis_sharkvis_available);
        assert!(!state.vis_cava_available);

        assert!(state.apply_message(&json!({
            "type": "visualizer",
            "sharkvis_available": false,
            "cava_available": false
        })));
        assert!(!state.vis_available);
    }

    #[test]
    fn settings_state_parses_and_reports_changes() {
        let mut state = DaemonState::default();
        assert!(!state.settings_ready);
        assert!(!state.settings_invalid);
        assert_eq!(state.settings_revision, 0);
        assert_eq!(state.settings_data, json!({}));

        let message = json!({
            "type": "settings_state",
            "ready": true,
            "invalid": false,
            "revision": 3,
            "data": {
                "quickSettings": {
                    "tiles": [{"id": "wifi", "span": 2, "slot": 0}]
                }
            }
        });
        assert!(state.apply_message(&message));
        assert!(state.settings_ready);
        assert!(!state.settings_invalid);
        assert_eq!(state.settings_revision, 3);
        assert_eq!(
            state.settings_data,
            json!({
                "quickSettings": {
                    "tiles": [{"id": "wifi", "span": 2, "slot": 0}]
                }
            })
        );
        assert!(!state.apply_message(&message));

        assert!(state.apply_message(&json!({
            "type": "settings_state",
            "ready": true,
            "invalid": false,
            "revision": 4,
            "data": {
                "quickSettings": {
                    "tiles": [{"id": "wifi", "span": 2, "slot": 0}]
                }
            }
        })));
        assert_eq!(state.settings_revision, 4);

        assert!(state.apply_message(&json!({
            "type": "settings_state",
            "invalid": true,
            "data": ["not", "an", "object"]
        })));
        assert!(state.settings_invalid);
        assert_eq!(state.settings_revision, 4);
        assert_eq!(
            state.settings_data,
            json!({
                "quickSettings": {
                    "tiles": [{"id": "wifi", "span": 2, "slot": 0}]
                }
            })
        );
        assert!(!state.apply_message(&json!({"type": "settings_state"})));
    }

    #[test]
    fn lock_state_defaults() {
        let state = DaemonState::default();
        assert_eq!(state.theme.cover_path, "");
        assert_eq!(state.theme.cover_ratio, 1.0);
        assert_eq!(state.wallpaper_path, "");
        assert_eq!(state.wallpaper_lock_path, "");
        assert_eq!(state.wallpaper_pos_x, 0.5);
        assert_eq!(state.wallpaper_pos_y, 0.5);
        assert_eq!(state.wallpaper_lock_pos_x, 0.5);
        assert_eq!(state.wallpaper_lock_pos_y, 0.5);
        assert_eq!(state.avatar_path, "");
        assert_eq!(state.blur_radius, 16.0);
        assert!(!state.idle_dimmed);
        assert_eq!(state.idle_dim_ratio, 0.3);
        assert!(!state.idle_screen_is_off);
        assert!(!state.idle_wake_held);
        assert!(!state.idle_wake_guard);
        assert!(!state.idle_stay_awake);
        assert!(!state.ui.power_open);
        assert!(!state.ui.power_close_pending);
        assert!(state.lock_blur_enabled);
    }

    #[test]
    fn wallpaper_state_parses_lock_fields_and_partial_updates() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "wallpaper_state",
            "path": "/wall.png",
            "lock_path": "/lock.png",
            "pos_x": 0.25,
            "pos_y": 0.75,
            "lock_pos_x": 0.1,
            "lock_pos_y": 0.9,
            "pause_mode": "window"
        })));
        assert_eq!(state.wallpaper_path, "/wall.png");
        assert_eq!(state.wallpaper_lock_path, "/lock.png");
        assert_eq!(state.wallpaper_pos_x, 0.25);
        assert_eq!(state.wallpaper_pos_y, 0.75);
        assert_eq!(state.wallpaper_lock_pos_x, 0.1);
        assert_eq!(state.wallpaper_lock_pos_y, 0.9);
        assert_eq!(state.wallpaper_pause_mode, "window");

        assert!(state.apply_message(&json!({
            "type": "wallpaper_state",
            "lock_path": "/other.png",
            "lock_pos_x": 0.4
        })));
        assert_eq!(state.wallpaper_path, "/wall.png");
        assert_eq!(state.wallpaper_lock_path, "/other.png");
        assert_eq!(state.wallpaper_pos_x, 0.25);
        assert_eq!(state.wallpaper_lock_pos_x, 0.4);
        assert_eq!(state.wallpaper_lock_pos_y, 0.9);
    }

    #[test]
    fn avatar_message_updates_path_only_when_present() {
        let mut state = DaemonState::default();
        assert!(!state.apply_message(&json!({"type": "avatar"})));
        assert_eq!(state.avatar_path, "");
        assert!(state.apply_message(&json!({"type": "avatar", "path": "/avatar.png"})));
        assert_eq!(state.avatar_path, "/avatar.png");
        assert!(!state.apply_message(&json!({"type": "avatar", "path": "/avatar.png"})));
        assert!(state.apply_message(&json!({"type": "avatar", "path": ""})));
        assert_eq!(state.avatar_path, "");
    }

    #[test]
    fn theme_cover_path_and_ratio_parse_with_positive_ratio_default() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "theme",
            "roles": {},
            "coverPath": "/cover.png",
            "coverRatio": 1.75
        })));
        assert_eq!(state.theme.cover_path, "/cover.png");
        assert_eq!(state.theme.cover_ratio, 1.75);

        assert!(state.apply_message(&json!({
            "type": "theme",
            "roles": {},
            "coverRatio": -2.0
        })));
        assert_eq!(state.theme.cover_path, "/cover.png");
        assert_eq!(state.theme.cover_ratio, 1.0);

        assert!(state.apply_message(&json!({
            "type": "theme",
            "roles": {},
            "coverRatio": 0.0
        })));
        assert_eq!(state.theme.cover_ratio, 1.0);

        assert!(state.apply_message(&json!({
            "type": "theme",
            "roles": {},
            "coverPath": "",
            "coverRatio": 2.5
        })));
        assert_eq!(state.theme.cover_path, "");
        assert_eq!(state.theme.cover_ratio, 2.5);
    }

    #[test]
    fn blur_radius_is_clamped_and_partial_updates_preserve_value() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({"type": "blur", "radius": 64})));
        assert_eq!(state.blur_radius, 32.0);
        assert!(state.apply_message(&json!({"type": "blur", "radius": -5.0})));
        assert_eq!(state.blur_radius, 0.0);
        assert!(state.apply_message(&json!({"type": "blur", "radius": 7.5})));
        assert_eq!(state.blur_radius, 7.5);
        assert!(!state.apply_message(&json!({"type": "blur", "radius": 7.5})));
        assert!(!state.apply_message(&json!({"type": "blur"})));
        assert_eq!(state.blur_radius, 7.5);
    }

    #[test]
    fn idle_snapshot_parses_lock_overlay_fields() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "idle",
            "dimmed": true,
            "dim_ratio": 0.4,
            "screen_is_off": true,
            "wake_held": true,
            "wake_guard": true,
            "stay_awake": true
        })));
        assert!(state.idle_dimmed);
        assert_eq!(state.idle_dim_ratio, 0.4);
        assert!(state.idle_screen_is_off);
        assert!(state.idle_wake_held);
        assert!(state.idle_wake_guard);
        assert!(state.idle_stay_awake);

        assert!(state.apply_message(&json!({
            "type": "idle",
            "dimmed": false
        })));
        assert!(!state.idle_dimmed);
        assert_eq!(state.idle_dim_ratio, 0.4);
        assert!(state.idle_screen_is_off);
        assert!(state.idle_wake_held);
        assert!(state.idle_wake_guard);
        assert!(state.idle_stay_awake);
    }

    #[test]
    fn ui_state_parses_lock_and_power_fields() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "locked": true,
            "power_open": true,
            "power_close_pending": false,
            "control_slider_drags": 0
        })));
        assert!(state.locked);
        assert!(state.ui.power_open);
        assert!(!state.ui.power_close_pending);
        assert!(!state.apply_message(&json!({
            "type": "ui_state",
            "locked": true,
            "power_open": true,
            "power_close_pending": false
        })));
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "power_open": false,
            "power_close_pending": true
        })));
        assert!(state.locked);
        assert!(!state.ui.power_open);
        assert!(state.ui.power_close_pending);
    }

    #[test]
    fn lock_ipc_blur_messages_update_state() {
        let mut state = DaemonState::default();
        assert!(!state.apply_message(&json!({
            "type": "ipc",
            "target": "bar",
            "action": "toggleBlur",
            "args": []
        })));
        assert!(!state.apply_message(&json!({
            "type": "ipc",
            "target": "lock",
            "action": "unknown",
            "args": []
        })));
        assert!(state.apply_message(&json!({
            "type": "ipc",
            "target": "lock",
            "action": "toggleBlur",
            "args": []
        })));
        assert!(!state.lock_blur_enabled);
        assert!(state.apply_message(&json!({
            "type": "ipc",
            "target": "lock",
            "action": "setBlur",
            "args": [true]
        })));
        assert!(state.lock_blur_enabled);
        assert!(!state.apply_message(&json!({
            "type": "ipc",
            "target": "lock",
            "action": "setBlur",
            "args": [true]
        })));
        assert!(state.apply_message(&json!({
            "type": "ipc",
            "target": "lock",
            "action": "setBlur",
            "args": [false]
        })));
        assert!(!state.lock_blur_enabled);
        assert!(!state.apply_message(&json!({
            "type": "ipc",
            "target": "lock",
            "action": "setBlur",
            "args": []
        })));
    }

    #[test]
    fn launcher_snapshot_parses_results_and_pins() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "launcher",
            "pinnedIds": ["firefox.desktop", "kitty.desktop", 7],
            "query": "fire",
            "results": [
                {
                    "id": "firefox.desktop",
                    "name": "Firefox",
                    "icon": "firefox",
                    "execString": "firefox %u",
                    "positions": [0, 1, 2, 3, -1, "bad", 1.5]
                },
                {"name": "Fallback"}
            ]
        })));
        assert_eq!(
            state.launcher_pinned_ids,
            vec!["firefox.desktop".to_string(), "kitty.desktop".to_string()]
        );
        assert_eq!(state.launcher_query, "fire");
        assert_eq!(
            state.launcher_results,
            vec![
                LauncherResult {
                    id: "firefox.desktop".to_string(),
                    name: "Firefox".to_string(),
                    icon: "firefox".to_string(),
                    exec_string: "firefox %u".to_string(),
                    positions: vec![0, 1, 2, 3],
                },
                LauncherResult {
                    id: String::new(),
                    name: "Fallback".to_string(),
                    icon: String::new(),
                    exec_string: String::new(),
                    positions: Vec::new(),
                },
            ]
        );
        let same = json!({
            "type": "launcher",
            "pinnedIds": ["firefox.desktop", "kitty.desktop"],
            "query": "fire",
            "results": [
                {
                    "id": "firefox.desktop",
                    "name": "Firefox",
                    "icon": "firefox",
                    "execString": "firefox %u",
                    "positions": [0, 1, 2, 3]
                },
                {"name": "Fallback"}
            ]
        });
        assert!(!state.apply_message(&same));
        assert!(state.apply_message(&json!({
            "type": "launcher",
            "pinnedIds": [],
            "query": "",
            "results": [{"id": "kitty.desktop", "name": "Kitty"}]
        })));
        assert_eq!(state.launcher_results.len(), 1);
        assert_eq!(state.launcher_results[0].name, "Kitty");
        assert!(state.launcher_pinned_ids.is_empty());
    }

    #[test]
    fn launcher_snapshot_defaults_and_skips_malformed_entries() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "launcher",
            "pinnedIds": "bad",
            "results": [null, 3, "text", {}, {"positions": "bad", "name": 5}]
        })));
        assert!(state.launcher_pinned_ids.is_empty());
        assert_eq!(state.launcher_query, "");
        assert_eq!(state.launcher_results.len(), 2);
        assert!(state.launcher_results[0].name.is_empty());
        assert!(state.launcher_results[1].positions.is_empty());
        assert!(state.apply_message(&json!({"type": "launcher"})));
        assert!(state.launcher_results.is_empty());
        assert!(!state.apply_message(&json!({"type": "launcher"})));
    }

    #[test]
    fn launcher_ui_fields_parse_from_ui_state_and_bar_ui() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "launcher_open": true,
            "launcher_close_pending": false
        })));
        assert!(state.ui.launcher_open);
        assert!(!state.ui.launcher_close_pending);
        assert!(!state.apply_message(&json!({
            "type": "ui_state",
            "launcher_open": true,
            "launcher_close_pending": false
        })));
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "launcher_open": false,
            "launcher_close_pending": true
        })));
        assert!(!state.ui.launcher_open);
        assert!(state.ui.launcher_close_pending);
        assert!(state.apply_message(&json!({
            "type": "bar_ui",
            "launcher_open": true,
            "launcher_close_pending": false
        })));
        assert!(state.ui.launcher_open);
        assert!(!state.ui.launcher_close_pending);
        assert!(state.apply_message(&json!({
            "type": "bar_ui",
            "launcher_open": false,
            "launcher_close_pending": true
        })));
        assert!(!state.ui.launcher_open);
        assert!(state.ui.launcher_close_pending);
    }

    #[test]
    fn wave_window_keeps_newest_samples_and_history_is_bounded() {
        let history = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(wave_window(&history, 3.0), &[3.0, 4.0, 5.0]);
        assert_eq!(wave_window(&history, 1.0), &[4.0, 5.0]);
        assert_eq!(wave_window(&history, 10.0), &history[..]);
        let mut bounded: Vec<f64> = (0..MAX_VIS_WAVE_HISTORY + 7)
            .map(|i| i as f64)
            .collect();
        trim_wave_history(&mut bounded);
        assert_eq!(bounded.len(), MAX_VIS_WAVE_HISTORY);
        assert_eq!(bounded[0], 7.0);
        assert_eq!(bounded[MAX_VIS_WAVE_HISTORY - 1], (MAX_VIS_WAVE_HISTORY + 6) as f64);
    }
}
