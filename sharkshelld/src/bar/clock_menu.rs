use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use smithay_client_toolkit::seat::keyboard::{Keysym, Modifiers};
use tiny_skia::Pixmap;

use crate::bar::draw::Painter;
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::model::{
    trim_wave_history, wave_window, Color, DaemonState, NotificationItem, Theme, VisMode,
};
use crate::bar::settings_menu::{decode_pixmap_file, decode_pixmap_file_cover, send_daemon};
use crate::cover;

pub const CARD_WIDTH: f32 = 700.0;
pub const CARD_HEIGHT: f32 = 424.0;

const CURVE_FAST_SPATIAL: [f32; 6] = [0.42, 1.67, 0.21, 0.9, 1.0, 1.0];
const CURVE_DEFAULT_SPATIAL: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];
const CURVE_DEFAULT_EFFECTS: [f32; 6] = [0.34, 0.8, 0.34, 1.0, 1.0, 1.0];
const CURVE_SLOW_EFFECTS: [f32; 6] = [0.34, 0.88, 0.34, 1.0, 1.0, 1.0];
const CURVE_STANDARD: [f32; 6] = [0.2, 0.0, 0.0, 1.0, 1.0, 1.0];
const CONTENT_Y: f32 = 46.0;
const CONTENT_MARGIN_X: f32 = 12.0;
const CONTENT_MARGIN_TOP: f32 = 8.0;
const CONTENT_MARGIN_BOTTOM: f32 = 12.0;
const DURATION_FAST_SPATIAL: Duration = Duration::from_millis(350);
const DURATION_SLOW_EFFECTS: Duration = Duration::from_millis(300);
const DURATION_DEFAULT_EFFECTS: Duration = Duration::from_millis(200);
const DURATION_FAST_EFFECTS: Duration = Duration::from_millis(150);
const DURATION_SWIPE: Duration = Duration::from_millis(260);
const DURATION_HOVER: Duration = Duration::from_millis(120);
const DURATION_RIPPLE: Duration = Duration::from_millis(600);
const DURATION_EXPAND: Duration = Duration::from_millis(500);
const DURATION_DISMISS: Duration = Duration::from_millis(240);
const DURATION_CLEAR: Duration = Duration::from_millis(230);
const DURATION_CLEAR_ANIM: Duration = Duration::from_millis(220);
const MAX_STATS_HISTORY: usize = 30;

const TAB_LABELS: [(&str, &str); 3] = [
    ("Calendar", "calendar"),
    ("System", "system"),
    ("Media", "media"),
];

const MONTH_FALLBACK: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const WEEKDAY_FALLBACK: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

