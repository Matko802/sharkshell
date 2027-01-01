use serde_json::{json, Value};

use crate::bar::model::{AudioState, BatteryState, DaemonState};

pub const TOP_CONTROLS_HEIGHT: f32 = 30.0;
pub const TOP_ROW_SPACING: f32 = 8.0;
pub const TOP_ICON_SIZE: f32 = 18.0;
pub const TOP_BATTERY_PX: f32 = 12.0;
pub const TOP_BATTERY_GAP: f32 = 4.0;
pub const QUICK_PADDING_X: f32 = 14.0;
pub const QUICK_TOP_MARGIN: f32 = 4.0;
pub const LANGUAGE_HEIGHT: f32 = 18.0;
pub const LOCK_CARD_MAX_HEIGHT: f32 = 500.0;
pub const CARD_RIGHT_MARGIN: f32 = 8.0;
pub const CARD_TOP_MARGIN: f32 = 6.0;
pub const CARD_CLOSED_GAP: f32 = 8.0;
pub const CARD_WIDTH: f32 = 340.0;
pub const CONTENT_WIDTH: f32 = 280.0;
pub const AVATAR_SIZE: f32 = 96.0;
pub const PASSWORD_WIDTH: f32 = 260.0;
pub const PASSWORD_PADDING_Y: f32 = 20.0;
pub const PASSWORD_TEXT_PADDING_X: f32 = 10.0;
pub const PASSWORD_TOGGLE_SIZE: f32 = 28.0;
pub const PASSWORD_TOGGLE_INSET: f32 = 4.0;
pub const PASSWORD_TOGGLE_GAP: f32 = 4.0;
pub const CONTENT_SPACING: f32 = 8.0;
pub const CARD_PADDING_V: f32 = 48.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.w > 0.0 && self.h > 0.0 && x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutMetrics {
    pub avatar_h: f32,
    pub username_h: f32,
    pub clock_h: f32,
    pub password_h: f32,
    pub failure_h: f32,
    pub height_progress: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockHit {
    TopControls,
    Language,
    Quick,
    Password,
    PasswordToggle,
    Card,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LockLayout {
    pub card: Rect,
    pub top_section: Rect,
    pub clock: Rect,
    pub bottom_section: Rect,
    pub password: Rect,
    pub password_full: Rect,
    pub password_toggle: Rect,
    pub failure: Rect,
    pub top_controls: Rect,
    pub language: Rect,
    pub quick: Rect,
    pub content_x: f32,
}

impl LockLayout {
    pub fn compute(output_width: f32, output_height: f32, metrics: &LayoutMetrics) -> Self {
        let top_full = if metrics.avatar_h > 0.0 && metrics.username_h > 0.0 {
            metrics.avatar_h + CONTENT_SPACING + metrics.username_h
        } else {
            metrics.avatar_h + metrics.username_h
        };
        let bottom_full = if metrics.password_h > 0.0 && metrics.failure_h > 0.0 {
            metrics.password_h + CONTENT_SPACING + metrics.failure_h
        } else {
            metrics.password_h + metrics.failure_h
        };
        let progress = metrics.height_progress.clamp(0.0, 1.0);
        let top_h = top_full * progress;
        let bottom_h = bottom_full * progress;
        let content_h = top_h + CONTENT_SPACING + metrics.clock_h + CONTENT_SPACING + bottom_h;
        let card_h = content_h + CARD_PADDING_V;
        let center_y = output_height / 2.0;
        let card = Rect::new(
            (output_width - CARD_WIDTH) / 2.0,
            center_y - card_h / 2.0,
            CARD_WIDTH,
            card_h,
        );
        let content_x = (output_width - CONTENT_WIDTH) / 2.0;
        let content_top = center_y - content_h / 2.0;
        let top_section = Rect::new(content_x, content_top, CONTENT_WIDTH, top_h);
        let clock_y = content_top + top_h + CONTENT_SPACING;
        let clock = Rect::new(content_x, clock_y, CONTENT_WIDTH, metrics.clock_h);
        let bottom_y = clock_y + metrics.clock_h + CONTENT_SPACING;
        let bottom_section = Rect::new(content_x, bottom_y, CONTENT_WIDTH, bottom_h);
        let password_x = (output_width - PASSWORD_WIDTH) / 2.0;
        let password_full = Rect::new(password_x, bottom_y, PASSWORD_WIDTH, metrics.password_h);
        let password_visible_h = metrics.password_h.min(bottom_h).max(0.0);
        let password = Rect::new(password_x, bottom_y, PASSWORD_WIDTH, password_visible_h);
        let toggle_size = PASSWORD_TOGGLE_SIZE.min(metrics.password_h).max(0.0);
        let password_toggle = Rect::new(
            password_full.right() - PASSWORD_TOGGLE_INSET - toggle_size,
            bottom_y + (metrics.password_h - toggle_size) / 2.0,
            toggle_size,
            toggle_size,
        );
        let failure_y = bottom_y + metrics.password_h + CONTENT_SPACING;
        let failure_visible_h = if metrics.failure_h > 0.0 {
            (bottom_h - metrics.password_h - CONTENT_SPACING).clamp(0.0, metrics.failure_h)
        } else {
            0.0
        };
        let failure = Rect::new(content_x, failure_y, CONTENT_WIDTH, failure_visible_h);
        let top_controls = Rect::new(0.0, 0.0, output_width, TOP_CONTROLS_HEIGHT);
        Self {
            card,
            top_section,
            clock,
            bottom_section,
            password,
            password_full,
            password_toggle,
            failure,
            top_controls,
            language: Rect::default(),
            quick: Rect::default(),
            content_x,
        }
    }

    pub fn with_top_controls(mut self, language_w: f32, battery_text_w: Option<f32>) -> Self {
        let quick_row_w = top_quick_row_width(battery_text_w);
        let quick_w = quick_row_w + QUICK_PADDING_X;
        let total_w = language_w + TOP_ROW_SPACING + quick_w;
        let start = self.top_controls.right() - total_w;
        self.language = Rect::new(
            start,
            (TOP_CONTROLS_HEIGHT - LANGUAGE_HEIGHT) / 2.0,
            language_w,
            LANGUAGE_HEIGHT,
        );
        self.quick = Rect::new(
            start + language_w + TOP_ROW_SPACING,
            QUICK_TOP_MARGIN,
            quick_w,
            TOP_CONTROLS_HEIGHT - 2.0 * QUICK_TOP_MARGIN,
        );
        self
    }

    #[cfg(test)]
    pub fn hit_password(&self, x: f32, y: f32) -> bool {
        self.password.contains(x, y)
    }

    #[cfg(test)]
    pub fn hit_card(&self, x: f32, y: f32) -> bool {
        self.card.contains(x, y)
    }

    pub fn hit_at(&self, x: f32, y: f32) -> Option<LockHit> {
        if self.language.contains(x, y) {
            return Some(LockHit::Language);
        }
        if self.quick.contains(x, y) {
            return Some(LockHit::Quick);
        }
        if self.password_toggle.contains(x, y) {
            return Some(LockHit::PasswordToggle);
        }
        if self.password.contains(x, y) {
            return Some(LockHit::Password);
        }
        if self.card.contains(x, y) {
            return Some(LockHit::Card);
        }
        if self.top_controls.contains(x, y) {
            return Some(LockHit::TopControls);
        }
        None
    }
}

pub fn top_quick_row_width(battery_text_w: Option<f32>) -> f32 {
    let base = TOP_ICON_SIZE + TOP_ROW_SPACING + TOP_ICON_SIZE;
    match battery_text_w {
        Some(width) => {
            base + TOP_ROW_SPACING + TOP_ICON_SIZE + TOP_BATTERY_GAP + width.max(0.0)
        }
        None => base,
    }
}

pub fn quick_audio_icon(audio: &AudioState) -> &'static str {
    audio.icon()
}

pub fn quick_network_icon(state: &DaemonState) -> &'static str {
    if state.network_online() {
        state.network_icon()
    } else {
        "wifi-off"
    }
}

