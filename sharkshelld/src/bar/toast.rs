use std::process::{Command, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

use crate::bar::draw::Painter;
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::model::{Color, PopupNotification, Theme};
use crate::bar::settings_menu::decode_pixmap_file_cover;
use crate::cover;

pub const CARD_WIDTH: f32 = 340.0;
pub const CARD_GAP: f32 = 8.0;
pub const STACK_TOP: f32 = 46.0;
pub const SURFACE_RIGHT_MARGIN: i32 = 8;

const CONTENT_MARGIN: f32 = 10.0;
const CONTENT_WIDTH: f32 = 320.0;
const CONTENT_SPACING: f32 = 6.0;
const COLUMN_SPACING: f32 = 2.0;
const ICON_SIZE: f32 = 34.0;
const ICON_GLYPH: f32 = 20.0;
const CONTROL_SIZE: f32 = 22.0;
const MIDDLE_X: f32 = 54.0;
const MIDDLE_WIDTH: f32 = 244.0;
const SUMMARY_SIZE: f32 = 12.0;
const BODY_SIZE: f32 = 10.0;
const APP_SIZE: f32 = 10.0;
const TIME_SIZE: f32 = 9.0;
const ACTION_SIZE: f32 = 9.0;
const ACTION_HEIGHT: f32 = 22.0;

const ENTER_DELAY: Duration = Duration::from_millis(16);
const ENTER_X_DURATION: Duration = Duration::from_millis(220);
const EXIT_X_DURATION: Duration = Duration::from_millis(150);
const OPACITY_DURATION: Duration = Duration::from_millis(130);
const EXPAND_DURATION: Duration = Duration::from_millis(180);
const ACTION_OPACITY_DURATION: Duration = Duration::from_millis(140);
const ROTATE_DURATION: Duration = Duration::from_millis(150);
const GLIDE_DURATION: Duration = Duration::from_millis(200);
const DISMISS_DELAY: Duration = Duration::from_millis(200);
const COPY_DURATION: Duration = Duration::from_millis(3000);
const HOVER_DURATION: Duration = Duration::from_millis(200);
const ACTION_HOVER_DURATION: Duration = Duration::from_millis(300);

const CURVE_FAST_EFFECTS: [f32; 6] = [0.31, 0.94, 0.34, 1.0, 1.0, 1.0];
const CURVE_DEFAULT_EFFECTS: [f32; 6] = [0.34, 0.8, 0.34, 1.0, 1.0, 1.0];
const CURVE_SLOW_EFFECTS: [f32; 6] = [0.34, 0.88, 0.34, 1.0, 1.0, 1.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ease {
    OutCubic,
    InCubic,
    FastEffects,
    DefaultEffects,
    SlowEffects,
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

impl Ease {
    fn eval(self, progress: f32) -> f32 {
        let u = progress.clamp(0.0, 1.0);
        match self {
            Ease::OutCubic => 1.0 - (1.0 - u).powi(3),
            Ease::InCubic => u * u * u,
            Ease::FastEffects => bezier_eval(&CURVE_FAST_EFFECTS, u),
            Ease::DefaultEffects => bezier_eval(&CURVE_DEFAULT_EFFECTS, u),
            Ease::SlowEffects => bezier_eval(&CURVE_SLOW_EFFECTS, u),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ScalarAnim {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    ease: Ease,
}

impl ScalarAnim {
    fn fixed(value: f32, now: Instant) -> Self {
        ScalarAnim {
            from: value,
            to: value,
            start: now,
            duration: Duration::ZERO,
            ease: Ease::OutCubic,
        }
    }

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
        self.from + (self.to - self.from) * self.ease.eval(progress)
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
            && (self.to - self.from).abs() > 0.0001
    }

    fn retarget(&mut self, to: f32, now: Instant, duration: Duration, ease: Ease) {
        let from = self.eval(now);
        *self = ScalarAnim {
            from,
            to,
            start: now,
            duration,
            ease,
        };
    }
}

#[derive(Clone, Copy, Debug)]
struct GlideAnim {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl GlideAnim {
    fn eval(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress >= 1.0 {
            return self.to;
        }
        let eased = 1.0 - (1.0 - progress).powi(3);
        self.from + (self.to - self.from) * eased
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
            && (self.to - self.from).abs() > 0.01
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Card,
    Expand,
    Close,
    Copy,
    Action(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Debug)]
struct ActionRect {
    rect: RectF,
    index: usize,
    text: String,
}

#[derive(Clone, Debug)]
struct ToastLayout {
    card_h: f32,
    summary_top: f32,
    summary_h: f32,
    body_top: f32,
    body_h: f32,
    action_visible: bool,
    action_top: f32,
    action_h: f32,
    action_opacity: f32,
    expand: RectF,
    close: RectF,
    copy: RectF,
    actions: Vec<ActionRect>,
    expand_rotation: f32,
}

impl ToastLayout {
    fn hit_at(&self, x: f32, y: f32) -> Hit {
        if self.expand.contains(x, y) {
            return Hit::Expand;
        }
        if self.action_visible && self.action_opacity > 0.001 {
            if self.close.contains(x, y) {
                return Hit::Close;
            }
            if self.copy.contains(x, y) {
                return Hit::Copy;
            }
            for action in &self.actions {
                if action.rect.contains(x, y) {
                    return Hit::Action(action.index);
                }
            }
        }
        Hit::Card
    }
}

fn line_height(fonts: &Fonts, size: f32) -> f32 {
    fonts
        .text
        .as_ref()
        .and_then(|font| font.horizontal_line_metrics(size))
        .map(|m| m.new_line_size)
        .unwrap_or(size * 1.2)
}

fn measure_width(fonts: &Fonts, text: &str, size: f32) -> f32 {
    text.chars()
        .filter_map(|ch| fonts.glyph(false, ch, size))
        .map(|glyph| glyph.advance)
        .sum()
}

fn wrap_lines(fonts: &Fonts, text: &str, size: f32, max_width: f32) -> Vec<String> {
    if text.is_empty() || max_width <= 0.0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut current = String::new();
        for word in para.split_whitespace() {
            if current.is_empty() {
                current.push_str(word);
                continue;
            }
            let candidate = format!("{} {}", current, word);
            if measure_width(fonts, &candidate, size) <= max_width {
                current = candidate;
            } else {
                lines.push(std::mem::take(&mut current));
                current.push_str(word);
            }
        }
        lines.push(current);
    }
    while lines.len() > 1 && lines.last().map_or(false, |line| line.is_empty()) {
        lines.pop();
    }
    if lines.len() == 1 && lines[0].is_empty() {
        lines.clear();
    }
    lines
}

fn spawn_wl_copy(text: &str) {
    let mut command = Command::new("wl-copy");
    command
        .arg(text)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return;
    };
    thread::spawn(move || {
        let _ = child.wait();
    });
}

pub(crate) struct ToastCard {
    notif: PopupNotification,
    entered: bool,
    enter_at: Instant,
    dismissing: bool,
    dismiss_at: Option<Instant>,
    remove_sent: bool,
    expanded: bool,
    dragging: bool,
    drag_off: f32,
    moved: bool,
    vertical_drag: bool,
    press_surface_x: f32,
    press_abs_y: f32,
    pressed_control: Option<Hit>,
    drag_started: bool,
    hovered: bool,
    hover_hit: Option<Hit>,
    paused: bool,
    pause_time: Instant,
    deadline: Instant,
    copy_until: Option<Instant>,
    x_anim: ScalarAnim,
    opacity_anim: ScalarAnim,
    expand_anim: ScalarAnim,
    action_opacity_anim: ScalarAnim,
    rotate_anim: ScalarAnim,
    control_hover: [ScalarAnim; 3],
    action_hover: [ScalarAnim; 3],
    y_target: f32,
    y_anim: Option<GlideAnim>,
    last_layout_h: f32,
    was_animating: bool,
    image_pix: Option<Rc<Pixmap>>,
    image_attempted: bool,
}

impl ToastCard {
    pub(crate) fn new(now: Instant, notif: PopupNotification) -> Self {
        let lifetime_ms = if notif.expire_timeout > 0 {
            notif.expire_timeout
        } else if notif.urgency == 2 {
            10000
        } else {
            5000
        };
        let lifetime = Duration::from_millis(lifetime_ms.max(1) as u64);
        let leaving = notif.leaving;
        let mut card = ToastCard {
            notif,
            entered: false,
            enter_at: now + ENTER_DELAY,
            dismissing: false,
            dismiss_at: None,
            remove_sent: false,
            expanded: false,
            dragging: false,
            drag_off: 0.0,
            moved: false,
            vertical_drag: false,
            press_surface_x: 0.0,
            press_abs_y: 0.0,
            pressed_control: None,
            drag_started: false,
            hovered: false,
            hover_hit: None,
            paused: false,
            pause_time: now,
            deadline: now + lifetime,
            copy_until: None,
            x_anim: ScalarAnim::fixed(360.0, now),
            opacity_anim: ScalarAnim::fixed(0.0, now),
            expand_anim: ScalarAnim::fixed(0.0, now),
            action_opacity_anim: ScalarAnim::fixed(0.0, now),
            rotate_anim: ScalarAnim::fixed(0.0, now),
            control_hover: [
                ScalarAnim::fixed(0.0, now),
                ScalarAnim::fixed(0.0, now),
                ScalarAnim::fixed(0.0, now),
            ],
            action_hover: [
                ScalarAnim::fixed(0.0, now),
                ScalarAnim::fixed(0.0, now),
                ScalarAnim::fixed(0.0, now),
            ],
            y_target: STACK_TOP,
            y_anim: None,
            last_layout_h: f32::NAN,
            was_animating: false,
            image_pix: None,
            image_attempted: false,
        };
        if leaving {
            card.start_dismiss(now);
        }
        card
    }

    pub(crate) fn notif_id(&self) -> i64 {
        self.notif.notif_id
    }

    pub(crate) fn update_notif(&mut self, notif: PopupNotification, now: Instant) -> bool {
        let old = std::mem::replace(&mut self.notif, notif);
        let mut changed = old != self.notif;
        if old.image != self.notif.image {
            self.image_pix = None;
            self.image_attempted = false;
            changed = true;
        }
        if self.notif.leaving && !self.dismissing {
            self.start_dismiss(now);
            changed = true;
        }
        changed
    }

    pub(crate) fn height(&self, fonts: &Fonts, now: Instant) -> f32 {
        self.layout(fonts, now).card_h
    }

    pub(crate) fn set_stack_target(&mut self, target: f32, now: Instant) {
        if (self.y_target - target).abs() < 0.01 && self.y_anim.is_none() {
            return;
        }
        let from = self.abs_y(now);
        self.y_target = target;
        if (from - target).abs() < 0.01 {
            self.y_anim = None;
        } else {
            self.y_anim = Some(GlideAnim {
                from,
                to: target,
                start: now,
                duration: GLIDE_DURATION,
            });
        }
    }

    fn abs_y(&self, now: Instant) -> f32 {
        match &self.y_anim {
            Some(anim) if anim.active(now) => anim.eval(now),
            _ => self.y_target,
        }
    }

    fn base_x(&self) -> f32 {
        if !self.entered || self.dismissing {
            360.0
        } else {
            0.0
        }
    }

    fn current_x(&self, now: Instant) -> f32 {
        if self.dragging {
            self.base_x() + self.drag_off
        } else {
            self.x_anim.eval(now)
        }
    }

    fn drag_fade(&self) -> f32 {
        1.0 - (self.drag_off.abs() / CARD_WIDTH).min(0.8)
    }

    fn effective_opacity(&self, transparent: bool, now: Instant) -> f32 {
        if transparent {
            1.0
        } else {
            (self.opacity_anim.eval(now).clamp(0.0, 1.0) * self.drag_fade()).clamp(0.0, 1.0)
        }
    }

    fn start_dismiss(&mut self, now: Instant) {
        if self.dismissing || self.remove_sent {
            return;
        }
        let current_x = self.current_x(now);
        let current_opacity =
            (self.opacity_anim.eval(now) * self.drag_fade()).clamp(0.0, 1.0);
        self.dragging = false;
        self.drag_off = 0.0;
        self.pressed_control = None;
        self.moved = false;
        self.vertical_drag = false;
        self.dismissing = true;
        self.dismiss_at = Some(now + DISMISS_DELAY);
        self.x_anim = ScalarAnim::new(current_x, 360.0, now, EXIT_X_DURATION, Ease::InCubic);
        self.opacity_anim =
            ScalarAnim::new(current_opacity, 0.0, now, OPACITY_DURATION, Ease::OutCubic);
    }

    fn set_expanded(&mut self, expanded: bool, now: Instant) {
        if self.expanded == expanded {
            return;
        }
        self.expanded = expanded;
        let target = if expanded { 1.0 } else { 0.0 };
        self.expand_anim
            .retarget(target, now, EXPAND_DURATION, Ease::OutCubic);
        self.action_opacity_anim
            .retarget(target, now, ACTION_OPACITY_DURATION, Ease::OutCubic);
        self.rotate_anim
            .retarget(target, now, ROTATE_DURATION, Ease::FastEffects);
    }

    fn set_hovered(&mut self, hovered: bool, now: Instant) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        if hovered {
            if !self.paused {
                self.paused = true;
                self.pause_time = now;
            }
        } else if self.paused {
            self.paused = false;
            let paused_for = now.saturating_duration_since(self.pause_time);
            self.deadline += paused_for;
            let minimum = now + Duration::from_millis(200);
            if self.deadline < minimum {
                self.deadline = minimum;
            }
        }
    }

    fn update_hover_animations(&mut self, hit: Option<Hit>, now: Instant) -> bool {
        if self.hover_hit == hit {
            return false;
        }
        self.hover_hit = hit;
        self.control_hover[0].retarget(
            if hit == Some(Hit::Expand) { 1.0 } else { 0.0 },
            now,
            HOVER_DURATION,
            Ease::DefaultEffects,
        );
        self.control_hover[1].retarget(
            if hit == Some(Hit::Close) { 1.0 } else { 0.0 },
            now,
            HOVER_DURATION,
            Ease::DefaultEffects,
        );
        self.control_hover[2].retarget(
            if hit == Some(Hit::Copy) { 1.0 } else { 0.0 },
            now,
            HOVER_DURATION,
            Ease::DefaultEffects,
        );
        for i in 0..3 {
            self.action_hover[i].retarget(
                if hit == Some(Hit::Action(i)) { 1.0 } else { 0.0 },
                now,
                ACTION_HOVER_DURATION,
                Ease::SlowEffects,
            );
        }
        true
    }

    fn layout(&self, fonts: &Fonts, now: Instant) -> ToastLayout {
        let s = &self.notif;
        let line_summary = line_height(fonts, SUMMARY_SIZE);
        let line_body = line_height(fonts, BODY_SIZE);
        let line_app = line_height(fonts, APP_SIZE);
        let time_w = if s.time.is_empty() {
            0.0
        } else {
            measure_width(fonts, &s.time, TIME_SIZE)
        };
        let expanded = self.expanded;
        let progress = self.expand_anim.eval(now).clamp(0.0, 1.0);
        let action_opacity = self.action_opacity_anim.eval(now).clamp(0.0, 1.0);
        let summary_collapsed_h = if s.summary.is_empty() {
            0.0
        } else {
            line_summary
        };
        let summary_lines_expanded = if s.summary.is_empty() {
            0
        } else {
            wrap_lines(fonts, &s.summary, SUMMARY_SIZE, MIDDLE_WIDTH)
                .len()
                .clamp(1, 3)
        };
        let summary_expanded_h = summary_lines_expanded as f32 * line_summary;
        let summary_h = summary_collapsed_h + (summary_expanded_h - summary_collapsed_h) * progress;
        let body_collapsed_h = if s.body.is_empty() { 0.0 } else { line_body };
        let body_lines_expanded = if s.body.is_empty() {
            0
        } else {
            wrap_lines(fonts, &s.body, BODY_SIZE, MIDDLE_WIDTH)
                .len()
                .clamp(1, 6)
        };
        let body_expanded_h = body_lines_expanded as f32 * line_body;
        let body_h = body_collapsed_h + (body_expanded_h - body_collapsed_h) * progress;
        let app_h = if expanded { line_app } else { 0.0 };
        let summary_top = CONTENT_MARGIN + if expanded { app_h + COLUMN_SPACING } else { 0.0 };
        let body_top = summary_top + summary_h + if s.body.is_empty() { 0.0 } else { COLUMN_SPACING };
        let middle_h = summary_top - CONTENT_MARGIN
            + summary_h
            + if s.body.is_empty() { 0.0 } else { COLUMN_SPACING + body_h };
        let header_h = ICON_SIZE.max(middle_h).max(CONTROL_SIZE);
        let action_h = progress * ACTION_HEIGHT;
        let action_visible = expanded || action_h > 0.5;
        let action_top = CONTENT_MARGIN + header_h + CONTENT_SPACING;
        let card_h = header_h
            + CONTENT_MARGIN * 2.0
            + if action_visible { CONTENT_SPACING + action_h } else { 0.0 };
        let expand = RectF {
            x: CARD_WIDTH - CONTENT_MARGIN - CONTROL_SIZE,
            y: CONTENT_MARGIN,
            w: CONTROL_SIZE,
            h: CONTROL_SIZE,
        };
        let close = RectF {
            x: CONTENT_MARGIN,
            y: action_top,
            w: CONTROL_SIZE,
            h: CONTROL_SIZE,
        };
        let copy = RectF {
            x: CARD_WIDTH - CONTENT_MARGIN - CONTROL_SIZE,
            y: action_top,
            w: CONTROL_SIZE,
            h: CONTROL_SIZE,
        };
        let mut actions = Vec::new();
        let count = s.actions.len().min(3);
        if count > 0 {
            let gaps = (count + 2) as f32;
            let available = (CONTENT_WIDTH - CONTROL_SIZE * 2.0 - CONTENT_SPACING * gaps).max(1.0);
            let natural: Vec<f32> = s.actions.iter().take(count).map(|a| {
                (measure_width(fonts, &a.text, ACTION_SIZE) + 20.0).min(150.0)
            }).collect();
            let total: f32 = natural.iter().sum();
            let scale = if total > available && total > 0.0 {
                available / total
            } else {
                1.0
            };
            let mut x = CONTENT_MARGIN + CONTROL_SIZE + CONTENT_SPACING;
            for (i, action) in s.actions.iter().take(count).enumerate() {
                let width = (natural[i] * scale).max(1.0);
                actions.push(ActionRect {
                    rect: RectF {
                        x,
                        y: action_top,
                        w: width,
                        h: ACTION_HEIGHT,
                    },
                    index: i,
                    text: action.text.clone(),
                });
                x += width + CONTENT_SPACING;
            }
        }
        ToastLayout {
            card_h,
            summary_top,
            summary_h,
            body_top,
            body_h,
            action_visible,
            action_top,
            action_h,
            action_opacity,
            expand,
            close,
            copy,
            actions,
            expand_rotation: self.rotate_anim.eval(now).clamp(0.0, 1.0),
        }
    }

    fn visual_animating(&self, now: Instant) -> bool {
        self.x_anim.active(now)
            || self.opacity_anim.active(now)
            || self.expand_anim.active(now)
            || self.action_opacity_anim.active(now)
            || self.rotate_anim.active(now)
            || self.control_hover.iter().any(|a| a.active(now))
            || self.action_hover.iter().any(|a| a.active(now))
            || self.y_anim.as_ref().map_or(false, |a| a.active(now))
    }
}

#[derive(Default)]
pub(crate) struct ToastTick {
    pub redraw: bool,
    pub animating: bool,
    pub reposition: bool,
    pub messages: Vec<Value>,
    pub next_deadline: Option<Instant>,
}

fn earlier(current: Option<Instant>, next: Instant) -> Option<Instant> {
    Some(current.map_or(next, |value| value.min(next)))
}

impl ToastCard {
    pub(crate) fn tick(&mut self, fonts: &Fonts, now: Instant) -> ToastTick {
        let mut out = ToastTick::default();
        if !self.entered {
            if now >= self.enter_at {
                self.entered = true;
                if !self.dismissing {
                    let from = self.x_anim.eval(now);
                    self.x_anim =
                        ScalarAnim::new(from, 0.0, now, ENTER_X_DURATION, Ease::OutCubic);
                    let from_opacity = self.opacity_anim.eval(now);
                    self.opacity_anim = ScalarAnim::new(
                        from_opacity,
                        1.0,
                        now,
                        OPACITY_DURATION,
                        Ease::OutCubic,
                    );
                }
                out.redraw = true;
            } else {
                out.next_deadline = earlier(out.next_deadline, self.enter_at);
            }
        }
        if !self.dismissing && !self.paused && now >= self.deadline {
            self.start_dismiss(now);
            out.redraw = true;
        }
        if !self.dismissing && !self.paused && self.deadline > now {
            out.next_deadline = earlier(out.next_deadline, self.deadline);
        }
        if let Some(at) = self.dismiss_at {
            if !self.remove_sent {
                if now >= at {
                    self.remove_sent = true;
                    out.messages.push(json!({
                        "op": "notif.removePopup",
                        "id": self.notif.notif_id,
                    }));
                } else {
                    out.next_deadline = earlier(out.next_deadline, at);
                }
            }
        }
        if let Some(until) = self.copy_until {
            if now >= until {
                self.copy_until = None;
                out.redraw = true;
            } else {
                out.next_deadline = earlier(out.next_deadline, until);
            }
        }
        let height = self.layout(fonts, now).card_h;
        if !self.last_layout_h.is_nan() && (height - self.last_layout_h).abs() > 0.01 {
            out.reposition = true;
        }
        self.last_layout_h = height;
        let animating = self.visual_animating(now);
        if animating {
            out.animating = true;
            out.redraw = true;
        }
        if self.was_animating && !animating {
            out.redraw = true;
        }
        self.was_animating = animating;
        out
    }
}

pub(crate) enum ToastPointerKind {
    Enter,
    Motion,
    Leave,
    Press(u32),
    Release(u32),
}

#[derive(Default)]
pub(crate) struct ToastPointerOutcome {
    pub redraw: bool,
    pub messages: Vec<Value>,
    pub cursor_pointer: bool,
}

impl ToastCard {
    pub(crate) fn handle_pointer(
        &mut self,
        fonts: &Fonts,
        now: Instant,
        kind: ToastPointerKind,
        x: f32,
        y: f32,
    ) -> ToastPointerOutcome {
        let mut out = ToastPointerOutcome::default();
        let layout = self.layout(fonts, now);
        let card_x = self.current_x(now);
        let card_y = self.abs_y(now);
        let inside = x >= card_x
            && x < card_x + CARD_WIDTH
            && y >= card_y
            && y < card_y + layout.card_h;
        let hit = if inside {
            Some(layout.hit_at(x - card_x, y - card_y))
        } else {
            None
        };
        match kind {
            ToastPointerKind::Enter | ToastPointerKind::Motion => {
                if self.hovered != inside {
                    self.set_hovered(inside, now);
                }
                let target = match hit {
                    Some(Hit::Card) | None => None,
                    other => other,
                };
                if self.update_hover_animations(target, now) {
                    out.redraw = true;
                }
                if self.dragging {
                    let dx = x - self.press_surface_x;
                    let dy = y - self.press_abs_y;
                    if !self.moved
                        && dy.abs() > dx.abs()
                        && dy.abs() > 8.0
                    {
                        self.moved = true;
                        self.vertical_drag = true;
                    } else if !self.moved && dx.abs() > 8.0 {
                        self.moved = true;
                        self.vertical_drag = false;
                    }
                    if self.moved {
                        if self.vertical_drag {
                            let expanded = dy > 0.0;
                            if self.expanded != expanded {
                                self.set_expanded(expanded, now);
                                out.redraw = true;
                            }
                        } else {
                            let next = dx.clamp(-CARD_WIDTH, CARD_WIDTH);
                            if (self.drag_off - next).abs() > 0.001 {
                                self.drag_off = next;
                                out.redraw = true;
                            }
                        }
                    }
                }
                out.cursor_pointer = inside || self.dragging;
            }
            ToastPointerKind::Leave => {
                if self.hovered {
                    self.set_hovered(false, now);
                }
                if self.update_hover_animations(None, now) {
                    out.redraw = true;
                }
            }
            ToastPointerKind::Press(button) => {
                if !matches!(button, 272 | 273 | 274) {
                    return out;
                }
                if button == 272 {
                    if let Some(control) = hit {
                        if control != Hit::Card {
                            self.pressed_control = Some(control);
                            self.drag_started = false;
                            self.dragging = false;
                            self.moved = false;
                            self.vertical_drag = false;
                            out.cursor_pointer = true;
                            return out;
                        }
                    }
                }
                if inside {
                    self.set_hovered(true, now);
                }
                if button == 274 {
                    self.start_dismiss(now);
                    out.redraw = true;
                    out.cursor_pointer = true;
                    return out;
                }
                self.pressed_control = None;
                self.dragging = true;
                self.drag_off = 0.0;
                self.moved = false;
                self.vertical_drag = false;
                self.press_surface_x = x;
                self.press_abs_y = y;
                self.drag_started = true;
                out.redraw = true;
                out.cursor_pointer = true;
            }
            ToastPointerKind::Release(button) => {
                if let Some(control) = self.pressed_control.take() {
                    if button == 272 {
                        let fresh = self.layout(fonts, now);
                        let card_x = self.current_x(now);
                        let card_y = self.abs_y(now);
                        let released_hit = if x >= card_x
                            && x < card_x + CARD_WIDTH
                            && y >= card_y
                            && y < card_y + fresh.card_h
                        {
                            Some(fresh.hit_at(x - card_x, y - card_y))
                        } else {
                            None
                        };
                        if released_hit == Some(control) {
                            match control {
                                Hit::Expand => {
                                    self.set_expanded(!self.expanded, now);
                                    out.redraw = true;
                                }
                                Hit::Close => {
                                    self.start_dismiss(now);
                                    out.redraw = true;
                                }
                                Hit::Copy => {
                                    let text = if !self.notif.body.is_empty() {
                                        self.notif.body.clone()
                                    } else {
                                        self.notif.summary.clone()
                                    };
                                    spawn_wl_copy(&text);
                                    self.copy_until = Some(now + COPY_DURATION);
                                    out.redraw = true;
                                }
                                Hit::Action(index) => {
                                    if let Some(action) = self.notif.actions.get(index) {
                                        out.messages.push(json!({
                                            "op": "notif.invokeAction",
                                            "id": self.notif.notif_id,
                                            "action": action.id,
                                        }));
                                    }
                                }
                                Hit::Card => {}
                            }
                        }
                    }
                    out.cursor_pointer = inside;
                    return out;
                }
                if self.drag_started {
                    self.drag_started = false;
                    if self.dragging {
                        let from = self.base_x() + self.drag_off;
                        if self.drag_off.abs() > CARD_WIDTH * 0.3 {
                            self.start_dismiss(now);
                            out.redraw = true;
                        } else {
                            self.dragging = false;
                            self.drag_off = 0.0;
                            let target = if self.entered && !self.dismissing {
                                0.0
                            } else {
                                360.0
                            };
                            let (duration, ease) = if target == 0.0 {
                                (ENTER_X_DURATION, Ease::OutCubic)
                            } else {
                                (EXIT_X_DURATION, Ease::InCubic)
                            };
                            if (from - target).abs() > 0.01 {
                                self.x_anim =
                                    ScalarAnim::new(from, target, now, duration, ease);
                            }
                            out.redraw = true;
                        }
                    }
                    if !self.moved && !self.dismissing {
                        if button == 273 {
                            self.start_dismiss(now);
                            out.redraw = true;
                        } else if button == 272 {
                            out.messages.push(json!({
                                "op": "notif.activate",
                                "id": self.notif.notif_id,
                            }));
                        }
                    }
                    out.cursor_pointer = inside;
                }
            }
        }
        out
    }
}

pub(crate) struct ToastFrame {
    pub card_x: f32,
    pub card_y: f32,
    pub card_h: f32,
    pub entered: bool,
}

fn fade(color: Color, opacity: f32) -> Color {
    Color {
        a: (color.a as f32 * opacity.clamp(0.0, 1.0)).round() as u8,
        ..color
    }
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8
    };
    Color {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: mix(a.a, b.a),
    }
}

fn resolve_notif_icon(
    icons: &mut IconCache,
    notif: &PopupNotification,
    px: u32,
) -> Option<Rc<Pixmap>> {
    if !notif.app_icon.is_empty() {
        return icons
            .themed_pixmap(&notif.app_icon, px)
            .or_else(|| icons.themed_pixmap("dialog-information", px));
    }
    if !notif.desktop_entry.is_empty() {
        return icons
            .themed_pixmap(&notif.desktop_entry, px)
            .or_else(|| icons.app_icon_pixmap(&notif.desktop_entry, px))
            .or_else(|| icons.themed_pixmap("dialog-information", px));
    }
    icons.themed_pixmap("dialog-information", px)
}

fn clip_rect(painter: &mut Painter<'_>, scale: f32, x: f32, y: f32, w: f32, h: f32) {
    let s = scale.max(0.01);
    painter.set_clip_rounded(
        (x * s).round(),
        (y * s).round(),
        (w * s).round().max(1.0),
        (h * s).round().max(1.0),
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
    );
}

fn spaced_width(painter: &Painter<'_>, text: &str, size: f32, spacing: f32) -> f32 {
    let mut width = 0.0;
    for (index, ch) in text.chars().enumerate() {
        if index > 0 {
            width += spacing;
        }
        width += painter.text_width(&ch.to_string(), size);
    }
    width
}

fn elide_spaced(
    painter: &Painter<'_>,
    text: &str,
    size: f32,
    spacing: f32,
    max_width: f32,
) -> String {
    if spaced_width(painter, text, size, spacing) <= max_width {
        return text.to_string();
    }
    let ellipsis_width = painter.text_width("…", size);
    let mut out = String::new();
    let mut width = 0.0;
    for ch in text.chars() {
        let cw = painter.text_width(&ch.to_string(), size);
        let extra = if out.is_empty() { cw } else { spacing + cw };
        if width + extra + ellipsis_width > max_width {
            break;
        }
        width += extra;
        out.push(ch);
    }
    out.push('…');
    out
}

fn draw_text_spaced(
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
        let piece = ch.to_string();
        let advance = painter.text_width(&piece, size);
        painter.draw_text_left(&piece, cursor, mid_y, size, color);
        cursor += advance + spacing;
    }
}

fn draw_card_contents(
    card: &ToastCard,
    layout: &ToastLayout,
    painter: &mut Painter<'_>,
    fonts: &Fonts,
    theme: &Theme,
    scale: f32,
    now: Instant,
    icon_pix: Option<&Rc<Pixmap>>,
    image_pix: Option<&Rc<Pixmap>>,
    image_file: bool,
) {
    let bg = if card.notif.urgency == 2 {
        theme.secondary_container
    } else {
        theme
            .surface_container
            .with_alpha(theme.surface_alpha())
    };
    painter.fill_rrect(
        0.0,
        0.0,
        CARD_WIDTH,
        layout.card_h,
        theme.shape_large(),
        bg,
    );
    let icon_bg = if card.notif.urgency == 2 {
        theme.error
    } else {
        theme.secondary_container
    };
    painter.fill_rrect(
        CONTENT_MARGIN,
        CONTENT_MARGIN,
        ICON_SIZE,
        ICON_SIZE,
        theme.shape_full(),
        icon_bg,
    );
    if image_file {
        if let Some(pix) = image_pix {
            painter.draw_pixmap_rect(
                pix.as_ref(),
                CONTENT_MARGIN,
                CONTENT_MARGIN,
                ICON_SIZE,
                ICON_SIZE,
                ICON_SIZE / 2.0,
                true,
            );
        }
    } else if let Some(pix) = icon_pix {
        painter.draw_pixmap_centered(
            pix,
            CONTENT_MARGIN + ICON_SIZE / 2.0,
            CONTENT_MARGIN + ICON_SIZE / 2.0,
            ICON_GLYPH,
            ICON_GLYPH,
        );
    }
    let expand_hover = card.control_hover[0].eval(now).clamp(0.0, 1.0);
    if expand_hover > 0.001 {
        painter.fill_rrect(
            layout.expand.x,
            layout.expand.y,
            layout.expand.w,
            layout.expand.h,
            theme.shape_full(),
            theme.on_surface.with_alpha(0.08 * expand_hover),
        );
    }
    painter.draw_material_icon_rotated(
        "expand_more",
        layout.expand.x + layout.expand.w / 2.0,
        layout.expand.y + layout.expand.h / 2.0,
        15.0,
        theme.on_surface_variant,
        layout.expand_rotation * 180.0,
    );
    let time = card.notif.time.as_str();
    let time_w = if time.is_empty() {
        0.0
    } else {
        painter.text_width(time, TIME_SIZE)
    };
    let line_summary = line_height(fonts, SUMMARY_SIZE);
    let line_body = line_height(fonts, BODY_SIZE);
    let line_app = line_height(fonts, APP_SIZE);
    let line_time = line_height(fonts, TIME_SIZE);
    if card.expanded {
        if !time.is_empty() {
            let tw = painter.text_width(time, TIME_SIZE);
            painter.draw_text_left(
                time,
                MIDDLE_X + MIDDLE_WIDTH - tw,
                CONTENT_MARGIN + line_app / 2.0,
                TIME_SIZE,
                theme.on_surface_variant,
            );
        }
        let app_max = (MIDDLE_WIDTH
            - if time.is_empty() {
                0.0
            } else {
                4.0 + time_w
            })
        .max(1.0);
        let app_text = elide_spaced(painter, &card.notif.app, APP_SIZE, 0.5, app_max);
        draw_text_spaced(
            painter,
            &app_text,
            MIDDLE_X,
            CONTENT_MARGIN + line_app / 2.0,
            APP_SIZE,
            0.5,
            theme.on_surface_variant,
        );
    }
    if !card.notif.summary.is_empty() {
        if card.expanded {
            let lines = wrap_lines(fonts, &card.notif.summary, SUMMARY_SIZE, MIDDLE_WIDTH);
            if !lines.is_empty() && layout.summary_h > 0.0 {
                clip_rect(
                    painter,
                    scale,
                    MIDDLE_X,
                    layout.summary_top,
                    MIDDLE_WIDTH,
                    layout.summary_h,
                );
                for (index, line) in lines.iter().take(3).enumerate() {
                    let mid = layout.summary_top + line_summary * (index as f32 + 0.5);
                    painter.draw_text_left(line, MIDDLE_X, mid, SUMMARY_SIZE, theme.on_surface);
                }
                painter.clear_clip();
            }
        } else {
            let max_width = (MIDDLE_WIDTH
                - if time.is_empty() {
                    0.0
                } else {
                    4.0 + time_w
                })
            .max(1.0);
            painter.draw_text_elided(
                &card.notif.summary,
                MIDDLE_X,
                layout.summary_top + line_summary / 2.0,
                SUMMARY_SIZE,
                theme.on_surface,
                max_width,
            );
            if !time.is_empty() {
                painter.draw_text_left(
                    time,
                    MIDDLE_X + MIDDLE_WIDTH - time_w,
                    layout.summary_top + line_time / 2.0,
                    TIME_SIZE,
                    theme.on_surface_variant,
                );
            }
        }
    } else if !card.expanded && !time.is_empty() {
        painter.draw_text_left(
            time,
            MIDDLE_X + MIDDLE_WIDTH - time_w,
            layout.summary_top + line_time / 2.0,
            TIME_SIZE,
            theme.on_surface_variant,
        );
    }
    if !card.notif.body.is_empty() && layout.body_h > 0.0 {
        if card.expanded {
            let lines = wrap_lines(fonts, &card.notif.body, BODY_SIZE, MIDDLE_WIDTH);
            if !lines.is_empty() {
                clip_rect(
                    painter,
                    scale,
                    MIDDLE_X,
                    layout.body_top,
                    MIDDLE_WIDTH,
                    layout.body_h,
                );
                for (index, line) in lines.iter().take(6).enumerate() {
                    let mid = layout.body_top + line_body * (index as f32 + 0.5);
                    painter.draw_text_left(
                        line,
                        MIDDLE_X,
                        mid,
                        BODY_SIZE,
                        theme.on_surface_variant,
                    );
                }
                painter.clear_clip();
            }
        } else {
            painter.draw_text_elided(
                &card.notif.body,
                MIDDLE_X,
                layout.body_top + line_body / 2.0,
                BODY_SIZE,
                theme.on_surface_variant,
                MIDDLE_WIDTH,
            );
        }
    }
    if layout.action_visible && layout.action_h > 0.5 && layout.action_opacity > 0.001 {
        let opacity = layout.action_opacity.clamp(0.0, 1.0);
        clip_rect(
            painter,
            scale,
            CONTENT_MARGIN,
            layout.action_top,
            CONTENT_WIDTH,
            layout.action_h,
        );
        let close_hover = card.control_hover[1].eval(now).clamp(0.0, 1.0);
        if close_hover > 0.001 {
            painter.fill_rrect(
                layout.close.x,
                layout.close.y,
                layout.close.w,
                layout.close.h,
                theme.shape_full(),
                fade(theme.on_surface.with_alpha(0.08 * close_hover), opacity),
            );
        }
        painter.draw_material_icon(
            "close",
            layout.close.x + layout.close.w / 2.0,
            layout.close.y + layout.close.h / 2.0,
            13.0,
            fade(theme.on_surface_variant, opacity),
        );
        for action in &layout.actions {
            let hover = card
                .action_hover
                .get(action.index)
                .map(|anim| anim.eval(now))
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            let fill = fade(
                lerp_color(theme.secondary_container, theme.secondary, hover),
                opacity,
            );
            painter.fill_rrect(
                action.rect.x,
                action.rect.y,
                action.rect.w,
                action.rect.h,
                theme.shape_full(),
                fill,
            );
            let max_width = (action.rect.w - 20.0).max(1.0).min(130.0);
            let text = if painter.text_width(&action.text, ACTION_SIZE) > max_width {
                painter.truncate_elided(&action.text, ACTION_SIZE, max_width)
            } else {
                action.text.clone()
            };
            let text_w = painter.text_width(&text, ACTION_SIZE);
            painter.draw_text_left(
                &text,
                action.rect.x + (action.rect.w - text_w) / 2.0,
                action.rect.y + action.rect.h / 2.0,
                ACTION_SIZE,
                fade(theme.on_secondary_container, opacity),
            );
        }
        let copy_hover = card.control_hover[2].eval(now).clamp(0.0, 1.0);
        if copy_hover > 0.001 {
            painter.fill_rrect(
                layout.copy.x,
                layout.copy.y,
                layout.copy.w,
                layout.copy.h,
                theme.shape_full(),
                fade(theme.on_surface.with_alpha(0.08 * copy_hover), opacity),
            );
        }
        let copying = card
            .copy_until
            .map_or(false, |until| now < until);
        painter.draw_material_icon(
            if copying { "check" } else { "content-copy" },
            layout.copy.x + layout.copy.w / 2.0,
            layout.copy.y + layout.copy.h / 2.0,
            14.0,
            fade(theme.on_surface_variant, opacity),
        );
        painter.clear_clip();
    }
}

pub(crate) fn draw_toast_surface(
    card: &mut ToastCard,
    fonts: &Fonts,
    icons: &mut IconCache,
    theme: &Theme,
    surface_width: f32,
    surface_height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> (Pixmap, ToastFrame) {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let pw = (surface_width * s).round().max(1.0) as u32;
    let ph = (surface_height * s).round().max(1.0) as u32;
    let mut surface = match reuse {
        Some(pixmap) if pixmap.width() == pw && pixmap.height() == ph => pixmap,
        _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    surface.fill(tiny_skia::Color::TRANSPARENT);
    let layout = card.layout(fonts, now);
    let card_x = card.current_x(now);
    let card_y = card.abs_y(now);
    let frame = ToastFrame {
        card_x,
        card_y,
        card_h: layout.card_h,
        entered: card.entered,
    };
    let opacity = card.effective_opacity(theme.transparent, now);
    if opacity <= 0.001
        || card_x >= surface_width
        || card_x + CARD_WIDTH <= 0.0
        || card_y >= surface_height
        || card_y + layout.card_h <= 0.0
    {
        return (surface, frame);
    }
    let image = card.notif.image.as_str();
    let image_file = !image.is_empty()
        && (image.starts_with('/')
            || image.starts_with("file://")
            || image.starts_with("image://"));
    let px = (ICON_GLYPH * s).round().max(1.0) as u32;
    let icon_pix = if image_file {
        if !card.image_attempted {
            card.image_attempted = true;
            let target = (ICON_SIZE * s).round().max(1.0) as u32;
            card.image_pix = cover::resolve_art(image)
                .and_then(|path| decode_pixmap_file_cover(&path, target))
                .map(Rc::new);
        }
        None
    } else {
        resolve_notif_icon(icons, &card.notif, px)
    };
    let cw = (CARD_WIDTH * s).round().max(1.0) as u32;
    let ch = (layout.card_h * s).round().max(1.0) as u32;
    let mut card_pixmap = Pixmap::new(cw, ch).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    card_pixmap.fill(tiny_skia::Color::TRANSPARENT);
    {
        let mut painter = Painter::new(card_pixmap, s, fonts, icons);
        draw_card_contents(
            card,
            &layout,
            &mut painter,
            fonts,
            theme,
            s,
            now,
            icon_pix.as_ref(),
            card.image_pix.as_ref(),
            image_file,
        );
        card_pixmap = painter.into_pixmap();
    }
    let dx = (card_x * s).round() as i32;
    let dy = (card_y * s).round() as i32;
    let (w0, h0) = (surface.width(), surface.height());
    if let Some(mut canvas) = tiny_skia::PixmapMut::from_bytes(surface.data_mut(), w0, h0) {
        let paint = PixmapPaint {
            opacity,
            quality: FilterQuality::Nearest,
            ..Default::default()
        };
        canvas.draw_pixmap(dx, dy, card_pixmap.as_ref(), &paint, Transform::identity(), None);
    }
    (surface, frame)
}


pub(crate) struct ToastTickOutcome {
    pub redraw: bool,
    pub animating: bool,
    pub messages: Vec<Value>,
    pub next_deadline: Option<Instant>,
}

pub(crate) struct ToastManager {
    cards: Vec<ToastCard>,
    reposition_at: Option<Instant>,
}

impl ToastManager {
    pub(crate) fn new() -> Self {
        ToastManager {
            cards: Vec::new(),
            reposition_at: None,
        }
    }

    pub(crate) fn cards(&self) -> &[ToastCard] {
        &self.cards
    }

    pub(crate) fn card_mut(&mut self, id: i64) -> Option<&mut ToastCard> {
        self.cards.iter_mut().find(|card| card.notif_id() == id)
    }

    pub(crate) fn hide(&mut self) {
        self.cards.clear();
        self.reposition_at = None;
    }

    fn schedule_reposition(&mut self, at: Instant) {
        match self.reposition_at {
            Some(current) if current <= at => {}
            _ => self.reposition_at = Some(at),
        }
    }

    pub(crate) fn sync(&mut self, popups: &[PopupNotification], now: Instant) -> bool {
        use std::collections::HashMap;
        let old_ids: Vec<i64> = self.cards.iter().map(|card| card.notif_id()).collect();
        let mut existing: HashMap<i64, ToastCard> = HashMap::new();
        for card in self.cards.drain(..) {
            existing.insert(card.notif_id(), card);
        }
        let mut next: Vec<ToastCard> = Vec::with_capacity(popups.len());
        let mut added = false;
        let mut updated = false;
        for popup in popups {
            let id = popup.notif_id;
            if let Some(mut card) = existing.remove(&id) {
                if card.update_notif(popup.clone(), now) {
                    updated = true;
                }
                next.push(card);
            } else {
                added = true;
                next.push(ToastCard::new(now, popup.clone()));
            }
        }
        let removed = !existing.is_empty();
        let new_ids: Vec<i64> = next.iter().map(|card| card.notif_id()).collect();
        let order_changed = old_ids != new_ids;
        self.cards = next;
        let changed = added || removed || updated || order_changed;
        if changed {
            self.schedule_reposition(now + Duration::from_millis(32));
        }
        changed
    }

    pub(crate) fn tick(&mut self, fonts: &Fonts, now: Instant) -> ToastTickOutcome {
        let mut out = ToastTickOutcome {
            redraw: false,
            animating: false,
            messages: Vec::new(),
            next_deadline: None,
        };
        let mut need_reposition = false;
        for card in &mut self.cards {
            let tick = card.tick(fonts, now);
            out.redraw |= tick.redraw;
            out.animating |= tick.animating;
            out.messages.extend(tick.messages);
            if let Some(deadline) = tick.next_deadline {
                out.next_deadline = earlier(out.next_deadline, deadline);
            }
            if tick.reposition {
                need_reposition = true;
            }
        }
        if need_reposition {
            self.schedule_reposition(now + Duration::from_millis(32));
        }
        if self
            .reposition_at
            .map_or(false, |at| now >= at)
        {
            self.reposition_at = None;
            let mut y = STACK_TOP;
            for card in &mut self.cards {
                let height = card.height(fonts, now);
                let height = if height > 0.0 { height } else { 80.0 };
                card.set_stack_target(y, now);
                y += height + CARD_GAP;
            }
            out.redraw = true;
            out.animating |= self.cards.iter().any(|card| card.visual_animating(now));
        }
        if let Some(at) = self.reposition_at {
            out.next_deadline = earlier(out.next_deadline, at);
        }
        out
    }
}
