pub const TOP_CONTROLS_HEIGHT: f32 = 30.0;
pub const CARD_WIDTH: f32 = 340.0;
pub const CONTENT_WIDTH: f32 = 280.0;
pub const AVATAR_SIZE: f32 = 96.0;
pub const PASSWORD_WIDTH: f32 = 260.0;
pub const PASSWORD_PADDING_Y: f32 = 20.0;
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
    Password,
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
    pub failure: Rect,
    pub top_controls: Rect,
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
            failure,
            top_controls,
            content_x,
        }
    }

    pub fn hit_top_controls(&self, x: f32, y: f32) -> bool {
        self.top_controls.contains(x, y)
    }

    pub fn hit_password(&self, x: f32, y: f32) -> bool {
        self.password.contains(x, y)
    }

    pub fn hit_card(&self, x: f32, y: f32) -> bool {
        self.card.contains(x, y)
    }

    pub fn hit_at(&self, x: f32, y: f32) -> Option<LockHit> {
        if self.top_controls.contains(x, y) {
            return Some(LockHit::TopControls);
        }
        if self.password.contains(x, y) {
            return Some(LockHit::Password);
        }
        if self.card.contains(x, y) {
            return Some(LockHit::Card);
        }
        None
    }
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