pub fn quick_battery_icon(battery: &BatteryState) -> Option<String> {
    battery.icon()
}

pub fn quick_battery_text(battery: &BatteryState) -> Option<String> {
    battery
        .present
        .then(|| format!("{}%", battery.percent.clamp(0, 100)))
}

pub fn quick_wheel_volume(vol: i32, up: bool) -> i32 {
    let base = if vol < 0 { 50 } else { vol };
    (base + if up { 5 } else { -5 }).clamp(0, 100)
}

pub fn quick_wheel_message(audio: &AudioState, up: bool) -> Value {
    json!({
        "op": "audio.setVol",
        "value": quick_wheel_volume(audio.vol, up),
    })
}

pub fn snap_value(value: f32, dpr: f32) -> f32 {
    let d = if dpr > 0.0 { dpr } else { 1.0 };
    (value * d).round() / d
}

pub fn control_card_rect(
    output_width: f32,
    dpr: f32,
    card_width: f32,
    card_height: f32,
    offset: f32,
) -> Rect {
    let x = (output_width - snap_value(CARD_RIGHT_MARGIN, dpr) - card_width).max(0.0);
    let rest_y = snap_value(CARD_TOP_MARGIN, dpr);
    let y = TOP_CONTROLS_HEIGHT
        + rest_y
        - (card_height + rest_y + CARD_CLOSED_GAP) * offset;
    Rect::new(x, y, card_width, card_height)
}

