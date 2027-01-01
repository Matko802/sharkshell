use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};
use smithay_client_toolkit::seat::keyboard::{Keysym, Modifiers};
use tiny_skia::{IntSize, Pixmap};

use crate::bar::draw::Painter;
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::model::{Color, Theme, VisMode, VisSettings};
use crate::settings;

pub const CARD_WIDTH: f32 = 700.0;
pub const CARD_HEIGHT: f32 = 424.0;
pub const CARD_SURFACE_HEIGHT: f32 = CARD_HEIGHT + 22.0;
const CURVE_FAST_SPATIAL: [f32; 6] = [0.42, 1.67, 0.21, 0.9, 1.0, 1.0];
const CURVE_DEFAULT_SPATIAL: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];
const CURVE_SLOW_EFFECTS: [f32; 6] = [0.34, 0.88, 0.34, 1.0, 1.0, 1.0];
const CURVE_DEFAULT_EFFECTS: [f32; 6] = [0.34, 0.8, 0.34, 1.0, 1.0, 1.0];
const CURVE_STANDARD: [f32; 6] = [0.2, 0.0, 0.0, 1.0, 1.0, 1.0];
const DURATION_FAST_SPATIAL: Duration = Duration::from_millis(350);
const DURATION_DEFAULT_SPATIAL: Duration = Duration::from_millis(500);
const DURATION_SLOW_EFFECTS: Duration = Duration::from_millis(300);
const DURATION_DEFAULT_EFFECTS: Duration = Duration::from_millis(200);
const DURATION_SCROLLBAR: Duration = Duration::from_millis(150);
const DURATION_RIPPLE: Duration = Duration::from_millis(600);
const DURATION_SLIDER_WAVE_IN: Duration = Duration::from_millis(180);
const DURATION_SLIDER_WAVE_HOLD: Duration = Duration::from_millis(420);
const DURATION_SLIDER_WAVE_OUT: Duration = Duration::from_millis(180);
const DURATION_SLIDER_WAVE_CYCLE: Duration = Duration::from_millis(1400);

const TABS: [(&str, &str); 7] = [
    ("Appearance", "wallpaper"),
    ("Sound", "audio-volume-high"),
    ("Account", "user-circle"),
    ("Visualizer", "equalizer"),
    ("Power", "suspend"),
    ("Apps", "settings"),
    ("About", "info"),
];


#[derive(Clone, Copy, Debug)]
enum Ease {
    Curve(&'static [f32; 6]),
    OutCubic,
}

fn bezier_eval(values: &[f32; 6], progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return values[5];
    }
    let x1 = values[0];
    let y1 = values[1];
    let x2 = values[2];
    let y2 = values[3];
    let x3 = values[4];
    let y3 = values[5];
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..24 {
        let t = (lo + hi) * 0.5;
        let mt = 1.0 - t;
        let x = 3.0 * mt * mt * t * x1 + 3.0 * mt * t * t * x2 + t * t * t * x3;
        if x < u {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) * 0.5;
    let mt = 1.0 - t;
    3.0 * mt * mt * t * y1 + 3.0 * mt * t * t * y2 + t * t * t * y3
}

fn ease_value(ease: Ease, progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    match ease {
        Ease::Curve(curve) => bezier_eval(curve, u),
        Ease::OutCubic => 1.0 - (1.0 - u).powi(3),
    }
}

#[derive(Clone, Debug)]
struct ScalarAnim {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    ease: Ease,
}

impl ScalarAnim {
    fn new(from: f32, to: f32, now: Instant, duration: Duration, ease: Ease) -> Self {
        ScalarAnim {
            from,
            to,
            start: now,
            duration,
            ease,
        }
    }