const SYS_CARDS: [(&str, &str); 4] = [
    ("Cpu", "brand-speedtest"),
    ("Mem", "cpu"),
    ("Disk", "database"),
    ("Gpu", "device-desktop"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClockHit {
    Dnd,
    StayAwake,
    Settings,
    Tab(usize),
    CalPrev,
    CalNext,
    CalTitle,
    NotifClearAll,
    NotifGroup(String),
    NotifRow(i64),
    NotifDismiss(i64),
    MediaPrev,
    MediaPlay,
    MediaNext,
    MediaProgress,
    MediaPlayer(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct MediaVisLayout {
    pub rect: (f32, f32, f32, f32),
    pub mode: VisMode,
    left_x: f32,
    left_w: f32,
    vis_y: f32,
    vis_h: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ClockLayout {
    hits: Vec<(f32, f32, f32, f32, ClockHit)>,
    pub calendar_rect: Option<(f32, f32, f32, f32)>,
    pub notif_rect: Option<(f32, f32, f32, f32)>,
    pub notif_max_scroll: f32,
    pub notif_row_width: f32,
    pub progress_rect: Option<(f32, f32, f32, f32)>,
    pub stats_rect: Option<(f32, f32, f32, f32)>,
    pub dots_rect: Option<(f32, f32, f32, f32)>,
    pub vis_layout: Option<MediaVisLayout>,
}

impl ClockLayout {
    pub fn hit_at(&self, x: f32, y: f32) -> Option<ClockHit> {
        self.hits
            .iter()
            .rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(_, _, _, _, hit)| hit.clone())
    }

    pub fn hit_rect_at(&self, x: f32, y: f32) -> Option<(ClockHit, f32, f32, f32, f32)> {
        self.hits
            .iter()
            .rev()
            .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
            .map(|(hx, hy, hw, hh, hit)| (hit.clone(), *hx, *hy, *hw, *hh))
    }

    fn push_hit(&mut self, x: f32, y: f32, w: f32, h: f32, hit: ClockHit) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.hits.push((x, y, w, h, hit));
    }

    fn push_clipped_hit(
        &mut self,
        clip: (f32, f32, f32, f32),
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        hit: ClockHit,
    ) {
        let x0 = x.max(clip.0);
        let y0 = y.max(clip.1);
        let x1 = (x + w).min(clip.0 + clip.2);
        let y1 = (y + h).min(clip.1 + clip.3);
        if x1 > x0 && y1 > y0 {
            self.push_hit(x0, y0, x1 - x0, y1 - y0, hit);
        }
    }

    fn clip_hits_from(&mut self, start: usize, clip: Rect) {
        if start >= self.hits.len() {
            return;
        }
        let mut kept = Vec::with_capacity(self.hits.len() - start);
        for (x, y, w, h, hit) in self.hits.drain(start..) {
            let x0 = x.max(clip.0);
            let y0 = y.max(clip.1);
            let x1 = (x + w).min(clip.0 + clip.2);
            let y1 = (y + h).min(clip.1 + clip.3);
            if x1 > x0 && y1 > y0 {
                kept.push((x0, y0, x1 - x0, y1 - y0, hit));
            }
        }
        self.hits.extend(kept);
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClockOutcome {
    pub redraw: bool,
    pub close: bool,
    pub close_notify: bool,
}

impl ClockOutcome {
    fn redraw() -> Self {
        ClockOutcome {
            redraw: true,
            ..Default::default()
        }
    }
}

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
    fn new(from: f32, to: f32, start: Instant, duration: Duration, ease: Ease) -> Self {
        ScalarAnim {
            from,
            to,
            start,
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
            let premultiplied = from as f32 * from_a + (to as f32 * to_a - from as f32 * from_a) * t;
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
struct NotifDrag {
    id: i64,
    press_x: f32,
    row_width: f32,
    moved: bool,
    shift: f32,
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

fn clock_hit_key(hit: &ClockHit) -> Option<String> {
    match hit {
        ClockHit::Dnd => Some("dnd".to_string()),
        ClockHit::StayAwake => Some("stay_awake".to_string()),
        ClockHit::Settings => Some("settings".to_string()),
        ClockHit::Tab(index) => Some(format!("tab:{}", index)),
        ClockHit::CalPrev => Some("cal_prev".to_string()),
        ClockHit::CalNext => Some("cal_next".to_string()),
        ClockHit::CalTitle => Some("cal_title".to_string()),
        ClockHit::NotifClearAll => Some("notif_clear".to_string()),
        ClockHit::MediaPrev => Some("media_prev".to_string()),
        ClockHit::MediaPlay => Some("media_play".to_string()),
        ClockHit::MediaNext => Some("media_next".to_string()),
        ClockHit::NotifGroup(_)
        | ClockHit::NotifRow(_)
        | ClockHit::NotifDismiss(_)
        | ClockHit::MediaProgress
        | ClockHit::MediaPlayer(_) => None,
    }
}

#[derive(Clone, Debug)]
struct DismissAnim {
    start: Instant,
    dir: i32,
    from_shift: f32,
    sent: bool,
}

#[derive(Clone, Debug)]
struct NotifGroupData {
    app: String,
    app_icon: String,
    desktop_entry: String,
    image: String,
    urgency: i64,
    notifs: Vec<NotificationItem>,
}

pub struct ClockMenuState {
    pub tab: usize,
    pub hover: Option<ClockHit>,
    pub pressed: Option<ClockHit>,
    press_button: u32,
    press_pos: Option<(f32, f32)>,
    pub calendar_year: i32,
    pub calendar_month: i32,
    pub numeric_month: bool,
    pub expanded_groups: HashSet<String>,
    pub clearing_all: bool,
    clear_all_at: Option<Instant>,
    pub notif_scroll: f32,
    pub sys_vals: [i64; 4],
    pub hist: [Vec<f64>; 4],
    page_anim: Option<ScalarAnim>,
    pub tab_repeat_dir: Option<i32>,
    pub tab_repeat_interval_ms: u64,
    tab_repeat_at: Option<Instant>,
    last_tab_switch: Option<Instant>,
    swipe_reset_at: Option<Instant>,
    swipe_duration_ms: u64,
    color_anims: HashMap<String, ColorAnim>,
    scalar_anims: HashMap<String, ScalarAnim>,
    pub progress_hovered: bool,
    pub dots_hovered: bool,
    pub scrubbing: bool,
    drag: Option<NotifDrag>,
    dismiss_anims: HashMap<i64, DismissAnim>,
    ripples: HashMap<String, RippleAnim>,
    pub anim_active_last: bool,
}

impl Default for ClockMenuState {
    fn default() -> Self {
        let (year, month, _) = today_ymd();
        ClockMenuState {
            tab: 0,
            hover: None,
            pressed: None,
            press_button: 272,
            press_pos: None,
            calendar_year: year,
            calendar_month: month,
            numeric_month: false,
            expanded_groups: HashSet::new(),
            clearing_all: false,
            clear_all_at: None,
            notif_scroll: 0.0,
            sys_vals: [-1; 4],
            hist: std::array::from_fn(|_| Vec::new()),
            page_anim: None,
            tab_repeat_dir: None,
            tab_repeat_interval_ms: 200,
            tab_repeat_at: None,
            last_tab_switch: None,
            swipe_reset_at: None,
            swipe_duration_ms: 260,
            color_anims: HashMap::new(),
            scalar_anims: HashMap::new(),
            progress_hovered: false,
            dots_hovered: false,
            scrubbing: false,
            drag: None,
            dismiss_anims: HashMap::new(),
            ripples: HashMap::new(),
            anim_active_last: false,
        }
    }
}

impl ClockMenuState {
    fn reset_for_open(&mut self, tab: usize) {
        let (year, month, _) = today_ymd();
        self.tab = tab.min(TAB_LABELS.len() - 1);
        self.hover = None;
        self.pressed = None;
        self.press_pos = None;
        self.calendar_year = year;
        self.calendar_month = month;
        self.numeric_month = false;
        self.expanded_groups.clear();
        self.clearing_all = false;
        self.clear_all_at = None;
        self.notif_scroll = 0.0;
        self.sys_vals = [-1; 4];
        self.hist = std::array::from_fn(|_| Vec::new());
        self.page_anim = None;
        self.tab_repeat_dir = None;
        self.tab_repeat_interval_ms = 200;
        self.tab_repeat_at = None;
        self.last_tab_switch = None;
        self.swipe_reset_at = None;
        self.swipe_duration_ms = 260;
        self.color_anims.clear();
        self.scalar_anims.clear();
        self.progress_hovered = false;
        self.dots_hovered = false;
        self.scrubbing = false;
        self.drag = None;
        self.dismiss_anims.clear();
        self.ripples.clear();
        self.anim_active_last = false;
    }

    pub fn reset_closed(&mut self) {
        self.hover = None;
        self.pressed = None;
        self.press_button = 272;
        self.press_pos = None;
        self.tab_repeat_dir = None;
        self.tab_repeat_at = None;
        self.swipe_reset_at = None;
        self.progress_hovered = false;
        self.dots_hovered = false;
        self.scrubbing = false;
        self.drag = None;
        self.ripples.clear();
    }

    pub fn shift_month(&mut self, dir: i32) {
        let mut month = self.calendar_month + dir;
        let mut year = self.calendar_year;
        while month < 1 {
            month += 12;
            year -= 1;
        }
        while month > 12 {
            month -= 12;
            year += 1;
        }
        self.calendar_year = year.clamp(1, 9999);
        self.calendar_month = month;
    }

    pub fn reset_calendar_today(&mut self) {
        let (year, month, _) = today_ymd();
        self.calendar_year = year;
        self.calendar_month = month;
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

    fn scalar_state(
        &mut self,
        key: &str,
        target: f32,
        now: Instant,
        duration: Duration,
        ease: Ease,
    ) -> f32 {
        if !self.scalar_anims.contains_key(key) {
            self.scalar_anims.insert(
                key.to_string(),
                ScalarAnim::new(target, target, now, duration, ease),
            );
            return target;
        }
        let current = self.scalar_anims.get(key).unwrap();
        if (current.to - target).abs() > 0.0001 {
            let from = current.eval(now);
            let anim = ScalarAnim::new(from, target, now, duration, ease);
            let value = anim.eval(now);
            self.scalar_anims.insert(key.to_string(), anim);
            return value;
        }
        current.eval(now)
    }

    fn scalar_from(
        &mut self,
        key: &str,
        from: f32,
        to: f32,
        now: Instant,
        duration: Duration,
        ease: Ease,
    ) {
        self.scalar_anims
            .insert(key.to_string(), ScalarAnim::new(from, to, now, duration, ease));
    }

    fn scalar_eval(&self, key: &str, now: Instant, fallback: f32) -> f32 {
        self.scalar_anims
            .get(key)
            .map(|anim| anim.eval(now))
            .unwrap_or(fallback)
    }

    fn toggle_group(&mut self, app: &str, now: Instant) {
        let expanded = if self.expanded_groups.contains(app) {
            self.expanded_groups.remove(app);
            false
        } else {
            self.expanded_groups.insert(app.to_string());
            true
        };
        let target = if expanded { 1.0 } else { 0.0 };
        let from = if expanded { 0.0 } else { 1.0 };
        let key_h = format!("expand_h:{}", app);
        if !self.scalar_anims.contains_key(&key_h) {
            self.scalar_from(
                &key_h,
                from,
                target,
                now,
                DURATION_EXPAND,
                Ease::Curve(&CURVE_DEFAULT_SPATIAL),
            );
        } else {
            self.scalar_state(
                &key_h,
                target,
                now,
                DURATION_EXPAND,
                Ease::Curve(&CURVE_DEFAULT_SPATIAL),
            );
        }
        let key_o = format!("expand_o:{}", app);
        if !self.scalar_anims.contains_key(&key_o) {
            self.scalar_from(
                &key_o,
                from,
                target,
                now,
                DURATION_FAST_EFFECTS,
                Ease::Curve(&CURVE_DEFAULT_EFFECTS),
            );
        } else {
            self.scalar_state(
                &key_o,
                target,
                now,
                DURATION_FAST_EFFECTS,
                Ease::Curve(&CURVE_DEFAULT_EFFECTS),
            );
        }
    }

    fn start_clear_all(&mut self, now: Instant) {
        if self.clearing_all {
            return;
        }
        self.clearing_all = true;
        self.clear_all_at = Some(now + DURATION_CLEAR);
        self.scalar_state(
            "clear",
            1.0,
            now,
            DURATION_CLEAR_ANIM,
            Ease::OutCubic,
        );
    }

    fn start_dismiss(&mut self, id: i64, dir: i32, from_shift: f32, now: Instant) {
        if self.dismiss_anims.contains_key(&id) {
            return;
        }
        self.dismiss_anims.insert(
            id,
            DismissAnim {
                start: now,
                dir,
                from_shift,
                sent: false,
            },
        );
    }

    fn page_position(&self, now: Instant) -> f32 {
        self.page_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(self.tab as f32)
    }

    pub fn set_tab(&mut self, tab: usize, now: Instant) {
        let tab = tab.min(TAB_LABELS.len() - 1);
        if tab == self.tab {
            return;
        }
        let from = self.page_position(now).clamp(0.0, (TAB_LABELS.len() - 1) as f32);
        self.tab = tab;
        let duration = if self.tab_repeat_interval_ms < 200 {
            Duration::from_millis(self.tab_repeat_interval_ms.max(80))
        } else {
            DURATION_SWIPE
        };
        self.page_anim = Some(ScalarAnim::new(
            from,
            tab as f32,
            now,
            duration,
            Ease::Curve(&CURVE_DEFAULT_SPATIAL),
        ));
        send_daemon(json!({"op": "ui.clock.setTab", "tab": tab as i64}));
    }

    fn switch_tab(&mut self, dir: i32, now: Instant) {
        if let Some(last) = self.last_tab_switch {
            if now.saturating_duration_since(last) > Duration::from_millis(350) {
                self.tab_repeat_interval_ms = 200;
            }
        }
        self.last_tab_switch = Some(now);
        self.swipe_duration_ms = if self.tab_repeat_interval_ms < 200 {
            self.tab_repeat_interval_ms.max(80)
        } else {
            260
        };
        let next = ((self.tab as i32 + dir + 3) % 3) as usize;
        self.set_tab(next, now);
    }

    pub fn begin_tab_repeat(&mut self, dir: i32, now: Instant) {
        self.tab_repeat_dir = Some(dir);
        self.tab_repeat_interval_ms = 200;
        self.switch_tab(dir, now);
        self.tab_repeat_at = Some(now + Duration::from_millis(200));
    }

    pub fn end_tab_repeat(&mut self, now: Instant) {
        self.tab_repeat_dir = None;
        self.tab_repeat_at = None;
        self.tab_repeat_interval_ms = 200;
        self.swipe_reset_at = Some(now + Duration::from_millis(350));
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

    fn release_ripples(&mut self, now: Instant) {
        for ripple in self.ripples.values_mut() {
            if ripple.fade_start.is_none() && now.saturating_duration_since(ripple.start) >= DURATION_RIPPLE {
                ripple.fade_start = Some(now);
            }
        }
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
        if fade_start.is_none() && !pressed {
            if elapsed >= DURATION_RIPPLE {
                fade_start = Some(anim.start + DURATION_RIPPLE);
            } else if radius > end_radius * 0.99 {
                fade_start = Some(now);
            }
            if fade_start.is_some() {
                if let Some(entry) = self.ripples.get_mut(key) {
                    entry.fade_start = fade_start;
                }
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

    pub fn animating(&self, now: Instant) -> bool {
        self.page_anim.as_ref().map(|a| a.active(now)).unwrap_or(false)
            || self.tab_repeat_dir.is_some()
            || self.tab_repeat_at.is_some()
            || self.swipe_reset_at.is_some()
            || self.clear_all_at.is_some()
            || self.scalar_anims.values().any(|a| a.active(now))
            || self.color_anims.values().any(|a| a.active(now))
            || self.ripples.values().any(|ripple| {
                if let Some(start) = ripple.fade_start {
                    now.saturating_duration_since(start) < DURATION_SLOW_EFFECTS
                } else {
                    now.saturating_duration_since(ripple.start) < DURATION_RIPPLE
                }
            })
            || self.dismiss_anims.values().any(|anim| {
                !anim.sent || now.saturating_duration_since(anim.start) < DURATION_DISMISS
            })
    }
}

pub struct ClockHub {
    pub state: ClockMenuState,
    pub screen: Option<String>,
    pub vis_levels: Vec<f64>,
    pub vis_wave_levels: Vec<f64>,
    pub vis_wave_history: Vec<f64>,
    vis_key: (String, i64, i64),
    notif_images: HashMap<String, Option<Rc<Pixmap>>>,
    art_key: (String, u32),
    art_generation: u64,
    art_pending: bool,
    art_done: bool,
    art_pixmap: Option<Rc<Pixmap>>,
}

impl Default for ClockHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockHub {
    pub fn new() -> Self {
        ClockHub {
            state: ClockMenuState::default(),
            screen: None,
            vis_levels: Vec::new(),
            vis_wave_levels: Vec::new(),
            vis_wave_history: Vec::new(),
            vis_key: (String::new(), 0, 0),
            notif_images: HashMap::new(),
            art_key: (String::new(), 0),
            art_generation: 0,
            art_pending: false,
            art_done: false,
            art_pixmap: None,
        }
    }

    pub fn set_screen(&mut self, screen: Option<String>) {
        self.screen = screen;
    }

    pub fn prepare(&mut self, tab: usize, now: Instant) -> ClockOutcome {
        self.state.reset_for_open(tab);
        self.vis_levels.clear();
        self.vis_wave_levels.clear();
        self.vis_wave_history.clear();
        self.vis_key = (String::new(), 0, 0);
        self.state
            .scalar_state("clear", 0.0, now, DURATION_CLEAR_ANIM, Ease::OutCubic);
        ClockOutcome::redraw()
    }

    pub fn reset_closed(&mut self) {
        self.state.reset_closed();
        self.notif_images.clear();
        self.notif_images.shrink_to_fit();
        self.art_key = (String::new(), 0);
        self.art_pixmap = None;
        self.art_done = false;
        self.art_pending = false;
        self.art_generation = self.art_generation.wrapping_add(1);
    }

    pub fn reset_vis(&mut self) {
        self.vis_levels.clear();
        self.vis_wave_levels.clear();
        self.vis_wave_history.clear();
        self.vis_key = (String::new(), 0, 0);
    }

    pub fn push_vis_frame(&mut self, daemon: &DaemonState, arr: &[f64]) -> bool {
        if arr.is_empty() {
            return false;
        }
        let key = (daemon.vis_mode.clone(), daemon.vis_bars, daemon.vis_fps);
        if self.vis_key != key {
            self.vis_levels.clear();
            self.vis_wave_levels.clear();
            self.vis_wave_history.clear();
            self.vis_key = key;
        }
        let next: Vec<f64> = arr
            .iter()
            .map(|value| {
                if value.is_finite() {
                    value.clamp(0.0, 100.0)
                } else {
                    0.0
                }
            })
            .collect();
        let mode = VisMode::parse(&daemon.vis_mode).unwrap_or(VisMode::Bars);
        if mode == VisMode::Wave {
            let smoothing = daemon.vis_wave_smoothing.clamp(0.0, 0.95);
            let stabilized = if smoothing <= 0.0 {
                next
            } else {
                let fps = daemon.vis_fps.clamp(1, 60).min(30).max(1) as f64;
                let k = smoothing.powf(60.0 / fps);
                let prev = &self.vis_wave_levels;
                let same = prev.len() == next.len();
                next.iter()
                    .enumerate()
                    .map(|(i, &target)| {
                        let base = if same { prev[i] } else { target };
                        base + (target - base) * (1.0 - k)
                    })
                    .collect()
            };
            self.vis_wave_history
                .extend(stabilized.iter().copied());
            trim_wave_history(&mut self.vis_wave_history);
            self.vis_wave_levels = stabilized;
        } else {
            self.vis_levels = next;
        }
        true
    }

    pub fn on_stats(&mut self, daemon: &DaemonState, visible: bool) -> bool {
        if !visible || self.state.tab != 1 {
            return false;
        }
        let vals = [
            daemon.stats_cpu,
            daemon.stats_mem,
            daemon.stats_disk,
            daemon.stats_gpu,
        ];
        let mut changed = self.state.sys_vals != vals;
        self.state.sys_vals = vals;
        for i in 0..4 {
            if vals[i] >= 0 {
                let value = vals[i].clamp(0, 100) as f64;
                if self.state.hist[i].last().copied() != Some(value)
                    || self.state.hist[i].len() >= MAX_STATS_HISTORY
                {
                    changed = true;
                }
                self.state.hist[i].push(value);
                if self.state.hist[i].len() > MAX_STATS_HISTORY {
                    let len = self.state.hist[i].len();
                    self.state.hist[i].drain(0..len - MAX_STATS_HISTORY);
                }
            }
        }
        changed
    }

    pub fn request_media_art(
        &mut self,
        daemon: &DaemonState,
        scale: f32,
    ) -> Option<(u64, String, u32)> {
        let raw = daemon
            .media_current
            .as_ref()
            .map(|cur| cur.track_art_url.clone())
            .unwrap_or_default();
        let target_px = (((CARD_HEIGHT
            - CONTENT_Y
            - CONTENT_MARGIN_TOP
            - CONTENT_MARGIN_BOTTOM)
            * scale.max(0.01))
            .round()
            .max(1.0)) as u32;
        let key = (raw, target_px);
        if self.art_key != key {
            self.art_key = key;
            self.art_pixmap = None;
            self.art_done = false;
            self.art_pending = false;
            self.art_generation = self.art_generation.wrapping_add(1);
        }
        if self.art_key.0.is_empty() || self.art_done || self.art_pending {
            return None;
        }
        self.art_pending = true;
        self.art_generation = self.art_generation.wrapping_add(1);
        Some((
            self.art_generation,
            self.art_key.0.clone(),
            self.art_key.1,
        ))
    }

    pub fn apply_media_art(&mut self, generation: u64, pixmap: Option<Pixmap>) -> bool {
        if !self.art_pending || generation != self.art_generation {
            return false;
        }
        self.art_pending = false;
        self.art_done = true;
        let changed = pixmap.is_some();
        self.art_pixmap = pixmap.map(Rc::new);
        changed
    }

    fn seek_at(&self, daemon: &DaemonState, x: f32, layout: &ClockLayout) {
        let Some((px, _, pw, _)) = layout.progress_rect else {
            return;
        };
        let Some(cur) = daemon.media_current.as_ref() else {
            return;
        };
        if !cur.position_supported || pw <= 0.0 {
            return;
        }
        let ratio = ((x - px) / pw).clamp(0.0, 1.0) as f64;
        send_daemon(json!({"op": "media.seek", "position": ratio * cur.length.max(0.0)}));
    }

    pub fn handle_pointer_move(
        &mut self,
        daemon: &DaemonState,
        x: f32,
        y: f32,
        inside: bool,
        layout: &ClockLayout,
        now: Instant,
    ) -> ClockOutcome {
        let mut changed = false;
        let hit = if inside { layout.hit_at(x, y) } else { None };
        if self.state.hover != hit {
            self.state.hover = hit;
            changed = true;
        }
        let progress = inside
            && layout
                .progress_rect
                .map(|(rx, ry, rw, rh)| {
                    x >= rx && x < rx + rw && y >= ry && y < ry + rh
                })
                .unwrap_or(false);
        if progress != self.state.progress_hovered {
            self.state.progress_hovered = progress;
            self.state.scalar_state(
                "progress",
                if progress { 1.0 } else { 0.0 },
                now,
                DURATION_HOVER,
                Ease::OutCubic,
            );
            changed = true;
        }
        let dots = inside
            && layout
                .dots_rect
                .map(|(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
                .unwrap_or(false);
        if dots != self.state.dots_hovered {
            self.state.dots_hovered = dots;
            self.state.scalar_state(
                "dots",
                if dots { 1.0 } else { 0.0 },
                now,
                DURATION_HOVER,
                Ease::OutCubic,
            );
            changed = true;
        }
        if self.state.scrubbing {
            self.seek_at(daemon, x, layout);
            changed = true;
        }
        if let Some(drag) = self.state.drag.as_mut() {
            let dx = x - drag.press_x;
            if !drag.moved && dx.abs() > 6.0 {
                drag.moved = true;
            }
            if drag.moved {
                drag.shift = dx.clamp(-drag.row_width, drag.row_width);
                changed = true;
            }
        }
        if changed {
            ClockOutcome::redraw()
        } else {
            ClockOutcome::default()
        }
    }

    pub fn handle_pointer_press(
        &mut self,
        daemon: &DaemonState,
        x: f32,
        y: f32,
        inside: bool,
        button: u32,
        layout: &ClockLayout,
        now: Instant,
    ) -> ClockOutcome {
        if !inside {
            if button != 272 {
                return ClockOutcome::default();
            }
            return ClockOutcome {
                redraw: false,
                close: true,
                close_notify: true,
            };
        }
        let hit = layout.hit_at(x, y);
        if button != 272 {
            if button == 273 && matches!(hit, Some(ClockHit::CalTitle)) {
                self.state.pressed = Some(ClockHit::CalTitle);
                self.state.press_button = button;
                self.state.press_pos = Some((x, y));
                if let Some((_, rx, ry, _, _)) = layout.hit_rect_at(x, y) {
                    self.state.start_ripple("cal_title", x - rx, y - ry, now);
                }
                return ClockOutcome::redraw();
            }
            return ClockOutcome::default();
        }
        self.state.press_button = button;
        self.state.press_pos = Some((x, y));
        if let Some(hit_ref) = hit.as_ref() {
            if let Some(key) = clock_hit_key(hit_ref) {
                if let Some((_, rx, ry, _, _)) = layout.hit_rect_at(x, y) {
                    self.state.start_ripple(&key, x - rx, y - ry, now);
                }
            }
        }
        match hit {
            Some(ClockHit::MediaPrev) => {
                self.state.pressed = Some(ClockHit::MediaPrev);
                send_daemon(json!({"op": "media.previous"}));
                ClockOutcome::redraw()
            }
            Some(ClockHit::MediaPlay) => {
                self.state.pressed = Some(ClockHit::MediaPlay);
                send_daemon(json!({"op": "media.playPause"}));
                ClockOutcome::redraw()
            }
            Some(ClockHit::MediaNext) => {
                self.state.pressed = Some(ClockHit::MediaNext);
                send_daemon(json!({"op": "media.next"}));
                ClockOutcome::redraw()
            }
            Some(ClockHit::MediaProgress) => {
                self.state.scrubbing = true;
                if !self.state.progress_hovered {
                    self.state.progress_hovered = true;
                    self.state.scalar_state(
                        "progress",
                        1.0,
                        now,
                        DURATION_HOVER,
                        Ease::OutCubic,
                    );
                }
                self.seek_at(daemon, x, layout);
                ClockOutcome::redraw()
            }
            Some(ClockHit::NotifRow(id)) => {
                let row_width = layout.notif_row_width.max(1.0);
                self.state.drag = Some(NotifDrag {
                    id,
                    press_x: x,
                    row_width,
                    moved: false,
                    shift: 0.0,
                });
                self.state.pressed = Some(ClockHit::NotifRow(id));
                ClockOutcome::redraw()
            }
            Some(hit) => {
                self.state.pressed = Some(hit);
                ClockOutcome::redraw()
            }
            None => {
                self.state.pressed = None;
                ClockOutcome {
                    redraw: self.state.hover.is_some(),
                    ..Default::default()
                }
            }
        }
    }

    pub fn handle_pointer_release(
        &mut self,
        daemon: &mut DaemonState,
        x: f32,
        y: f32,
        inside: bool,
        layout: &ClockLayout,
        now: Instant,
    ) -> ClockOutcome {
        let mut outcome = ClockOutcome::default();
        if self.state.scrubbing {
            self.state.scrubbing = false;
            outcome.redraw = true;
        }
        if let Some(drag) = self.state.drag.take() {
            if drag.moved {
                if drag.shift.abs() > drag.row_width * 0.3 {
                    let dir = if drag.shift >= 0.0 { 1 } else { -1 };
                    self.state
                        .start_dismiss(drag.id, dir, drag.shift, now);
                } else {
                    self.state.scalar_from(
                        &format!("shift:{}", drag.id),
                        drag.shift,
                        0.0,
                        now,
                        Duration::from_millis(200),
                        Ease::OutCubic,
                    );
                }
            } else {
                send_daemon(json!({"op": "notif.activate", "id": drag.id}));
                self.state.start_dismiss(drag.id, 1, 0.0, now);
                outcome.close = true;
                outcome.close_notify = true;
            }
            self.state.pressed = None;
            self.state.press_pos = None;
            outcome.redraw = true;
            return outcome;
        }
        let pressed = self.state.pressed.take();
        self.state.release_ripples(now);
        self.state.press_pos = None;
        if let Some(hit) = pressed {
            if matches!(
                hit,
                ClockHit::MediaPrev | ClockHit::MediaPlay | ClockHit::MediaNext
            ) {
                outcome.redraw = true;
                return outcome;
            }
            if matches!(hit, ClockHit::MediaProgress) {
                return ClockOutcome::redraw();
            }
            if inside && layout.hit_at(x, y) == Some(hit.clone()) {
                let button = self.state.press_button;
                let activated = self.activate_hit(daemon, hit, button, layout, now);
                outcome.redraw |= activated.redraw;
                outcome.close |= activated.close;
                outcome.close_notify |= activated.close_notify;
            } else {
                outcome.redraw = true;
            }
        }
        outcome
    }

    pub fn handle_pointer_leave(&mut self, now: Instant) -> ClockOutcome {
        let mut changed = false;
        if self.state.hover.take().is_some() {
            changed = true;
        }
        if self.state.progress_hovered {
            self.state.progress_hovered = false;
            self.state.scalar_state(
                "progress",
                0.0,
                now,
                DURATION_HOVER,
                Ease::OutCubic,
            );
            changed = true;
        }
        if self.state.dots_hovered {
            self.state.dots_hovered = false;
            self.state.scalar_state(
                "dots",
                0.0,
                now,
                DURATION_HOVER,
                Ease::OutCubic,
            );
            changed = true;
        }
        if self.state.drag.take().is_some() {
            changed = true;
        }
        if self.state.scrubbing {
            self.state.scrubbing = false;
            changed = true;
        }
        if self.state.pressed.take().is_some() {
            self.state.release_ripples(now);
            changed = true;
        }
        self.state.press_pos = None;
        if changed {
            ClockOutcome::redraw()
        } else {
            ClockOutcome::default()
        }
    }

    fn activate_hit(
        &mut self,
        daemon: &mut DaemonState,
        hit: ClockHit,
        button: u32,
        layout: &ClockLayout,
        now: Instant,
    ) -> ClockOutcome {
        match hit {
            ClockHit::Dnd | ClockHit::StayAwake => {
                let value = flip_toggle(daemon, &hit).unwrap_or(false);
                if let Some(command) = toggle_command(&hit, value) {
                    send_daemon(command);
                }
                ClockOutcome::redraw()
            }
            ClockHit::Settings => {
                let screen = self.screen.clone().unwrap_or_default();
                send_daemon(json!({"op": "ui.settings.openFromClock", "screen": screen}));
                ClockOutcome {
                    redraw: false,
                    close: true,
                    close_notify: false,
                }
            }
            ClockHit::Tab(idx) => {
                if idx != self.state.tab {
                    self.state.set_tab(idx, now);
                    ClockOutcome::redraw()
                } else {
                    ClockOutcome::default()
                }
            }
            ClockHit::CalPrev => {
                self.state.shift_month(-1);
                ClockOutcome::redraw()
            }
            ClockHit::CalNext => {
                self.state.shift_month(1);
                ClockOutcome::redraw()
            }
            ClockHit::CalTitle => {
                if button == 273 {
                    self.state.reset_calendar_today();
                } else {
                    self.state.numeric_month = !self.state.numeric_month;
                }
                ClockOutcome::redraw()
            }
            ClockHit::NotifClearAll => {
                self.state.start_clear_all(now);
                ClockOutcome::redraw()
            }
            ClockHit::NotifGroup(app) => {
                self.state.toggle_group(&app, now);
                ClockOutcome::redraw()
            }
            ClockHit::NotifDismiss(id) => {
                let shift = self
                    .state
                    .scalar_eval(&format!("shift:{}", id), now, 0.0);
                self.state.start_dismiss(id, 1, shift, now);
                ClockOutcome::redraw()
            }
            ClockHit::NotifRow(id) => {
                let shift = self
                    .state
                    .scalar_eval(&format!("shift:{}", id), now, 0.0);
                self.state.start_dismiss(id, 1, shift, now);
                ClockOutcome::redraw()
            }
            ClockHit::MediaPlayer(idx) => {
                send_daemon(json!({"op": "media.select", "index": idx as i64}));
                ClockOutcome::redraw()
            }
            ClockHit::MediaProgress => {
                if layout.progress_rect.is_some() {
                    ClockOutcome::redraw()
                } else {
                    ClockOutcome::default()
                }
            }
            ClockHit::MediaPrev | ClockHit::MediaPlay | ClockHit::MediaNext => {
                ClockOutcome::default()
            }
        }
    }

    pub fn handle_wheel(
        &mut self,
        x: f32,
        y: f32,
        vertical: f32,
        layout: &ClockLayout,
        now: Instant,
    ) -> ClockOutcome {
        if vertical == 0.0 {
            return ClockOutcome::default();
        }
        if let Some((rx, ry, rw, rh)) = layout.calendar_rect {
            if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
                if vertical > 0.0 {
                    self.state.shift_month(-1);
                } else {
                    self.state.shift_month(1);
                }
                return ClockOutcome::redraw();
            }
        }
        if let Some((rx, ry, rw, rh)) = layout.notif_rect {
            if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
                let max_scroll = layout.notif_max_scroll.max(0.0);
                if max_scroll <= 0.0 {
                    return ClockOutcome::default();
                }
                let delta = vertical * 42.0;
                let next = (self.state.notif_scroll + delta).clamp(0.0, max_scroll);
                if (next - self.state.notif_scroll).abs() > 0.001 {
                    self.state.notif_scroll = next;
                    let _ = now;
                    return ClockOutcome::redraw();
                }
            }
        }
        ClockOutcome::default()
    }

    pub fn handle_key(
        &mut self,
        keysym: Keysym,
        _utf8: Option<&str>,
        modifiers: Modifiers,
        now: Instant,
    ) -> ClockOutcome {
        if keysym == Keysym::Escape {
            return ClockOutcome {
                redraw: false,
                close: true,
                close_notify: true,
            };
        }
        if keysym == Keysym::Tab || keysym == Keysym::ISO_Left_Tab {
            let dir = if keysym == Keysym::ISO_Left_Tab || modifiers.shift {
                -1
            } else {
                1
            };
            self.state.begin_tab_repeat(dir, now);
            return ClockOutcome::redraw();
        }
        ClockOutcome::default()
    }

    pub fn release_key(&mut self, now: Instant) {
        self.state.end_tab_repeat(now);
    }

    pub fn tick(&mut self, daemon: &DaemonState, now: Instant) -> ClockOutcome {
        let mut outcome = ClockOutcome::default();
        if self.state.advance_tab_repeat(now) {
            outcome.redraw = true;
        }
        if let Some(at) = self.state.swipe_reset_at {
            if now >= at {
                self.state.swipe_reset_at = None;
                self.state.swipe_duration_ms = 260;
            }
        }
        if let Some(at) = self.state.clear_all_at {
            if now >= at {
                self.state.clear_all_at = None;
                self.state.clearing_all = false;
                self.state.expanded_groups.clear();
                self.state.scalar_state(
                    "clear",
                    0.0,
                    now,
                    DURATION_CLEAR_ANIM,
                    Ease::OutCubic,
                );
                send_daemon(json!({"op": "notif.clear"}));
                outcome.redraw = true;
            }
        }
        let mut to_send = Vec::new();
        for (id, anim) in self.state.dismiss_anims.iter_mut() {
            if !anim.sent && now.saturating_duration_since(anim.start) >= DURATION_DISMISS {
                anim.sent = true;
                to_send.push(*id);
            }
        }
        for id in to_send {
            send_daemon(json!({"op": "notif.dismiss", "id": id}));
        }
        let present: HashSet<i64> = daemon.notifications.iter().map(|n| n.notif_id).collect();
        self.state.dismiss_anims.retain(|id, _| present.contains(id));
        if let Some(drag) = self.state.drag.as_ref() {
            if !present.contains(&drag.id) {
                self.state.drag = None;
                outcome.redraw = true;
            }
        }
        outcome
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.state.animating(now)
    }
}

fn page_card_width(scale: f32) -> f32 {
    let margin_x = snap(CONTENT_MARGIN_X, scale);
    let gap = snap(8.0, scale);
    ((CARD_WIDTH - margin_x * 2.0) - gap) / 2.0
}

fn snap(v: f32, scale: f32) -> f32 {
    let s = scale.max(0.01);
    (v * s).round() / s
}

fn top_row(scale: f32) -> (f32, f32) {
    let s = scale.max(0.01);
    (snap(12.0, s), snap(34.0, s))
}

fn top_tab_background(x: f32, y: f32, height: f32) -> (f32, f32, f32, f32) {
    (x + 2.0, y, 76.0, height)
}

fn fade(color: Color, factor: f32) -> Color {
    Color {
        a: (color.a as f32 * factor.clamp(0.0, 1.0)).round() as u8,
        ..color
    }
}

fn overlay(color: Color, alpha: f32) -> Color {
    Color {
        a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        ..color
    }
}

fn draw_clock_ripple(
    painter: &mut Painter<'_>,
    state: &mut ClockMenuState,
    key: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    clip: (f32, f32, f32, f32, f32),
    color: Color,
    hit: &ClockHit,
    now: Instant,
) {
    let pressed = state.pressed.as_ref() == Some(hit);
    if let Some((press_x, press_y, circle_radius, alpha)) = state.ripple(key, w, h, now, pressed) {
        painter.fill_circle_clipped(
            clip.0,
            clip.1,
            clip.2,
            clip.3,
            clip.4,
            x + press_x,
            y + press_y,
            circle_radius,
            Color {
                a: (color.a as f32 * alpha).round().clamp(0.0, 255.0) as u8,
                ..color
            },
        );
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn out_cubic(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    1.0 - (1.0 - u).powi(3)
}

fn today_ymd() -> (i32, i32, i32) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
    if ok {
        (tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
    } else {
        (1970, 1, 1)
    }
}

fn days_from_civil(year: i32, month: i32, day: i32) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn weekday(year: i32, month: i32, day: i32) -> i32 {
    (days_from_civil(year, month, day) + 4).rem_euclid(7) as i32
}

fn monday_first_weekday(year: i32, month: i32) -> i32 {
    (weekday(year, month, 1) + 6) % 7
}

fn capitalize_label(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out: String = first.to_uppercase().collect();
    out.push_str(chars.as_str());
    out
}

fn weekday_labels() -> &'static [String; 7] {
    static LABELS: OnceLock<[String; 7]> = OnceLock::new();
    LABELS.get_or_init(|| {
        let locale = unsafe {
            libc::newlocale(
                libc::LC_TIME_MASK,
                b"\0".as_ptr() as *const libc::c_char,
                std::ptr::null_mut(),
            )
        };
        if locale.is_null() {
            return std::array::from_fn(|i| WEEKDAY_FALLBACK[i].to_string());
        }
        let labels: [String; 7] = std::array::from_fn(|i| {
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            tm.tm_year = 124;
            tm.tm_mon = 0;
            tm.tm_mday = (i + 1) as libc::c_int;
            tm.tm_wday = ((i + 1) % 7) as libc::c_int;
            let mut buf = [0u8; 64];
            let n = unsafe {
                libc::strftime_l(
                    buf.as_mut_ptr() as *mut libc::c_char,
                    buf.len(),
                    b"%a\0".as_ptr() as *const libc::c_char,
                    &tm,
                    locale,
                )
            };
            if n == 0 {
                return WEEKDAY_FALLBACK[i].to_string();
            }
            let label = std::str::from_utf8(&buf[..n]).unwrap_or(WEEKDAY_FALLBACK[i]);
            if label.is_empty() {
                WEEKDAY_FALLBACK[i].to_string()
            } else {
                capitalize_label(label)
            }
        });
        unsafe {
            libc::freelocale(locale);
        }
        labels
    })
}

fn month_labels() -> &'static [String; 12] {
    static LABELS: OnceLock<[String; 12]> = OnceLock::new();
    LABELS.get_or_init(|| {
        let locale = unsafe {
            libc::newlocale(
                libc::LC_TIME_MASK,
                b"\0".as_ptr() as *const libc::c_char,
                std::ptr::null_mut(),
            )
        };
        if locale.is_null() {
            return std::array::from_fn(|i| MONTH_FALLBACK[i].to_string());
        }
        let labels: [String; 12] = std::array::from_fn(|i| {
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            tm.tm_year = 124;
            tm.tm_mon = i as libc::c_int;
            tm.tm_mday = 1;
            let mut buf = [0u8; 64];
            let n = unsafe {
                libc::strftime_l(
                    buf.as_mut_ptr() as *mut libc::c_char,
                    buf.len(),
                    b"%B\0".as_ptr() as *const libc::c_char,
                    &tm,
                    locale,
                )
            };
            if n == 0 {
                return MONTH_FALLBACK[i].to_string();
            }
            let label = std::str::from_utf8(&buf[..n]).unwrap_or(MONTH_FALLBACK[i]);
            if label.is_empty() {
                MONTH_FALLBACK[i].to_string()
            } else {
                capitalize_label(label)
            }
        });
        unsafe {
            libc::freelocale(locale);
        }
        labels
    })
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn prev_month(year: i32, month: i32) -> (i32, i32) {
    if month <= 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    }
}

fn next_month(year: i32, month: i32) -> (i32, i32) {
    if month >= 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    }
}

fn rewrite_google_art(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        if bytes[i] == b'=' && i + 2 < input.len() {
            if bytes[i + 1] == b's' && bytes[i + 2].is_ascii_digit() {
                let mut j = i + 2;
                while j < input.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                out.push_str("=s544");
                i = j;
                continue;
            }
            if bytes[i + 1] == b'w' && bytes[i + 2].is_ascii_digit() {
                let mut j = i + 2;
                while j < input.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j + 2 < input.len()
                    && bytes[j] == b'-'
                    && bytes[j + 1] == b'h'
                    && bytes[j + 2].is_ascii_digit()
                {
                    let mut k = j + 2;
                    while k < input.len() && bytes[k].is_ascii_digit() {
                        k += 1;
                    }
                    out.push_str("=w544-h544");
                    i = k;
                    continue;
                }
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn hi_res_art(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut url = raw.to_string();
    if url.contains("googleusercontent.com") || url.contains("ggpht.com") {
        url = rewrite_google_art(&url);
    }
    if url.contains("ytimg.com") {
        for from in ["/hqdefault.", "/mqdefault.", "/sddefault.", "/default."] {
            if url.contains(from) {
                url = url.replace(from, "/maxresdefault.");
            }
        }
    }
    url
}

pub(crate) fn load_media_art(raw: &str, target_px: u32) -> Option<Pixmap> {
    if raw.is_empty() {
        return None;
    }
    let hi = hi_res_art(raw);
    let load = |url: &str| -> Option<Pixmap> {
        let path = cover::resolve_media_art(url)?;
        decode_pixmap_file_cover(&path, target_px)
    };
    if !hi.is_empty() {
        if let Some(pix) = load(&hi) {
            return Some(pix);
        }
    }
    if hi != raw {
        if let Some(pix) = load(raw) {
            return Some(pix);
        }
    }
    None
}

fn file_art(item: &NotificationItem) -> String {
    let image = item.image.as_str();
    if image.starts_with('/')
        || image.starts_with("file://")
        || image.starts_with("image://")
    {
        image.to_string()
    } else {
        String::new()
    }
}

fn build_notif_groups(daemon: &DaemonState) -> Vec<NotifGroupData> {
    let mut map: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<NotifGroupData> = Vec::new();
    for item in &daemon.notifications {
        let app = if !item.app_name.is_empty() {
            item.app_name.clone()
        } else if !item.desktop_entry.is_empty() {
            item.desktop_entry.clone()
        } else if !item.app.is_empty() {
            item.app.clone()
        } else {
            "Notification".to_string()
        };
        let idx = if let Some(index) = map.get(&app).copied() {
            index
        } else {
            let index = groups.len();
            map.insert(app.clone(), index);
            groups.push(NotifGroupData {
                app,
                app_icon: String::new(),
                desktop_entry: String::new(),
                image: String::new(),
                urgency: 0,
                notifs: Vec::new(),
            });
            index
        };
        let group = &mut groups[idx];
        if group.app_icon.is_empty() && !item.app_icon.is_empty() {
            group.app_icon = item.app_icon.clone();
        }
        if group.desktop_entry.is_empty() && !item.desktop_entry.is_empty() {
            group.desktop_entry = item.desktop_entry.clone();
        }
        if group.image.is_empty() {
            let image = file_art(item);
            if !image.is_empty() {
                group.image = image;
            }
        }
        if item.urgency > group.urgency {
            group.urgency = item.urgency;
        }
        group.notifs.push(item.clone());
    }
    groups
}

fn load_notif_image(
    cache: &mut HashMap<String, Option<Rc<Pixmap>>>,
    image: &str,
) -> Option<Rc<Pixmap>> {
    if image.is_empty() {
        return None;
    }
    if let Some(hit) = cache.get(image) {
        return hit.clone();
    }
    let pix = if image.starts_with('/') || image.starts_with("file://") {
        cover::resolve_art(image)
            .and_then(|path| decode_pixmap_file(&path))
            .map(Rc::new)
    } else {
        None
    };
    if cache.len() >= 64 {
        cache.clear();
        cache.shrink_to_fit();
    }
    cache.insert(image.to_string(), pix.clone());
    pix
}

fn group_icon_pixmap(icons: &mut IconCache, group: &NotifGroupData, px: u32) -> Option<Rc<Pixmap>> {
    let mut pix = None;
    if !group.app_icon.is_empty() {
        pix = icons.themed_pixmap(&group.app_icon, px);
    } else if !group.desktop_entry.is_empty() {
        pix = icons.themed_pixmap(&group.desktop_entry, px);
        if pix.is_none() {
            pix = icons.app_icon_pixmap(&group.desktop_entry, px);
        }
    }
    pix.or_else(|| icons.themed_pixmap("dialog-information", px))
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

type Rect = (f32, f32, f32, f32);

fn rect_intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.0.max(b.0);
    let y0 = a.1.max(b.1);
    let x1 = (a.0 + a.2).min(b.0 + b.2);
    let y1 = (a.1 + a.3).min(b.1 + b.3);
    if x1 > x0 && y1 > y0 {
        Some((x0, y0, x1 - x0, y1 - y0))
    } else {
        None
    }
}

fn apply_clip(painter: &mut Painter<'_>, scale: f32, rect: Rect, radius: f32) {
    let s = scale.max(0.01);
    let card_w = (CARD_WIDTH * s).round().max(1.0);
    let card_h = (CARD_HEIGHT * s).round().max(1.0);
    let card_r = (radius * s).round().max(0.0);
    painter.set_clip_rounded(
        (rect.0 * s).round(),
        (rect.1 * s).round(),
        (rect.2 * s).round().max(1.0),
        (rect.3 * s).round().max(1.0),
        1.0,
        1.0,
        (card_w - 2.0).max(1.0),
        (card_h - 2.0).max(1.0),
        (card_r - 1.0).max(0.0),
    );
}

fn fill_selected_round(
    painter: &mut Painter<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    left: bool,
    right: bool,
    color: Color,
) {
    if color.a == 0 || w <= 0.0 || h <= 0.0 {
        return;
    }
    if left && right {
        painter.fill_rrect(x, y, w, h, radius, color);
    } else if !left && !right {
        painter.fill_rect(x, y, w, h, color);
    } else if left {
        painter.fill_rrect(x, y, w, h, radius, color);
        painter.fill_rect((x + radius).min(x + w), y, (w - radius).max(0.0), h, color);
    } else {
        painter.fill_rrect(x, y, w, h, radius, color);
        painter.fill_rect(x, y, (w - radius).max(0.0), h, color);
    }
}

fn draw_top_tabs(
    painter: &mut Painter<'_>,
    state: &mut ClockMenuState,
    theme: &Theme,
    scale: f32,
    now: Instant,
    layout: &mut ClockLayout,
) {
    let s = scale.max(0.01);
    let (row_y, row_h) = top_row(scale);
    for (idx, (label, _)) in TAB_LABELS.iter().enumerate() {
        let x = snap(12.0, s) + idx as f32 * 80.0;
        let active = state.tab == idx;
        let hovered = state.hover == Some(ClockHit::Tab(idx));
        let target_bg = if active {
            theme.secondary_container
        } else if hovered {
            overlay(theme.on_surface, 0.08)
        } else {
            Color::TRANSPARENT
        };
        let bg = state.color_anim(
            &format!("tab:{}", idx),
            target_bg,
            now,
            DURATION_DEFAULT_EFFECTS,
            Ease::Curve(&CURVE_DEFAULT_EFFECTS),
        );
        let (bg_x, bg_y, bg_w, bg_h) = top_tab_background(x, row_y, row_h);
        if bg.a > 0 {
            painter.fill_rrect(bg_x, bg_y, bg_w, bg_h, theme.shape_full(), bg);
        }
        let fg = if active {
            theme.on_secondary_container
        } else {
            theme.on_surface_variant
        };
        let hit = ClockHit::Tab(idx);
        if let Some(key) = clock_hit_key(&hit) {
            draw_clock_ripple(
                painter,
                state,
                &key,
                x,
                row_y,
                80.0,
                row_h,
                (bg_x, bg_y, bg_w, bg_h, theme.shape_full()),
                fg,
                &hit,
                now,
            );
        }
        painter.draw_text_centered(label, x + 40.0, row_y + row_h / 2.0, 12.0, fg);
        layout.push_hit(x, row_y, 80.0, row_h, hit);
    }
}

fn draw_top_buttons(
    painter: &mut Painter<'_>,
    state: &mut ClockMenuState,
    daemon: &DaemonState,
    theme: &Theme,
    scale: f32,
    now: Instant,
    layout: &mut ClockLayout,
) {
    let s = scale.max(0.01);
    let (y, size) = top_row(scale);
    let spacing = snap(4.0, s);
    let total_w = size * 3.0 + spacing * 2.0;
    let x0 = snap(CARD_WIDTH - 12.0, s) - total_w;
    let hits = [ClockHit::Dnd, ClockHit::StayAwake, ClockHit::Settings];
    for (idx, hit) in hits.iter().enumerate() {
        let x = x0 + idx as f32 * (size + spacing);
        let active = match hit {
            ClockHit::Dnd => daemon.notif_dnd,
            ClockHit::StayAwake => daemon.idle_stay_awake,
            _ => false,
        };
        let glyph = match hit {
            ClockHit::Dnd => "do-not-disturb-on",
            ClockHit::StayAwake => {
                if active {
                    "coffee"
                } else {
                    "coffee-off"
                }
            }
            _ => "settings",
        };
        let bg = state.color_anim(
            &format!("topbg:{}", idx),
            if active {
                theme.primary
            } else {
                theme.secondary_container
            },
            now,
            DURATION_DEFAULT_EFFECTS,
            Ease::Curve(&CURVE_DEFAULT_EFFECTS),
        );
        if bg.a > 0 {
            painter.fill_rrect(x, y, size, size, theme.shape_full(), bg);
        }
        let fg = state.color_anim(
            &format!("topfg:{}", idx),
            if active {
                theme.on_primary
            } else {
                theme.on_secondary_container
            },
            now,
            DURATION_DEFAULT_EFFECTS,
            Ease::Curve(&CURVE_DEFAULT_EFFECTS),
        );
        let hovered = state.hover.as_ref() == Some(hit);
        let hover_target = if hovered {
            overlay(fg, 0.08)
        } else {
            Color::TRANSPARENT
        };
        let hover_bg = state.color_anim(
            &format!("topbtn:{}", idx),
            hover_target,
            now,
            DURATION_HOVER,
            Ease::OutCubic,
        );
        if hover_bg.a > 0 {
            painter.fill_rrect(x, y, size, size, theme.shape_full(), hover_bg);
        }
        if let Some(key) = clock_hit_key(hit) {
            draw_clock_ripple(
                painter,
                state,
                &key,
                x,
                y,
                size,
                size,
                (x, y, size, size, theme.shape_full()),
                fg,
                hit,
                now,
            );
        }
        painter.draw_material_icon(glyph, x + size / 2.0, y + size / 2.0, 18.0, fg);
        layout.push_hit(x, y, size, size, hit.clone());
    }
}

fn draw_system_page(
    painter: &mut Painter<'_>,
    state: &ClockMenuState,
    theme: &Theme,
    scale: f32,
    ox: f32,
    layout: &mut ClockLayout,
) {
    let s = scale.max(0.01);
    let margin_x = snap(CONTENT_MARGIN_X, s);
    let margin_top = snap(CONTENT_MARGIN_TOP, s);
    let margin_bottom = snap(CONTENT_MARGIN_BOTTOM, s);
    let grid_x = ox + margin_x;
    let grid_y = CONTENT_Y + margin_top;
    let grid_w = CARD_WIDTH - margin_x * 2.0;
    let grid_h = CARD_HEIGHT - CONTENT_Y - margin_top - margin_bottom;
    layout.stats_rect = Some((grid_x, grid_y, grid_w, grid_h));
    let gap = snap(8.0, s);
    let card_w = (grid_w - gap) / 2.0;
    let card_h = (grid_h - gap) / 2.0;
    let hairline = 1.0 / s;
    for idx in 0..4 {
        let col = (idx % 2) as f32;
        let row = (idx / 2) as f32;
        let x = grid_x + col * (card_w + gap);
        let y = grid_y + row * (card_h + gap);
        painter.stroke_rrect(
            x,
            y,
            card_w,
            card_h,
            theme.shape_medium(),
            hairline,
            theme.outline_variant_role,
        );
        let inner_x = x + 10.0;
        let inner_y = y + 10.0;
        let inner_w = (card_w - 20.0).max(0.0);
        let inner_h = (card_h - 20.0).max(0.0);
        let top_h = 14.0;
        let top_cy = inner_y + top_h / 2.0;
        let (label, icon) = SYS_CARDS[idx];
        painter.draw_material_icon(icon, inner_x + 7.0, top_cy, 14.0, theme.on_surface);
        painter.draw_text_left(&format!("  {}", label), inner_x + 14.0, top_cy, 10.0, theme.on_surface);
        let value = state.sys_vals[idx];
        let value_text = if value >= 0 {
            format!("{}%", value)
        } else {
            "--".to_string()
        };
        draw_text_right_elided(
            painter,
            &value_text,
            inner_x + inner_w,
            top_cy,
            11.0,
            theme.on_surface,
            80.0,
        );
        let spark_h = 20.0;
        let spark_y = inner_y + inner_h - spark_h;
        let ring_top = inner_y + top_h + 4.0;
        let ring_bottom = spark_y - 4.0;
        let cx = x + card_w / 2.0;
        let cy = (ring_top + ring_bottom) / 2.0;
        let radius = 28.0;
        painter.stroke_arc(
            cx,
            cy,
            radius,
            0.0,
            std::f32::consts::TAU,
            3.0,
            theme.outline_variant_role,
        );
        let pct = if value > 0 {
            value.clamp(0, 100) as f32 / 100.0
        } else {
            0.0
        };
        if pct > 0.0 {
            painter.stroke_arc(
                cx,
                cy,
                radius,
                -std::f32::consts::FRAC_PI_2,
                std::f32::consts::TAU * pct,
                3.0,
                theme.on_surface,
            );
        }
        let hist = &state.hist[idx];
        if hist.len() >= 2 && inner_w > 0.0 {
            let points: Vec<(f32, f32)> = hist
                .iter()
                .enumerate()
                .map(|(i, value)| {
                    let x = inner_x + i as f32 / (hist.len() - 1) as f32 * inner_w;
                    let y = spark_y + spark_h - (value.clamp(0.0, 100.0) as f32 / 100.0) * spark_h;
                    (x, y)
                })
                .collect();
            painter.stroke_polyline(&points, 1.0, theme.on_surface);
        }
    }
}

fn fmt_time(t: f64) -> String {
    let value = if t.is_finite() && t > 0.0 { t } else { 0.0 };
    let minutes = (value / 60.0).floor() as i64;
    let seconds = (value % 60.0).floor() as i64;
    format!("{}:{:02}", minutes, seconds)
}

fn clamp_pct_f64(v: f64) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 100.0) as f32
    } else {
        0.0
    }
}

fn draw_media_visualizer(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    theme: &Theme,
    left_x: f32,
    left_w: f32,
    vis_y: f32,
    vis_h: f32,
    levels: &[f64],
    wave_history: &[f64],
) -> Option<MediaVisLayout> {
    if vis_h <= 0.0 || left_w <= 0.0 {
        return None;
    }
    let mode = VisMode::parse(&daemon.vis_mode).unwrap_or(VisMode::Bars);
    let rect = if mode == VisMode::Bars {
        let row_x = left_x + 8.0;
        let row_y = vis_y + 8.0;
        let row_w = (left_w - 16.0).max(0.0);
        let row_h = (vis_h - 16.0).max(0.0);
        let n = daemon.vis_bars.max(0) as usize;
        if n == 0 || row_w <= 0.0 || row_h <= 0.0 {
            return None;
        }
        let spacing = 2.0;
        let bar_w = ((row_w - (n as f32 - 1.0) * spacing) / n as f32).max(1.0);
        let draw_n = n.min(512);
        for i in 0..draw_n {
            let level = levels.get(i).copied().map(clamp_pct_f64).unwrap_or(0.0);
            let bar_h = (row_h * level / 100.0).max(2.0).min(row_h.max(2.0));
            let x = row_x + i as f32 * (bar_w + spacing);
            let y = row_y + row_h - bar_h;
            painter.fill_rect(x, y, bar_w, bar_h, theme.on_surface);
        }
        (row_x, row_y, row_w, row_h)
    } else {
        let square = mode == VisMode::Oscilloscope;
        let base_w = if square { left_w.min(vis_h) } else { left_w };
        let canvas_w = (base_w - 16.0).max(0.0);
        let canvas_h = if square {
            canvas_w
        } else {
            (vis_h - 16.0).max(0.0)
        };
        if canvas_w <= 0.0 || canvas_h <= 0.0 {
            return None;
        }
        let canvas_x = left_x + (left_w - canvas_w) / 2.0;
        let canvas_y = vis_y + (vis_h - canvas_h) / 2.0;
        let scale = painter.scale();
        let width_px = (2.0 * scale).round().max(1.0);
        let half = width_px / scale * 0.5;
        let span_x = (canvas_w - 2.0 * half).max(0.0);
        let span_y = (canvas_h - 2.0 * half).max(0.0);
        if square {
            if levels.len() >= 4 {
                let pairs = levels.len() / 2;
                let mut points = Vec::with_capacity(pairs);
                for i in 0..pairs {
                    let x = canvas_x + half + clamp_pct_f64(levels[2 * i]) / 100.0 * span_x;
                    let y = canvas_y + half
                        + (1.0 - clamp_pct_f64(levels[2 * i + 1]) / 100.0) * span_y;
                    points.push((x, y));
                }
                painter.stroke_polyline(&points, 2.0, theme.on_surface);
            }
        } else {
            let window = wave_window(wave_history, canvas_w);
            if window.len() >= 2 {
                let count = window.len();
                let mut points = Vec::with_capacity(count);
                for (i, &raw) in window.iter().enumerate() {
                    let v = clamp_pct_f64(raw);
                    let x = canvas_x + half + i as f32 / (count - 1) as f32 * span_x;
                    let y = canvas_y + half + (1.0 - v / 100.0) * span_y;
                    points.push((x, y));
                }
                painter.stroke_polyline(&points, 2.0, theme.on_surface);
            }
        }
        (canvas_x, canvas_y, canvas_w, canvas_h)
    };
    Some(MediaVisLayout {
        rect,
        mode,
        left_x,
        left_w,
        vis_y,
        vis_h,
    })
}

pub fn draw_clock_vis_patch(
    daemon: &DaemonState,
    hub: &ClockHub,
    fonts: &Fonts,
    icons: &mut IconCache,
    scale: f32,
    layout: MediaVisLayout,
    x0: f32,
    y0: f32,
    px_w: u32,
    px_h: u32,
    reuse: Option<Pixmap>,
) -> Option<Pixmap> {
    let theme = &daemon.theme;
    let surface = Color {
        a: (theme.surface_container_low.a as f32 * theme.surface_alpha()).round() as u8,
        ..theme.surface_container_low
    };
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
        _ => Pixmap::new(px_w, px_h)?,
    };
    pixmap.fill(tiny_skia::Color::from_rgba8(
        surface.r, surface.g, surface.b, surface.a,
    ));
    let mut painter = Painter::new_on_existing(pixmap, scale, fonts, icons);
    painter.set_offset_px(-x0, -y0);
    let _ = draw_media_visualizer(
        &mut painter,
        daemon,
        theme,
        layout.left_x,
        layout.left_w,
        layout.vis_y,
        layout.vis_h,
        &hub.vis_levels,
        &hub.vis_wave_history,
    );
    Some(painter.into_pixmap())
}

fn draw_media_progress(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ClockMenuState,
    theme: &Theme,
    scale: f32,
    now: Instant,
    progress_x: f32,
    progress_y: f32,
    progress_h: f32,
    hairline: f32,
    page_clip: Rect,
) {
    let hovered = state.progress_hovered || state.scrubbing;
    let anim = state.scalar_state(
        "progress",
        if hovered { 1.0 } else { 0.0 },
        now,
        DURATION_HOVER,
        Ease::OutCubic,
    );
    let bg = state.color_anim(
        "progress_bg",
        if hovered {
            theme.surface_container_highest
        } else {
            theme.outline_variant_role
        },
        now,
        DURATION_HOVER,
        Ease::OutCubic,
    );
    let box_w = lerp(200.0, 220.0, anim);
    let box_h = lerp(8.0, 14.0, anim);
    let bx = progress_x + (220.0 - box_w) / 2.0;
    let by = progress_y + (progress_h - box_h) / 2.0;
    painter.fill_rrect(bx, by, box_w, box_h, theme.shape_full(), bg);
    if hovered {
        painter.stroke_rrect(
            bx,
            by,
            box_w,
            box_h,
            theme.shape_full(),
            hairline,
            theme.outline_variant_role,
        );
    }
    let ratio = if daemon.media_length > 0.0 {
        (daemon.media_position / daemon.media_length).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let fill_h = lerp(6.0, 8.0, anim);
    let fill_w = box_w * ratio;
    let fill_y = by + (box_h - fill_h) / 2.0;
    if fill_w > 0.0 {
        painter.fill_rrect(bx, fill_y, fill_w, fill_h, theme.shape_full(), theme.primary);
    }
    if hovered {
        let mid = progress_y + progress_h / 2.0;
        let current_text = fmt_time(daemon.media_position);
        let duration_text = fmt_time(daemon.media_length);
        painter.draw_text_left(
            &current_text,
            progress_x + 6.0,
            mid,
            9.0,
            theme.on_surface_variant,
        );
        let duration_w = painter.text_width(&duration_text, 9.0);
        painter.draw_text_left(
            &duration_text,
            progress_x + 220.0 - 6.0 - duration_w,
            mid,
            9.0,
            theme.on_surface_variant,
        );
        if let Some(clip) = rect_intersect(page_clip, (bx, progress_y, fill_w, progress_h)) {
            apply_clip(painter, scale, clip, theme.shape_extra_large());
            painter.draw_text_left(
                &current_text,
                progress_x + 6.0,
                mid,
                9.0,
                theme.on_primary,
            );
            painter.draw_text_left(
                &duration_text,
                progress_x + 220.0 - 6.0 - duration_w,
                mid,
                9.0,
                theme.on_primary,
            );
            apply_clip(painter, scale, page_clip, theme.shape_extra_large());
        }
    } else {
        apply_clip(painter, scale, page_clip, theme.shape_extra_large());
    }
}

pub fn draw_clock_progress_patch(
    daemon: &DaemonState,
    hub: &mut ClockHub,
    fonts: &Fonts,
    icons: &mut IconCache,
    scale: f32,
    layout: &ClockLayout,
    x0: f32,
    y0: f32,
    px_w: u32,
    px_h: u32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> Option<Pixmap> {
    let (progress_x, progress_y, _, progress_h) = layout.progress_rect?;
    let theme = &daemon.theme;
    let surface = Color {
        a: (theme.surface_container_low.a as f32 * theme.surface_alpha()).round() as u8,
        ..theme.surface_container_low
    };
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
        _ => Pixmap::new(px_w, px_h)?,
    };
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let mut painter = Painter::new_on_existing(pixmap, scale, fonts, icons);
    painter.set_offset_px(-x0, -y0);
    painter.fill_rrect(
        0.0,
        0.0,
        CARD_WIDTH,
        CARD_HEIGHT,
        theme.shape_extra_large(),
        surface,
    );
    let page_clip = (0.0, CONTENT_Y, CARD_WIDTH, CARD_HEIGHT - CONTENT_Y);
    let hairline = 1.0 / scale.max(0.01);
    draw_media_progress(
        &mut painter,
        daemon,
        &mut hub.state,
        theme,
        scale,
        now,
        progress_x,
        progress_y,
        progress_h,
        hairline,
        page_clip,
    );
    Some(painter.into_pixmap())
}

pub fn draw_clock_stats_patch(
    daemon: &DaemonState,
    hub: &ClockHub,
    fonts: &Fonts,
    icons: &mut IconCache,
    scale: f32,
    x0: f32,
    y0: f32,
    px_w: u32,
    px_h: u32,
    reuse: Option<Pixmap>,
) -> Option<Pixmap> {
    let theme = &daemon.theme;
    let surface = Color {
        a: (theme.surface_container_low.a as f32 * theme.surface_alpha()).round() as u8,
        ..theme.surface_container_low
    };
    let mut pixmap = match reuse {
        Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
        _ => Pixmap::new(px_w, px_h)?,
    };
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    let mut painter = Painter::new_on_existing(pixmap, scale, fonts, icons);
    painter.set_offset_px(-x0, -y0);
    painter.fill_rrect(
        0.0,
        0.0,
        CARD_WIDTH,
        CARD_HEIGHT,
        theme.shape_extra_large(),
        surface,
    );
    draw_system_page(
        &mut painter,
        &hub.state,
        theme,
        scale,
        0.0,
        &mut ClockLayout::default(),
    );
    Some(painter.into_pixmap())
}

fn draw_media_page(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ClockMenuState,
    theme: &Theme,
    scale: f32,
    now: Instant,
    ox: f32,
    page_clip: Rect,
    art_pixmap: Option<&Rc<Pixmap>>,
    levels: &[f64],
    wave_history: &[f64],
    layout: &mut ClockLayout,
    interactive: bool,
) {
    let s = scale.max(0.01);
    let margin_x = snap(CONTENT_MARGIN_X, s);
    let margin_top = snap(CONTENT_MARGIN_TOP, s);
    let margin_bottom = snap(CONTENT_MARGIN_BOTTOM, s);
    let left_x = ox + margin_x;
    let left_y = CONTENT_Y + margin_top;
    let left_w = 302.0;
    let left_h = CARD_HEIGHT - CONTENT_Y - margin_top - margin_bottom;
    let cur = daemon.media_current.as_ref();
    let title = if let Some(player) = cur {
        if player.track_title.is_empty() {
            "Unknown"
        } else {
            player.track_title.as_str()
        }
    } else {
        "no songs playing"
    };
    let title_lines = painter.wrap_text_lines(title, 15.0, left_w);
    let title_count = title_lines.len().clamp(1, 2);
    let title_h = title_count as f32 * 19.0;
    painter.draw_text_wrapped(
        title,
        left_x,
        left_y,
        left_w,
        19.0,
        15.0,
        theme.on_surface,
        2,
    );
    let subtitle = if let Some(player) = cur {
        let artist = player.track_artist.as_str();
        let album = player.track_album.as_str();
        if !artist.is_empty() && !album.is_empty() {
            format!("{} — {}", artist, album)
        } else if !artist.is_empty() {
            artist.to_string()
        } else if !album.is_empty() {
            album.to_string()
        } else {
            player.identity.clone()
        }
    } else {
        String::new()
    };
    let subtitle_h = if subtitle.is_empty() { 0.0 } else { 14.0 };
    if !subtitle.is_empty() {
        painter.draw_text_elided(
            &subtitle,
            left_x,
            left_y + title_h + 2.0 + 7.0,
            11.0,
            theme.on_surface_variant,
            left_w,
        );
    }
    let text_h = title_h + if subtitle_h > 0.0 { 2.0 + subtitle_h } else { 0.0 };
    let show_progress = cur.map(|p| p.length_supported).unwrap_or(false);
    let transport_h = 36.0;
    let progress_h = 18.0;
    let vis_y = left_y + text_h + 6.0;
    let extra = if show_progress { 6.0 + progress_h } else { 0.0 };
    let vis_h = (left_h - text_h - 6.0 - 6.0 - transport_h - extra).max(0.0);
    let transport_y = vis_y + vis_h + 6.0;
    let progress_y = transport_y + transport_h + 6.0;
    layout.vis_layout = draw_media_visualizer(
        painter,
        daemon,
        theme,
        left_x,
        left_w,
        vis_y,
        vis_h,
        levels,
        wave_history,
    );
    let transport_w = 148.0;
    let transport_x = left_x + (left_w - transport_w) / 2.0;
    let hairline = 1.0 / s;
    painter.fill_rrect(
        transport_x,
        transport_y,
        transport_w,
        transport_h,
        theme.shape_medium(),
        theme.surface_container_highest,
    );
    painter.stroke_rrect(
        transport_x,
        transport_y,
        transport_w,
        transport_h,
        theme.shape_medium(),
        hairline,
        theme.outline_variant_role,
    );
    let tx = transport_x + 1.0;
    let play_icon = if cur.map(|p| p.is_playing).unwrap_or(false) {
        "player-pause"
    } else {
        "player-play"
    };
    let transport_hits = [
        (
            ClockHit::MediaPrev,
            "media_prev",
            tx,
            44.0,
            "player-skip-back",
            18.0,
            true,
            false,
        ),
        (
            ClockHit::MediaPlay,
            "media_play",
            tx + 45.0,
            56.0,
            play_icon,
            22.0,
            false,
            false,
        ),
        (
            ClockHit::MediaNext,
            "media_next",
            tx + 102.0,
            44.0,
            "player-skip-forward",
            18.0,
            false,
            true,
        ),
    ];
    for (hit, key, bx, bw, icon, icon_size, left_round, right_round) in transport_hits {
        let pressed = state.pressed.as_ref() == Some(&hit);
        let hovered = state.hover.as_ref() == Some(&hit);
        let target_bg = if pressed {
            theme.primary
        } else if hovered {
            overlay(theme.on_surface, 0.08)
        } else {
            Color::TRANSPARENT
        };
        let bg = state.color_anim(
            &format!("{}_bg", key),
            target_bg,
            now,
            DURATION_HOVER,
            Ease::OutCubic,
        );
        if bg.a > 0 {
            if left_round || right_round {
                fill_selected_round(
                    painter,
                    bx,
                    transport_y,
                    bw,
                    transport_h,
                    theme.shape_medium(),
                    left_round,
                    right_round,
                    bg,
                );
            } else {
                painter.fill_rect(bx, transport_y, bw, transport_h, bg);
            }
        }
        let fg = state.color_anim(
            &format!("{}_fg", key),
            if pressed {
                theme.on_primary
            } else {
                theme.on_surface
            },
            now,
            DURATION_HOVER,
            Ease::OutCubic,
        );
        apply_clip(painter, s, (bx, transport_y, bw, transport_h), theme.shape_extra_large());
        draw_clock_ripple(
            painter,
            state,
            key,
            bx,
            transport_y,
            bw,
            transport_h,
            (
                transport_x,
                transport_y,
                transport_w,
                transport_h,
                theme.shape_medium(),
            ),
            fg,
            &hit,
            now,
        );
        apply_clip(painter, s, page_clip, theme.shape_extra_large());
        painter.draw_material_icon(
            icon,
            bx + bw / 2.0,
            transport_y + transport_h / 2.0,
            icon_size,
            fg,
        );
        layout.push_hit(bx, transport_y, bw, transport_h, hit);
    }
    painter.fill_rect(tx + 44.0, transport_y, 1.0, transport_h, theme.outline_variant_role);
    painter.fill_rect(tx + 101.0, transport_y, 1.0, transport_h, theme.outline_variant_role);
    let progress_x = left_x + (left_w - 220.0) / 2.0;
    if show_progress {
        layout.push_hit(progress_x, progress_y, 220.0, progress_h, ClockHit::MediaProgress);
        layout.progress_rect = Some((progress_x, progress_y, 220.0, progress_h));
        draw_media_progress(
            painter,
            daemon,
            state,
            theme,
            scale,
            now,
            progress_x,
            progress_y,
            progress_h,
            hairline,
            page_clip,
        );
    }
    let art_size = CARD_HEIGHT - CONTENT_Y - margin_top - margin_bottom;
    let art_x = ox + CARD_WIDTH - margin_x - art_size;
    let art_y = CONTENT_Y + margin_top;
    let art_rect = (art_x, art_y, art_size, art_size);
    if let Some(pix) = art_pixmap {
        painter.draw_pixmap_at(pix, art_x, art_y);
    } else {
        painter.fill_rect(
            art_x,
            art_y,
            art_size,
            art_size,
            theme.surface_container_highest,
        );
        painter.draw_material_icon(
            "music",
            art_x + art_size / 2.0,
            art_y + art_size / 2.0,
            48.0,
            theme.on_surface_variant,
        );
    }
    let players = daemon.media_players.max(0) as usize;
    let dots_anim = state.scalar_state(
        "dots",
        if state.dots_hovered { 1.0 } else { 0.0 },
        now,
        DURATION_HOVER,
        Ease::OutCubic,
    );
    if players > 1 {
        let count = players.min(64);
        let spacing = lerp(4.0, 2.0, dots_anim);
        let active_w = lerp(6.0, 18.0, dots_anim);
        let inactive_w = lerp(6.0, 10.0, dots_anim);
        let dot_h = lerp(6.0, 8.0, dots_anim);
        let mut widths = Vec::with_capacity(count);
        for i in 0..count {
            widths.push(if i == daemon.media_index {
                active_w
            } else {
                inactive_w
            });
        }
        let row_w: f32 = widths.iter().sum::<f32>() + spacing * (count.saturating_sub(1)) as f32;
        let container_h = lerp(10.0, 16.0, dots_anim);
        let container_w = row_w + 12.0;
        let center_x = art_x + art_size / 2.0;
        let bottom = art_y + art_size - 6.0;
        let container_y = bottom - container_h;
        let container_x = center_x - container_w / 2.0;
        layout.dots_rect = Some((container_x, container_y, container_w, container_h));
        if let Some(clip) = rect_intersect(page_clip, art_rect) {
            apply_clip(painter, scale, clip, theme.shape_extra_large());
            if dots_anim > 0.001 || state.dots_hovered {
                painter.fill_rrect(
                    container_x,
                    container_y,
                    container_w,
                    container_h,
                    theme.shape_full(),
                    overlay(theme.on_surface, 0.08 * dots_anim),
                );
                if state.dots_hovered {
                    painter.stroke_rrect(
                        container_x,
                        container_y,
                        container_w,
                        container_h,
                        theme.shape_full(),
                        hairline,
                        theme.outline_variant_role,
                    );
                }
            }
            let mut cursor = center_x - row_w / 2.0;
            let dot_y = container_y + (container_h - dot_h) / 2.0;
            for (i, width) in widths.iter().enumerate() {
                let active = i == daemon.media_index;
                painter.fill_rrect(
                    cursor,
                    dot_y,
                    *width,
                    dot_h,
                    theme.shape_full(),
                    if active {
                        theme.primary
                    } else {
                        theme.on_surface_variant
                    },
                );
                if interactive {
                    layout.push_clipped_hit(
                        art_rect,
                        cursor,
                        dot_y,
                        *width,
                        dot_h,
                        ClockHit::MediaPlayer(i),
                    );
                }
                cursor += *width + spacing;
            }
            apply_clip(painter, scale, page_clip, theme.shape_extra_large());
        }
    }
}

fn draw_calendar_group(
    painter: &mut Painter<'_>,
    state: &mut ClockMenuState,
    theme: &Theme,
    scale: f32,
    now: Instant,
    ox: f32,
    layout: &mut ClockLayout,
) {
    let s = scale.max(0.01);
    let margin_x = snap(CONTENT_MARGIN_X, s);
    let margin_top = snap(CONTENT_MARGIN_TOP, s);
    let margin_bottom = snap(CONTENT_MARGIN_BOTTOM, s);
    let gx = ox + margin_x;
    let gy = CONTENT_Y + margin_top;
    let gw = page_card_width(s);
    let gh = CARD_HEIGHT - CONTENT_Y - margin_top - margin_bottom;
    let hairline = 1.0 / s;
    painter.stroke_rrect(
        gx,
        gy,
        gw,
        gh,
        theme.shape_large(),
        hairline,
        theme.outline_variant_role,
    );
    layout.calendar_rect = Some((gx, gy, gw, gh));
    let ix = gx + 10.0;
    let iy = gy + 10.0;
    let iw = gw - 20.0;
    let ih = gh - 20.0;
    let nav_y = iy;
    let nav_h = 28.0;
    let prev_x = ix;
    let next_x = ix + iw - 28.0;
    for (hit, key, bx, icon) in [
        (ClockHit::CalPrev, "cal_prev", prev_x, "chevron-left"),
        (ClockHit::CalNext, "cal_next", next_x, "chevron-right"),
    ] {
        let hovered = state.hover.as_ref() == Some(&hit);
        let hover_target = if hovered {
            overlay(theme.on_surface, 0.08)
        } else {
            Color::TRANSPARENT
        };
        let bg = state.color_anim(
            &format!("{}_hover", key),
            hover_target,
            now,
            DURATION_HOVER,
            Ease::OutCubic,
        );
        if bg.a > 0 {
            painter.fill_rrect(bx, nav_y, 28.0, 28.0, theme.shape_full(), bg);
        }
        draw_clock_ripple(
            painter,
            state,
            key,
            bx,
            nav_y,
            28.0,
            28.0,
            (bx, nav_y, 28.0, 28.0, theme.shape_full()),
            theme.on_surface,
            &hit,
            now,
        );
        painter.draw_material_icon(
            icon,
            bx + 14.0,
            nav_y + 14.0,
            16.0,
            theme.on_surface,
        );
        layout.push_hit(bx, nav_y, 28.0, 28.0, hit);
    }
    let title_x = ix + 32.0;
    let title_w = iw - 64.0;
    let title_hit = ClockHit::CalTitle;
    let title_hovered = state.hover.as_ref() == Some(&title_hit);
    let title_bg = state.color_anim(
        "cal_title_hover",
        if title_hovered {
            overlay(theme.on_surface, 0.08)
        } else {
            Color::TRANSPARENT
        },
        now,
        DURATION_HOVER,
        Ease::OutCubic,
    );
    if title_bg.a > 0 {
        painter.fill_rrect(
            title_x,
            nav_y,
            title_w,
            nav_h,
            theme.shape_full(),
            title_bg,
        );
    }
    draw_clock_ripple(
        painter,
        state,
        "cal_title",
        title_x,
        nav_y,
        title_w,
        nav_h,
        (title_x, nav_y, title_w, nav_h, theme.shape_full()),
        theme.on_surface,
        &title_hit,
        now,
    );
    let title_text = if state.numeric_month {
        format!("{:02} {:04}", state.calendar_month, state.calendar_year)
    } else {
        let month_name = month_labels()
            .get((state.calendar_month - 1).clamp(0, 11) as usize)
            .map(String::as_str)
            .unwrap_or("");
        format!("{} {}", month_name, state.calendar_year)
    };
    painter.draw_text_centered(
        &title_text,
        title_x + title_w / 2.0,
        nav_y + nav_h / 2.0,
        12.0,
        theme.primary,
    );
    layout.push_hit(title_x, nav_y, title_w, nav_h, title_hit);
    let header_y = nav_y + nav_h + 4.0;
    let header_h = 16.0;
    let grid_x = ix;
    let grid_y = header_y + header_h + 4.0;
    let grid_w = iw;
    let grid_h = (iy + ih - grid_y).max(0.0);
    let spacing = 3.0;
    let cell_w = ((grid_w - spacing * 6.0) / 7.0).max(0.0);
    let cell_h = ((grid_h - spacing * 5.0) / 6.0).max(0.0);
    let labels = weekday_labels();
    for (col, label) in labels.iter().enumerate() {
        let cx = grid_x + col as f32 * (cell_w + spacing) + cell_w / 2.0;
        let color = if col >= 5 {
            theme.tertiary
        } else {
            theme.on_surface
        };
        painter.draw_text_centered(label, cx, header_y + header_h / 2.0, 10.0, color);
    }
    if cell_w <= 0.0 || cell_h <= 0.0 {
        return;
    }
    let (today_y, today_m, today_d) = today_ymd();
    let year = state.calendar_year;
    let month = state.calendar_month.clamp(1, 12);
    let first_weekday = monday_first_weekday(year, month);
    let month_days = days_in_month(year, month);
    let (py, pm) = prev_month(year, month);
    let (ny, nm) = next_month(year, month);
    let prev_days = days_in_month(py, pm);
    for i in 0..42 {
        let col = i % 7;
        let row = i / 7;
        let offset = i - first_weekday;
        let (dy, dm, dd, in_month) = if offset < 0 {
            (py, pm, prev_days + offset + 1, false)
        } else if offset < month_days {
            (year, month, offset + 1, true)
        } else {
            (ny, nm, offset - month_days + 1, false)
        };
        let cx = grid_x + col as f32 * (cell_w + spacing) + cell_w / 2.0;
        let cy = grid_y + row as f32 * (cell_h + spacing) + cell_h / 2.0;
        let is_today = dy == today_y && dm == today_m && dd == today_d;
        if is_today {
            painter.fill_rrect(
                cx - 12.0,
                cy - 12.0,
                24.0,
                24.0,
                theme.shape_full(),
                theme.primary,
            );
        }
        let weekend = col >= 5;
        let base_color = if is_today {
            theme.on_primary
        } else if weekend {
            theme.tertiary
        } else {
            theme.on_surface_variant
        };
        let color = if is_today || in_month {
            base_color
        } else {
            fade(base_color, 0.4)
        };
        painter.draw_text_centered(&dd.to_string(), cx, cy, 11.0, color);
    }
}

#[derive(Clone, Debug)]
struct RowGeom {
    height: f32,
    leaving: Option<f32>,
    summary_lines: usize,
    body_lines: usize,
    time_h: f32,
}

#[derive(Clone, Debug)]
struct GroupGeom {
    header_h: f32,
    expanded_content_h: f32,
    group_h: f32,
    expand_h: f32,
    expand_o: f32,
    rows: Vec<RowGeom>,
}

fn measure_notifications(
    painter: &Painter<'_>,
    groups: &[NotifGroupData],
    state: &ClockMenuState,
    now: Instant,
    view_h: f32,
) -> (Vec<GroupGeom>, f32) {
    let mut geoms = Vec::with_capacity(groups.len());
    for group in groups {
        let expanded = state.expanded_groups.contains(&group.app);
        let first = group.notifs.first();
        let summary_text = first.map(|n| n.summary.as_str()).unwrap_or("");
        let body_text = first.map(|n| n.body.as_str()).unwrap_or("");
        let app_h = 14.0;
        let summary_h = if summary_text.is_empty() { 0.0 } else { 14.0 };
        let body_shown = !expanded && !body_text.is_empty();
        let mut col_h = app_h;
        if summary_h > 0.0 {
            col_h += 1.0 + summary_h;
        }
        if body_shown {
            col_h += 1.0 + 12.0;
        }
        let header_h = 34.0f32.max(col_h).max(22.0);
        let mut rows = Vec::with_capacity(group.notifs.len());
        for notif in &group.notifs {
            let summary_lines = if notif.summary.is_empty() {
                0
            } else {
                painter
                    .wrap_text_lines(&notif.summary, 11.0, 260.0)
                    .len()
                    .min(2)
            };
            let body_lines = if notif.body.is_empty() {
                0
            } else {
                painter
                    .wrap_text_lines(&notif.body, 10.0, 278.0)
                    .len()
                    .min(5)
            };
            let time_h = if notif.time.is_empty() { 0.0 } else { 12.0 };
            let mut content = 0.0;
            let mut parts = 0;
            if summary_lines > 0 {
                content += summary_lines as f32 * 14.0;
                parts += 1;
            }
            if body_lines > 0 {
                if parts > 0 {
                    content += 2.0;
                }
                content += body_lines as f32 * 13.0;
                parts += 1;
            }
            if time_h > 0.0 {
                if parts > 0 {
                    content += 2.0;
                }
                content += time_h;
            }
            let base_h = content + 16.0;
            let leaving = state
                .dismiss_anims
                .get(&notif.notif_id)
                .map(|anim| now.saturating_duration_since(anim.start).as_secs_f32());
            let height = if let Some(elapsed) = leaving {
                base_h * (1.0 - out_cubic(elapsed / 0.24))
            } else {
                base_h
            };
            rows.push(RowGeom {
                height,
                leaving,
                summary_lines,
                body_lines,
                time_h,
            });
        }
        let expanded_content_h = if rows.is_empty() {
            0.0
        } else {
            rows.iter().map(|r| r.height).sum::<f32>() + 6.0 * (rows.len() - 1) as f32
        };
        let target = if expanded { 1.0 } else { 0.0 };
        let expand_h = state.scalar_eval(&format!("expand_h:{}", group.app), now, target);
        let expand_o = state.scalar_eval(&format!("expand_o:{}", group.app), now, target);
        let group_h = header_h
            + 16.0
            + if expand_h > 0.001 {
                4.0 + expanded_content_h * expand_h
            } else {
                0.0
            };
        geoms.push(GroupGeom {
            header_h,
            expanded_content_h,
            group_h,
            expand_h,
            expand_o,
            rows,
        });
    }
    let total = if geoms.is_empty() {
        0.0
    } else {
        geoms.iter().map(|g| g.group_h).sum::<f32>() + 6.0 * (geoms.len() - 1) as f32
    };
    let max_scroll = (total - view_h).max(0.0);
    (geoms, max_scroll)
}

fn draw_notifications_group(
    painter: &mut Painter<'_>,
    state: &mut ClockMenuState,
    groups: &[NotifGroupData],
    group_icons: &[Option<Rc<Pixmap>>],
    notif_images: &mut HashMap<String, Option<Rc<Pixmap>>>,
    theme: &Theme,
    scale: f32,
    now: Instant,
    ox: f32,
    page_clip: Rect,
    layout: &mut ClockLayout,
    interactive: bool,
) {
    let s = scale.max(0.01);
    let margin_x = snap(CONTENT_MARGIN_X, s);
    let margin_top = snap(CONTENT_MARGIN_TOP, s);
    let margin_bottom = snap(CONTENT_MARGIN_BOTTOM, s);
    let gw = page_card_width(s);
    let gx = ox + CARD_WIDTH - margin_x - gw;
    let gy = CONTENT_Y + margin_top;
    let gh = CARD_HEIGHT - CONTENT_Y - margin_top - margin_bottom;
    let hairline = 1.0 / s;
    painter.stroke_rrect(
        gx,
        gy,
        gw,
        gh,
        theme.shape_large(),
        hairline,
        theme.outline_variant_role,
    );
    let ix = gx + 10.0;
    let iy = gy + 10.0;
    let iw = gw - 20.0;
    let ih = gh - 20.0;
    let card_w = iw;
    let row_w = card_w - 16.0;
    let header_h = 22.0;
    let total_notifs: usize = groups.iter().map(|g| g.notifs.len()).sum();
    let vis = state.scalar_state(
        "notif_count",
        if total_notifs > 0 { 1.0 } else { 0.0 },
        now,
        DURATION_DEFAULT_EFFECTS,
        Ease::Curve(&CURVE_DEFAULT_EFFECTS),
    );
    let slide = state.scalar_state(
        "notif_count_slide",
        if total_notifs > 0 { 1.0 } else { 0.0 },
        now,
        DURATION_FAST_SPATIAL,
        Ease::Curve(&CURVE_FAST_SPATIAL),
    );
    if total_notifs > 0 && vis > 0.001 {
        let text = total_notifs.to_string();
        let width = painter.text_width(&text, 12.0);
        let x = ix - (1.0 - slide) * (width + 4.0);
        painter.draw_text_left(
            &text,
            x,
            iy + header_h / 2.0,
            12.0,
            fade(theme.outline_role, vis),
        );
    }
    let clear_x = ix + iw - 22.0;
    let clear_y = iy;
    if total_notifs > 0 && vis > 0.001 {
        let clear_hit = ClockHit::NotifClearAll;
        let clear_hovered = state.hover.as_ref() == Some(&clear_hit);
        let clear_bg = state.color_anim(
            "notif_clear_hover",
            if clear_hovered {
                overlay(theme.on_surface, 0.08)
            } else {
                Color::TRANSPARENT
            },
            now,
            DURATION_HOVER,
            Ease::OutCubic,
        );
        if clear_bg.a > 0 {
            painter.fill_rrect(
                clear_x,
                clear_y,
                22.0,
                22.0,
                theme.shape_full(),
                fade(clear_bg, vis),
            );
        }
        draw_clock_ripple(
            painter,
            state,
            "notif_clear",
            clear_x,
            clear_y,
            22.0,
            22.0,
            (clear_x, clear_y, 22.0, 22.0, theme.shape_full()),
            fade(theme.on_surface, vis),
            &clear_hit,
            now,
        );
        painter.draw_material_icon(
            "clear_all",
            clear_x + 11.0,
            clear_y + 11.0,
            15.0,
            fade(theme.on_surface, vis),
        );
        if interactive && !state.clearing_all && vis > 0.05 {
            layout.push_hit(
                clear_x,
                clear_y,
                22.0,
                22.0,
                ClockHit::NotifClearAll,
            );
        }
    }
    let scroll_x = ix;
    let scroll_y = iy + header_h + 8.0;
    let scroll_w = iw;
    let scroll_h = (iy + ih - scroll_y).max(0.0);
    let scroll_rect = (scroll_x, scroll_y, scroll_w, scroll_h);
    layout.notif_rect = Some(scroll_rect);
    layout.notif_row_width = row_w;
    if groups.is_empty() {
        if let Some(clip) = rect_intersect(page_clip, scroll_rect) {
            apply_clip(painter, scale, clip, theme.shape_extra_large());
            let cx = scroll_x + scroll_w / 2.0;
            let cy = scroll_y + scroll_h / 2.0;
            let top = cy - 29.5;
            painter.draw_material_icon(
                "notifications-disabled",
                cx,
                top + 17.0,
                34.0,
                theme.outline_variant_role,
            );
            painter.draw_text_centered(
                "All up to date!",
                cx,
                top + 34.0 + 8.0 + 8.5,
                13.0,
                theme.outline_variant_role,
            );
            apply_clip(painter, scale, page_clip, theme.shape_extra_large());
        }
        return;
    }
    let (geoms, max_scroll) =
        measure_notifications(painter, groups, state, now, scroll_h);
    layout.notif_max_scroll = max_scroll;
    state.notif_scroll = state.notif_scroll.clamp(0.0, max_scroll);
    let clear_val = state
        .scalar_eval("clear", now, if state.clearing_all { 1.0 } else { 0.0 })
        .clamp(0.0, 1.0);
    let Some(scroll_clip) = rect_intersect(page_clip, scroll_rect) else {
        return;
    };
    apply_clip(painter, scale, scroll_clip, theme.shape_extra_large());
    let mut group_y = scroll_y - state.notif_scroll;
    for (gidx, group) in groups.iter().enumerate() {
        let Some(geom) = geoms.get(gidx) else {
            continue;
        };
        let opacity = (1.0 - clear_val).clamp(0.0, 1.0);
        let shift = clear_val * card_w;
        let card_x = ix + shift;
        if opacity <= 0.002 {
            group_y += geom.group_h + 6.0;
            continue;
        }
        if group_y + geom.group_h >= scroll_y
            && group_y < scroll_y + scroll_h
        {
            let bg = if group.urgency == 2 {
                fade(overlay(theme.error, 0.14), opacity)
            } else {
                fade(theme.surface_container_high, opacity)
            };
            painter.fill_rrect(
                card_x,
                group_y,
                card_w,
                geom.group_h,
                theme.shape_large(),
                bg,
            );
            let hx = card_x + 8.0;
            let hy = group_y + 8.0;
            let icon_cx = hx + 17.0;
            let icon_cy = hy + 17.0;
            painter.fill_rrect(
                hx,
                hy,
                34.0,
                34.0,
                theme.shape_full(),
                fade(
                    if group.urgency == 2 {
                        theme.error
                    } else {
                        theme.secondary_container
                    },
                    opacity,
                ),
            );
            if !group.image.is_empty() {
                if let Some(pix) = load_notif_image(notif_images, &group.image) {
                    painter.draw_pixmap_rect(&pix, hx, hy, 34.0, 34.0, 17.0, true);
                }
            } else if let Some(Some(pix)) = group_icons.get(gidx) {
                if opacity > 0.05 {
                    painter.draw_pixmap_centered(&pix, icon_cx, icon_cy, 20.0, 20.0);
                }
            } else {
                painter.draw_material_icon(
                    "dialog-information",
                    icon_cx,
                    icon_cy,
                    20.0,
                    fade(theme.on_secondary_container, opacity),
                );
            }
            let time_text = group
                .notifs
                .first()
                .map(|n| n.time.as_str())
                .unwrap_or("");
            let time_w = painter.text_width(time_text, 9.0);
            let count_text = group.notifs.len().to_string();
            let count_w = painter.text_width(&count_text, 10.0);
            let pill_w = count_w + 29.0;
            let pill_h = 22.0;
            let col_x = hx + 34.0 + 8.0;
            let col_w = (row_w - 34.0 - 24.0 - time_w - pill_w).max(0.0);
            let summary_text = group
                .notifs
                .first()
                .map(|n| n.summary.as_str())
                .unwrap_or("");
            let body_text = group
                .notifs
                .first()
                .map(|n| n.body.as_str())
                .unwrap_or("");
            painter.draw_text_elided(
                &group.app,
                col_x,
                hy + 7.0,
                11.0,
                fade(theme.on_surface_variant, opacity),
                col_w,
            );
            let summary_present = !summary_text.is_empty();
            if summary_present {
                painter.draw_text_elided(
                    summary_text,
                    col_x,
                    hy + 22.0,
                    11.0,
                    fade(theme.on_surface, opacity),
                    col_w,
                );
            }
            let expanded = state.expanded_groups.contains(&group.app);
            if !expanded && !body_text.is_empty() {
                let body_mid = hy + if summary_present { 36.0 } else { 22.0 };
                painter.draw_text_elided(
                    body_text,
                    col_x,
                    body_mid,
                    9.0,
                    fade(theme.outline_role, opacity),
                    col_w,
                );
            }
            let pill_x = hx + row_w - pill_w;
            let pill_y = hy;
            if !time_text.is_empty() {
                painter.draw_text_left(
                    time_text,
                    pill_x - 8.0 - time_w,
                    hy + 2.0 + 6.0,
                    9.0,
                    fade(theme.outline_role, opacity),
                );
            }
            let pill_hover = matches!(
                state.hover.as_ref(),
                Some(ClockHit::NotifGroup(app)) if app == &group.app
            );
            let pill_bg_target = if pill_hover {
                overlay(theme.on_surface, 0.08)
            } else {
                theme.surface_container_highest
            };
            let pill_bg = state.color_anim(
                &format!("pill:{}", group.app),
                pill_bg_target,
                now,
                DURATION_SLOW_EFFECTS,
                Ease::Curve(&CURVE_SLOW_EFFECTS),
            );
            painter.fill_rrect(
                pill_x,
                pill_y,
                pill_w,
                pill_h,
                theme.shape_full(),
                fade(pill_bg, opacity),
            );
            painter.draw_text_left(
                &count_text,
                pill_x + 7.0,
                pill_y + 11.0,
                10.0,
                fade(theme.on_surface_variant, opacity),
            );
            painter.draw_material_icon(
                if expanded {
                    "expand_less"
                } else {
                    "expand_more"
                },
                pill_x + 7.0 + count_w + 1.0 + 7.0,
                pill_y + 11.0,
                14.0,
                fade(theme.on_surface_variant, opacity),
            );
            if interactive
                && !state.clearing_all
                && opacity > 0.05
                && let Some(clip) = rect_intersect(scroll_clip, (pill_x, pill_y, pill_w, pill_h))
            {
                layout.push_hit(
                    clip.0,
                    clip.1,
                    clip.2,
                    clip.3,
                    ClockHit::NotifGroup(group.app.clone()),
                );
            }
            let expanded_h = geom.expanded_content_h * geom.expand_h;
            if expanded_h > 0.01 && geom.expand_o > 0.001 {
                let exp_x = card_x + 8.0;
                let exp_y = hy + geom.header_h + 4.0;
                let exp_w = row_w;
                let exp_rect = (exp_x, exp_y, exp_w, expanded_h);
                if let Some(outer_clip) = rect_intersect(scroll_clip, exp_rect) {
                    let mut row_y = exp_y;
                    for (ridx, notif) in group.notifs.iter().enumerate() {
                        let Some(row_geom) = geom.rows.get(ridx) else {
                            continue;
                        };
                        let row_h = row_geom.height;
                        if row_h > 0.05 {
                            let mut alpha = opacity * geom.expand_o;
                            let mut scale_fac = 1.0f32;
                            if let Some(elapsed) = row_geom.leaving {
                                let p = (elapsed / 0.16).clamp(0.0, 1.0);
                                let eased = out_cubic(p);
                                alpha *= 1.0 - eased;
                                scale_fac = 1.0 - 0.08 * eased;
                            }
                            if let Some(drag) = state
                                .drag
                                .as_ref()
                                .filter(|d| d.id == notif.notif_id && d.moved)
                            {
                                let drag_fade =
                                    1.0 - (drag.shift.abs() / drag.row_width.max(1.0)).min(0.8);
                                alpha *= drag_fade;
                            }
                            if alpha > 0.002 {
                                let row_shift = if let Some(anim) =
                                    state.dismiss_anims.get(&notif.notif_id)
                                {
                                    let elapsed = row_geom
                                        .leaving
                                        .unwrap_or_else(|| {
                                            now.saturating_duration_since(anim.start).as_secs_f32()
                                        });
                                    let target = if anim.dir >= 0 {
                                        row_w + 24.0
                                    } else {
                                        -(row_w + 24.0)
                                    };
                                    let p = (elapsed / 0.22).clamp(0.0, 1.0);
                                    anim.from_shift + (target - anim.from_shift) * out_cubic(p)
                                } else if let Some(drag) = state
                                    .drag
                                    .as_ref()
                                    .filter(|d| d.id == notif.notif_id)
                                {
                                    if drag.moved {
                                        drag.shift
                                    } else {
                                        0.0
                                    }
                                } else {
                                    state.scalar_eval(
                                        &format!("shift:{}", notif.notif_id),
                                        now,
                                        0.0,
                                    )
                                };
                                let row_x = exp_x + row_shift;
                                let scaled_w = row_w * scale_fac;
                                let scaled_h = row_h * scale_fac;
                                let sx = row_x + (row_w - scaled_w) / 2.0;
                                let sy = row_y + (row_h - scaled_h) / 2.0;
                                let visual = (sx, sy, scaled_w, scaled_h);
                                if let Some(clip) = rect_intersect(outer_clip, visual) {
                                    apply_clip(painter, scale, clip, theme.shape_extra_large());
                                    painter.fill_rrect(
                                        sx,
                                        sy,
                                        scaled_w,
                                        scaled_h,
                                        theme.shape_medium(),
                                        fade(theme.surface_container_highest, alpha),
                                    );
                                    let r_inner_x = row_x + 8.0;
                                    let r_inner_y = row_y + 8.0;
                                    let summary_color = fade(theme.on_surface, alpha);
                                    let body_color = fade(theme.outline_role, alpha);
                                    let mut cursor = r_inner_y;
                                    if row_geom.summary_lines > 0 {
                                        painter.draw_text_wrapped(
                                            &notif.summary,
                                            r_inner_x,
                                            cursor,
                                            260.0,
                                            14.0,
                                            11.0,
                                            summary_color,
                                            2,
                                        );
                                        cursor += row_geom.summary_lines as f32 * 14.0;
                                    }
                                    if row_geom.body_lines > 0 {
                                        if row_geom.summary_lines > 0 {
                                            cursor += 2.0;
                                        }
                                        painter.draw_text_wrapped(
                                            &notif.body,
                                            r_inner_x,
                                            cursor,
                                            278.0,
                                            13.0,
                                            10.0,
                                            body_color,
                                            5,
                                        );
                                        cursor += row_geom.body_lines as f32 * 13.0;
                                    }
                                    if row_geom.time_h > 0.0 {
                                        if row_geom.summary_lines > 0 || row_geom.body_lines > 0 {
                                            cursor += 2.0;
                                        }
                                        painter.draw_text_left(
                                            &notif.time,
                                            r_inner_x,
                                            cursor + 6.0,
                                            9.0,
                                            body_color,
                                        );
                                    }
                                    let close_x = row_x + row_w - 6.0 - 16.0;
                                    let close_y = row_y + 6.0;
                                    if state.hover
                                        == Some(ClockHit::NotifDismiss(notif.notif_id))
                                    {
                                        painter.fill_rrect(
                                            close_x,
                                            close_y,
                                            16.0,
                                            16.0,
                                            theme.shape_full(),
                                            fade(overlay(theme.on_surface, 0.12), alpha),
                                        );
                                    }
                                    painter.draw_material_icon(
                                        "close",
                                        close_x + 8.0,
                                        close_y + 8.0,
                                        12.0,
                                        fade(theme.on_surface_variant, alpha),
                                    );
                                    apply_clip(painter, scale, scroll_clip, theme.shape_extra_large());
                                }
                                if interactive
                                    && !state.clearing_all
                                    && row_geom.leaving.is_none()
                                    && geom.expand_o > 0.5
                                {
                                    layout.push_clipped_hit(
                                        outer_clip,
                                        row_x,
                                        row_y,
                                        row_w,
                                        row_h,
                                        ClockHit::NotifRow(notif.notif_id),
                                    );
                                    let close_x = row_x + row_w - 6.0 - 16.0;
                                    let close_y = row_y + 6.0;
                                    layout.push_clipped_hit(
                                        outer_clip,
                                        close_x,
                                        close_y,
                                        16.0,
                                        16.0,
                                        ClockHit::NotifDismiss(notif.notif_id),
                                    );
                                }
                            }
                        }
                        row_y += row_h + 6.0;
                    }
                    apply_clip(painter, scale, scroll_clip, theme.shape_extra_large());
                }
            }
        }
        group_y += geom.group_h + 6.0;
    }
    apply_clip(painter, scale, page_clip, theme.shape_extra_large());
}

fn draw_calendar_page(
    painter: &mut Painter<'_>,
    daemon: &DaemonState,
    state: &mut ClockMenuState,
    groups: &[NotifGroupData],
    group_icons: &[Option<Rc<Pixmap>>],
    notif_images: &mut HashMap<String, Option<Rc<Pixmap>>>,
    theme: &Theme,
    scale: f32,
    now: Instant,
    ox: f32,
    page_clip: Rect,
    layout: &mut ClockLayout,
    interactive: bool,
) {
    let _ = daemon;
    draw_calendar_group(painter, state, theme, scale, now, ox, layout);
    draw_notifications_group(
        painter,
        state,
        groups,
        group_icons,
        notif_images,
        theme,
        scale,
        now,
        ox,
        page_clip,
        layout,
        interactive,
    );
}

pub fn draw_clock_menu(
    daemon: &DaemonState,
    hub: &mut ClockHub,
    fonts: &Fonts,
    icons: &mut IconCache,
    width: f32,
    height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> (Pixmap, ClockLayout) {
    let theme = &daemon.theme;
    let page_pos = hub.state.page_position(now);
    let need_notifs = page_pos < 1.0;
    let groups = if need_notifs {
        build_notif_groups(daemon)
    } else {
        Vec::new()
    };
    let icon_px = (20.0 * scale.max(0.01)).round().max(1.0) as u32;
    let group_icons: Vec<Option<Rc<Pixmap>>> = if need_notifs {
        groups
            .iter()
            .map(|group| group_icon_pixmap(icons, group, icon_px))
            .collect()
    } else {
        Vec::new()
    };
    let s = scale.max(0.01);
    let pw = (width * s).round().max(1.0) as u32;
    let ph = (height * s).round().max(1.0) as u32;
    let mut main = match reuse {
        Some(pix) if pix.width() == pw && pix.height() == ph => pix,
        _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    main.fill(tiny_skia::Color::TRANSPARENT);
    let mut layout = ClockLayout::default();
    let art_pixmap = hub.art_pixmap.clone();
    let levels = &hub.vis_levels;
    let wave_history = &hub.vis_wave_history;
    let state = &mut hub.state;
    let notif_images = &mut hub.notif_images;
    let mut painter = Painter::new(main, scale, fonts, icons);
    let radius = theme.shape_extra_large();
    let surface = Color {
        a: (theme.surface_container_low.a as f32 * theme.surface_alpha()).round() as u8,
        ..theme.surface_container_low
    };
    painter.fill_rrect(0.0, 0.0, width, height, radius, surface);
    painter.stroke_rrect(
        0.0,
        0.0,
        width,
        height,
        radius,
        1.0 / s,
        theme.primary,
    );
    apply_clip(
        &mut painter,
        s,
        (0.0, 0.0, CARD_WIDTH, CARD_HEIGHT),
        radius,
    );
    draw_top_tabs(&mut painter, state, theme, s, now, &mut layout);
    draw_top_buttons(&mut painter, state, daemon, theme, s, now, &mut layout);
    let swipe_clip = (0.0, CONTENT_Y, width, (height - CONTENT_Y).max(0.0));
    let active_tab = state.tab;
    for pass in 0..2 {
        for idx in 0..TAB_LABELS.len() {
            let is_active = idx == active_tab;
            if is_active != (pass == 1) {
                continue;
            }
            let ox = (idx as f32 - page_pos) * CARD_WIDTH;
            let page_rect = (ox, CONTENT_Y, CARD_WIDTH, CARD_HEIGHT - CONTENT_Y);
            let Some(clip) = rect_intersect(swipe_clip, page_rect) else {
                continue;
            };
            let mut discard = ClockLayout::default();
            let target = if is_active { &mut layout } else { &mut discard };
            let before = target.hits.len();
            match idx {
                0 => {
                    apply_clip(&mut painter, s, clip, theme.shape_extra_large());
                    draw_calendar_page(
                        &mut painter,
                        daemon,
                        state,
                        &groups,
                        &group_icons,
                        notif_images,
                        theme,
                        s,
                        now,
                        ox,
                        clip,
                        target,
                        is_active,
                    );
                }
                1 => {
                    apply_clip(&mut painter, s, clip, theme.shape_extra_large());
                    draw_system_page(&mut painter, state, theme, s, ox, target);
                }
                _ => {
                    apply_clip(&mut painter, s, clip, theme.shape_extra_large());
                    draw_media_page(
                        &mut painter,
                        daemon,
                        state,
                        theme,
                        s,
                        now,
                        ox,
                        clip,
                        art_pixmap.as_ref(),
                        levels,
                        wave_history,
                        target,
                        is_active,
                    );
                }
            }
            painter.clear_clip();
            if is_active {
                target.clip_hits_from(before, clip);
            }
        }
    }
    painter.clear_clip();
    let pix = painter.into_pixmap();
    (pix, layout)
}

fn toggle_command(hit: &ClockHit, value: bool) -> Option<Value> {
    match hit {
        ClockHit::Dnd => Some(json!({"op": "notif.dnd", "value": value})),
        ClockHit::StayAwake => Some(json!({"op": "idle.setStayAwake", "value": value})),
        _ => None,
    }
}

fn flip_toggle(daemon: &mut DaemonState, hit: &ClockHit) -> Option<bool> {
    match hit {
        ClockHit::Dnd => {
            daemon.notif_dnd = !daemon.notif_dnd;
            Some(daemon.notif_dnd)
        }
        ClockHit::StayAwake => {
            daemon.idle_stay_awake = !daemon.idle_stay_awake;
            Some(daemon.idle_stay_awake)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_and_notifications_use_system_card_gap() {
        for scale in [1.0f32, 1.25, 1.5] {
            let s = scale.max(0.01);
            let margin_x = snap(CONTENT_MARGIN_X, s);
            let gap = snap(8.0, s);
            let card_w = page_card_width(s);
            let left_end = margin_x + card_w;
            let right_start = CARD_WIDTH - margin_x - card_w;
            assert!((right_start - left_end - gap).abs() < 0.001);
        }
    }

    #[test]
    fn top_tabs_match_top_button_height() {
        for scale in [1.0, 1.25, 1.5] {
            let (y, height) = top_row(scale);
            assert_eq!(y, snap(12.0, scale));
            assert_eq!(height, snap(34.0, scale));

            let (bg_x, bg_y, bg_w, bg_h) = top_tab_background(20.0, y, height);
            assert_eq!((bg_x, bg_y, bg_w, bg_h), (22.0, y, 76.0, height));
        }
    }

    #[test]
    fn toggles_update_local_state_immediately() {
        let mut daemon = DaemonState::default();
        assert_eq!(flip_toggle(&mut daemon, &ClockHit::Dnd), Some(true));
        assert!(daemon.notif_dnd);
        assert_eq!(flip_toggle(&mut daemon, &ClockHit::StayAwake), Some(true));
        assert!(daemon.idle_stay_awake);
        assert_eq!(flip_toggle(&mut daemon, &ClockHit::Dnd), Some(false));
        assert!(!daemon.notif_dnd);
        assert_eq!(flip_toggle(&mut daemon, &ClockHit::Settings), None);
    }

    #[test]
    fn clock_hit_keys_map_buttons() {
        assert_eq!(clock_hit_key(&ClockHit::Dnd).as_deref(), Some("dnd"));
        assert_eq!(
            clock_hit_key(&ClockHit::StayAwake).as_deref(),
            Some("stay_awake")
        );
        assert_eq!(
            clock_hit_key(&ClockHit::Settings).as_deref(),
            Some("settings")
        );
        assert_eq!(clock_hit_key(&ClockHit::Tab(2)).as_deref(), Some("tab:2"));
        assert_eq!(
            clock_hit_key(&ClockHit::CalPrev).as_deref(),
            Some("cal_prev")
        );
        assert_eq!(
            clock_hit_key(&ClockHit::CalNext).as_deref(),
            Some("cal_next")
        );
        assert_eq!(
            clock_hit_key(&ClockHit::CalTitle).as_deref(),
            Some("cal_title")
        );
        assert_eq!(
            clock_hit_key(&ClockHit::NotifClearAll).as_deref(),
            Some("notif_clear")
        );
        assert_eq!(
            clock_hit_key(&ClockHit::MediaPrev).as_deref(),
            Some("media_prev")
        );
        assert_eq!(
            clock_hit_key(&ClockHit::MediaPlay).as_deref(),
            Some("media_play")
        );
        assert_eq!(
            clock_hit_key(&ClockHit::MediaNext).as_deref(),
            Some("media_next")
        );
        assert_eq!(clock_hit_key(&ClockHit::NotifRow(1)), None);
        assert_eq!(clock_hit_key(&ClockHit::MediaProgress), None);
    }

    #[test]
    fn ripple_expands_then_fades_after_release() {
        let start = Instant::now();
        let mut state = ClockMenuState::default();
        state.start_ripple("dnd", 17.0, 17.0, start);
        assert!(state.animating(start));
        let (px, py, radius0, alpha0) = state.ripple("dnd", 34.0, 34.0, start, true).unwrap();
        assert_eq!((px, py), (17.0, 17.0));
        assert_eq!(alpha0, 0.1);
        assert!(radius0 < 1.0);
        let expanded_at = start + DURATION_RIPPLE;
        let (_, _, radius1, alpha1) = state
            .ripple("dnd", 34.0, 34.0, expanded_at, true)
            .unwrap();
        assert!(radius1 > 20.0);
        assert!((alpha1 - 0.1).abs() < 0.001);
        let fade_start = expanded_at + Duration::from_millis(10);
        assert!(state.ripple("dnd", 34.0, 34.0, fade_start, false).is_some());
        let faded = fade_start + DURATION_SLOW_EFFECTS;
        assert!(state.ripple("dnd", 34.0, 34.0, faded, false).is_none());
        assert!(!state.animating(faded + Duration::from_millis(1)));
    }

    #[test]
    fn stale_ripple_expires_without_replay() {
        let start = Instant::now();
        let mut state = ClockMenuState::default();
        state.start_ripple("media_prev", 22.0, 18.0, start);
        let mid = start + DURATION_RIPPLE + Duration::from_millis(100);
        let (_, _, _, alpha) = state.ripple("media_prev", 44.0, 36.0, mid, false).unwrap();
        assert!(alpha > 0.0 && alpha < 0.1);
        assert!(state.animating(mid));
        let done = start + DURATION_RIPPLE + DURATION_SLOW_EFFECTS;
        assert!(state.ripple("media_prev", 44.0, 36.0, done, false).is_none());
        assert!(state.ripples.is_empty());
        assert!(!state.animating(done));
    }

    #[test]
    fn toggle_clicks_flip_state_and_emit_matching_commands() {
        let now = Instant::now();
        let mut hub = ClockHub::new();
        let mut daemon = DaemonState::default();
        let mut layout = ClockLayout::default();
        layout.push_hit(0.0, 0.0, 34.0, 34.0, ClockHit::Dnd);
        hub.handle_pointer_press(&daemon, 10.0, 10.0, true, 272, &layout, now);
        assert_eq!(hub.state.pressed, Some(ClockHit::Dnd));
        let outcome = hub.handle_pointer_release(&mut daemon, 10.0, 10.0, true, &layout, now);
        assert!(daemon.notif_dnd);
        assert!(outcome.redraw);
        assert_eq!(
            toggle_command(&ClockHit::Dnd, daemon.notif_dnd),
            Some(json!({"op": "notif.dnd", "value": true}))
        );
        hub.handle_pointer_press(&daemon, 10.0, 10.0, true, 272, &layout, now);
        let outcome = hub.handle_pointer_release(&mut daemon, 10.0, 10.0, true, &layout, now);
        assert!(!daemon.notif_dnd);
        assert!(outcome.redraw);
        assert_eq!(
            toggle_command(&ClockHit::Dnd, daemon.notif_dnd),
            Some(json!({"op": "notif.dnd", "value": false}))
        );

        let mut layout = ClockLayout::default();
        layout.push_hit(0.0, 0.0, 34.0, 34.0, ClockHit::StayAwake);
        hub.handle_pointer_press(&daemon, 10.0, 10.0, true, 272, &layout, now);
        let outcome = hub.handle_pointer_release(&mut daemon, 10.0, 10.0, true, &layout, now);
        assert!(daemon.idle_stay_awake);
        assert!(outcome.redraw);
        assert_eq!(
            toggle_command(&ClockHit::StayAwake, daemon.idle_stay_awake),
            Some(json!({"op": "idle.setStayAwake", "value": true}))
        );
    }
}