pub fn control_card_local(card: Rect, x: f32, y: f32) -> Option<(f32, f32)> {
    if y < TOP_CONTROLS_HEIGHT {
        return None;
    }
    if !card.contains(x, y) {
        return None;
    }
    Some((x - card.x, y - card.y))
}

pub fn menu_backdrop_click(menu_open: bool, card: Rect, quick: Rect, x: f32, y: f32) -> bool {
    if !menu_open {
        return false;
    }
    if quick.contains(x, y) {
        return false;
    }
    !card.contains(x, y)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeAction {
    Pass,
    Consume,
    Wake,
    Release,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WakeGuard {
    key_down: bool,
    key_used: bool,
    pointer_down: bool,
    pointer_used: bool,
}

impl WakeGuard {
    fn sync(&mut self, active: bool) {
        if !active {
            self.key_used = false;
            self.pointer_used = false;
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn used(&self) -> bool {
        self.key_used || self.pointer_used
    }

    pub fn key_press(&mut self, active: bool) -> WakeAction {
        self.sync(active);
        if self.key_down {
            return WakeAction::Consume;
        }
        if active && !self.key_used {
            self.key_down = true;
            self.key_used = true;
            WakeAction::Wake
        } else {
            WakeAction::Pass
        }
    }

    pub fn key_release(&mut self, active: bool) -> WakeAction {
        self.sync(active);
        if self.key_down {
            self.key_down = false;
            WakeAction::Release
        } else {
            WakeAction::Pass
        }
    }

    pub fn pointer_press(&mut self, active: bool) -> WakeAction {
        self.sync(active);
        if self.pointer_down {
            return WakeAction::Consume;
        }
        if active && !self.pointer_used {
            self.pointer_down = true;
            self.pointer_used = true;
            WakeAction::Wake
        } else {
            WakeAction::Pass
        }
    }

    pub fn pointer_release(&mut self, active: bool) -> WakeAction {
        self.sync(active);
        if self.pointer_down {
            self.pointer_down = false;
            WakeAction::Release
        } else {
            WakeAction::Pass
        }
    }

    pub fn wheel(&mut self, active: bool) -> WakeAction {
        self.sync(active);
        if active {
            WakeAction::Wake
        } else {
            WakeAction::Pass
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EscapeResolution {
    pub consumed: bool,
    pub close_power: bool,
    pub close_menu: bool,
}

pub fn resolve_escape(menu_open: bool, power_open: bool) -> EscapeResolution {
    if !menu_open && !power_open {
        return EscapeResolution::default();
    }
    EscapeResolution {
        consumed: true,
        close_power: power_open,
        close_menu: menu_open,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown_metrics() -> LayoutMetrics {
        LayoutMetrics {
            avatar_h: 96.0,
            username_h: 16.0,
            clock_h: 112.0,
            password_h: 36.0,
            failure_h: 0.0,
            height_progress: 1.0,
        }
    }

    #[test]
    fn layout_centers_card_and_password_field() {
        let metrics = shown_metrics();
        let layout = LockLayout::compute(1920.0, 1080.0, &metrics);
        assert_eq!(layout.card.w, 340.0);
        assert_eq!(layout.card.x, 790.0);
        let content_h = 96.0 + 8.0 + 16.0 + 8.0 + 112.0 + 8.0 + 36.0;
        assert_eq!(layout.card.h, content_h + 48.0);
        assert_eq!(layout.card.y, 540.0 - (content_h + 48.0) / 2.0);
        assert_eq!(layout.password_full.w, 260.0);
        assert_eq!(layout.password_full.h, 36.0);
        assert_eq!(layout.password_full.x, 830.0);
        assert_eq!(layout.password_full.y, layout.bottom_section.y);
        assert_eq!(layout.clock.y, layout.top_section.bottom() + 8.0);
        assert_eq!(layout.bottom_section.y, layout.clock.bottom() + 8.0);
        assert!(layout.hit_password(900.0, layout.password_full.y + 10.0));
        assert!(layout.hit_card(900.0, layout.card.y + 5.0));
        assert_eq!(
            layout.hit_at(900.0, layout.password_full.y + 10.0),
            Some(LockHit::Password)
        );
        assert_eq!(layout.hit_at(800.0, 0.0), Some(LockHit::TopControls));
        assert_eq!(layout.hit_at(10.0, 500.0), None);
        assert_eq!(layout.top_controls.h, 30.0);
        assert_eq!(layout.password_toggle.w, PASSWORD_TOGGLE_SIZE);
        assert_eq!(layout.password_toggle.h, PASSWORD_TOGGLE_SIZE);
        assert_eq!(
            layout.password_toggle.right(),
            layout.password_full.right() - PASSWORD_TOGGLE_INSET
        );
        assert_eq!(
            layout.hit_at(
                layout.password_toggle.x + 1.0,
                layout.password_toggle.y + 1.0
            ),
            Some(LockHit::PasswordToggle)
        );
        assert_eq!(
            layout.hit_at(layout.password_toggle.x - 1.0, layout.password_toggle.y + 1.0),
            Some(LockHit::Password)
        );
    }

    #[test]
    fn layout_includes_failure_and_collapses_sections() {
        let mut metrics = shown_metrics();
        metrics.failure_h = 14.0;
        let expanded = LockLayout::compute(1280.0, 720.0, &metrics);
        assert_eq!(expanded.bottom_section.h, 36.0 + 8.0 + 14.0);
        assert_eq!(expanded.failure.y, expanded.password_full.bottom() + 8.0);
        assert_eq!(expanded.failure.h, 14.0);
        metrics.height_progress = 0.0;
        let collapsed = LockLayout::compute(1280.0, 720.0, &metrics);
        assert_eq!(collapsed.top_section.h, 0.0);
        assert_eq!(collapsed.bottom_section.h, 0.0);
        assert_eq!(collapsed.password.h, 0.0);
        assert_eq!(collapsed.failure.h, 0.0);
        assert!(!collapsed.hit_password(
            collapsed.password_full.x + 10.0,
            collapsed.password_full.y + 10.0
        ));
        metrics.height_progress = 0.5;
        let half = LockLayout::compute(1280.0, 720.0, &metrics);
        assert!((half.top_section.h - 60.0).abs() < 0.001);
        assert!((half.bottom_section.h - 29.0).abs() < 0.001);
        assert!((half.password.h - 29.0).abs() < 0.001);
    }

    #[test]
    fn wake_guard_consumes_first_key_pair() {
        let mut guard = WakeGuard::default();
        assert_eq!(guard.key_press(true), WakeAction::Wake);
        assert_eq!(guard.key_press(true), WakeAction::Consume);
        assert_eq!(guard.key_release(true), WakeAction::Release);
        assert_eq!(guard.key_release(true), WakeAction::Pass);
        assert_eq!(guard.key_press(true), WakeAction::Pass);
        assert_eq!(guard.key_release(true), WakeAction::Pass);
        guard.reset();
        assert_eq!(guard.key_press(false), WakeAction::Pass);
        assert_eq!(guard.key_release(false), WakeAction::Pass);
        assert_eq!(guard.key_press(true), WakeAction::Wake);
        assert_eq!(guard.key_release(true), WakeAction::Release);
        assert_eq!(guard.key_press(false), WakeAction::Pass);
        guard.reset();
        assert_eq!(guard.key_press(true), WakeAction::Wake);
    }

    #[test]
    fn wake_guard_consumes_first_pointer_pair_and_wheel() {
        let mut guard = WakeGuard::default();
        assert_eq!(guard.pointer_press(true), WakeAction::Wake);
        assert_eq!(guard.pointer_press(true), WakeAction::Consume);
        assert_eq!(guard.pointer_release(true), WakeAction::Release);
        assert_eq!(guard.pointer_release(true), WakeAction::Pass);
        assert_eq!(guard.pointer_press(true), WakeAction::Pass);
        assert_eq!(guard.pointer_release(true), WakeAction::Pass);
        assert_eq!(guard.wheel(true), WakeAction::Wake);
        assert_eq!(guard.wheel(true), WakeAction::Wake);
        assert_eq!(guard.wheel(false), WakeAction::Pass);
        guard.reset();
        assert_eq!(guard.pointer_press(false), WakeAction::Pass);
        assert_eq!(guard.pointer_release(false), WakeAction::Pass);
    }

    #[test]
    fn top_controls_geometry_and_hits_include_battery() {
        let layout = LockLayout::compute(1920.0, 1080.0, &shown_metrics())
            .with_top_controls(20.0, Some(24.0));
        let quick_w = 18.0 + 8.0 + 18.0 + 8.0 + 18.0 + 4.0 + 24.0 + 14.0;
        assert_eq!(layout.quick.w, quick_w);
        assert_eq!(layout.quick.right(), 1920.0);
        assert_eq!(layout.quick.h, 22.0);
        assert_eq!(layout.quick.y, 4.0);
        assert_eq!(layout.language.right() + 8.0, layout.quick.x);
        assert_eq!(layout.language.h, 18.0);
        assert_eq!(
            layout.hit_at(layout.language.x + 1.0, layout.language.y + 1.0),
            Some(LockHit::Language)
        );
        assert_eq!(
            layout.hit_at(layout.quick.x + 1.0, layout.quick.y + 1.0),
            Some(LockHit::Quick)
        );
        let no_battery = LockLayout::compute(1920.0, 1080.0, &shown_metrics())
            .with_top_controls(20.0, None);
        assert_eq!(no_battery.quick.w, 18.0 + 8.0 + 18.0 + 14.0);
    }

    #[test]
    fn quick_icons_and_wheel_volume_follow_state() {
        let mut state = DaemonState::default();
        assert_eq!(quick_network_icon(&state), "wifi-off");
        state.net_kind = "wifi".to_string();
        state.net_sig = 80;
        assert!(quick_network_icon(&state).starts_with("wifi"));
        state.net_kind = "eth".to_string();
        assert_eq!(quick_network_icon(&state), "network-wired");
        let audio = AudioState { vol: 20, muted: false, ..Default::default() };
        assert_eq!(quick_audio_icon(&audio), "audio-volume-low");
        let muted = AudioState { vol: 80, muted: true, ..Default::default() };
        assert_eq!(quick_audio_icon(&muted), "audio-volume-muted");
        let battery = BatteryState { present: false, ..Default::default() };
        assert_eq!(quick_battery_icon(&battery), None);
        let charging = BatteryState {
            present: true,
            percent: 45,
            status: "Charging".to_string(),
        };
        assert_eq!(quick_battery_icon(&charging), Some("bat-40-chg".to_string()));
        assert_eq!(quick_battery_text(&charging), Some("45%".to_string()));
        assert_eq!(quick_battery_text(&battery), None);
        assert_eq!(quick_wheel_volume(-1, true), 55);
        assert_eq!(quick_wheel_volume(-1, false), 45);
        assert_eq!(quick_wheel_volume(98, true), 100);
        assert_eq!(quick_wheel_volume(2, false), 0);
        assert_eq!(
            quick_wheel_message(&audio, true),
            json!({"op": "audio.setVol", "value": 25})
        );
        assert_eq!(
            quick_wheel_message(&AudioState::default(), false),
            json!({"op": "audio.setVol", "value": 45})
        );
    }

    #[test]
    fn language_label_maps_known_layout_names() {
        let mut state = DaemonState::default();
        assert_eq!(state.language_label(), "?");
        state.layout_names = vec!["Slovak (QWERTY)".to_string()];
        state.layout_current = 0;
        assert_eq!(state.language_label(), "sk");
        state.layout_names = vec!["English (US)".to_string()];
        assert_eq!(state.language_label(), "us");
        state.layout_names = vec!["German (nodeadkeys)".to_string()];
        assert_eq!(state.language_label(), "german");
        state.layout_names = vec!["".to_string()];
        assert_eq!(state.language_label(), "?");
    }

    #[test]
    fn menu_backdrop_click_ignores_quick_button_and_card() {
        let card = Rect::new(1000.0, 36.0, 356.0, 300.0);
        let quick = Rect::new(1800.0, 4.0, 106.0, 22.0);
        assert!(!menu_backdrop_click(false, card, quick, 10.0, 10.0));
        assert!(!menu_backdrop_click(true, card, quick, 1810.0, 10.0));
        assert!(!menu_backdrop_click(true, card, quick, 1100.0, 100.0));
        assert!(menu_backdrop_click(true, card, quick, 1100.0, 10.0));
        assert!(menu_backdrop_click(true, card, quick, 500.0, 100.0));
        assert!(menu_backdrop_click(true, card, quick, 1100.0, 20.0));
    }

    #[test]
    fn control_card_rect_and_point_translation_match_lock_layout() {
        let rest = control_card_rect(1920.0, 1.0, 356.0, 300.0, 0.0);
        assert_eq!(rest, Rect::new(1920.0 - 8.0 - 356.0, 36.0, 356.0, 300.0));
        let hidden = control_card_rect(1920.0, 1.0, 356.0, 300.0, 1.0);
        assert!(hidden.bottom() < TOP_CONTROLS_HEIGHT);
        assert_eq!(
            control_card_local(rest, rest.x + 10.0, rest.y + 12.0),
            Some((10.0, 12.0))
        );
        assert_eq!(control_card_local(rest, rest.x + 10.0, 20.0), None);
        assert_eq!(control_card_local(rest, rest.x - 1.0, 100.0), None);
        let narrow = control_card_rect(300.0, 1.0, 356.0, 200.0, 0.0);
        assert_eq!(narrow.x, 0.0);
        assert_eq!(narrow.y, 36.0);
    }

    #[test]
    fn escape_priority_hooks_close_overlays_first() {
        assert_eq!(resolve_escape(false, false), EscapeResolution::default());
        assert_eq!(
            resolve_escape(true, false),
            EscapeResolution {
                consumed: true,
                close_power: false,
                close_menu: true,
            }
        );
        assert_eq!(
            resolve_escape(false, true),
            EscapeResolution {
                consumed: true,
                close_power: true,
                close_menu: false,
            }
        );
        assert_eq!(
            resolve_escape(true, true),
            EscapeResolution {
                consumed: true,
                close_power: true,
                close_menu: true,
            }
        );
    }
}