    fn eval(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress >= 1.0 {
            return self.to;
        }
        let eased = ease_value(self.ease, progress);
        self.from + (self.to - self.from) * eased
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
            && (self.to - self.from).abs() > 0.0001
    }
}

#[derive(Clone, Debug)]
struct ColorAnim {
    from: Color,
    to: Color,
    start: Instant,
    duration: Duration,
    ease: Ease,
}

impl ColorAnim {
    fn eval(&self, now: Instant) -> Color {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress >= 1.0 {
            return self.to;
        }
        let t = ease_value(self.ease, progress).clamp(0.0, 1.0);
        let from_a = self.from.a as f32 / 255.0;
        let to_a = self.to.a as f32 / 255.0;
        let out_a = from_a + (to_a - from_a) * t;
        if out_a <= 0.0 {
            return Color::TRANSPARENT;
        }
        let channel = |from: u8, to: u8| -> u8 {
            let premultiplied =
                from as f32 * from_a + (to as f32 * to_a - from as f32 * from_a) * t;
            (premultiplied / out_a).round().clamp(0.0, 255.0) as u8
        };
        Color {
            r: channel(self.from.r, self.to.r),
            g: channel(self.from.g, self.to.g),
            b: channel(self.from.b, self.to.b),
            a: (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
        }
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration && self.from != self.to
    }
}

#[derive(Clone, Debug)]
struct RippleAnim {
    press_x: f32,
    press_y: f32,
    start: Instant,
    fade_start: Option<Instant>,
}

fn ripple_end_radius(x: f32, y: f32, w: f32, h: f32) -> f32 {
    let d0 = x * x + y * y;
    let dx = x - w;
    let d1 = dx * dx + y * y;
    let dy = y - h;
    let d2 = x * x + dy * dy;
    let d3 = dx * dx + dy * dy;
    d0.max(d1).max(d2).max(d3).sqrt() * 1.3
}

#[derive(Clone, Debug)]
struct SliderWaveAnim {
    started: Instant,
    released: Option<Instant>,
}

#[derive(Clone, Debug, Default)]
pub struct AudioDevice {
    pub id: i64,
    pub desc: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AudioData {
    pub sinks: Vec<AudioDevice>,
    pub sources: Vec<AudioDevice>,
}

#[derive(Clone, Debug)]
pub struct PerfData {
    pub mode: String,
    pub has_performance: bool,
    pub degraded: bool,
    pub charge_limit: Option<i64>,
}

impl Default for PerfData {
    fn default() -> Self {
        PerfData {
            mode: "balanced".to_string(),
            has_performance: true,
            degraded: false,
            charge_limit: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InfoData {
    pub qs_version: String,
    pub compositor: String,
    pub kernel: String,
    pub uptime: String,
    pub host: String,
    pub renderer: String,
    pub renderer_device: String,
    pub renderer_detail: String,
    pub renderer_setting: String,
    pub renderer_override: String,
    pub session: String,
    pub display: String,
    pub pid: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppRowData {
    pub cat: String,
    pub label: String,
    pub icon: String,
    pub current: String,
}

#[derive(Clone, Debug, Default)]
pub struct AppsData {
    pub entries: Vec<AppEntry>,
    pub browsers: Vec<AppEntry>,
    pub file_managers: Vec<AppEntry>,
    pub mail_clients: Vec<AppEntry>,
    pub terminals: Vec<AppEntry>,
    pub rows: Vec<AppRowData>,
    pub browser_id: String,
    pub files_id: String,
    pub mail_id: String,
    pub term_choice: String,
    pub mime_defaults: HashMap<String, String>,
}

impl AppsData {
    fn ensure_rows(&mut self) {
        if self.rows.is_empty() {
            self.rows = vec![
                AppRowData {
                    cat: "browser".into(),
                    label: "Web browser".into(),
                    icon: "search".into(),
                    current: if self.browser_id.is_empty() {
                        "System default".into()
                    } else {
                        self.display_name(&self.browser_id)
                    },
                },
                AppRowData {
                    cat: "files".into(),
                    label: "File manager".into(),
                    icon: "folder".into(),
                    current: if self.files_id.is_empty() {
                        "System default".into()
                    } else {
                        self.display_name(&self.files_id)
                    },
                },
                AppRowData {
                    cat: "terminal".into(),
                    label: "Terminal".into(),
                    icon: "cpu".into(),
                    current: if self.term_choice.is_empty() {
                        "Automatic".into()
                    } else {
                        self.display_name(&self.term_choice)
                    },
                },
                AppRowData {
                    cat: "mail".into(),
                    label: "Email client".into(),
                    icon: "notifications".into(),
                    current: if self.mail_id.is_empty() {
                        "Not set".into()
                    } else {
                        self.display_name(&self.mail_id)
                    },
                },
            ];
        }
    }

    pub fn display_name(&self, id: &str) -> String {
        let key = if id.ends_with(".desktop") {
            id.to_string()
        } else {
            format!("{}.desktop", id)
        };
        for entry in &self.entries {
            if entry.id == id || entry.id == key {
                return entry.name.clone();
            }
        }
        id.strip_suffix(".desktop").unwrap_or(id).to_string()
    }

    pub fn current_id(&self, cat: &str) -> String {
        match cat {
            "browser" => self.browser_id.clone(),
            "files" => self.files_id.clone(),
            "mail" => self.mail_id.clone(),
            "terminal" => self.term_choice.clone(),
            _ => String::new(),
        }
    }

    pub fn is_default(&self, cat: &str) -> bool {
        if cat == "terminal" {
            return self.term_choice.is_empty();
        }
        let key = match cat {
            "browser" => "x-scheme-handler/http",
            "files" => "inode/directory",
            "mail" => "x-scheme-handler/mailto",
            _ => return true,
        };
        self.mime_defaults
            .get(key)
            .map(|value| value.trim().is_empty())
            .unwrap_or(true)
    }

    pub fn reset_label(&self, cat: &str) -> &'static str {
        match cat {
            "terminal" => "Automatic",
            "mail" => "Not set",
            _ => "System default",
        }
    }

    fn recommended(&self, cat: &str) -> &[AppEntry] {
        match cat {
            "browser" => &self.browsers,
            "files" => &self.file_managers,
            "mail" => &self.mail_clients,
            "terminal" => &self.terminals,
            _ => &[],
        }
    }

    pub fn options(&self, cat: &str, query: &str) -> Vec<AppEntry> {
        let q = query.trim().to_lowercase();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for entry in self.recommended(cat) {
            if !entry.id.is_empty() && seen.insert(entry.id.clone()) {
                out.push(entry.clone());
            }
        }
        let current = self.current_id(cat);
        if !current.is_empty() && seen.insert(current.clone()) {
            if let Some(entry) = self.entries.iter().find(|entry| entry.id == current) {
                out.push(entry.clone());
            }
        }
        if !q.is_empty() {
            out.retain(|entry| {
                entry.name.to_lowercase().contains(&q) || entry.id.to_lowercase().contains(&q)
            });
        }
        out
    }
}

pub struct SettingsData {
    pub blur: f64,
    pub corner: f64,
    pub transparency: bool,
    pub transparency_amount: f64,
    pub static_rgb: bool,
    pub static_rgb_available: bool,
    pub dark_mode: bool,
    pub renderer: String,
    pub icon_theme: String,
    pub icon_themes: Vec<(String, String)>,
    pub pause_mode: String,
    pub visualizer: VisSettings,
    pub visualizer_available: bool,
    pub avatar: String,
    pub avatar_pixmap: Option<(String, Rc<Pixmap>)>,
    pub logo: Option<Rc<Pixmap>>,
    pub keyboard_brightness_available: bool,
    pub keyboard_brightness: f32,
    pub lock_timeout: i64,
    pub screen_off_delay: i64,
    pub locked_screen_off_delay: i64,
    pub suspend_timeout: i64,
    pub lock_def: i64,
    pub screen_off_def: i64,
    pub locked_screen_off_def: i64,
    pub suspend_def: i64,
    pub perf: PerfData,
    pub audio: AudioData,
    pub apps: AppsData,
    pub info: InfoData,
    pub settings_stamp: Option<(u128, u64)>,
}

impl Default for SettingsData {
    fn default() -> Self {
        SettingsData {
            blur: 16.0,
            corner: 16.0,
            transparency: false,
            transparency_amount: 0.15,
            static_rgb: false,
            static_rgb_available: false,
            dark_mode: true,
            renderer: "auto".into(),
            icon_theme: "sharkshell-material".into(),
            icon_themes: Vec::new(),
            pause_mode: "off".into(),
            visualizer: VisSettings::default(),
            visualizer_available: visualizer_backend_available(),
            avatar: String::new(),
            avatar_pixmap: None,
            logo: None,
            keyboard_brightness_available: false,
            keyboard_brightness: -1.0,
            lock_timeout: 300,
            screen_off_delay: 300,
            locked_screen_off_delay: 60,
            suspend_timeout: 900,
            lock_def: 300,
            screen_off_def: 300,
            locked_screen_off_def: 60,
            suspend_def: 900,
            perf: PerfData::default(),
            audio: AudioData::default(),
            apps: AppsData::default(),
            info: InfoData::default(),
            settings_stamp: None,
        }
    }
}

pub(crate) fn sharkshell_logo() -> Option<Rc<Pixmap>> {
    image::load_from_memory(include_bytes!("../../assets/watchshark.png"))
        .ok()
        .map(|img| img.resize_exact(256, 256, image::imageops::FilterType::Lanczos3))
        .and_then(|img| rgba_to_pixmap(img.to_rgba8()))
        .map(Rc::new)
}

impl SettingsData {
    pub fn new() -> Self {
        let mut data = SettingsData::default();
        data.logo = sharkshell_logo();
        data.reload(true);
        data
    }

    pub fn icon_theme_label(&self) -> String {
        for (id, name) in &self.icon_themes {
            if id == &self.icon_theme {
                return name.clone();
            }
        }
        self.icon_theme.clone()
    }

    pub fn pause_mode_label(&self) -> &'static str {
        match self.pause_mode.as_str() {
            "fullscreen" => "Fullscreen",
            "window" => "Active window",
            _ => "Never",
        }
    }

    pub fn renderer_label(&self) -> &'static str {
        renderer_mode_label(&self.renderer)
    }

    pub fn reload(&mut self, force: bool) -> bool {
        let stamp = file_stamp(&settings::settings_path());
        if !force && stamp == self.settings_stamp {
            return false;
        }
        self.settings_stamp = stamp;
        let doc = settings::load();
        let mut changed = false;
        if let Some(value) = settings::get_bool(&doc, "appearance", "darkMode") {
            if value != self.dark_mode {
                self.dark_mode = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_str(&doc, "system", "renderer") {
            let value = match value.trim().to_ascii_lowercase().as_str() {
                "vulkan" | "vk" => "vulkan",
                "opengl" | "gl" | "egl" | "gles" => "opengl",
                "software" | "cpu" | "skia" => "software",
                _ => "auto",
            };
            if value != self.renderer {
                self.renderer = value.to_string();
                changed = true;
            }
        }
        if let Some(value) = settings::get_str(&doc, "appearance", "iconTheme") {
            let value = if value.trim().is_empty() {
                "sharkshell-material".to_string()
            } else {
                value.to_string()
            };
            if value != self.icon_theme {
                self.icon_theme = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_f64(&doc, "appearance", "blurRadius") {
            if (value - self.blur).abs() > 0.0001 {
                self.blur = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_f64(&doc, "appearance", "cornerRadius") {
            if (value - self.corner).abs() > 0.0001 {
                self.corner = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_bool(&doc, "appearance", "transparency") {
            if value != self.transparency {
                self.transparency = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_f64(&doc, "appearance", "transparencyAmount") {
            if (value - self.transparency_amount).abs() > 0.0001 {
                self.transparency_amount = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_bool(&doc, "appearance", "staticRgb") {
            if value != self.static_rgb {
                self.static_rgb = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_str(&doc, "appearance", "pauseWallpaper") {
            let value = match value {
                "fullscreen" => "fullscreen",
                "window" => "window",
                _ => "off",
            };
            if value != self.pause_mode {
                self.pause_mode = value.to_string();
                changed = true;
            }
        }
        if let Some(value) = settings::get_str(&doc, "account", "avatar") {
            if value != self.avatar {
                self.avatar = value.to_string();
                changed = true;
            }
        }
        if self
            .avatar_pixmap
            .as_ref()
            .map(|(key, _)| key != &self.avatar)
            .unwrap_or(!self.avatar.is_empty())
        {
            self.avatar_pixmap = if self.avatar.is_empty() {
                None
            } else {
                decode_pixmap_file(Path::new(&self.avatar))
                    .map(|pix| (self.avatar.clone(), Rc::new(pix)))
            };
        }
        if let Some(value) = settings::get_i64(&doc, "power", "lockTimeout") {
            if value != self.lock_timeout {
                self.lock_timeout = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_i64(&doc, "power", "screenOffDelay") {
            if value != self.screen_off_delay {
                self.screen_off_delay = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_i64(&doc, "power", "lockedScreenOffDelay") {
            if value != self.locked_screen_off_delay {
                self.locked_screen_off_delay = value;
                changed = true;
            }
        }
        if let Some(value) = settings::get_i64(&doc, "power", "suspendTimeout") {
            if value != self.suspend_timeout {
                self.suspend_timeout = value;
                changed = true;
            }
        }
        let old_vis = (
            self.visualizer.mode.as_str(),
            self.visualizer.bars,
            self.visualizer.width,
            self.visualizer.thickness,
            self.visualizer.fps,
            self.visualizer.wave_smoothing,
            self.visualizer.topbar,
            self.visualizer.follow_music,
        );
        self.visualizer.load_from_settings();
        let new_vis = (
            self.visualizer.mode.as_str(),
            self.visualizer.bars,
            self.visualizer.width,
            self.visualizer.thickness,
            self.visualizer.fps,
            self.visualizer.wave_smoothing,
            self.visualizer.topbar,
            self.visualizer.follow_music,
        );
        if old_vis != new_vis {
            changed = true;
        }
        if !self.visualizer_available {
            self.visualizer_available = visualizer_backend_available();
        }
        self.apps.ensure_rows();
        changed
    }

    pub fn apply_message(&mut self, msg: &Value) -> bool {
        let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");
        let mut changed = false;
        match kind {
            "theme" => {
                if let Some(value) = msg.get("darkMode").and_then(Value::as_bool) {
                    if value != self.dark_mode {
                        self.dark_mode = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("iconTheme").and_then(Value::as_str) {
                    if !value.is_empty() && value != self.icon_theme {
                        self.icon_theme = value.to_string();
                        changed = true;
                    }
                }
            }
            "blur" => {
                if let Some(value) = msg.get("radius").and_then(Value::as_f64) {
                    if (value - self.blur).abs() > 0.0001 {
                        self.blur = value;
                        changed = true;
                    }
                }
            }
            "corner" => {
                if let Some(value) = msg.get("radius").and_then(Value::as_f64) {
                    if (value - self.corner).abs() > 0.0001 {
                        self.corner = value;
                        changed = true;
                    }
                }
            }
            "transparency" => {
                if let Some(value) = msg.get("transparent").and_then(Value::as_bool) {
                    if value != self.transparency {
                        self.transparency = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("amount").and_then(Value::as_f64) {
                    if (value - self.transparency_amount).abs() > 0.0001 {
                        self.transparency_amount = value;
                        changed = true;
                    }
                }
            }
            "rgb" => {
                if let Some(value) = msg.get("enabled").and_then(Value::as_bool) {
                    if value != self.static_rgb {
                        self.static_rgb = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("available").and_then(Value::as_bool) {
                    if value != self.static_rgb_available {
                        self.static_rgb_available = value;
                        changed = true;
                    }
                }
            }
            "perf" => {
                if let Some(value) = msg.get("mode").and_then(Value::as_str) {
                    if value != self.perf.mode {
                        self.perf.mode = value.to_string();
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("has_performance").and_then(Value::as_bool) {
                    if value != self.perf.has_performance {
                        self.perf.has_performance = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("degraded").and_then(Value::as_bool) {
                    if value != self.perf.degraded {
                        self.perf.degraded = value;
                        changed = true;
                    }
                }
            }
            "idle" => {
                if let Some(value) = msg.get("lock_timeout").and_then(Value::as_i64) {
                    if value != self.lock_timeout {
                        self.lock_timeout = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("screen_off_delay").and_then(Value::as_i64) {
                    if value != self.screen_off_delay {
                        self.screen_off_delay = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg
                    .get("locked_screen_off_delay")
                    .and_then(Value::as_i64)
                {
                    if value != self.locked_screen_off_delay {
                        self.locked_screen_off_delay = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("suspend_timeout").and_then(Value::as_i64) {
                    if value != self.suspend_timeout {
                        self.suspend_timeout = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg.get("lock_def").and_then(Value::as_i64) {
                    self.lock_def = value;
                }
                if let Some(value) = msg.get("screen_off_def").and_then(Value::as_i64) {
                    self.screen_off_def = value;
                }
                if let Some(value) = msg.get("locked_screen_off_def").and_then(Value::as_i64) {
                    self.locked_screen_off_def = value;
                }
                if let Some(value) = msg.get("suspend_def").and_then(Value::as_i64) {
                    self.suspend_def = value;
                }
            }
            "apps" => {
                let mut apps = AppsData::default();
                if let Some(list) = msg.get("entries").and_then(Value::as_array) {
                    for item in list {
                        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                        if id.is_empty() {
                            continue;
                        }
                        let name = item.get("name").and_then(Value::as_str).unwrap_or(id);
                        apps.entries.push(AppEntry {
                            id: id.to_string(),
                            name: name.to_string(),
                        });
                    }
                }
                let load = |key: &str| -> Vec<AppEntry> {
                    msg.get(key)
                        .and_then(Value::as_array)
                        .map(|list| {
                            list.iter()
                                .filter_map(|item| {
                                    let id = item.get("id").and_then(Value::as_str)?;
                                    let name = item.get("name").and_then(Value::as_str).unwrap_or(id);
                                    Some(AppEntry {
                                        id: id.to_string(),
                                        name: name.to_string(),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                apps.browsers = load("browsers");
                apps.file_managers = load("fileManagers");
                apps.mail_clients = load("mailClients");
                apps.terminals = load("terminals");
                if let Some(list) = msg.get("rows").and_then(Value::as_array) {
                    for item in list {
                        apps.rows.push(AppRowData {
                            cat: item
                                .get("cat")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            label: item
                                .get("label")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            icon: item
                                .get("icon")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            current: item
                                .get("current")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        });
                    }
                }
                apps.browser_id = msg
                    .get("browserId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                apps.files_id = msg
                    .get("filesId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                apps.mail_id = msg
                    .get("mailId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                apps.term_choice = msg
                    .get("termChoice")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if let Some(map) = msg.get("mimeDefaults").and_then(Value::as_object) {
                    for (key, value) in map {
                        if let Some(text) = value.as_str() {
                            apps.mime_defaults.insert(key.clone(), text.to_string());
                        }
                    }
                }
                apps.ensure_rows();
                self.apps = apps;
                changed = true;
            }
            "stats" => {
                if let Some(value) = msg
                    .get("keyboard_backlight_available")
                    .and_then(Value::as_bool)
                {
                    if value != self.keyboard_brightness_available {
                        self.keyboard_brightness_available = value;
                        changed = true;
                    }
                }
                if let Some(value) = msg
                    .get("keyboard_backlight_bright")
                    .and_then(Value::as_f64)
                {
                    let value = value as f32;
                    if (value - self.keyboard_brightness).abs() > 0.0005 {
                        self.keyboard_brightness = value;
                        changed = true;
                    }
                }
            }
            "keyboard_brightness" => {
                let available = msg
                    .get("available")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if available != self.keyboard_brightness_available {
                    self.keyboard_brightness_available = available;
                    changed = true;
                }
                let value = if available {
                    msg.get("bright").and_then(Value::as_f64).unwrap_or(-1.0) as f32
                } else {
                    -1.0
                };
                if (value - self.keyboard_brightness).abs() > 0.0005 {
                    self.keyboard_brightness = value;
                    changed = true;
                }
            }
            _ => {}
        }
        if changed {
            self.apps.ensure_rows();
        }
        changed
    }
}

fn rgba_to_pixmap(image: image::RgbaImage) -> Option<Pixmap> {
    let (width, height) = image.dimensions();
    let mut raw = image.into_raw();
    for px in raw.chunks_exact_mut(4) {
        let alpha = px[3] as u32;
        if alpha < 255 {
            px[0] = ((px[0] as u32 * alpha + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * alpha + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * alpha + 127) / 255) as u8;
        }
    }
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(raw, size)
}

fn load_pixmap_image(path: &Path) -> Option<image::RgbaImage> {
    let bytes = fs::read(path).ok()?;
    image::load_from_memory(&bytes).ok().map(|image| image.to_rgba8())
}

pub(crate) fn decode_pixmap_file(path: &Path) -> Option<Pixmap> {
    let image = load_pixmap_image(path)?;
    let (w, h) = image.dimensions();
    let max_dim = w.max(h);
    let image = if max_dim > 128 {
        let k = 128.0 / max_dim as f32;
        let tw = ((w as f32 * k).round() as u32).max(1);
        let th = ((h as f32 * k).round() as u32).max(1);
        image::imageops::resize(&image, tw, th, image::imageops::FilterType::Lanczos3)
    } else {
        image
    };
    rgba_to_pixmap(image)
}

pub(crate) fn decode_pixmap_file_cover(path: &Path, target_px: u32) -> Option<Pixmap> {
    let image = load_pixmap_image(path)?;
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let cropped = image::imageops::crop_imm(&image, x0, y0, side, side).to_image();
    let target = target_px.clamp(1, 4096);
    let resized = image::imageops::resize(
        &cropped,
        target,
        target,
        image::imageops::FilterType::Lanczos3,
    );
    rgba_to_pixmap(resized)
}

fn file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    Some((mtime, meta.len()))
}

fn visualizer_backend_available() -> bool {
    true
}

pub fn scan_icon_themes() -> Vec<(String, String)> {
    let home = env::var("HOME").unwrap_or_default();
    let data_home = env::var("XDG_DATA_HOME")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("{}/.local/share", home));
    let dirs = [
        format!("{}/icons", data_home),
        format!("{}/.icons", home),
        "/usr/share/icons".to_string(),
        "/run/current-system/sw/share/icons".to_string(),
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(id) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !seen.insert(id.to_string()) {
                continue;
            }
            let index = path.join("index.theme");
            let Ok(text) = fs::read_to_string(&index) else {
                continue;
            };
            if !text.lines().any(|line| line.starts_with("Directories=")) {
                continue;
            }
            let name = text
                .lines()
                .find_map(|line| line.strip_prefix("Name="))
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(id);
            out.push((id.to_string(), name.to_string()));
        }
    }
    out.sort_by(|a, b| {
        if a.0 == "sharkshell-material" {
            return std::cmp::Ordering::Less;
        }
        if b.0 == "sharkshell-material" {
            return std::cmp::Ordering::Greater;
        }
        a.1.to_lowercase().cmp(&b.1.to_lowercase())
    });
    out
}

pub fn collect_info() -> InfoData {
    let qs_version = Command::new("sharkshell")
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    let compositor = env::var("SHARKSHELL_COMPOSITOR")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            env::var("NIRI_SOCKET")
                .ok()
                .filter(|value| !value.is_empty())
                .map(|_| "niri".to_string())
        })
        .or_else(|| {
            env::var("SWAYSOCK")
                .ok()
                .filter(|value| !value.is_empty())
                .map(|_| "sway".to_string())
        })
        .or_else(|| {
            env::var("HYPRLAND_INSTANCE_SIGNATURE")
                .ok()
                .filter(|value| !value.is_empty())
                .map(|_| "hyprland".to_string())
        })
        .or_else(|| {
            let desktop = env::var("XDG_CURRENT_DESKTOP")
                .or_else(|_| env::var("XDG_SESSION_DESKTOP"))
                .unwrap_or_default()
                .to_lowercase();
            if desktop.contains("niri") {
                Some("niri".into())
            } else if desktop.contains("mango") {
                Some("mango".into())
            } else if desktop.contains("sway") {
                Some("sway".into())
            } else if desktop.contains("hyprland") {
                Some("hyprland".into())
            } else {
                None
            }
        })
        .unwrap_or_else(|| "unknown".into());
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let uptime = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|text| {
            let secs = text.split_whitespace().next()?.parse::<f64>().ok()? as u64;
            let days = secs / 86400;
            let hours = (secs % 86400) / 3600;
            let minutes = (secs % 3600) / 60;
            if days > 0 {
                Some(format!("{}d {}h {}m", days, hours, minutes))
            } else if hours > 0 {
                Some(format!("{}h {}m", hours, minutes))
            } else {
                Some(format!("{}m", minutes))
            }
        })
        .unwrap_or_default();
    let user = env::var("USER").unwrap_or_else(|_| "user".into());
    let host = fs::read_to_string("/etc/hostname")
        .map(|value| value.trim().to_string())
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| env::var("HOSTNAME").ok())
        .unwrap_or_default();
    let renderer_status = crate::gpu::status();
    let renderer = match renderer_status.backend {
        crate::gpu::Backend::Vulkan => "Vulkan",
        crate::gpu::Backend::OpenGL => "OpenGL",
        crate::gpu::Backend::Software => "Software",
    }
    .to_string();
    let renderer_device = if renderer_status.device.is_empty() {
        "unknown".into()
    } else {
        renderer_status.device
    };
    let renderer_detail = if renderer_status.detail.is_empty() {
        "unknown".into()
    } else {
        renderer_status.detail
    };
    let doc = settings::load();
    let renderer_setting = renderer_mode_label(
        settings::get_str(&doc, "system", "renderer").unwrap_or("auto"),
    )
    .to_string();
    let env_override = env::var("SHARKSHELL_RENDERER")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let renderer_override = match env_override {
        Some(value) if renderer_setting == "Auto" => format!("SHARKSHELL_RENDERER={}", value),
        Some(value) => format!("SHARKSHELL_RENDERER={} (ignored)", value),
        None => "none".into(),
    };
    let session = env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "unknown".into());
    let display = env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "unknown".into());
    InfoData {
        qs_version,
        compositor,
        kernel,
        uptime,
        host: format!("{}@{}", user, host),
        renderer,
        renderer_device,
        renderer_detail,
        renderer_setting,
        renderer_override,
        session,
        display,
        pid: std::process::id().to_string(),
    }
}

pub fn collect_audio() -> AudioData {
    let snapshot = crate::audio_watch::snapshot();
    let sinks = snapshot
        .sinks
        .into_iter()
        .map(|device| AudioDevice {
            id: device.id,
            desc: device.desc,
            is_default: device.is_default,
        })
        .collect();
    let sources = snapshot
        .sources
        .into_iter()
        .map(|device| AudioDevice {
            id: device.id,
            desc: device.desc,
            is_default: device.is_default,
        })
        .collect();
    AudioData { sinks, sources }
}

pub fn collect_perf() -> PerfData {
    let (mode, has_performance, degraded) = crate::perf::collect_profile();
    PerfData {
        mode,
        has_performance,
        degraded,
        charge_limit: crate::charge::current_limit(),
    }
}

fn socket_path() -> PathBuf {
    if let Ok(dir) = env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("sharkshell.sock");
        }
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/sharkshell-{}.sock", uid))
}

struct DaemonSender {
    stream: Option<UnixStream>,
}

static DAEMON_SENDER: OnceLock<Mutex<DaemonSender>> = OnceLock::new();

fn daemon_sender() -> &'static Mutex<DaemonSender> {
    DAEMON_SENDER.get_or_init(|| Mutex::new(DaemonSender { stream: None }))
}

fn connect_daemon() -> Option<UnixStream> {
    let stream = UnixStream::connect(socket_path()).ok()?;
    let reader = stream.try_clone().ok()?;
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    Some(stream)
}

pub fn send_daemon(op: Value) {
    let Ok(mut line) = serde_json::to_string(&op) else {
        return;
    };
    line.push('\n');
    let mut guard = daemon_sender()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    for _ in 0..2 {
        if guard.stream.is_none() {
            guard.stream = connect_daemon();
        }
        let Some(stream) = guard.stream.as_mut() else {
            return;
        };
        if stream.write_all(line.as_bytes()).is_ok() {
            return;
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
        guard.stream = None;
    }
}

fn spawn_reap(mut command: Command) {
    let Ok(mut child) = command.spawn() else {
        return;
    };
    thread::spawn(move || {
        let _ = child.wait();
    });
}

pub fn spawn_ipc(target: &str, action: &str) {
    let mut command = Command::new("sharkshell");
    command
        .args(["ipc", "call", target, action])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if command.spawn().is_err() {
        let mut fallback = Command::new("sharkshellctl");
        fallback
            .args([target, action])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        spawn_reap(fallback);
    }
}

pub fn fmt_dur(seconds: i64) -> String {
    if seconds <= 0 {
        return "off".into();
    }
    if seconds < 60 {
        return format!("{}s", seconds);
    }
    let minutes = (seconds as f64 / 60.0 * 10.0).round() / 10.0;
    if (minutes.fract()).abs() < f64::EPSILON {
        format!("{}m", minutes as i64)
    } else {
        format!("{:.1}m", minutes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SliderId {
    Blur,
    Corner,
    Transparency,
    KeyboardBrightness,
    LockTimeout,
    ScreenOff,
    Suspend,
    ChargeLimit,
}

fn slider_quantized_value(id: &SliderId, value: f64) -> f64 {
    let value = value.clamp(0.0, 1.0);
    match id {
        SliderId::Blur | SliderId::Corner => (value * 32.0 * 10.0).round() / 10.0,
        SliderId::Transparency => (value * 0.5 * 100.0).round() / 100.0,
        SliderId::KeyboardBrightness => (value * 100.0).round() / 100.0,
        SliderId::LockTimeout | SliderId::ScreenOff => (value * 1800.0).round(),
        SliderId::Suspend => (value * 3600.0).round(),
        SliderId::ChargeLimit => {
            let min = crate::charge::MIN_LIMIT as f64;
            let max = crate::charge::MAX_LIMIT as f64;
            (min + value * (max - min)).round()
        }
    }
}

fn slider_preview_display(id: &SliderId, fraction: f32) -> (String, f32) {
    let value = slider_quantized_value(id, fraction as f64);
    match id {
        SliderId::Blur | SliderId::Corner => (
            format!("{}", value.round() as i64),
            (value / 32.0).clamp(0.0, 1.0) as f32,
        ),
        SliderId::Transparency => (
            format!("{}%", (value * 100.0).round() as i64),
            (value / 0.5).clamp(0.0, 1.0) as f32,
        ),
        SliderId::KeyboardBrightness => (
            format!("{}%", (value * 100.0).round() as i64),
            value.clamp(0.0, 1.0) as f32,
        ),
        SliderId::LockTimeout | SliderId::ScreenOff => {
            let seconds = value as i64;
            (
                fmt_dur(seconds),
                (seconds.max(0) as f32 / 1800.0).clamp(0.0, 1.0),
            )
        }
        SliderId::Suspend => {
            let seconds = value as i64;
            (
                fmt_dur(seconds),
                (seconds.max(0) as f32 / 3600.0).clamp(0.0, 1.0),
            )
        }
        SliderId::ChargeLimit => {
            let min = crate::charge::MIN_LIMIT as f64;
            let max = crate::charge::MAX_LIMIT as f64;
            (
                format!("{}%", value.round() as i64),
                ((value - min) / (max - min)).clamp(0.0, 1.0) as f32,
            )
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisAction {
    Mode,
    Bars,
    Topbar,
    Thickness,
    Fps,
    Smoothing,
    Width,
    FollowMusic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Wallpaper,
    ToggleIconThemes,
    SetIconTheme(String),
    CyclePauseWallpaper,
    CycleRenderer,
    ToggleDebug,
    ToggleDarkMode,
    ToggleStaticRgb,
    Visualizer(VisAction),
    Perf(String),
    ToggleApp(usize),
    AppReset(usize),
    AppOption { cat: String, id: String },
    AvatarChoose,
    AvatarClear,
    AudioDefault { id: i64, sink: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsHit {
    Tab(usize),
    Close,
    Row(Action),
    Option(Action),
    Slider(SliderId),
    Reset(SliderId),
    Search,
}

#[derive(Clone, Debug)]
struct SliderBox {
    x: f32,
    w: f32,
    id: SliderId,
}

#[derive(Clone, Debug, Default)]
pub struct SettingsLayout {
    hits: Vec<(f32, f32, f32, f32, SettingsHit)>,
    sliders: Vec<SliderBox>,
    selectable_content: Vec<(f32, f32, Action)>,
    pub content_x: f32,
    pub content_y: f32,
    pub content_w: f32,
    pub content_h: f32,
    pub max_scroll: f32,
}

impl SettingsLayout {
    pub fn hit_at(&self, x: f32, y: f32) -> Option<SettingsHit> {
        self.hits
            .iter()
            .rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(_, _, _, _, hit)| hit.clone())
    }

    pub fn hit_rect_at(&self, x: f32, y: f32) -> Option<(SettingsHit, f32, f32)> {
        self.hits
            .iter()
            .rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(hx, hy, _, _, hit)| (hit.clone(), *hx, *hy))
    }

    pub fn slider_box(&self, id: &SliderId) -> Option<(f32, f32)> {
        self.sliders
            .iter()
            .find(|slider| &slider.id == id)
            .map(|slider| (slider.x, slider.w))
    }
}

#[derive(Default)]
pub struct SettingsOutcome {
    pub redraw: bool,
    pub close: bool,
    pub picker: Option<&'static str>,
    pub refresh_audio: bool,
    pub refresh_perf: bool,
    pub refresh_info: bool,
    pub renderer_changed: bool,
    pub audio_default: Option<i64>,
    pub perf_invalidate: bool,
}

pub struct SettingsMenuState {
    pub tab: usize,
    pub sel: usize,
    pub hover: Option<SettingsHit>,
    pub keyboard_hover: bool,
    pub scroll: f32,
    pub icon_theme_expanded: bool,
    pub debug_expanded: bool,
    pub expanded_app: Option<usize>,
    pub app_search: String,
    pub search_focus: bool,
    pub dragging: Option<SliderId>,
    drag_preview: Option<f32>,
    pub scroll_active_until: Option<Instant>,
    pub page_pos: f32,
    page_anim: Option<ScalarAnim>,
    pub card_offset: f32,
    card_anim: Option<ScalarAnim>,
    pub open_pending: bool,
    pub closing: bool,
    color_anims: HashMap<String, ColorAnim>,
    toggle_anims: HashMap<String, ScalarAnim>,
    slider_anims: HashMap<String, ScalarAnim>,
    slider_waves: HashMap<String, SliderWaveAnim>,
    scrollbar_anim: Option<ScalarAnim>,
    pub tab_repeat_dir: Option<i32>,
    pub tab_repeat_interval_ms: u64,
    pub tab_repeat_at: Option<Instant>,
    pub anim_active_last: bool,
    pub pressed: Option<SettingsHit>,
    pub press_pos: Option<(f32, f32)>,
    ripples: HashMap<String, RippleAnim>,
    toggle_press_anims: HashMap<String, ScalarAnim>,
}

impl Default for SettingsMenuState {
    fn default() -> Self {
        SettingsMenuState {
            tab: 0,
            sel: 0,
            hover: None,
            keyboard_hover: true,
            scroll: 0.0,
            icon_theme_expanded: false,
            debug_expanded: false,
            expanded_app: None,
            app_search: String::new(),
            search_focus: false,
            dragging: None,
            drag_preview: None,
            scroll_active_until: None,
            page_pos: 0.0,
            page_anim: None,
            card_offset: 0.0,
            card_anim: None,
            open_pending: false,
            closing: false,
            color_anims: HashMap::new(),
            toggle_anims: HashMap::new(),
            slider_anims: HashMap::new(),
            slider_waves: HashMap::new(),
            scrollbar_anim: None,
            tab_repeat_dir: None,
            tab_repeat_interval_ms: 200,
            tab_repeat_at: None,
            anim_active_last: false,
            pressed: None,
            press_pos: None,
            ripples: HashMap::new(),
            toggle_press_anims: HashMap::new(),
        }
    }
}

impl SettingsMenuState {
    pub fn clear_slider_waves(&mut self) {
        self.slider_waves.clear();
    }

    pub fn prepare(&mut self, tab: usize) {
        self.tab = tab.min(TABS.len() - 1);
        self.sel = 0;
        self.hover = None;
        self.keyboard_hover = true;
        self.scroll = 0.0;
        self.icon_theme_expanded = false;
        self.debug_expanded = false;
        self.expanded_app = None;
        self.app_search.clear();
        self.search_focus = false;
        self.dragging = None;
        self.drag_preview = None;
        self.scroll_active_until = None;
        self.page_pos = self.tab as f32;
        self.page_anim = None;
        self.color_anims.clear();
        self.toggle_anims.clear();
        self.slider_anims.clear();
        self.slider_waves.clear();
        self.scrollbar_anim = None;
        self.tab_repeat_dir = None;
        self.tab_repeat_interval_ms = 200;
        self.tab_repeat_at = None;
        self.anim_active_last = false;
        self.pressed = None;
        self.press_pos = None;
        self.ripples.clear();
        self.toggle_press_anims.clear();
    }

    pub fn fresh_open(&mut self) {
        self.card_anim = None;
        self.card_offset = 1.0;
        self.closing = false;
        self.open_pending = true;
    }

    pub fn has_card_anim(&self) -> bool {
        self.card_anim.is_some()
    }

    pub fn begin_pending_open(&mut self, now: Instant) {
        if self.open_pending {
            self.start_open(now);
        }
    }

    pub fn reset_closed_card(&mut self) {
        self.card_anim = None;
        self.card_offset = 0.0;
        self.open_pending = false;
        self.closing = false;
    }

    pub fn start_open(&mut self, now: Instant) {
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = false;
        self.card_offset = from;
        self.card_anim = Some(ScalarAnim::new(
            from,
            0.0,
            now,
            DURATION_DEFAULT_SPATIAL,
            Ease::Curve(&CURVE_DEFAULT_SPATIAL),
        ));
    }

    pub fn start_close(&mut self, now: Instant) {
        if self.closing {
            return;
        }
        let from = self.card_offset(now);
        self.open_pending = false;
        self.pressed = None;
        self.press_pos = None;
        self.dragging = None;
        self.drag_preview = None;
        self.slider_waves.clear();
        self.closing = true;
        self.card_anim = Some(ScalarAnim::new(
            from,
            1.0,
            now,
            DURATION_DEFAULT_SPATIAL,
            Ease::Curve(&CURVE_DEFAULT_SPATIAL),
        ));
        self.tab_repeat_dir = None;
        self.tab_repeat_at = None;
    }

    pub fn card_offset(&self, now: Instant) -> f32 {
        self.card_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(self.card_offset)
    }

    pub fn close_anim_finished(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| now.saturating_duration_since(anim.start) >= anim.duration)
            .unwrap_or(true)
    }

    pub fn page_position(&self, now: Instant) -> f32 {
        self.page_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(self.page_pos)
    }

    pub fn set_tab(&mut self, tab: usize, now: Instant) {
        let tab = tab.min(TABS.len() - 1);
        if tab == self.tab && self.page_anim.is_none() {
            return;
        }
        let from = self.page_position(now);
        self.tab = tab;
        self.sel = 0;
        self.hover = None;
        self.keyboard_hover = true;
        self.scroll = 0.0;
        self.icon_theme_expanded = false;
        self.debug_expanded = false;
        self.expanded_app = None;
        self.app_search.clear();
        self.search_focus = false;
        self.dragging = None;
        self.drag_preview = None;
        self.slider_waves.clear();
        self.scroll_active_until = None;
        self.pressed = None;
        self.press_pos = None;
        self.page_pos = from;
        self.page_anim = Some(ScalarAnim::new(
            from,
            tab as f32,
            now,
            DURATION_DEFAULT_SPATIAL,
            Ease::Curve(&CURVE_DEFAULT_SPATIAL),
        ));
    }

    pub fn switch_tab(&mut self, dir: i32, now: Instant) {
        let len = TABS.len() as i32;
        let next = (self.tab as i32 + dir).rem_euclid(len) as usize;
        self.set_tab(next, now);
    }

    pub fn begin_tab_repeat(&mut self, dir: i32, now: Instant) {
        self.tab_repeat_dir = Some(dir);
        self.tab_repeat_interval_ms = 200;
        self.switch_tab(dir, now);
        self.tab_repeat_at = Some(now + Duration::from_millis(200));
    }

    pub fn end_tab_repeat(&mut self) {
        self.tab_repeat_dir = None;
        self.tab_repeat_at = None;
        self.tab_repeat_interval_ms = 200;
    }

    pub fn advance_tab_repeat(&mut self, now: Instant) -> bool {
        let Some(dir) = self.tab_repeat_dir else {
            return false;
        };
        let Some(at) = self.tab_repeat_at else {
            return false;
        };
        if now < at {
            return false;
        }
        self.tab_repeat_interval_ms =
            ((self.tab_repeat_interval_ms as f64 * 0.82).round() as u64).max(80);
        self.switch_tab(dir, now);
        self.tab_repeat_at = Some(now + Duration::from_millis(self.tab_repeat_interval_ms));
        true
    }

    fn color_anim(
        &mut self,
        key: &str,
        target: Color,
        now: Instant,
        duration: Duration,
        ease: Ease,
    ) -> Color {
        if !self.color_anims.contains_key(key) {
            self.color_anims.insert(
                key.to_string(),
                ColorAnim {
                    from: target,
                    to: target,
                    start: now,
                    duration,
                    ease,
                },
            );
            return target;
        }
        let current = self.color_anims.get(key).unwrap();
        if current.to != target {
            let from = current.eval(now);
            let anim = ColorAnim {
                from,
                to: target,
                start: now,
                duration,
                ease,
            };
            let value = anim.eval(now);
            self.color_anims.insert(key.to_string(), anim);
            return value;
        }
        current.eval(now)
    }

    fn toggle_progress(&mut self, key: &str, checked: bool, now: Instant) -> f32 {
        let target = if checked { 1.0 } else { 0.0 };
        if let Some(anim) = self.toggle_anims.get(key) {
            if (anim.to - target).abs() > 0.0001 {
                let from = anim.eval(now);
                self.toggle_anims.insert(
                    key.to_string(),
                    ScalarAnim::new(
                        from,
                        target,
                        now,
                        DURATION_FAST_SPATIAL,
                        Ease::Curve(&CURVE_FAST_SPATIAL),
                    ),
                );
                return from;
            }
            return anim.eval(now);
        }
        self.toggle_anims.insert(
            key.to_string(),
            ScalarAnim::new(
                target,
                target,
                now,
                DURATION_FAST_SPATIAL,
                Ease::Curve(&CURVE_FAST_SPATIAL),
            ),
        );
        target
    }

    fn toggle_press_progress(&mut self, key: &str, pressed: bool, now: Instant) -> f32 {
        let target = if pressed { 1.0 } else { 0.0 };
        if let Some(anim) = self.toggle_press_anims.get(key) {
            if (anim.to - target).abs() > 0.0001 {
                let from = anim.eval(now);
                self.toggle_press_anims.insert(
                    key.to_string(),
                    ScalarAnim::new(
                        from,
                        target,
                        now,
                        DURATION_FAST_SPATIAL,
                        Ease::Curve(&CURVE_FAST_SPATIAL),
                    ),
                );
                return from;
            }
            return anim.eval(now);
        }
        self.toggle_press_anims.insert(
            key.to_string(),
            ScalarAnim::new(
                target,
                target,
                now,
                DURATION_FAST_SPATIAL,
                Ease::Curve(&CURVE_FAST_SPATIAL),
            ),
        );
        target
    }

    pub fn start_ripple(&mut self, key: &str, press_x: f32, press_y: f32, now: Instant) {
        self.ripples.retain(|_, ripple| {
            if let Some(start) = ripple.fade_start {
                now.saturating_duration_since(start) < DURATION_SLOW_EFFECTS
            } else {
                now.saturating_duration_since(ripple.start) < DURATION_RIPPLE
            }
        });
        self.ripples.insert(
            key.to_string(),
            RippleAnim {
                press_x,
                press_y,
                start: now,
                fade_start: None,
            },
        );
    }

    fn ripple(
        &mut self,
        key: &str,
        width: f32,
        height: f32,
        now: Instant,
        pressed: bool,
    ) -> Option<(f32, f32, f32, f32)> {
        let anim = self.ripples.get(key)?.clone();
        let elapsed = now.saturating_duration_since(anim.start);
        let end_radius = ripple_end_radius(anim.press_x, anim.press_y, width, height);
        let progress = (elapsed.as_secs_f32() / DURATION_RIPPLE.as_secs_f32()).clamp(0.0, 1.0);
        let eased = ease_value(Ease::Curve(&CURVE_STANDARD), progress);
        let radius = end_radius * eased;
        let mut fade_start = anim.fade_start;
        if fade_start.is_none() && !pressed && (elapsed >= DURATION_RIPPLE || radius > end_radius * 0.99)
        {
            fade_start = Some(now);
            if let Some(entry) = self.ripples.get_mut(key) {
                entry.fade_start = fade_start;
            }
        }
        let alpha = if let Some(start) = fade_start {
            let fade_elapsed = now.saturating_duration_since(start);
            if fade_elapsed >= DURATION_SLOW_EFFECTS {
                self.ripples.remove(key);
                return None;
            }
            let fp = fade_elapsed.as_secs_f32() / DURATION_SLOW_EFFECTS.as_secs_f32();
            let fe = ease_value(Ease::Curve(&CURVE_SLOW_EFFECTS), fp);
            0.1 * (1.0 - fe)
        } else {
            0.1
        };
        Some((anim.press_x, anim.press_y, radius, alpha))
    }

    fn slider_visual(
        &mut self,
        key: &str,
        target: f32,
        dragging: bool,
        now: Instant,
    ) -> f32 {
        if dragging {
            self.slider_anims.insert(
                key.to_string(),
                ScalarAnim::new(target, target, now, Duration::ZERO, Ease::OutCubic),
            );
            return target;
        }
        if let Some(anim) = self.slider_anims.get(key) {
            if (anim.to - target).abs() > 0.0001 {
                let from = anim.eval(now);
                self.slider_anims.insert(
                    key.to_string(),
                    ScalarAnim::new(
                        from,
                        target,
                        now,
                        DURATION_DEFAULT_SPATIAL,
                        Ease::Curve(&CURVE_DEFAULT_SPATIAL),
                    ),
                );
                self.pulse_slider_wave(key, now);
                return from;
            }
            return anim.eval(now);
        }
        self.slider_anims.insert(
            key.to_string(),
            ScalarAnim::new(
                target,
                target,
                now,
                DURATION_DEFAULT_SPATIAL,
                Ease::Curve(&CURVE_DEFAULT_SPATIAL),
            ),
        );
        target
    }

    fn start_slider_wave(&mut self, key: &str, now: Instant) {
        self.slider_waves.insert(
            key.to_string(),
            SliderWaveAnim {
                started: now,
                released: None,
            },
        );
    }

    fn pulse_slider_wave(&mut self, key: &str, now: Instant) {
        self.slider_waves.insert(
            key.to_string(),
            SliderWaveAnim {
                started: now,
                released: Some(now),
            },
        );
    }

    fn release_slider_wave(&mut self, key: &str, now: Instant) {
        if let Some(wave) = self.slider_waves.get_mut(key) {
            wave.released = Some(now);
        }
    }

    fn slider_wave(&mut self, key: &str, now: Instant) -> (f32, f32) {
        let Some(wave) = self.slider_waves.get(key).cloned() else {
            return (0.0, 0.0);
        };
        let elapsed = now.saturating_duration_since(wave.started);
        let in_progress = (elapsed.as_secs_f32()
            / DURATION_SLIDER_WAVE_IN.as_secs_f32())
        .clamp(0.0, 1.0);
        let mut amount = 1.0 - (1.0 - in_progress).powi(3);
        if let Some(released) = wave.released {
            let since = now.saturating_duration_since(released);
            if since >= DURATION_SLIDER_WAVE_HOLD {
                let out = (since.saturating_sub(DURATION_SLIDER_WAVE_HOLD).as_secs_f32()
                    / DURATION_SLIDER_WAVE_OUT.as_secs_f32())
                .clamp(0.0, 1.0);
                if out >= 1.0 {
                    self.slider_waves.remove(key);
                    return (0.0, 0.0);
                }
                amount = amount.min((1.0 - out).powi(3));
            }
        }
        let phase = (elapsed.as_secs_f32() / DURATION_SLIDER_WAVE_CYCLE.as_secs_f32()) % 1.0;
        (amount, phase)
    }

    fn set_scrollbar_target(&mut self, target: f32, now: Instant) {
        let from = self
            .scrollbar_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(target);
        self.scrollbar_anim = Some(ScalarAnim::new(
            from,
            target,
            now,
            DURATION_SCROLLBAR,
            Ease::OutCubic,
        ));
    }

    pub fn activate_scrollbar(&mut self, now: Instant) {
        self.scroll_active_until = Some(now + Duration::from_millis(900));
        self.set_scrollbar_target(0.8, now);
    }

    pub fn release_scrollbar(&mut self, now: Instant) {
        self.scroll_active_until = None;
        self.set_scrollbar_target(0.0, now);
    }

    pub fn scrollbar_alpha(&self, now: Instant) -> f32 {
        self.scrollbar_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(0.0)
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.card_anim.as_ref().map(|a| a.active(now)).unwrap_or(false)
            || self.content_animating(now)
    }

    pub fn content_animating(&self, now: Instant) -> bool {
        self.page_anim.as_ref().map(|a| a.active(now)).unwrap_or(false)
            || self.tab_repeat_dir.is_some()
            || self.toggle_anims.values().any(|a| a.active(now))
            || self.toggle_press_anims.values().any(|a| a.active(now))
            || self.ripples.values().any(|ripple| {
                if let Some(start) = ripple.fade_start {
                    now.saturating_duration_since(start) < DURATION_SLOW_EFFECTS
                } else {
                    now.saturating_duration_since(ripple.start) < DURATION_RIPPLE
                }
            })
            || self.slider_anims.values().any(|a| a.active(now))
            || self.slider_waves.values().any(|wave| {
                wave.released.map_or(true, |released| {
                    now.saturating_duration_since(released)
                        < DURATION_SLIDER_WAVE_HOLD + DURATION_SLIDER_WAVE_OUT
                })
            })
            || self.color_anims.values().any(|a| a.active(now))
            || self
                .scrollbar_anim
                .as_ref()
                .map(|a| a.active(now))
                .unwrap_or(false)
    }

    fn ensure_visible(&mut self, layout: &SettingsLayout) {
        let Some((y, h, _)) = layout.selectable_content.get(self.sel) else {
            return;
        };
        let view_h = layout.content_h;
        if *y < self.scroll {
            self.scroll = (*y - 4.0).max(0.0);
        } else if y + h > self.scroll + view_h {
            self.scroll = (y + h - view_h + 4.0).max(0.0);
        }
        self.scroll = self.scroll.clamp(0.0, layout.max_scroll.max(0.0));
    }
}

struct PendingEcho {
    seq: i64,
    until: Instant,
}

pub struct SettingsHub {
    pub data: SettingsData,
    pub state: SettingsMenuState,
    pending: HashMap<&'static str, PendingEcho>,
    next_seq: i64,
}

impl SettingsHub {
    pub fn new() -> Self {
        let mut data = SettingsData::new();
        data.icon_themes = scan_icon_themes();
        SettingsHub {
            data,
            state: SettingsMenuState::default(),
            pending: HashMap::new(),
            next_seq: 0,
        }
    }

    pub fn open(&mut self, tab: usize) -> SettingsOutcome {
        self.prune_pending();
        self.state.prepare(tab);
        self.data.reload(true);
        self.data.icon_themes = scan_icon_themes();
        SettingsOutcome {
            redraw: true,
            close: false,
            picker: None,
            refresh_audio: true,
            refresh_perf: tab == 4,
            refresh_info: tab == 6,
            ..Default::default()
        }
    }

    fn take_seq(&mut self) -> i64 {
        self.next_seq += 1;
        self.next_seq
    }

    fn mark_echo(&mut self, key: &'static str, seq: i64) {
        self.pending.insert(
            key,
            PendingEcho {
                seq,
                until: Instant::now() + Duration::from_secs(5),
            },
        );
    }

    fn prune_pending(&mut self) {
        let now = Instant::now();
        self.pending.retain(|_, entry| entry.until > now);
    }

    fn filter_seq_field(
        &mut self,
        obj: &mut serde_json::Map<String, Value>,
        field: &str,
        seq_field: &str,
        key: &'static str,
    ) {
        if !obj.contains_key(field) {
            return;
        }
        let seq = obj.get(seq_field).and_then(Value::as_i64).unwrap_or(0);
        let Some(pending) = self.pending.get(key) else {
            return;
        };
        if seq >= pending.seq {
            self.pending.remove(key);
        } else {
            obj.remove(field);
        }
    }

    pub fn filter_feedback(&mut self, msg: &Value) -> Option<Value> {
        let kind = msg.get("type").and_then(Value::as_str)?;
        if !matches!(kind, "blur" | "corner" | "transparency" | "idle") {
            return None;
        }
        self.prune_pending();
        let mut filtered = msg.clone();
        let Some(obj) = filtered.as_object_mut() else {
            return Some(filtered);
        };
        match kind {
            "blur" => self.filter_seq_field(obj, "radius", "radius_seq", "blur"),
            "corner" => self.filter_seq_field(obj, "radius", "radius_seq", "corner"),
            "transparency" => {
                self.filter_seq_field(obj, "transparent", "transparent_seq", "transparency.transparent");
                self.filter_seq_field(obj, "amount", "amount_seq", "transparency.amount");
            }
            "idle" => {
                self.filter_seq_field(obj, "lock_timeout", "lock_timeout_seq", "idle.lock");
                self.filter_seq_field(
                    obj,
                    "screen_off_delay",
                    "screen_off_delay_seq",
                    "idle.screen_off",
                );
                self.filter_seq_field(
                    obj,
                    "locked_screen_off_delay",
                    "locked_screen_off_delay_seq",
                    "idle.locked_screen_off",
                );
                self.filter_seq_field(
                    obj,
                    "suspend_timeout",
                    "suspend_timeout_seq",
                    "idle.suspend",
                );
            }
            _ => {}
        }
        Some(filtered)
    }

    pub fn apply_message(&mut self, msg: &Value) -> bool {
        self.data.apply_message(msg)
    }

    pub fn reload(&mut self) -> bool {
        self.prune_pending();
        if !self.pending.is_empty() {
            return false;
        }
        self.data.reload(false)
    }

    pub fn release_key(&mut self) {
        self.state.end_tab_repeat();
    }

    fn activate(&mut self, action: &Action) -> SettingsOutcome {
        let mut outcome = SettingsOutcome {
            redraw: true,
            ..Default::default()
        };
        match action {
            Action::Wallpaper => {
                outcome.close = true;
                outcome.picker = Some("wallpaper");
            }
            Action::ToggleIconThemes => {
                self.state.icon_theme_expanded = !self.state.icon_theme_expanded;
            }
            Action::SetIconTheme(name) => {
                self.data.icon_theme = name.clone();
                self.state.icon_theme_expanded = false;
                settings::set_str("appearance", "iconTheme", name);
                send_daemon(json!({"op": "theme.setIconTheme", "theme": name}));
            }
            Action::CyclePauseWallpaper => {
                let next = match self.data.pause_mode.as_str() {
                    "off" => "fullscreen",
                    "fullscreen" => "window",
                    _ => "off",
                };
                self.data.pause_mode = next.to_string();
                settings::set_str("appearance", "pauseWallpaper", next);
            }
            Action::CycleRenderer => {
                let next = match self.data.renderer.as_str() {
                    "auto" => "vulkan",
                    "vulkan" => "opengl",
                    "opengl" => "software",
                    _ => "auto",
                };
                self.data.renderer = next.to_string();
                settings::set_str("system", "renderer", next);
                crate::gpu::reload();
                crate::gpu::active();
                outcome.renderer_changed = true;
            }
            Action::ToggleDebug => {
                self.state.debug_expanded = !self.state.debug_expanded;
            }
            Action::ToggleDarkMode => {
                let value = !self.data.dark_mode;
                self.data.dark_mode = value;
                settings::set_bool("appearance", "darkMode", value);
                send_daemon(json!({"op": "theme.setDark", "dark": value}));
            }
            Action::ToggleStaticRgb => {
                let value = !self.data.static_rgb;
                self.data.static_rgb = value;
                settings::set_bool("appearance", "staticRgb", value);
                send_daemon(json!({"op": "rgb.setEnabled", "value": value}));
            }
            Action::Visualizer(vis) => {
                self.cycle_visualizer(vis);
            }
            Action::Perf(mode) => {
                if mode == "performance" && !self.data.perf.has_performance {
                    return SettingsOutcome::default();
                }
                self.data.perf.mode = mode.clone();
                send_daemon(json!({"op": "perf.set", "mode": mode}));
                outcome.perf_invalidate = true;
            }
            Action::ToggleApp(idx) => {
                let idx = *idx;
                if self.state.expanded_app == Some(idx) {
                    self.state.expanded_app = None;
                    self.state.search_focus = false;
                } else {
                    self.state.expanded_app = Some(idx);
                    self.state.app_search.clear();
                    self.state.search_focus = false;
                }
            }
            Action::AppReset(idx) => {
                let cat = self
                    .data
                    .apps
                    .rows
                    .get(*idx)
                    .map(|row| row.cat.clone())
                    .unwrap_or_default();
                if !cat.is_empty() {
                    send_daemon(json!({"op": "apps.reset", "cat": cat}));
                }
                self.state.app_search.clear();
                self.state.expanded_app = None;
                self.state.search_focus = false;
            }
            Action::AppOption { cat, id } => {
                send_daemon(json!({"op": "apps.set", "cat": cat, "id": id}));
                self.state.app_search.clear();
                self.state.expanded_app = None;
                self.state.search_focus = false;
            }
            Action::AvatarChoose => {
                outcome.close = true;
                outcome.picker = Some("avatar");
            }
            Action::AvatarClear => {
                self.data.avatar.clear();
                settings::set_str("account", "avatar", "");
            }
            Action::AudioDefault { id, sink } => {
                if *sink {
                    for device in &mut self.data.audio.sinks {
                        device.is_default = device.id == *id;
                    }
                } else {
                    for device in &mut self.data.audio.sources {
                        device.is_default = device.id == *id;
                    }
                }
                outcome.audio_default = Some(*id);
            }
        }
        outcome
    }

    fn cycle_visualizer(&mut self, vis: &VisAction) {
        let settings = &mut self.data.visualizer;
        match vis {
            VisAction::Mode => {
                settings.mode = settings.mode.next();
                settings::set_str("visualizer", "mode", settings.mode.as_str());
            }
            VisAction::Bars => {
                let options = [24, 32, 48, 64];
                let idx = options.iter().position(|v| *v == settings.bars).unwrap_or(2);
                settings.bars = options[(idx + 1) % options.len()];
                settings::set_i64("visualizer", "bars", settings.bars);
            }
            VisAction::Topbar => {
                settings.topbar = !settings.topbar;
                settings::set_bool("visualizer", "topbar", settings.topbar);
            }
            VisAction::Thickness => {
                let options = [1, 2, 3, 4];
                let idx = options.iter().position(|v| *v == settings.thickness).unwrap_or(0);
                settings.thickness = options[(idx + 1) % options.len()];
                settings::set_i64("visualizer", "thickness", settings.thickness);
            }
            VisAction::Fps => {
                let options = [10, 15, 20, 30, 45, 60];
                let idx = options.iter().position(|v| *v == settings.fps).unwrap_or(1);
                settings.fps = options[(idx + 1) % options.len()];
                settings::set_i64("visualizer", "fps", settings.fps);
            }
            VisAction::Smoothing => {
                let options = [0.0, 0.25, 0.5, 0.75, 0.9, 0.95];
                let idx = options
                    .iter()
                    .position(|v| (v - settings.wave_smoothing).abs() < 0.001)
                    .unwrap_or(2);
                settings.wave_smoothing = options[(idx + 1) % options.len()];
                settings::set_f64("visualizer", "waveSmoothing", settings.wave_smoothing);
            }
            VisAction::Width => {
                let options = [80, 100, 120, 140, 160, 180, 200, 240];
                let idx = options.iter().position(|v| *v == settings.width).unwrap_or(3);
                settings.width = options[(idx + 1) % options.len()];
                settings::set_i64("visualizer", "width", settings.width);
            }
            VisAction::FollowMusic => {
                settings.follow_music = !settings.follow_music;
                settings::set_bool("visualizer", "followMusic", settings.follow_music);
            }
        }
    }

    pub fn handle_hit(&mut self, hit: SettingsHit) -> SettingsOutcome {
        match hit {
            SettingsHit::Tab(idx) => {
                if idx != self.state.tab {
                    self.state.set_tab(idx, Instant::now());
                    return SettingsOutcome {
                        redraw: true,
                        refresh_audio: idx == 1,
                        refresh_perf: idx == 4,
                        refresh_info: idx == 6,
                        ..Default::default()
                    };
                }
                SettingsOutcome::default()
            }
            SettingsHit::Close => SettingsOutcome {
                close: true,
                ..Default::default()
            },
            SettingsHit::Row(action) | SettingsHit::Option(action) => self.activate(&action),
            SettingsHit::Reset(id) => self.reset_slider(&id),
            SettingsHit::Slider(id) => {
                let now = Instant::now();
                self.state.start_slider_wave(&format!("{:?}", id), now);
                self.state.dragging = Some(id);
                self.state.drag_preview = None;
                SettingsOutcome {
                    redraw: true,
                    ..Default::default()
                }
            }
            SettingsHit::Search => {
                self.state.search_focus = true;
                SettingsOutcome {
                    redraw: true,
                    ..Default::default()
                }
            }
        }
    }

    pub fn end_drag(&mut self) -> bool {
        let Some(id) = self.state.dragging.take() else {
            return false;
        };
        if let Some(value) = self.state.drag_preview.take() {
            let _ = self.set_slider(&id, value);
        }
        self.state
            .release_slider_wave(&format!("{:?}", id), Instant::now());
        true
    }

    pub fn drag_to(&mut self, x: f32, layout: &SettingsLayout) -> SettingsOutcome {
        let Some(id) = self.state.dragging.clone() else {
            return SettingsOutcome::default();
        };
        let Some((sx, sw)) = layout.slider_box(&id) else {
            return SettingsOutcome::default();
        };
        let value = ((x - sx) / sw.max(1.0)).clamp(0.0, 1.0);
        let changed = self.state.drag_preview != Some(value);
        self.state.drag_preview = Some(value);
        SettingsOutcome {
            redraw: changed,
            ..Default::default()
        }
    }

    fn set_slider(&mut self, id: &SliderId, value: f32) -> SettingsOutcome {
        let value = slider_quantized_value(id, value as f64);
        let mut changed = false;
        match id {
            SliderId::Blur => {
                let radius = value;
                if (radius - self.data.blur).abs() > 0.0001 {
                    let seq = self.take_seq();
                    self.data.blur = radius;
                    self.mark_echo("blur", seq);
                    send_daemon(json!({"op": "blur.set", "value": radius, "seq": seq}));
                    changed = true;
                }
            }
            SliderId::Corner => {
                let radius = value;
                if (radius - self.data.corner).abs() > 0.0001 {
                    let seq = self.take_seq();
                    self.data.corner = radius;
                    self.mark_echo("corner", seq);
                    send_daemon(json!({"op": "corner.set", "value": radius, "seq": seq}));
                    changed = true;
                }
            }
            SliderId::Transparency => {
                let amount = value;
                let transparency = amount > 0.0;
                if (amount - self.data.transparency_amount).abs() > 0.0001
                    || transparency != self.data.transparency
                {
                    let seq = self.take_seq();
                    self.data.transparency_amount = amount;
                    self.data.transparency = transparency;
                    self.mark_echo("transparency.amount", seq);
                    self.mark_echo("transparency.transparent", seq);
                    send_daemon(json!({"op": "transparency.setAmount", "value": amount, "seq": seq}));
                    send_daemon(json!({"op": "transparency.set", "value": transparency, "seq": seq}));
                    changed = true;
                }
            }
            SliderId::KeyboardBrightness => {
                let value = value as f32;
                if (value - self.data.keyboard_brightness).abs() > 0.0001 {
                    self.data.keyboard_brightness = value;
                    send_daemon(json!({"op": "keyboard_brightness.set", "value": value}));
                    changed = true;
                }
            }
            SliderId::LockTimeout => {
                let value = value as i64;
                if value != self.data.lock_timeout {
                    let seq = self.take_seq();
                    self.data.lock_timeout = value;
                    self.mark_echo("idle.lock", seq);
                    send_daemon(json!({"op": "idle.setLockTimeout", "value": value, "seq": seq}));
                    changed = true;
                }
            }
            SliderId::ScreenOff => {
                let value = value as i64;
                if value != self.data.screen_off_delay {
                    let seq = self.take_seq();
                    self.data.screen_off_delay = value;
                    self.mark_echo("idle.screen_off", seq);
                    send_daemon(json!({"op": "idle.setScreenOffDelay", "value": value, "seq": seq}));
                    changed = true;
                }
            }
            SliderId::Suspend => {
                let value = value as i64;
                if value != self.data.suspend_timeout {
                    let seq = self.take_seq();
                    self.data.suspend_timeout = value;
                    self.mark_echo("idle.suspend", seq);
                    send_daemon(json!({"op": "idle.setSuspendTimeout", "value": value, "seq": seq}));
                    changed = true;
                }
            }
            SliderId::ChargeLimit => {
                let value = value as i64;
                if Some(value) != self.data.perf.charge_limit {
                    let actual = crate::charge::write_limit(value)
                        .or_else(crate::charge::read_limit);
                    crate::charge::save_limit(actual.unwrap_or(value));
                    if actual != self.data.perf.charge_limit {
                        self.data.perf.charge_limit = actual;
                        changed = true;
                    }
                }
            }
        }
        SettingsOutcome {
            redraw: changed,
            ..Default::default()
        }
    }

    fn reset_slider(&mut self, id: &SliderId) -> SettingsOutcome {
        let outcome = SettingsOutcome {
            redraw: true,
            ..Default::default()
        };
        let seq = self.take_seq();
        match id {
            SliderId::Blur => {
                self.data.blur = 16.0;
                self.mark_echo("blur", seq);
                send_daemon(json!({"op": "blur.reset", "seq": seq}));
            }
            SliderId::Corner => {
                self.data.corner = 16.0;
                self.mark_echo("corner", seq);
                send_daemon(json!({"op": "corner.reset", "seq": seq}));
            }
            SliderId::Transparency => {
                self.data.transparency_amount = 0.15;
                self.data.transparency = true;
                self.mark_echo("transparency.amount", seq);
                self.mark_echo("transparency.transparent", seq);
                send_daemon(json!({"op": "transparency.resetAmount", "seq": seq}));
                send_daemon(json!({"op": "transparency.set", "value": true, "seq": seq}));
            }
            SliderId::KeyboardBrightness => {
                self.data.keyboard_brightness = 1.0;
                send_daemon(json!({"op": "keyboard_brightness.set", "value": 1.0}));
            }
            SliderId::LockTimeout => {
                let value = self.data.lock_def;
                self.data.lock_timeout = value;
                self.mark_echo("idle.lock", seq);
                send_daemon(json!({"op": "idle.setLockTimeout", "value": value, "seq": seq}));
            }
            SliderId::ScreenOff => {
                let value = self.data.screen_off_def;
                self.data.screen_off_delay = value;
                self.mark_echo("idle.screen_off", seq);
                send_daemon(json!({"op": "idle.setScreenOffDelay", "value": value, "seq": seq}));
            }
            SliderId::Suspend => {
                let value = self.data.suspend_def;
                self.data.suspend_timeout = value;
                self.mark_echo("idle.suspend", seq);
                send_daemon(json!({"op": "idle.setSuspendTimeout", "value": value, "seq": seq}));
            }
            SliderId::ChargeLimit => {
                let actual = crate::charge::write_limit(crate::charge::MAX_LIMIT)
                    .or_else(crate::charge::read_limit);
                crate::charge::save_limit(actual.unwrap_or(crate::charge::MAX_LIMIT));
                self.data.perf.charge_limit = actual;
            }
        }
        self.state
            .pulse_slider_wave(&format!("{:?}", id), Instant::now());
        outcome
    }

    pub fn handle_key(
        &mut self,
        keysym: Keysym,
        utf8: Option<&str>,
        modifiers: Modifiers,
        layout: &SettingsLayout,
    ) -> SettingsOutcome {
        let mut outcome = SettingsOutcome::default();
        if self.state.search_focus {
            if keysym == Keysym::Escape {
                if !self.state.app_search.is_empty() {
                    self.state.app_search.clear();
                } else {
                    self.state.search_focus = false;
                }
                outcome.redraw = true;
                return outcome;
            }
            if keysym == Keysym::BackSpace {
                self.state.app_search.pop();
                outcome.redraw = true;
                return outcome;
            }
            if keysym == Keysym::Return || keysym == Keysym::KP_Enter {
                if let Some(idx) = self.state.expanded_app {
                    let cat = self
                        .data
                        .apps
                        .rows
                        .get(idx)
                        .map(|row| row.cat.clone())
                        .unwrap_or_default();
                    let options = self.data.apps.options(&cat, &self.state.app_search);
                    if let Some(entry) = options.first() {
                        return self.activate(&Action::AppOption {
                            cat,
                            id: entry.id.clone(),
                        });
                    }
                }
                return outcome;
            }
            if modifiers.ctrl || modifiers.alt || modifiers.logo {
                return outcome;
            }
            if let Some(text) = utf8 {
                let mut changed = false;
                for ch in text.chars() {
                    if !ch.is_control() {
                        self.state.app_search.push(ch);
                        changed = true;
                    }
                }
                if changed {
                    outcome.redraw = true;
                }
                return outcome;
            }
            return outcome;
        }
        if keysym == Keysym::Escape {
            outcome.close = true;
            return outcome;
        }
        if keysym == Keysym::Left {
            let now = Instant::now();
            self.state.switch_tab(-1, now);
            outcome.redraw = true;
            outcome.refresh_audio = self.state.tab == 1;
            outcome.refresh_perf = self.state.tab == 4;
            outcome.refresh_info = self.state.tab == 6;
            return outcome;
        }
        if keysym == Keysym::Right {
            let now = Instant::now();
            self.state.switch_tab(1, now);
            outcome.redraw = true;
            outcome.refresh_audio = self.state.tab == 1;
            outcome.refresh_perf = self.state.tab == 4;
            outcome.refresh_info = self.state.tab == 6;
            return outcome;
        }
        if keysym == Keysym::Tab || keysym == Keysym::ISO_Left_Tab {
            let dir = if keysym == Keysym::ISO_Left_Tab || modifiers.shift {
                -1
            } else {
                1
            };
            let now = Instant::now();
            self.state.begin_tab_repeat(dir, now);
            outcome.redraw = true;
            return outcome;
        }
        if keysym == Keysym::Up {
            if !layout.selectable_content.is_empty() {
                self.state.keyboard_hover = true;
                self.state.sel = self.state.sel.saturating_sub(1);
                self.state.ensure_visible(layout);
                outcome.redraw = true;
            }
            return outcome;
        }
        if keysym == Keysym::Down {
            if !layout.selectable_content.is_empty() {
                let last = layout.selectable_content.len() - 1;
                self.state.keyboard_hover = true;
                self.state.sel = (self.state.sel + 1).min(last);
                self.state.ensure_visible(layout);
                outcome.redraw = true;
            }
            return outcome;
        }
        if keysym == Keysym::Return || keysym == Keysym::KP_Enter {
            if let Some((_, _, action)) = layout.selectable_content.get(self.state.sel) {
                return self.activate(&action.clone());
            }
        }
        outcome
    }
}

enum PageItem {
    Gap(f32),
    Section(&'static str),
    Action {
        icon: &'static str,
        label: String,
        subtitle: String,
        action: Action,
        active: Option<usize>,
    },
    Value {
        icon: &'static str,
        label: &'static str,
        value: String,
        action: Action,
        active: Option<usize>,
    },
    Switch {
        icon: &'static str,
        label: &'static str,
        subtitle: String,
        checked: bool,
        action: Action,
        active: Option<usize>,
    },
    Change {
        icon: &'static str,
        label: String,
        current: String,
        expanded: bool,
        action: Action,
        active: Option<usize>,
    },
    Choice {
        icon: &'static str,
        label: String,
        subtitle: String,
        selected: bool,
        dimmed: bool,
        action: Action,
        active: Option<usize>,
    },
    Slider {
        icon: &'static str,
        label: &'static str,
        text: String,
        value: f32,
        id: SliderId,
    },
    Option {
        label: String,
        selected: bool,
        action: Action,
        indent: f32,
        right: f32,
    },
    Search {
        placeholder: &'static str,
        text: String,
        active: bool,
        indent: f32,
        right: f32,
    },
    Info {
        label: String,
        value: String,
    },
    Message {
        icon: &'static str,
        label: &'static str,
    },
    Banner {
        label: &'static str,
    },
    Profile {
        path: String,
        action: Action,
    },
    AvatarFile {
        path: String,
        action: Action,
    },
    AboutHeader,
}

fn snap(v: f32, scale: f32) -> f32 {
    let s = scale.max(0.01);
    (v * s).round() / s
}

fn even(v: f32, scale: f32) -> f32 {
    let s = scale.max(0.01);
    (v * s / 2.0).round() * 2.0 / s
}

impl PageItem {
    fn height(&self, scale: f32) -> f32 {
        let h = match self {
            PageItem::Gap(h) => *h,
            PageItem::Section(_) => 14.0,
            PageItem::Action { .. } | PageItem::Switch { .. } => 58.0,
            PageItem::Value { .. } => 56.0,
            PageItem::Choice { .. } => 58.0,
            PageItem::Change { .. } => 64.0,
            PageItem::Slider { .. } => 70.0,
            PageItem::Option { .. } => 36.0,
            PageItem::Search { .. } => 34.0,
            PageItem::Info { .. } => 36.0,
            PageItem::Message { .. } => 220.0,
            PageItem::Banner { .. } => 42.0,
            PageItem::Profile { .. } => 82.0,
            PageItem::AvatarFile { .. } => 62.0,
            PageItem::AboutHeader => 124.0,
        };
        match self {
            PageItem::Gap(_) => snap(h, scale),
            _ => even(h, scale),
        }
    }

    fn is_card(&self) -> bool {
        matches!(
            self,
            PageItem::Action { .. }
                | PageItem::Value { .. }
                | PageItem::Switch { .. }
                | PageItem::Change { .. }
                | PageItem::Choice { .. }
                | PageItem::Slider { .. }
                | PageItem::Profile { .. }
                | PageItem::AvatarFile { .. }
                | PageItem::Info { .. }
        )
    }

    fn action(&self) -> Option<Action> {
        match self {
            PageItem::Action { action, .. }
            | PageItem::Value { action, .. }
            | PageItem::Switch { action, .. }
            | PageItem::Change { action, .. }
            | PageItem::Choice { action, .. } => Some(action.clone()),
            _ => None,
        }
    }

    fn is_selectable(&self) -> bool {
        matches!(
            self,
            PageItem::Action { .. }
                | PageItem::Value { .. }
                | PageItem::Switch { .. }
                | PageItem::Change { .. }
                | PageItem::Choice { .. }
        )
    }

    fn active_index(&self) -> Option<usize> {
        match self {
            PageItem::Action { active, .. }
            | PageItem::Value { active, .. }
            | PageItem::Switch { active, .. }
            | PageItem::Change { active, .. }
            | PageItem::Choice { active, .. } => *active,
            _ => None,
        }
    }

    fn set_active(&mut self, idx: usize) {
        match self {
            PageItem::Action { active, .. }
            | PageItem::Value { active, .. }
            | PageItem::Switch { active, .. }
            | PageItem::Change { active, .. }
            | PageItem::Choice { active, .. } => {
                if active.is_none() {
                    *active = Some(idx);
                }
            }
            _ => {}
        }
    }
}

fn vis_mode_label(mode: VisMode) -> &'static str {
    match mode {
        VisMode::Bars => "Bars",
        VisMode::Wave => "Wave",
        VisMode::Oscilloscope => "Oscilloscope",
    }
}

fn renderer_mode_label(value: &str) -> &'static str {
    match value.trim().to_ascii_lowercase().as_str() {
        "vulkan" | "vk" => "Vulkan",
        "opengl" | "gl" | "egl" | "gles" => "OpenGL",
        "software" | "cpu" | "skia" => "Software",
        _ => "Auto",
    }
}

fn build_page_items(data: &SettingsData, state: &SettingsMenuState, tab: usize) -> Vec<PageItem> {
    let mut items = Vec::new();
    match tab {
        0 => {
            items.push(PageItem::Section("Appearance"));
            items.push(PageItem::Action {
                icon: "wallpaper",
                label: "Wallpaper".into(),
                subtitle: "Set the desktop background".into(),
                action: Action::Wallpaper,
                active: None,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Value {
                icon: "apps",
                label: "Icon theme",
                value: data.icon_theme_label(),
                action: Action::ToggleIconThemes,
                active: None,
            });
            if state.icon_theme_expanded {
                if data.icon_themes.is_empty() {
                    items.push(PageItem::Gap(4.0));
                    items.push(PageItem::Info {
                        label: "No icon themes found".into(),
                        value: String::new(),
                    });
                } else {
                    for (i, (id, name)) in data.icon_themes.iter().enumerate() {
                        if i > 0 {
                            items.push(PageItem::Gap(2.0));
                        }
                        items.push(PageItem::Option {
                            label: name.clone(),
                            selected: id == &data.icon_theme,
                            action: Action::SetIconTheme(id.clone()),
                            indent: 60.0,
                            right: 14.0,
                        });
                    }
                }
                items.push(PageItem::Gap(10.0));
            }
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Value {
                icon: "player-pause",
                label: "Pause wallpaper",
                value: data.pause_mode_label().into(),
                action: Action::CyclePauseWallpaper,
                active: None,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Switch {
                icon: if data.dark_mode { "dark-mode" } else { "light-mode" },
                label: "Dark mode",
                subtitle: if data.dark_mode {
                    "Dark colors are active".into()
                } else {
                    "Light colors are active".into()
                },
                checked: data.dark_mode,
                action: Action::ToggleDarkMode,
                active: None,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Switch {
                icon: "brightness",
                label: "Static colors",
                subtitle: if data.static_rgb_available {
                    "Override RGB with wallpaper colors".into()
                } else {
                    "OpenRGB server not detected".into()
                },
                checked: data.static_rgb,
                action: Action::ToggleStaticRgb,
                active: None,
            });
            items.push(PageItem::Section("Effects"));
            items.push(PageItem::Slider {
                icon: "opacity",
                label: "Blur",
                text: format!("{}", data.blur.round() as i64),
                value: (data.blur / 32.0).clamp(0.0, 1.0) as f32,
                id: SliderId::Blur,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Slider {
                icon: "rounded-corner",
                label: "Corners",
                text: format!("{}", data.corner.round() as i64),
                value: (data.corner / 32.0).clamp(0.0, 1.0) as f32,
                id: SliderId::Corner,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Slider {
                icon: "layers",
                label: "Transparency",
                text: format!("{}%", (data.transparency_amount * 100.0).round() as i64),
                value: (data.transparency_amount / 0.5).clamp(0.0, 1.0) as f32,
                id: SliderId::Transparency,
            });
            items.push(PageItem::Section("Graphics"));
            items.push(PageItem::Value {
                icon: "cpu",
                label: "Renderer",
                value: data.renderer_label().into(),
                action: Action::CycleRenderer,
                active: None,
            });
        }
        1 => {
            items.push(PageItem::Section("Output"));
            if data.audio.sinks.is_empty() {
                items.push(PageItem::Info {
                    label: "No output devices found".into(),
                    value: String::new(),
                });
            } else {
                for device in &data.audio.sinks {
                    items.push(PageItem::Choice {
                        icon: "audio-volume-high",
                        label: device.desc.clone(),
                        subtitle: "Audio output".into(),
                        selected: device.is_default,
                        dimmed: false,
                        action: Action::AudioDefault {
                            id: device.id,
                            sink: true,
                        },
                        active: None,
                    });
                }
            }
            items.push(PageItem::Section("Input"));
            if data.audio.sources.is_empty() {
                items.push(PageItem::Info {
                    label: "No input devices found".into(),
                    value: String::new(),
                });
            } else {
                for device in &data.audio.sources {
                    items.push(PageItem::Choice {
                        icon: "mic",
                        label: device.desc.clone(),
                        subtitle: "Audio input".into(),
                        selected: device.is_default,
                        dimmed: false,
                        action: Action::AudioDefault {
                            id: device.id,
                            sink: false,
                        },
                        active: None,
                    });
                }
            }
        }
        2 => {
            items.push(PageItem::Section("Profile"));
            items.push(PageItem::Profile {
                path: data.avatar.clone(),
                action: Action::AvatarChoose,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::AvatarFile {
                path: data.avatar.clone(),
                action: Action::AvatarClear,
            });
        }
        3 => {
            if !data.visualizer_available {
                items.push(PageItem::Message {
                    icon: "error",
                    label: "Visualizer is currently unavailable",
                });
            } else {
                let vis = &data.visualizer;
                items.push(PageItem::Section("VISUALIZER"));
                items.push(PageItem::Value {
                    icon: "equalizer",
                    label: "Mode",
                    value: vis_mode_label(vis.mode).into(),
                    action: Action::Visualizer(VisAction::Mode),
                    active: None,
                });
                items.push(PageItem::Gap(4.0));
                items.push(PageItem::Value {
                    icon: "tune",
                    label: "Bars",
                    value: vis.bars.to_string(),
                    action: Action::Visualizer(VisAction::Bars),
                    active: None,
                });
                items.push(PageItem::Gap(4.0));
                items.push(PageItem::Switch {
                    icon: "music",
                    label: "Show in top bar",
                    subtitle: "Audio bars in the bar".into(),
                    checked: vis.topbar,
                    action: Action::Visualizer(VisAction::Topbar),
                    active: None,
                });
                items.push(PageItem::Gap(4.0));
                items.push(PageItem::Value {
                    icon: "bar-chart",
                    label: "Bar thickness",
                    value: format!("{}px", vis.thickness),
                    action: Action::Visualizer(VisAction::Thickness),
                    active: None,
                });
                items.push(PageItem::Gap(4.0));
                items.push(PageItem::Value {
                    icon: "tune",
                    label: "Frame rate",
                    value: format!("{} fps", vis.fps),
                    action: Action::Visualizer(VisAction::Fps),
                    active: None,
                });
                items.push(PageItem::Gap(4.0));
                items.push(PageItem::Value {
                    icon: "waves",
                    label: "Wave stabilizer",
                    value: if vis.wave_smoothing <= 0.0 {
                        "Off".into()
                    } else {
                        format!("{}%", (vis.wave_smoothing * 100.0).round() as i64)
                    },
                    action: Action::Visualizer(VisAction::Smoothing),
                    active: None,
                });
                items.push(PageItem::Gap(4.0));
                items.push(PageItem::Value {
                    icon: "graphic-eq",
                    label: "Width",
                    value: format!("{}px", vis.width),
                    action: Action::Visualizer(VisAction::Width),
                    active: None,
                });
                items.push(PageItem::Gap(4.0));
                items.push(PageItem::Switch {
                    icon: "music",
                    label: "Follow music",
                    subtitle: "Use album cover colors for the shell and RGB, and the cover as a Liquid wallpaper".into(),
                    checked: vis.follow_music,
                    action: Action::Visualizer(VisAction::FollowMusic),
                    active: None,
                });
            }
        }
        4 => {
            items.push(PageItem::Section("Performance"));
            let perf = &data.perf;
            let modes = [
                ("performance", "Performance", "cpu"),
                ("balanced", "Balanced", "tune"),
                ("power-saver", "Power Saver", "hibernate"),
            ];
            for (mode, label, icon) in modes {
                let available = mode != "performance" || perf.has_performance;
                items.push(PageItem::Choice {
                    icon,
                    label: label.into(),
                    subtitle: if !available {
                        "Not available on this system".into()
                    } else {
                        String::new()
                    },
                    selected: perf.mode == mode,
                    dimmed: !available,
                    action: Action::Perf(mode.into()),
                    active: None,
                });
            }
            if perf.degraded {
                items.push(PageItem::Banner {
                    label: "System reports degraded performance",
                });
            }
            if data.keyboard_brightness_available {
                items.push(PageItem::Section("Keyboard"));
                items.push(PageItem::Slider {
                    icon: "keyboard",
                    label: "Keyboard brightness",
                    text: format!(
                        "{}%",
                        (data.keyboard_brightness.clamp(0.0, 1.0) * 100.0).round() as i64
                    ),
                    value: data.keyboard_brightness.clamp(0.0, 1.0),
                    id: SliderId::KeyboardBrightness,
                });
            }
            if let Some(limit) = perf.charge_limit {
                items.push(PageItem::Section("Battery"));
                items.push(PageItem::Slider {
                    icon: "bat-100-chg",
                    label: "Charge limit",
                    text: format!("{}%", limit),
                    value: ((limit - crate::charge::MIN_LIMIT) as f32
                        / (crate::charge::MAX_LIMIT - crate::charge::MIN_LIMIT) as f32)
                        .clamp(0.0, 1.0),
                    id: SliderId::ChargeLimit,
                });
            }
            items.push(PageItem::Section("Screen Behavior"));
            items.push(PageItem::Slider {
                icon: "lock",
                label: "Lock the screen after",
                text: fmt_dur(data.lock_timeout),
                value: (data.lock_timeout as f32 / 1800.0).clamp(0.0, 1.0),
                id: SliderId::LockTimeout,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Slider {
                icon: "device-desktop",
                label: "Turn off the screen after",
                text: fmt_dur(data.screen_off_delay),
                value: (data.screen_off_delay as f32 / 1800.0).clamp(0.0, 1.0),
                id: SliderId::ScreenOff,
            });
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Slider {
                icon: "suspend",
                label: "Automatic suspend",
                text: fmt_dur(data.suspend_timeout),
                value: (data.suspend_timeout as f32 / 3600.0).clamp(0.0, 1.0),
                id: SliderId::Suspend,
            });
        }
        5 => {
            items.push(PageItem::Section("Default Applications"));
            let count = data.apps.rows.len();
            for (idx, row) in data.apps.rows.iter().enumerate() {
                let expanded = state.expanded_app == Some(idx);
                items.push(PageItem::Change {
                    icon: match row.icon.as_str() {
                        "search" => "search",
                        "folder" => "folder",
                        "cpu" => "cpu",
                        "notifications" => "notifications",
                        _ => "settings",
                    },
                    label: row.label.clone(),
                    current: row.current.clone(),
                    expanded,
                    action: Action::ToggleApp(idx),
                    active: None,
                });
                if expanded {
                    let cat = row.cat.as_str();
                    items.push(PageItem::Gap(4.0));
                    items.push(PageItem::Option {
                        label: data.apps.reset_label(cat).into(),
                        selected: data.apps.is_default(cat),
                        action: Action::AppReset(idx),
                        indent: 64.0,
                        right: 14.0,
                    });
                    items.push(PageItem::Gap(4.0));
                    items.push(PageItem::Search {
                        placeholder: "Search applications",
                        text: state.app_search.clone(),
                        active: state.search_focus,
                        indent: 64.0,
                        right: 14.0,
                    });
                    let options = data.apps.options(cat, &state.app_search);
                    if options.is_empty() {
                        items.push(PageItem::Gap(4.0));
                        items.push(PageItem::Info {
                            label: "No applications found".into(),
                            value: String::new(),
                        });
                        items.push(PageItem::Gap(4.0));
                    } else {
                        items.push(PageItem::Gap(2.0));
                        let current = data.apps.current_id(cat);
                        for (opt_idx, entry) in options.into_iter().enumerate() {
                            if opt_idx > 0 {
                                items.push(PageItem::Gap(2.0));
                            }
                            items.push(PageItem::Option {
                                selected: entry.id == current,
                                label: entry.name,
                                action: Action::AppOption {
                                    cat: cat.to_string(),
                                    id: entry.id,
                                },
                                indent: 64.0,
                                right: 14.0,
                            });
                        }
                        items.push(PageItem::Gap(10.0));
                    }
                }
                if idx + 1 < count {
                    items.push(PageItem::Gap(4.0));
                }
            }
        }
        _ => {
            items.push(PageItem::AboutHeader);
            items.push(PageItem::Gap(4.0));
            let info = &data.info;
            let rows = [
                ("Quickshell".to_string(), if info.qs_version.is_empty() { "unknown".into() } else { info.qs_version.clone() }),
                ("Compositor".to_string(), if info.compositor.is_empty() { "unknown".into() } else { info.compositor.clone() }),
                ("Kernel".to_string(), if info.kernel.is_empty() { "unknown".into() } else { info.kernel.clone() }),
                ("Uptime".to_string(), if info.uptime.is_empty() { "unknown".into() } else { info.uptime.clone() }),
                ("Host".to_string(), if info.host.is_empty() { "unknown".into() } else { info.host.clone() }),
            ];
            for (i, (label, value)) in rows.into_iter().enumerate() {
                items.push(PageItem::Info { label, value });
                if i + 1 < 5 {
                    items.push(PageItem::Gap(4.0));
                }
            }
            items.push(PageItem::Gap(4.0));
            items.push(PageItem::Value {
                icon: "cpu",
                label: "Debug",
                value: if state.debug_expanded { "Hide".into() } else { "Show".into() },
                action: Action::ToggleDebug,
                active: None,
            });
            if state.debug_expanded {
                let debug_rows = [
                    ("Rendering engine", info.renderer.clone()),
                    ("Renderer device", info.renderer_device.clone()),
                    ("Renderer status", info.renderer_detail.clone()),
                    ("Renderer mode", info.renderer_setting.clone()),
                    ("Env override", info.renderer_override.clone()),
                    ("Session", info.session.clone()),
                    ("Display", info.display.clone()),
                    ("PID", info.pid.clone()),
                ];
                for (label, value) in debug_rows {
                    items.push(PageItem::Gap(4.0));
                    items.push(PageItem::Info {
                        label: label.to_string(),
                        value,
                    });
                }
            }
        }
    }
    let mut wrapped = Vec::new();
    let mut has_block = false;
    let mut prev_card = false;
    for item in items {
        match item {
            PageItem::Section(_) => {
                if has_block && !matches!(wrapped.last(), Some(PageItem::Gap(_))) {
                    wrapped.push(PageItem::Gap(13.0));
                }
                wrapped.push(item);
                wrapped.push(PageItem::Gap(13.0));
                has_block = true;
                prev_card = false;
            }
            PageItem::Message { .. } | PageItem::Banner { .. } => {
                if has_block && !matches!(wrapped.last(), Some(PageItem::Gap(_))) {
                    wrapped.push(PageItem::Gap(13.0));
                }
                wrapped.push(item);
                has_block = true;
                prev_card = false;
            }
            PageItem::Gap(_) => {
                wrapped.push(item);
                prev_card = false;
            }
            other => {
                let card = other.is_card();
                if card && has_block && !matches!(wrapped.last(), Some(PageItem::Gap(_))) {
                    wrapped.push(PageItem::Gap(if prev_card { 4.0 } else { 13.0 }));
                }
                wrapped.push(other);
                has_block = true;
                prev_card = card;
            }
        }
    }
    let mut selectable = 0usize;
    for item in &mut wrapped {
        if item.is_selectable() {
            item.set_active(selectable);
            selectable += 1;
        }
    }
    wrapped
}

fn blend(color: Color, alpha: f32) -> Color {
    Color {
        a: (color.a as f32 * alpha.clamp(0.0, 1.0)).round() as u8,
        ..color
    }
}

fn composite_over(base: Color, top: Color) -> Color {
    let ta = top.a as f32 / 255.0;
    let ba = base.a as f32 / 255.0;
    let out_a = ta + ba * (1.0 - ta);
    if out_a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let channel = |b: u8, t: u8| -> u8 {
        ((t as f32 * ta + b as f32 * ba * (1.0 - ta)) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::rgba(
        channel(base.r, top.r),
        channel(base.g, top.g),
        channel(base.b, top.b),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

#[derive(Clone, Copy)]
struct CardSpan {
    top: bool,
    bottom: bool,
}

fn card_spans(items: &[PageItem]) -> Vec<Option<CardSpan>> {
    let mut spans = vec![None; items.len()];
    let mut i = 0;
    while i < items.len() {
        if !items[i].is_card() {
            i += 1;
            continue;
        }
        let start = i;
        let mut members = vec![i];
        let mut next = i + 1;
        loop {
            let mut k = next;
            let mut gap = 0.0;
            while k < items.len() {
                if let PageItem::Gap(h) = &items[k] {
                    gap += *h;
                    k += 1;
                } else {
                    break;
                }
            }
            if k < items.len() && items[k].is_card() && gap <= 4.0 + 0.001 {
                members.push(k);
                next = k + 1;
            } else {
                break;
            }
        }
        let last = members.len() - 1;
        for (pos, idx) in members.into_iter().enumerate() {
            spans[idx] = Some(CardSpan {
                top: pos == 0,
                bottom: pos == last,
            });
        }
        i = if next > start { next } else { start + 1 };
    }
    spans
}

fn fill_card_row(
    painter: &mut Painter<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    top: bool,
    bottom: bool,
    color: Color,
) {
    if top && bottom {
        painter.fill_rrect(x, y, w, h, radius, color);
        return;
    }
    if !top && !bottom {
        painter.fill_rect(x, y, w, h, color);
        return;
    }
    let r = radius.min(h / 2.0).min(w / 2.0);
    painter.fill_rrect(x, y, w, h, radius, color);
    if top {
        painter.fill_rect(x, y + h - r, w, r, color);
    } else {
        painter.fill_rect(x, y, w, r, color);
    }
}

fn draw_text_right_elided(
    painter: &mut Painter<'_>,
    text: &str,
    right: f32,
    mid_y: f32,
    size: f32,
    color: Color,
    max_width: f32,
) {
    let width = painter.text_width(text, size);
    if width <= max_width {
        painter.draw_text_left(text, right - width, mid_y, size, color);
        return;
    }
    let out = painter.truncate_elided(text, size, max_width);
    let width = painter.text_width(&out, size);
    painter.draw_text_left(&out, right - width, mid_y, size, color);
}

fn draw_tracked_text(
    painter: &mut Painter<'_>,
    text: &str,
    x: f32,
    mid_y: f32,
    size: f32,
    spacing: f32,
    color: Color,
) {
    let mut cursor = x;
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let piece = ch.encode_utf8(&mut buf);
        let width = painter.draw_text_left(piece, cursor, mid_y, size, color);
        cursor += width + spacing;
    }
}

fn draw_row_icon(
    painter: &mut Painter<'_>,
    theme: &Theme,
    icon: &str,
    cx: f32,
    cy: f32,
    active: bool,
    background: Color,
    scale: f32,
) {
    let size = even(34.0, scale);
    let cx = snap(cx, scale);
    let cy = snap(cy, scale);
    painter.fill_rrect(
        cx - size / 2.0,
        cy - size / 2.0,
        size,
        size,
        theme.shape_full(),
        background,
    );
    painter.draw_material_icon(
        icon,
        cx,
        cy,
        19.0,
        if active {
            theme.primary
        } else {
            theme.on_surface_variant
        },
    );
}

fn draw_state_ripple(
    painter: &mut Painter<'_>,
    state: &mut SettingsMenuState,
    key: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: Color,
    hit: &SettingsHit,
    now: Instant,
) {
    let pressed = state.pressed.as_ref() == Some(hit);
    if let Some((press_x, press_y, circle_radius, alpha)) = state.ripple(key, w, h, now, pressed) {
        painter.fill_circle_clipped(
            x,
            y,
            w,
            h,
            radius,
            x + press_x,
            y + press_y,
            circle_radius,
            blend(color, alpha),
        );
    }
}

fn draw_slider_track(
    painter: &mut Painter<'_>,
    theme: &Theme,
    x: f32,
    y: f32,
    w: f32,
    value: f32,
    wave_amount: f32,
    wave_phase: f32,
    scale: f32,
) {
    let s = scale.max(0.01);
    let left = snap(x, s);
    let right = snap(x + w, s);
    let x = left;
    let w = (right - left).max(0.0);
    let track_h = even(4.0, s);
    let handle_w = even(4.0, s);
    let handle_h = even(14.0, s);
    let gap = snap(4.0, s);
    let cy = snap(y, s);
    let center_x = snap(x + value.clamp(0.0, 1.0) * w, s);
    let handle_x = center_x - handle_w / 2.0;
    let fill_w = (handle_x - gap - x).max(0.0);
    if fill_w > 0.0 {
        if wave_amount >= 0.01 {
            let pad = track_h / 2.0;
            let end = fill_w - pad;
            let span = w.max(1.0);
            let amplitude = wave_amount * 2.2;
            let mut points: Vec<(f32, f32)> = Vec::new();
            if end <= pad {
                points.push((x + pad, cy));
            } else {
                let step = ((end - pad) / 40.0).clamp(2.0, 4.0);
                let mut px = pad;
                while px < end {
                    let angle = 5.0 * 2.0 * std::f32::consts::PI * px / span
                        + wave_phase * 2.0 * std::f32::consts::PI;
                    points.push((x + px, cy + amplitude * angle.sin()));
                    px += step;
                }
                let angle = 5.0 * 2.0 * std::f32::consts::PI * end / span
                    + wave_phase * 2.0 * std::f32::consts::PI;
                points.push((x + end, cy + amplitude * angle.sin()));
            }
            if points.len() >= 2 {
                painter.stroke_polyline(&points, track_h, theme.primary);
            }
        } else {
            painter.fill_rrect(
                x,
                cy - track_h / 2.0,
                fill_w,
                track_h,
                theme.shape_full(),
                theme.primary,
            );
        }
    }
    let rem_x = snap(handle_x + handle_w + gap, s);
    let rem_w = (x + w - rem_x).max(0.0);
    if rem_w > 0.0 {
        painter.fill_rrect(
            rem_x,
            cy - track_h / 2.0,
            rem_w,
            track_h,
            theme.shape_full(),
            theme.secondary_container,
        );
    }
    painter.fill_rrect(
        handle_x,
        cy - handle_h / 2.0,
        handle_w,
        handle_h,
        theme.shape_full(),
        theme.primary,
    );
}

fn draw_content_painted(
    painter: &mut Painter<'_>,
    items: &[PageItem],
    data: &SettingsData,
    state: &mut SettingsMenuState,
    theme: &Theme,
    scale: f32,
    width: f32,
    height: f32,
    scroll: f32,
    layout: &mut SettingsLayout,
    content_off_x: f32,
    content_off_y: f32,
    now: Instant,
) {
    let x0 = 20.0;
    let w0 = (width - 40.0).max(10.0);
    let border_w = 1.0 / scale.max(1.0);
    let card_radius = theme.shape_medium();
    let hover_bg = composite_over(theme.surface_container, blend(theme.on_surface, 0.08));
    let card_spans = card_spans(items);
    let mut y = 0.0 - scroll;
    for (idx, item) in items.iter().enumerate() {
        let h = item.height(scale);
        let visible = y + h > 0.0 && y < height;
        let span = card_spans[idx].unwrap_or(CardSpan {
            top: true,
            bottom: true,
        });
        let row_radius = if span.top || span.bottom { card_radius } else { 0.0 };
        if visible && item.is_card() {
            fill_card_row(
                painter,
                x0,
                y,
                w0,
                h,
                card_radius,
                span.top,
                span.bottom,
                theme.surface_container,
            );
        }
        match item {
            PageItem::Gap(_) => {}
            PageItem::Section(text) => {
                if visible {
                    let s = scale.max(0.01);
                    draw_tracked_text(
                        painter,
                        text,
                        x0,
                        snap(y + h / 2.0, s),
                        10.0,
                        1.4,
                        theme.on_surface_variant,
                    );
                }
            }
            PageItem::Message { icon, label } => {
                if visible {
                    let s = scale.max(0.01);
                    let box_size = even(54.0, s);
                    let cx = snap(x0 + w0 / 2.0, s);
                    let cy = snap(y + 98.0, s);
                    painter.fill_rrect(
                        cx - box_size / 2.0,
                        cy - box_size / 2.0,
                        box_size,
                        box_size,
                        theme.shape_full(),
                        theme.surface_container_highest,
                    );
                    painter.draw_material_icon(icon, cx, cy, 26.0, theme.on_surface_variant);
                    painter.draw_text_centered(
                        label,
                        cx,
                        snap(y + 142.0, s),
                        12.0,
                        theme.on_surface_variant,
                    );
                }
            }
            PageItem::Banner { label } => {
                if visible {
                    let s = scale.max(0.01);
                    painter.fill_rrect(x0, y, w0, h, theme.shape_medium(), theme.error);
                    let fg = Color::rgba(0x69, 0x00, 0x05, 255);
                    let cy = snap(y + h / 2.0, s);
                    painter.draw_material_icon(
                        "error",
                        snap(x0 + 14.0 + 9.0, s),
                        cy,
                        18.0,
                        fg,
                    );
                    painter.draw_text_elided(
                        label,
                        x0 + 14.0 + 18.0 + 10.0,
                        cy,
                        11.0,
                        fg,
                        w0 - 56.0,
                    );
                }
            }
            PageItem::Profile { path, action } => {
                if visible {
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    let avatar = even(50.0, s);
                    let ax = snap(x0 + 14.0, s);
                    let ay = cy - avatar / 2.0;
                    painter.fill_rrect(
                        ax,
                        ay,
                        avatar,
                        avatar,
                        theme.shape_full(),
                        theme.surface_container_highest,
                    );
                    if let Some((key, pix)) = data.avatar_pixmap.as_ref() {
                        if key == path {
                            painter.draw_pixmap_centered(
                                pix,
                                ax + avatar / 2.0,
                                cy,
                                avatar,
                                avatar,
                            );
                        }
                    } else {
                        painter.draw_text_centered(
                            "?",
                            ax + avatar / 2.0,
                            cy,
                            20.0,
                            theme.on_surface_variant,
                        );
                    }
                    painter.stroke_rrect(
                        ax,
                        ay,
                        avatar,
                        avatar,
                        theme.shape_full(),
                        border_w,
                        theme.outline_variant_role,
                    );
                    let tx = snap(x0 + 14.0 + avatar + 14.0, s);
                    let bw = even(70.0, s);
                    let bh = even(30.0, s);
                    let bx = snap(x0 + w0 - 14.0, s) - bw;
                    let by = cy - bh / 2.0;
                    let max_text = (bx - 14.0 - tx).max(10.0);
                    let title = if path.is_empty() {
                        "No profile picture".to_string()
                    } else {
                        path.rsplit('/').next().unwrap_or(path).to_string()
                    };
                    let subtitle = if path.is_empty() {
                        "Add a picture for your account"
                    } else {
                        "Custom avatar"
                    };
                    painter.draw_text_elided(
                        &title,
                        tx,
                        cy - 7.0,
                        13.0,
                        theme.on_surface,
                        max_text,
                    );
                    painter.draw_text_elided(
                        subtitle,
                        tx,
                        cy + 9.0,
                        11.0,
                        theme.on_surface_variant,
                        max_text,
                    );
                    let hovered = state.hover == Some(SettingsHit::Row(action.clone()));
                    let choose_bg = state.color_anim(
                        "profile:choose",
                        if hovered {
                            theme.primary
                        } else {
                            Color::TRANSPARENT
                        },
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    painter.fill_rrect(bx, by, bw, bh, theme.shape_full(), choose_bg);
                    painter.stroke_rrect(
                        bx,
                        by,
                        bw,
                        bh,
                        theme.shape_full(),
                        border_w,
                        theme.outline_variant_role,
                    );
                    painter.draw_text_centered(
                        "Choose",
                        bx + bw / 2.0,
                        cy,
                        10.0,
                        if hovered {
                            theme.on_primary
                        } else {
                            theme.on_surface
                        },
                    );
                    draw_state_ripple(
                        painter,
                        state,
                        &format!("row:{:?}", action),
                        bx,
                        by,
                        bw,
                        bh,
                        theme.shape_full(),
                        theme.on_surface,
                        &SettingsHit::Row(action.clone()),
                        now,
                    );
                    layout.hits.push((
                        content_off_x + bx,
                        content_off_y + by,
                        bw,
                        bh,
                        SettingsHit::Row(action.clone()),
                    ));
                }
            }
            PageItem::AvatarFile { path, action } => {
                if visible {
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    draw_row_icon(
                        painter,
                        theme,
                        "camera-photo",
                        x0 + 31.0,
                        cy,
                        false,
                        theme.surface_container_highest,
                        scale,
                    );
                    let tx = x0 + 62.0;
                    let shows_clear = !path.is_empty();
                    let bw = even(66.0, s);
                    let bh = even(28.0, s);
                    let bx = snap(x0 + w0 - 14.0, s) - bw;
                    let by = cy - bh / 2.0;
                    let max_text = if shows_clear {
                        (bx - 14.0 - tx).max(10.0)
                    } else {
                        (x0 + w0 - 14.0 - tx).max(10.0)
                    };
                    painter.draw_text_elided(
                        "Avatar file",
                        tx,
                        cy - 7.0,
                        12.0,
                        theme.on_surface,
                        max_text,
                    );
                    painter.draw_text_elided(
                        if path.is_empty() { "No file selected" } else { path },
                        tx,
                        cy + 8.0,
                        10.0,
                        theme.on_surface_variant,
                        max_text,
                    );
                    if shows_clear {
                        let hovered = state.hover == Some(SettingsHit::Row(action.clone()));
                        let remove_bg = state.color_anim(
                            "profile:remove",
                            if hovered {
                                theme.primary
                            } else {
                                Color::TRANSPARENT
                            },
                            now,
                            DURATION_SLOW_EFFECTS,
                            Ease::Curve(&CURVE_SLOW_EFFECTS),
                        );
                        painter.fill_rrect(bx, by, bw, bh, theme.shape_full(), remove_bg);
                        painter.stroke_rrect(
                            bx,
                            by,
                            bw,
                            bh,
                            theme.shape_full(),
                            border_w,
                            theme.outline_variant_role,
                        );
                        painter.draw_text_centered(
                            "Remove",
                            bx + bw / 2.0,
                            cy,
                            10.0,
                            if hovered {
                                theme.on_primary
                            } else {
                                theme.on_surface_variant
                            },
                        );
                        draw_state_ripple(
                            painter,
                            state,
                            &format!("row:{:?}", action),
                            bx,
                            by,
                            bw,
                            bh,
                            theme.shape_full(),
                            theme.on_surface,
                            &SettingsHit::Row(action.clone()),
                            now,
                        );
                        layout.hits.push((
                            content_off_x + bx,
                            content_off_y + by,
                            bw,
                            bh,
                            SettingsHit::Row(action.clone()),
                        ));
                    }
                }
            }
            PageItem::AboutHeader => {
                if visible {
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    painter.draw_text_left("SharkShell", x0 + 18.0, cy - 12.0, 21.0, theme.on_surface);
                    painter.draw_text_left(
                        &format!("v{}", env!("CARGO_PKG_VERSION")),
                        x0 + 18.0,
                        cy + 14.0,
                        11.0,
                        theme.on_surface_variant,
                    );
                    if let Some(logo) = data.logo.as_ref() {
                        let logo_size = even(100.0, s);
                        let logo_cx = snap(x0 + w0 - 12.0, s) - logo_size / 2.0;
                        painter.draw_pixmap_centered(
                            logo,
                            logo_cx,
                            cy,
                            logo_size,
                            logo_size,
                        );
                    }
                }
            }
            PageItem::Action {
                icon,
                label,
                subtitle,
                action,
                active,
            } => {
                if visible {
                    let active_row = state.keyboard_hover
                        && active.map(|i| i == state.sel).unwrap_or(false);
                    let hovered = !state.keyboard_hover
                        && state.hover == Some(SettingsHit::Row(action.clone()));
                    let row_key = format!("{:?}", action);
                    let target_bg = if active_row || hovered {
                        hover_bg
                    } else {
                        Color::TRANSPARENT
                    };
                    let raw_bg = state.color_anim(
                        &format!("row:{}", row_key),
                        target_bg,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    if raw_bg.a > 0 {
                        fill_card_row(
                            painter,
                            x0,
                            y,
                            w0,
                            h,
                            card_radius,
                            span.top,
                            span.bottom,
                            composite_over(theme.surface_container, raw_bg),
                        );
                    }
                    let fg = theme.on_surface;
                    let muted = theme.on_surface_variant;
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    let icon_bg_target = theme.surface_container_highest;
                    let icon_bg = state.color_anim(
                        &format!("icon:{}", row_key),
                        icon_bg_target,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    draw_row_icon(painter, theme, icon, x0 + 31.0, cy, false, icon_bg, scale);
                    let label_y = if subtitle.is_empty() { cy } else { cy - 7.0 };
                    painter.draw_text_elided(label, x0 + 62.0, label_y, 13.0, fg, w0 - 62.0 - 36.0);
                    if !subtitle.is_empty() {
                        painter.draw_text_elided(
                            subtitle,
                            x0 + 62.0,
                            cy + 9.0,
                            11.0,
                            muted,
                            w0 - 62.0 - 36.0,
                        );
                    }
                    let chev_size = even(18.0, s);
                    painter.draw_material_icon(
                        "chevron-right",
                        snap(x0 + w0 - 14.0, s) - chev_size / 2.0,
                        cy,
                        chev_size,
                        theme.on_surface_variant,
                    );
                    draw_state_ripple(
                        painter,
                        state,
                        &format!("row:{}", row_key),
                        x0,
                        y,
                        w0,
                        h,
                        row_radius,
                        theme.on_surface,
                        &SettingsHit::Row(action.clone()),
                        now,
                    );
                    layout.hits.push((
                        content_off_x + x0,
                        content_off_y + y,
                        w0,
                        h,
                        SettingsHit::Row(action.clone()),
                    ));
                }
            }
            PageItem::Value {
                icon,
                label,
                value,
                action,
                active,
            } => {
                if visible {
                    let active_row = state.keyboard_hover
                        && active.map(|i| i == state.sel).unwrap_or(false);
                    let hovered = !state.keyboard_hover
                        && state.hover == Some(SettingsHit::Row(action.clone()));
                    let row_key = format!("{:?}", action);
                    let target_bg = if active_row || hovered {
                        hover_bg
                    } else {
                        Color::TRANSPARENT
                    };
                    let raw_bg = state.color_anim(
                        &format!("row:{}", row_key),
                        target_bg,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    if raw_bg.a > 0 {
                        fill_card_row(
                            painter,
                            x0,
                            y,
                            w0,
                            h,
                            card_radius,
                            span.top,
                            span.bottom,
                            composite_over(theme.surface_container, raw_bg),
                        );
                    }
                    let fg = theme.on_surface;
                    let muted = theme.on_surface_variant;
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    let icon_bg_target = theme.surface_container_highest;
                    let icon_bg = state.color_anim(
                        &format!("icon:{}", row_key),
                        icon_bg_target,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    draw_row_icon(painter, theme, icon, x0 + 31.0, cy, false, icon_bg, scale);
                    let right = snap(x0 + w0 - 14.0, s);
                    let chev_size = even(18.0, s);
                    let value_w = painter.text_width(value, 11.0);
                    painter.draw_text_elided(
                        label,
                        x0 + 62.0,
                        cy,
                        13.0,
                        fg,
                        (w0 - 62.0 - 14.0 - 18.0 - 14.0 - value_w - 14.0).max(10.0),
                    );
                    painter.draw_text_left(
                        value,
                        right - 18.0 - 14.0 - value_w,
                        cy,
                        11.0,
                        muted,
                    );
                    painter.draw_material_icon(
                        "chevron-right",
                        right - chev_size / 2.0,
                        cy,
                        chev_size,
                        theme.on_surface_variant,
                    );
                    draw_state_ripple(
                        painter,
                        state,
                        &format!("row:{}", row_key),
                        x0,
                        y,
                        w0,
                        h,
                        row_radius,
                        theme.on_surface,
                        &SettingsHit::Row(action.clone()),
                        now,
                    );
                    layout.hits.push((
                        content_off_x + x0,
                        content_off_y + y,
                        w0,
                        h,
                        SettingsHit::Row(action.clone()),
                    ));
                }
            }
            PageItem::Switch {
                icon,
                label,
                subtitle,
                checked,
                action,
                active,
            } => {
                if visible {
                    let active_row = state.keyboard_hover
                        && active.map(|i| i == state.sel).unwrap_or(false);
                    let hovered = !state.keyboard_hover
                        && state.hover == Some(SettingsHit::Row(action.clone()));
                    let row_key = format!("{:?}", action);
                    let target_bg = if active_row || hovered {
                        hover_bg
                    } else {
                        Color::TRANSPARENT
                    };
                    let raw_bg = state.color_anim(
                        &format!("row:{}", row_key),
                        target_bg,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    if raw_bg.a > 0 {
                        fill_card_row(
                            painter,
                            x0,
                            y,
                            w0,
                            h,
                            card_radius,
                            span.top,
                            span.bottom,
                            composite_over(theme.surface_container, raw_bg),
                        );
                    }
                    let fg = theme.on_surface;
                    let muted = theme.on_surface_variant;
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    let icon_bg_target = theme.surface_container_highest;
                    let icon_bg = state.color_anim(
                        &format!("icon:{}", row_key),
                        icon_bg_target,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    draw_row_icon(painter, theme, icon, x0 + 31.0, cy, false, icon_bg, scale);
                    let sw = even(51.0, s);
                    let sh = even(30.0, s);
                    let knob = even(26.0, s);
                    let inset = 2.0 / s;
                    let sx = snap(x0 + w0 - 14.0, s) - sw;
                    let sy = snap(cy - sh / 2.0, s);
                    let label_y = if subtitle.is_empty() { cy } else { cy - 7.0 };
                    painter.draw_text_elided(
                        label,
                        x0 + 62.0,
                        label_y,
                        13.0,
                        fg,
                        w0 - 62.0 - 14.0 - sw - 14.0,
                    );
                    if !subtitle.is_empty() {
                        painter.draw_text_elided(
                            subtitle,
                            x0 + 62.0,
                            cy + 9.0,
                            11.0,
                            muted,
                            w0 - 62.0 - 14.0 - sw - 14.0,
                        );
                    }
                    let toggle_pressed = state.pressed.as_ref()
                        == Some(&SettingsHit::Row(action.clone()))
                        && state
                            .press_pos
                            .map(|(px, py)| {
                                let card_x = content_off_x + sx;
                                let card_y = content_off_y + sy;
                                px >= card_x && px < card_x + sw && py >= card_y && py < card_y + sh
                            })
                            .unwrap_or(false);
                    let press_progress = state.toggle_press_progress(
                        &format!("press:{}", row_key),
                        toggle_pressed,
                        now,
                    );
                    let progress = state.toggle_progress(
                        &format!("toggle:{}", row_key),
                        *checked,
                        now,
                    );
                    let track_color = state.color_anim(
                        &format!("track:{}", row_key),
                        if *checked {
                            theme.primary
                        } else {
                            theme.surface_container_highest
                        },
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    painter.fill_rrect(sx, sy, sw, sh, theme.shape_full(), track_color);
                    let kx_off = sx + inset;
                    let kx_on = sx + sw - knob - inset;
                    let kx = kx_off + (kx_on - kx_off) * progress;
                    let ky = sy + inset;
                    let knob_color = state.color_anim(
                        &format!("knob:{}", row_key),
                        if *checked {
                            theme.on_primary
                        } else {
                            theme.outline_role
                        },
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    painter.fill_rrect(kx, ky, knob, knob, theme.shape_full(), knob_color);
                    let icon_size = even(18.0, s);
                    let ix = kx + (knob - icon_size) / 2.0;
                    let iy = ky + (knob - icon_size) / 2.0;
                    let check_color = state.color_anim(
                        &format!("check:{}", row_key),
                        if *checked {
                            theme.primary
                        } else {
                            theme.surface_container_highest
                        },
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    let p = progress;
                    let pp = press_progress.clamp(0.0, 1.0);
                    let mix = |unpressed: (f32, f32), pressed: (f32, f32)| {
                        (
                            unpressed.0 + (pressed.0 - unpressed.0) * pp,
                            unpressed.1 + (pressed.1 - unpressed.1) * pp,
                        )
                    };
                    let lerp = |a: f32, b: f32| a + (b - a) * p;
                    let p1 = mix((lerp(0.15, 0.15), lerp(0.15, 0.5)), (0.2, 0.5));
                    let p2 = mix((lerp(0.85, 0.4), lerp(0.85, 0.7)), (0.8, 0.5));
                    let p3 = mix((lerp(0.15, 0.4), lerp(0.85, 0.7)), (0.2, 0.5));
                    let p4 = mix((lerp(0.85, 0.85), lerp(0.15, 0.2)), (0.8, 0.5));
                    let s1 = (ix + icon_size * p1.0, iy + icon_size * p1.1);
                    let e1 = (ix + icon_size * p2.0, iy + icon_size * p2.1);
                    let s2 = (ix + icon_size * p3.0, iy + icon_size * p3.1);
                    let e2 = (ix + icon_size * p4.0, iy + icon_size * p4.1);
                    painter.stroke_polyline(&[s1, e1], 2.0, check_color);
                    painter.stroke_polyline(&[s2, e2], 2.0, check_color);
                    draw_state_ripple(
                        painter,
                        state,
                        &format!("row:{}", row_key),
                        x0,
                        y,
                        w0,
                        h,
                        row_radius,
                        theme.on_surface,
                        &SettingsHit::Row(action.clone()),
                        now,
                    );
                    layout.hits.push((
                        content_off_x + x0,
                        content_off_y + y,
                        w0,
                        h,
                        SettingsHit::Row(action.clone()),
                    ));
                }
            }
            PageItem::Change {
                icon,
                label,
                current,
                expanded,
                action,
                active,
            } => {
                if visible {
                    let active_row = state.keyboard_hover
                        && active.map(|i| i == state.sel).unwrap_or(false);
                    let hovered = !state.keyboard_hover
                        && state.hover == Some(SettingsHit::Row(action.clone()));
                    let row_key = format!("{:?}", action);
                    let target_bg = if active_row || hovered {
                        hover_bg
                    } else {
                        Color::TRANSPARENT
                    };
                    let raw_bg = state.color_anim(
                        &format!("row:{}", row_key),
                        target_bg,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    if raw_bg.a > 0 {
                        fill_card_row(
                            painter,
                            x0,
                            y,
                            w0,
                            h,
                            card_radius,
                            span.top,
                            span.bottom,
                            composite_over(theme.surface_container, raw_bg),
                        );
                    }
                    let fg = theme.on_surface;
                    let muted = theme.on_surface_variant;
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    let icon_bg_target = theme.surface_container_highest;
                    let icon_bg = state.color_anim(
                        &format!("icon:{}", row_key),
                        icon_bg_target,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    draw_row_icon(painter, theme, icon, x0 + 31.0, cy, false, icon_bg, scale);
                    let bw = even(72.0, s);
                    let bh = even(28.0, s);
                    let bx = snap(x0 + w0 - 14.0, s) - bw;
                    let by = snap(cy - bh / 2.0, s);
                    painter.draw_text_elided(
                        label,
                        x0 + 62.0,
                        cy - 7.0,
                        13.0,
                        fg,
                        (bx - 14.0 - (x0 + 62.0)).max(10.0),
                    );
                    painter.draw_text_elided(
                        current,
                        x0 + 62.0,
                        cy + 9.0,
                        10.0,
                        muted,
                        (bx - 14.0 - (x0 + 62.0)).max(10.0),
                    );
                    let hot = active_row || hovered || *expanded;
                    let change_bg = state.color_anim(
                        &format!("changebtn:{}", row_key),
                        if hot {
                            theme.primary
                        } else {
                            Color::TRANSPARENT
                        },
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    painter.fill_rrect(bx, by, bw, bh, theme.shape_full(), change_bg);
                    painter.stroke_rrect(
                        bx,
                        by,
                        bw,
                        bh,
                        theme.shape_full(),
                        border_w,
                        theme.outline_variant_role,
                    );
                    let bfg = if hot {
                        theme.on_primary
                    } else {
                        theme.on_surface
                    };
                    painter.draw_text_centered(
                        if *expanded { "Hide" } else { "Change" },
                        bx + bw / 2.0,
                        cy,
                        10.0,
                        bfg,
                    );
                    draw_state_ripple(
                        painter,
                        state,
                        &format!("row:{}", row_key),
                        x0,
                        y,
                        w0,
                        h,
                        row_radius,
                        theme.on_surface,
                        &SettingsHit::Row(action.clone()),
                        now,
                    );
                    layout.hits.push((
                        content_off_x + x0,
                        content_off_y + y,
                        w0,
                        h,
                        SettingsHit::Row(action.clone()),
                    ));
                }
            }
            PageItem::Choice {
                icon,
                label,
                subtitle,
                selected,
                dimmed,
                action,
                active,
            } => {
                if visible {
                    let active_row = state.keyboard_hover
                        && active.map(|i| i == state.sel).unwrap_or(false);
                    let hovered = !state.keyboard_hover
                        && state.hover == Some(SettingsHit::Row(action.clone()));
                    let on = *selected;
                    let row_key = format!("{:?}", action);
                    let target_bg = if on {
                        theme.primary
                    } else if (active_row || hovered) && !*dimmed {
                        hover_bg
                    } else {
                        Color::TRANSPARENT
                    };
                    let raw_bg = state.color_anim(
                        &format!("row:{}", row_key),
                        target_bg,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    let bg = composite_over(theme.surface_container, raw_bg);
                    if raw_bg.a > 0 {
                        fill_card_row(
                            painter,
                            x0,
                            y,
                            w0,
                            h,
                            card_radius,
                            span.top,
                            span.bottom,
                            bg,
                        );
                    }
                    let fg = if *dimmed {
                        blend(theme.on_surface, 0.45)
                    } else if on {
                        theme.on_primary
                    } else {
                        theme.on_surface
                    };
                    let muted = if *dimmed {
                        blend(theme.on_surface_variant, 0.45)
                    } else if on {
                        blend(theme.on_primary, 0.85)
                    } else {
                        theme.on_surface_variant
                    };
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    let choice_icon_target = if on {
                        theme.on_primary
                    } else if *dimmed {
                        blend(theme.surface_container_highest, 0.45)
                    } else {
                        theme.surface_container_highest
                    };
                    let choice_icon_bg = state.color_anim(
                        &format!("icon:{}", row_key),
                        choice_icon_target,
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    draw_row_icon(
                        painter,
                        theme,
                        icon,
                        x0 + 31.0,
                        cy,
                        on,
                        choice_icon_bg,
                        scale,
                    );
                    let label_y = if subtitle.is_empty() { cy } else { cy - 7.0 };
                    painter.draw_text_elided(
                        label,
                        x0 + 62.0,
                        label_y,
                        13.0,
                        fg,
                        w0 - 62.0 - 14.0 - 18.0 - 14.0,
                    );
                    if !subtitle.is_empty() {
                        painter.draw_text_elided(
                            subtitle,
                            x0 + 62.0,
                            cy + 9.0,
                            11.0,
                            muted,
                            w0 - 62.0 - 14.0 - 18.0 - 14.0,
                        );
                    }
                    if *selected {
                        let chev_size = even(18.0, s);
                        painter.draw_material_icon(
                            "check",
                            snap(x0 + w0 - 14.0, s) - chev_size / 2.0,
                            cy,
                            chev_size,
                            if on { theme.on_primary } else { theme.primary },
                        );
                    }
                    if !*dimmed {
                        draw_state_ripple(
                            painter,
                            state,
                            &format!("row:{}", row_key),
                            x0,
                            y,
                            w0,
                            h,
                            row_radius,
                            theme.on_surface,
                            &SettingsHit::Row(action.clone()),
                            now,
                        );
                        layout.hits.push((
                            content_off_x + x0,
                            content_off_y + y,
                            w0,
                            h,
                            SettingsHit::Row(action.clone()),
                        ));
                    }
                }
            }
            PageItem::Slider {
                icon,
                label,
                text,
                value,
                id,
            } => {
                if visible {
                    let s = scale.max(0.01);
                    let dragging = state.dragging.as_ref() == Some(id);
                    let preview = if dragging {
                        state
                            .drag_preview
                            .map(|fraction| slider_preview_display(id, fraction))
                    } else {
                        None
                    };
                    let text = preview
                        .as_ref()
                        .map(|(text, _)| text.as_str())
                        .unwrap_or(text.as_str());
                    let value = preview
                        .as_ref()
                        .map(|(_, value)| *value)
                        .unwrap_or(*value);
                    let cy = snap(y + 20.0, s);
                    painter.draw_material_icon(
                        icon,
                        snap(x0 + 14.0 + 9.5, s),
                        cy,
                        19.0,
                        theme.on_surface_variant,
                    );
                    painter.draw_text_elided(
                        label,
                        x0 + 45.0,
                        cy,
                        12.0,
                        theme.on_surface,
                        w0 - 45.0 - 14.0 - 22.0 - 14.0 - painter.text_width(text, 11.0) - 8.0,
                    );
                    let text_w = painter.text_width(text, 11.0);
                    let reset_size = even(22.0, s);
                    let reset_x = snap(x0 + w0 - 14.0, s) - reset_size;
                    let reset_y = snap(y + 9.0, s);
                    painter.draw_text_left(
                        text,
                        reset_x - 12.0 - text_w,
                        cy,
                        11.0,
                        theme.on_surface_variant,
                    );
                    let hover_reset = state.hover == Some(SettingsHit::Reset(id.clone()));
                    let reset_bg = state.color_anim(
                        &format!("reset:{:?}", id),
                        if hover_reset {
                            blend(theme.on_surface, 0.08)
                        } else {
                            Color::TRANSPARENT
                        },
                        now,
                        DURATION_DEFAULT_EFFECTS,
                        Ease::Curve(&CURVE_DEFAULT_EFFECTS),
                    );
                    if reset_bg.a > 0 {
                        painter.fill_rrect(
                            reset_x,
                            reset_y,
                            reset_size,
                            reset_size,
                            theme.shape_full(),
                            reset_bg,
                        );
                    }
                    painter.draw_material_icon(
                        "refresh",
                        reset_x + reset_size / 2.0,
                        snap(reset_y + reset_size / 2.0, s),
                        14.0,
                        theme.on_surface,
                    );
                    draw_state_ripple(
                        painter,
                        state,
                        &format!("reset:{:?}", id),
                        reset_x,
                        reset_y,
                        reset_size,
                        reset_size,
                        theme.shape_full(),
                        theme.on_surface,
                        &SettingsHit::Reset(id.clone()),
                        now,
                    );
                    layout.hits.push((
                        content_off_x + reset_x,
                        content_off_y + reset_y,
                        reset_size,
                        reset_size,
                        SettingsHit::Reset(id.clone()),
                    ));
                    let tx = snap(x0 + 14.0 + 31.0, s);
                    let tw = (snap(x0 + w0 - 14.0, s) - tx).max(10.0);
                    let ty = snap(y + 45.0, s);
                    let visual = state.slider_visual(
                        &format!("{:?}", id),
                        value,
                        dragging,
                        now,
                    );
                    let (wave_amount, wave_phase) = state.slider_wave(&format!("{:?}", id), now);
                    draw_slider_track(
                        painter,
                        theme,
                        tx,
                        ty,
                        tw,
                        visual,
                        wave_amount,
                        wave_phase,
                        scale,
                    );
                    let hit_x = content_off_x + tx;
                    let hit_y = content_off_y + snap(ty - 12.0, s);
                    layout.sliders.push(SliderBox {
                        x: hit_x,
                        w: tw,
                        id: id.clone(),
                    });
                    layout.hits.push((
                        hit_x,
                        hit_y,
                        tw,
                        28.0,
                        SettingsHit::Slider(id.clone()),
                    ));
                }
            }
            PageItem::Option {
                label,
                selected,
                action,
                indent,
                right,
            } => {
                if visible {
                    let s = scale.max(0.01);
                    let ox = snap(x0 + *indent, s);
                    let ow = (snap(x0 + w0 - *right, s) - ox).max(10.0);
                    let cy = snap(y + h / 2.0, s);
                    let hovered = state.hover == Some(SettingsHit::Option(action.clone()));
                    let bg = state.color_anim(
                        &format!("option:{:?}", action),
                        if *selected {
                            theme.surface_container_highest
                        } else if hovered {
                            blend(theme.on_surface, 0.08)
                        } else {
                            Color::TRANSPARENT
                        },
                        now,
                        DURATION_SLOW_EFFECTS,
                        Ease::Curve(&CURVE_SLOW_EFFECTS),
                    );
                    if bg.a > 0 {
                        painter.fill_rrect(ox, y, ow, h, theme.shape_full(), bg);
                    }
                    let mut tx = snap(ox + 12.0, s);
                    if *selected {
                        painter.draw_material_icon("check", tx + 7.5, cy, 15.0, theme.primary);
                        tx += 25.0;
                    }
                    painter.draw_text_elided(
                        label,
                        tx,
                        cy,
                        11.0,
                        theme.on_surface,
                        ox + ow - tx - 12.0,
                    );
                    draw_state_ripple(
                        painter,
                        state,
                        &format!("option:{:?}", action),
                        ox,
                        y,
                        ow,
                        h,
                        theme.shape_full(),
                        theme.on_surface,
                        &SettingsHit::Option(action.clone()),
                        now,
                    );
                    layout.hits.push((
                        content_off_x + ox,
                        content_off_y + y,
                        ow,
                        h,
                        SettingsHit::Option(action.clone()),
                    ));
                }
            }
            PageItem::Search {
                placeholder,
                text,
                active,
                indent,
                right,
            } => {
                if visible {
                    let s = scale.max(0.01);
                    let sx = snap(x0 + *indent, s);
                    let sw = (snap(x0 + w0 - *right, s) - sx).max(10.0);
                    let sy = snap(y, s);
                    let sh = even(34.0, s);
                    let cy = snap(sy + sh / 2.0, s);
                    painter.fill_rrect(
                        sx,
                        sy,
                        sw,
                        sh,
                        theme.shape_full(),
                        theme.surface_container_high,
                    );
                    painter.stroke_rrect(
                        sx,
                        sy,
                        sw,
                        sh,
                        theme.shape_full(),
                        border_w,
                        if *active {
                            theme.primary
                        } else {
                            theme.outline_variant_role
                        },
                    );
                    painter.draw_material_icon(
                        "search",
                        snap(sx + 12.0 + 7.5, s),
                        cy,
                        15.0,
                        theme.on_surface_variant,
                    );
                    let display = if text.is_empty() { placeholder } else { text.as_str() };
                    let color = if text.is_empty() {
                        theme.on_surface_variant
                    } else {
                        theme.on_surface
                    };
                    let text_x = snap(sx + 12.0 + 15.0 + 8.0, s);
                    painter.draw_text_left(display, text_x, cy, 11.0, color);
                    if *active && !text.is_empty() {
                        let tw = painter.text_width(text, 11.0);
                        let cursor_margin = snap(8.0, s);
                        painter.fill_rect(
                            text_x + tw + 1.0,
                            sy + cursor_margin,
                            border_w,
                            (sh - cursor_margin * 2.0).max(0.0),
                            theme.primary,
                        );
                    }
                    layout.hits.push((
                        content_off_x + sx,
                        content_off_y + sy,
                        sw,
                        sh,
                        SettingsHit::Search,
                    ));
                }
            }
            PageItem::Info { label, value } => {
                if visible {
                    let s = scale.max(0.01);
                    let cy = snap(y + h / 2.0, s);
                    painter.draw_text_elided(
                        label,
                        x0 + 18.0,
                        cy,
                        11.0,
                        theme.on_surface_variant,
                        110.0,
                    );
                    let max_value_w = (w0 - 18.0 - 18.0 - 110.0 - 12.0).max(10.0);
                    draw_text_right_elided(
                        painter,
                        value,
                        x0 + w0 - 18.0,
                        cy,
                        12.0,
                        theme.on_surface,
                        max_value_w,
                    );
                }
            }
        }
        y += h;
    }
}

fn clip_content_hits(
    layout: &mut SettingsLayout,
    from: usize,
    clip_x: f32,
    clip_y: f32,
    clip_w: f32,
    clip_h: f32,
) {
    let x1 = clip_x + clip_w;
    let y1 = clip_y + clip_h;
    let mut hits = layout.hits.split_off(from);
    hits.retain_mut(|(hx, hy, hw, hh, _)| {
        let nx0 = (*hx).max(clip_x);
        let ny0 = (*hy).max(clip_y);
        let nx1 = (*hx + *hw).min(x1);
        let ny1 = (*hy + *hh).min(y1);
        if nx1 > nx0 && ny1 > ny0 {
            *hx = nx0;
            *hy = ny0;
            *hw = nx1 - nx0;
            *hh = ny1 - ny0;
            true
        } else {
            false
        }
    });
    layout.hits.extend(hits);
}

pub fn draw_settings_menu(
    data: &SettingsData,
    state: &mut SettingsMenuState,
    theme: &Theme,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> (Pixmap, SettingsLayout) {
    let mut layout = SettingsLayout {
        content_x: snap(208.0, scale),
        content_y: snap(64.0, scale),
        content_w: snap(width - 208.0, scale),
        content_h: snap((height - 74.0).max(1.0), scale),
        ..Default::default()
    };
    let target_items = build_page_items(data, state, state.tab);
    let total_h: f32 = target_items.iter().map(|item| item.height(scale)).sum();
    let max_scroll = (total_h - layout.content_h).max(0.0);
    state.scroll = state.scroll.clamp(0.0, max_scroll);
    let mut y = 0.0;
    let mut selectables = Vec::new();
    for item in &target_items {
        let h = item.height(scale);
        if item.is_selectable() {
            if let (Some(index), Some(action)) = (item.active_index(), item.action()) {
                selectables.push((index, y, h, action));
            }
        }
        y += h;
    }
    selectables.sort_by_key(|entry| entry.0);
    layout.selectable_content = selectables
        .into_iter()
        .map(|(_, y, h, action)| (y, h, action))
        .collect();
    layout.max_scroll = max_scroll;
    if layout.selectable_content.is_empty() {
        state.sel = 0;
    } else if state.sel >= layout.selectable_content.len() {
        state.sel = layout.selectable_content.len() - 1;
    }
    let page_pos = state
        .page_position(now)
        .clamp(0.0, (TABS.len() - 1) as f32);
    let content_x = layout.content_x;
    let content_y = layout.content_y;
    let content_w = layout.content_w;
    let content_h = layout.content_h;
    let pw = (width * scale).round().max(1.0) as u32;
    let ph = (height * scale).round().max(1.0) as u32;
    let mut main = match reuse {
        Some(pix) if pix.width() == pw && pix.height() == ph => pix,
        _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    main.fill(tiny_skia::Color::TRANSPARENT);
    let mut painter = Painter::new(main, scale, fonts, icons);
    let radius = theme.shape_extra_large();
    let surface = Color {
        a: (theme.surface_container_low.a as f32 * theme.surface_alpha()).round() as u8,
        ..theme.surface_container_low
    };
    painter.fill_rrect(0.0, 0.0, width, height, radius, surface);
    let border_w = 1.0 / scale.max(1.0);
    painter.stroke_rrect(
        0.0,
        0.0,
        width,
        height,
        radius,
        border_w,
        theme.primary,
    );
    let card_w_px = (width * scale).round().max(1.0);
    let card_h_px = (height * scale).round().max(1.0);
    let card_r_px = (radius * scale).round().max(0.0);
    let card_inner_w = (card_w_px - 2.0).max(1.0);
    let card_inner_h = (card_h_px - 2.0).max(1.0);
    let card_inner_r = (card_r_px - 1.0).max(0.0);
    painter.set_clip_rounded(
        1.0,
        1.0,
        card_inner_w,
        card_inner_h,
        1.0,
        1.0,
        card_inner_w,
        card_inner_h,
        card_inner_r,
    );
    let s = scale.max(0.01);
    let header_size = even(34.0, s);
    let header_cx = snap(33.0, s);
    let header_cy = snap(31.0, s);
    painter.fill_rrect(
        header_cx - header_size / 2.0,
        header_cy - header_size / 2.0,
        header_size,
        header_size,
        theme.shape_full(),
        theme.secondary_container,
    );
    painter.draw_material_icon("settings", header_cx, header_cy, 20.0, theme.on_secondary_container);
    painter.draw_text_left("Settings", 60.0, 25.0, 15.0, theme.on_surface);
    painter.draw_text_left("SharkShell", 60.0, 41.0, 10.0, theme.on_surface_variant);
    let tab_x = snap(12.0, s);
    let tab_w = even(snap(208.0 - 12.0, s) - tab_x, s);
    let tab_h = even(41.0, s);
    let tab_pitch = tab_h + snap(2.0, s);
    let tab_y0 = snap(62.0, s);
    let tab_icon_cx = snap(35.5, s);
    let tab_text_x = snap(57.0, s);
    for (idx, (name, glyph)) in TABS.iter().enumerate() {
        let ty = tab_y0 + idx as f32 * tab_pitch;
        let cy = ty + tab_h / 2.0;
        let active = idx == state.tab;
        let hovered = state.hover == Some(SettingsHit::Tab(idx));
        let target_bg = if active {
            theme.secondary_container
        } else if hovered {
            blend(theme.on_surface, 0.08)
        } else {
            Color::TRANSPARENT
        };
        let bg = state.color_anim(
            &format!("tab:{}", idx),
            target_bg,
            now,
            DURATION_SLOW_EFFECTS,
            Ease::Curve(&CURVE_SLOW_EFFECTS),
        );
        if bg.a > 0 {
            painter.fill_rrect(tab_x, ty, tab_w, tab_h, theme.shape_full(), bg);
        }
        let fg = if active {
            theme.on_secondary_container
        } else {
            theme.on_surface_variant
        };
        painter.draw_material_icon(glyph, tab_icon_cx, cy, 19.0, fg);
        painter.draw_text_left(name, tab_text_x, cy, 12.0, fg);
        draw_state_ripple(
            &mut painter,
            state,
            &format!("tab:{}", idx),
            tab_x,
            ty,
            tab_w,
            tab_h,
            theme.shape_full(),
            theme.on_surface,
            &SettingsHit::Tab(idx),
            now,
        );
        layout.hits.push((tab_x, ty, tab_w, tab_h, SettingsHit::Tab(idx)));
    }
    painter.fill_rect(
        208.0 - border_w,
        0.0,
        border_w,
        height,
        blend(theme.outline_variant_role, 0.6),
    );
    let tab = state.tab.min(TABS.len() - 1);
    painter.draw_text_left(TABS[tab].0, 228.0, 32.0, 21.0, theme.on_surface);
    let close_hover = state.hover == Some(SettingsHit::Close);
    let close_bg = state.color_anim(
        "close",
        if close_hover {
            blend(theme.on_surface, 0.08)
        } else {
            Color::TRANSPARENT
        },
        now,
        DURATION_DEFAULT_EFFECTS,
        Ease::Curve(&CURVE_DEFAULT_EFFECTS),
    );
    let close_size = even(34.0, s);
    let close_x = snap(width - 14.0, s) - close_size;
    let close_y = snap(15.0, s);
    let close_cx = close_x + close_size / 2.0;
    let close_cy = close_y + close_size / 2.0;
    if close_bg.a > 0 {
        painter.fill_rrect(
            close_x,
            close_y,
            close_size,
            close_size,
            theme.shape_full(),
            close_bg,
        );
    }
    painter.draw_material_icon(
        "close",
        close_cx,
        close_cy,
        18.0,
        theme.on_surface,
    );
    draw_state_ripple(
        &mut painter,
        state,
        "close",
        close_x,
        close_y,
        close_size,
        close_size,
        theme.shape_full(),
        theme.on_surface,
        &SettingsHit::Close,
        now,
    );
    layout.hits.push((close_x, close_y, close_size, close_size, SettingsHit::Close));
    let base = page_pos.floor() as i32;
    let frac = page_pos - base as f32;
    let steady = frac.abs() <= 0.0001;
    let content_clip_w = (content_w - 12.0).max(1.0);
    let ox = (content_x * scale).round();
    let oy = (content_y * scale).round();
    let cw = (content_clip_w * scale).round().max(1.0);
    let ch = (content_h * scale).round().max(1.0);
    let mut page_indices = Vec::new();
    if steady {
        if base >= 0 && (base as usize) < TABS.len() {
            page_indices.push(base);
        }
    } else {
        page_indices.push(base);
        page_indices.push(base + 1);
    }
    painter.set_clip_rounded(
        ox,
        oy,
        cw,
        ch,
        1.0,
        1.0,
        (card_w_px - 2.0).max(1.0),
        (card_h_px - 2.0).max(1.0),
        (card_r_px - 1.0).max(0.0),
    );
    for idx in page_indices {
        let dx_logical = if steady {
            0.0
        } else {
            (idx as f32 - page_pos) * content_w
        };
        if !steady && (dx_logical <= -content_w + 0.01 || dx_logical >= content_w - 0.01) {
            continue;
        }
        if idx < 0 || idx >= TABS.len() as i32 {
            continue;
        }
        let idx = idx as usize;
        let fallback;
        let items = if idx == state.tab {
            &target_items
        } else {
            fallback = build_page_items(data, state, idx);
            &fallback
        };
        let is_target = idx == state.tab;
        let mut discard = SettingsLayout::default();
        let hits_before = layout.hits.len();
        let page_layout = if is_target && steady {
            &mut layout
        } else {
            &mut discard
        };
        let px = ((content_x + dx_logical) * scale).round();
        painter.set_offset_px(px, oy);
        draw_content_painted(
            &mut painter,
            items,
            data,
            state,
            theme,
            scale,
            content_w,
            content_h,
            if is_target { state.scroll } else { 0.0 },
            page_layout,
            content_x + dx_logical,
            content_y,
            now,
        );
        if is_target && steady {
            clip_content_hits(
                &mut layout,
                hits_before,
                content_x,
                content_y,
                content_clip_w,
                content_h,
            );
        }
    }
    painter.clear_offset();
    painter.clear_clip();
    let main_pix = painter.into_pixmap();
    let scrollbar_alpha = state.scrollbar_alpha(now);
    if layout.max_scroll > 0.0 && scrollbar_alpha > 0.001 {
        let mut painter = Painter::new_on_existing(main_pix, scale, fonts, icons);
        painter.set_clip_rounded(
            1.0,
            1.0,
            card_inner_w,
            card_inner_h,
            1.0,
            1.0,
            card_inner_w,
            card_inner_h,
            card_inner_r,
        );
        let s = scale.max(0.01);
        let thumb_w = even(4.0, s);
        let track_x = snap(layout.content_x + layout.content_w - 7.0, s) - thumb_w;
        let track_y = snap(layout.content_y, s);
        let track_h = snap(layout.content_h, s);
        let total_h = layout.content_h + layout.max_scroll;
        let thumb_h = even((track_h * layout.content_h / total_h).max(24.0), s);
        let thumb_y = snap(
            track_y
                + (track_h - thumb_h) * (state.scroll / layout.max_scroll).clamp(0.0, 1.0),
            s,
        );
        painter.fill_rrect(
            track_x,
            thumb_y,
            thumb_w,
            thumb_h,
            theme.shape_full(),
            blend(theme.on_surface_variant, scrollbar_alpha),
        );
        return (painter.into_pixmap(), layout);
    }
    (main_pix, layout)
}
