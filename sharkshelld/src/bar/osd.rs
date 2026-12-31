use std::time::{Duration, Instant};

use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

use crate::bar::draw::Painter;
use crate::bar::icons::{Fonts, IconCache};
use crate::bar::model::{AudioState, Color, Theme};

pub const CARD_WIDTH: f32 = 380.0;
pub const CARD_HEIGHT: f32 = 56.0;
pub const SURFACE_WIDTH: f32 = 380.0;
pub const SURFACE_HEIGHT: f32 = 200.0;
pub const VOLUME_SOUND_SCRIPT: &str = "d=\"$XDG_DATA_DIRS:/usr/share:/usr/local/share:/run/current-system/sw/share\"; oifs=\"$IFS\"; IFS=':'; for x in $d; do p=\"$x/sounds/freedesktop/stereo/audio-volume-change.oga\"; if [ -f \"$p\" ]; then if command -v pw-play >/dev/null 2>&1; then exec pw-play \"$p\" 2>/dev/null; fi; if command -v paplay >/dev/null 2>&1; then exec paplay \"$p\" 2>/dev/null; fi; fi; done; IFS=\"$oifs\"";

const ARM_DELAY: Duration = Duration::from_millis(1500);
const HIDE_DELAY: Duration = Duration::from_millis(1800);
const EXIT_DURATION: Duration = Duration::from_millis(520);
const SOUND_DEBOUNCE: Duration = Duration::from_millis(150);
const CARD_ANIM_DURATION: Duration = Duration::from_millis(500);
const COLOR_SHORT_DURATION: Duration = Duration::from_millis(150);
const COLOR_SLIDER_DURATION: Duration = Duration::from_millis(300);
const SLIDER_ANIM_DURATION: Duration = Duration::from_millis(500);
const HOLD_DURATION: Duration = Duration::from_millis(2500);
const WAVE_IN_DURATION: Duration = Duration::from_millis(180);
const WAVE_HOLD_DURATION: Duration = Duration::from_millis(420);
const WAVE_OUT_DURATION: Duration = Duration::from_millis(180);
const WAVE_CYCLE_DURATION: Duration = Duration::from_millis(1400);
const CURVE_DEFAULT_SPATIAL: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];
const CURVE_SLIDER_EFFECTS: [f32; 6] = [0.34, 0.88, 0.34, 1.0, 1.0, 1.0];
const SHOWN_MARGIN: f32 = 64.0;
const HIDDEN_MARGIN: f32 = -(CARD_HEIGHT + 20.0);
const HIDDEN_SCALE: f32 = 0.94;
const SLIDER_X: f32 = 64.0;
const SLIDER_WIDTH: f32 = 242.0;
const SLIDER_HEIGHT: f32 = 36.0;
const WHEEL_STEP: f32 = 0.05;
const HOLD_RELEASE: f32 = 0.01;
const WAVE_THRESHOLD: f32 = 0.005;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdKind {
    Volume,
    Brightness,
    KeyboardBrightness,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsdHit {
    Icon,
    Slider,
}

#[cfg(test)]
pub type VolumeHit = OsdHit;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OsdOutcome {
    pub redraw: bool,
    pub show_surfaces: bool,
    pub destroy_surfaces: bool,
    pub play_sound: bool,
    pub set_volume: Option<i32>,
    pub set_brightness: Option<f32>,
    pub set_keyboard_brightness: Option<f32>,
    pub toggle_mute: bool,
    pub slider_delta: i64,
}

pub type VolumeOutcome = OsdOutcome;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderGeometry {
    pub track_h: f32,
    pub handle_w: f32,
    pub handle_h: f32,
    pub gap: f32,
    pub handle_x: f32,
    pub fill: f32,
    pub remaining_x: f32,
    pub remaining_opacity: f32,
}

pub fn outcome_messages(outcome: &OsdOutcome) -> Vec<serde_json::Value> {
    let mut messages = Vec::new();
    if outcome.slider_delta != 0 {
        messages.push(serde_json::json!({
            "op": "ui.control.sliderDrags",
            "delta": outcome.slider_delta
        }));
    }
    if let Some(value) = outcome.set_volume {
        messages.push(serde_json::json!({
            "op": "audio.setVol",
            "value": value
        }));
    }
    if let Some(value) = outcome.set_brightness {
        messages.push(serde_json::json!({
            "op": "brightness.set",
            "value": value
        }));
    }
    if let Some(value) = outcome.set_keyboard_brightness {
        messages.push(serde_json::json!({
            "op": "keyboard_brightness.set",
            "value": value
        }));
    }
    if outcome.toggle_mute {
        messages.push(serde_json::json!({
            "op": "audio.toggleMute"
        }));
    }
    messages
}

fn clamped_brightness(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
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

fn out_cubic(progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    1.0 - (1.0 - u).powi(3)
}

fn wave_fall_eval(start: Instant, from: f32, now: Instant) -> f32 {
    let elapsed = now.saturating_duration_since(start).as_secs_f32();
    let progress = (elapsed / WAVE_OUT_DURATION.as_secs_f32()).clamp(0.0, 1.0);
    from * (1.0 - out_cubic(progress))
}

fn snap(v: f32, scale: f32) -> f32 {
    let d = if scale > 0.0 { scale } else { 1.0 };
    (v * d).round() / d
}

fn even(v: f32, scale: f32) -> f32 {
    let d = if scale > 0.0 { scale } else { 1.0 };
    (v * d / 2.0).round() * 2.0 / d
}

fn clamped_from_audio(audio: &AudioState) -> f32 {
    (audio.vol.max(0) as f32 / 100.0).clamp(0.0, 1.0)
}

fn round_pct(value: f32) -> i32 {
    ((value.clamp(0.0, 1.0) * 100.0).round() as i32).clamp(0, 100)
}

#[derive(Clone, Copy, Debug)]
struct ScalarAnim {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl ScalarAnim {
    fn fixed(value: f32, now: Instant) -> Self {
        ScalarAnim {
            from: value,
            to: value,
            start: now,
            duration: Duration::ZERO,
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
        self.from
            + (self.to - self.from) * bezier_eval(&CURVE_DEFAULT_SPATIAL, progress)
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
            && (self.to - self.from).abs() > 0.0001
    }

    fn retarget(&mut self, to: f32, now: Instant, duration: Duration) {
        self.from = self.eval(now);
        self.to = to;
        self.start = now;
        self.duration = duration;
    }

    fn end(&self) -> Instant {
        self.start + self.duration
    }
}

#[derive(Clone, Copy, Debug)]
struct ColorAnim {
    from: Color,
    to: Color,
    start: Instant,
    duration: Duration,
    curve: Option<[f32; 6]>,
}

impl ColorAnim {
    fn fixed(value: Color, now: Instant) -> Self {
        ColorAnim {
            from: value,
            to: value,
            start: now,
            duration: Duration::ZERO,
            curve: None,
        }
    }

    fn eval(&self, now: Instant) -> Color {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress >= 1.0 {
            return self.to;
        }
        let t = match self.curve {
            Some(curve) => bezier_eval(&curve, progress),
            None => progress,
        }
        .clamp(0.0, 1.0);
        let lerp = |a: u8, b: u8| -> u8 {
            (a as f32 + (b as f32 - a as f32) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Color {
            r: lerp(self.from.r, self.to.r),
            g: lerp(self.from.g, self.to.g),
            b: lerp(self.from.b, self.to.b),
            a: lerp(self.from.a, self.to.a),
        }
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration && self.from != self.to
    }

    fn end(&self) -> Instant {
        self.start + self.duration
    }
}

fn animate_color(
    slot: &mut Option<ColorAnim>,
    target: Color,
    now: Instant,
    duration: Duration,
    curve: Option<[f32; 6]>,
) -> Color {
    match slot {
        None => {
            *slot = Some(ColorAnim::fixed(target, now));
            target
        }
        Some(anim) => {
            if anim.to != target {
                let from = anim.eval(now);
                *anim = ColorAnim {
                    from,
                    to: target,
                    start: now,
                    duration,
                    curve,
                };
            }
            anim.eval(now)
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CardColors {
    card: Color,
    circle: Color,
    icon: Color,
    label: Color,
    slider_primary: Color,
    slider_remaining: Color,
}

#[derive(Clone, Debug)]
pub struct Osd {
    kind: OsdKind,
    arm_at: Instant,
    shown: bool,
    enter_pending: bool,
    hide_at: Option<Instant>,
    exit_until: Option<Instant>,
    last_sound: Option<Instant>,
    card_margin: ScalarAnim,
    card_opacity: ScalarAnim,
    card_scale: ScalarAnim,
    card_color: Option<ColorAnim>,
    circle_color: Option<ColorAnim>,
    icon_color: Option<ColorAnim>,
    label_color: Option<ColorAnim>,
    slider_primary_color: Option<ColorAnim>,
    slider_remaining_color: Option<ColorAnim>,
    last_now: Instant,
    last_clamped: f32,
    dragging: bool,
    drag_value: f32,
    held: bool,
    held_value: f32,
    hold_until: Option<Instant>,
    ready: bool,
    pressed_icon: bool,
    waving: bool,
    wave_hold_until: Option<Instant>,
    wave_rise_from: f32,
    wave_rise_start: Instant,
    wave_fall: Option<(Instant, f32)>,
    phase_origin: Option<Instant>,
    slider_visual: ScalarAnim,
}

impl Osd {
    fn new(kind: OsdKind, now: Instant) -> Self {
        Osd {
            kind,
            arm_at: now + ARM_DELAY,
            shown: false,
            enter_pending: false,
            hide_at: None,
            exit_until: None,
            last_sound: None,
            card_margin: ScalarAnim::fixed(HIDDEN_MARGIN, now),
            card_opacity: ScalarAnim::fixed(0.0, now),
            card_scale: ScalarAnim::fixed(HIDDEN_SCALE, now),
            card_color: None,
            circle_color: None,
            icon_color: None,
            label_color: None,
            slider_primary_color: None,
            slider_remaining_color: None,
            last_now: now,
            last_clamped: 0.0,
            dragging: false,
            drag_value: 0.0,
            held: false,
            held_value: 0.0,
            hold_until: None,
            ready: false,
            pressed_icon: false,
            waving: false,
            wave_hold_until: None,
            wave_rise_from: 0.0,
            wave_rise_start: now,
            wave_fall: None,
            phase_origin: None,
            slider_visual: ScalarAnim::fixed(0.0, now),
        }
    }

    fn on_change(
        &mut self,
        now: Instant,
        prev: f32,
        next: f32,
        changed: bool,
        locked: bool,
        control_open: bool,
        slider_drags: i64,
    ) -> OsdOutcome {
        self.last_now = now;
        let prev = prev.clamp(0.0, 1.0);
        let clamped = next.clamp(0.0, 1.0);
        self.last_clamped = clamped;
        let old_shown = self.shown_from(prev, now);
        if self.held && (clamped - self.held_value).abs() <= HOLD_RELEASE {
            self.held = false;
            self.hold_until = None;
        }
        let new_shown = self.shown_from(clamped, now);
        if new_shown != old_shown && !self.dragging {
            let from = if self.ready {
                self.slider_visual.eval(now)
            } else {
                new_shown
            };
            self.set_visual(from, new_shown, now);
            if self.ready {
                self.pulse(now);
            }
        }
        if now < self.arm_at || locked || control_open || !changed {
            return OsdOutcome::default();
        }
        let was_visible = self.visible(now);
        let was_shown = self.shown;
        self.shown = true;
        self.hide_at = Some(now + HIDE_DELAY);
        self.exit_until = None;
        if !was_visible {
            self.enter_pending = true;
        } else if !was_shown {
            self.start_open(now);
        }
        let play_sound = self.kind == OsdKind::Volume
            && slider_drags == 0
            && self
                .last_sound
                .map_or(true, |last| now.saturating_duration_since(last) >= SOUND_DEBOUNCE);
        if play_sound {
            self.last_sound = Some(now);
        }
        OsdOutcome {
            redraw: true,
            show_surfaces: true,
            play_sound,
            ..OsdOutcome::default()
        }
    }

    fn set_value_outcome(&self, redraw: bool, value: f32, slider_delta: i64) -> OsdOutcome {
        let value = value.clamp(0.0, 1.0);
        let (set_volume, set_brightness, set_keyboard_brightness) = match self.kind {
            OsdKind::Volume => (Some(round_pct(value)), None, None),
            OsdKind::Brightness => (None, Some(value), None),
            OsdKind::KeyboardBrightness => (None, None, Some(value)),
        };
        OsdOutcome {
            redraw,
            set_volume,
            set_brightness,
            set_keyboard_brightness,
            slider_delta,
            ..OsdOutcome::default()
        }
    }

    pub fn tick(&mut self, now: Instant) -> OsdOutcome {
        self.last_now = now;
        let mut outcome = OsdOutcome::default();
        if self.shown {
            if let Some(hide_at) = self.hide_at {
                if now >= hide_at {
                    self.shown = false;
                    self.hide_at = None;
                    self.exit_until = Some(hide_at + EXIT_DURATION);
                    self.card_margin
                        .retarget(HIDDEN_MARGIN, hide_at, CARD_ANIM_DURATION);
                    self.card_opacity
                        .retarget(0.0, hide_at, CARD_ANIM_DURATION);
                    self.card_scale
                        .retarget(HIDDEN_SCALE, hide_at, CARD_ANIM_DURATION);
                    outcome.redraw = true;
                }
            }
        }
        if self.held {
            if let Some(hold_until) = self.hold_until {
                if now >= hold_until {
                    let old_shown = self.held_value.clamp(0.0, 1.0);
                    self.held = false;
                    self.hold_until = None;
                    let clamped = self.last_clamped;
                    let new_shown = self.shown_from(clamped, now);
                    if !self.dragging {
                        let from = self.slider_visual.eval(now);
                        self.set_visual(from, new_shown, now);
                        if self.ready && new_shown != old_shown {
                            self.pulse(now);
                        }
                    }
                    outcome.redraw = true;
                }
            }
        }
        if self.waving {
            if let Some(hold_until) = self.wave_hold_until {
                if now >= hold_until {
                    self.waving = false;
                    self.wave_hold_until = None;
                    self.wave_fall = Some((hold_until, 1.0));
                    outcome.redraw = true;
                }
            }
        }
        if !self.waving && self.wave_fall.is_some() && self.wave_amount(now) <= WAVE_THRESHOLD {
            self.wave_fall = None;
            self.phase_origin = None;
            outcome.redraw = true;
        }
        if let Some(exit_until) = self.exit_until {
            if now >= exit_until {
                self.exit_until = None;
                if self.dragging {
                    outcome.slider_delta = -1;
                }
                self.dragging = false;
                self.drag_value = 0.0;
                self.held = false;
                self.held_value = 0.0;
                self.hold_until = None;
                self.ready = false;
                self.pressed_icon = false;
                self.waving = false;
                self.wave_hold_until = None;
                self.wave_rise_from = 0.0;
                self.wave_rise_start = now;
                self.wave_fall = None;
                self.phase_origin = None;
                self.slider_visual = ScalarAnim::fixed(self.last_clamped, now);
                self.card_margin = ScalarAnim::fixed(HIDDEN_MARGIN, now);
                self.card_opacity = ScalarAnim::fixed(0.0, now);
                self.card_scale = ScalarAnim::fixed(HIDDEN_SCALE, now);
                self.card_color = None;
                self.circle_color = None;
                self.icon_color = None;
                self.label_color = None;
                self.slider_primary_color = None;
                self.slider_remaining_color = None;
                outcome.destroy_surfaces = true;
                outcome.redraw = true;
            }
        }
        outcome
    }

    pub fn begin_enter(&mut self, now: Instant) {
        self.enter_pending = false;
        self.start_open(now);
    }

    pub fn enter_pending(&self) -> bool {
        self.enter_pending
    }

    pub fn visible(&self, now: Instant) -> bool {
        if self.enter_pending {
            return false;
        }
        if self.shown {
            return true;
        }
        self.exit_until.map_or(false, |until| now < until)
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.card_margin.active(now)
            || self.card_opacity.active(now)
            || self.card_scale.active(now)
            || (self.ready && !self.dragging && self.slider_visual.active(now))
            || self.card_color.as_ref().map_or(false, |anim| anim.active(now))
            || self.circle_color.as_ref().map_or(false, |anim| anim.active(now))
            || self.icon_color.as_ref().map_or(false, |anim| anim.active(now))
            || self.label_color.as_ref().map_or(false, |anim| anim.active(now))
            || self
                .slider_primary_color
                .as_ref()
                .map_or(false, |anim| anim.active(now))
            || self
                .slider_remaining_color
                .as_ref()
                .map_or(false, |anim| anim.active(now))
            || self.wave_animating(now)
    }

    fn wave_animating(&self, now: Instant) -> bool {
        if self.waving {
            if let Some(hold) = self.wave_hold_until {
                if now >= hold {
                    return wave_fall_eval(hold, 1.0, now) > WAVE_THRESHOLD;
                }
            }
            if now.saturating_duration_since(self.wave_rise_start) < WAVE_IN_DURATION {
                return true;
            }
            self.wave_amount(now) > WAVE_THRESHOLD
        } else if self.wave_fall.is_some() {
            self.wave_amount(now) > WAVE_THRESHOLD
        } else {
            false
        }
    }

    pub fn next_deadline(&self, now: Instant) -> Option<Duration> {
        let mut best: Option<Duration> = None;
        let mut consider = |deadline: Instant| {
            let remaining = deadline.saturating_duration_since(now);
            best = Some(best.map_or(remaining, |current| current.min(remaining)));
        };
        if self.shown {
            if let Some(hide_at) = self.hide_at {
                consider(hide_at);
            }
        }
        if let Some(exit_until) = self.exit_until {
            consider(exit_until);
        }
        for anim in [&self.card_margin, &self.card_opacity, &self.card_scale] {
            if anim.active(now) {
                consider(anim.end());
            }
        }
        for anim in [
            &self.card_color,
            &self.circle_color,
            &self.icon_color,
            &self.label_color,
            &self.slider_primary_color,
            &self.slider_remaining_color,
        ] {
            if let Some(anim) = anim.as_ref() {
                if anim.active(now) {
                    consider(anim.end());
                }
            }
        }
        if self.ready && !self.dragging && self.slider_visual.active(now) {
            consider(self.slider_visual.end());
        }
        if self.held {
            if let Some(hold_until) = self.hold_until {
                consider(hold_until);
            }
        }
        if self.waving {
            if let Some(hold_until) = self.wave_hold_until {
                consider(hold_until);
                if now >= hold_until {
                    consider(hold_until + WAVE_OUT_DURATION);
                }
            }
            let rise_end = self.wave_rise_start + WAVE_IN_DURATION;
            if now < rise_end {
                consider(rise_end);
            }
        } else if let Some((start, _)) = self.wave_fall {
            let end = start + WAVE_OUT_DURATION;
            if now < end {
                consider(end);
            } else {
                consider(now);
            }
        }
        best
    }

    pub fn mark_ready(&mut self) {
        self.ready = true;
    }

    pub fn card_rect(
        &self,
        surface_width: f32,
        surface_height: f32,
        now: Instant,
    ) -> (f32, f32, f32, f32) {
        let margin = self.card_margin.eval(now);
        let x = (surface_width - CARD_WIDTH) / 2.0;
        let y = surface_height - CARD_HEIGHT - margin;
        (x, y, CARD_WIDTH, CARD_HEIGHT)
    }

    pub fn card_opacity(&self, transparent: bool, now: Instant) -> f32 {
        if transparent {
            1.0
        } else {
            self.card_opacity.eval(now)
        }
    }

    pub fn card_scale(&self, transparent: bool, now: Instant) -> f32 {
        if transparent {
            1.0
        } else {
            self.card_scale.eval(now)
        }
    }

    fn resolve_colors(&mut self, alert: bool, theme: &Theme, now: Instant) -> CardColors {
        let muted = alert;
        let card = theme.surface_container.with_alpha(theme.surface_alpha());
        let circle = if muted {
            theme.error_container
        } else {
            theme.secondary_container
        };
        let icon = if muted {
            theme.on_error_container
        } else {
            theme.on_secondary_container
        };
        let label = if muted {
            theme.on_surface_variant
        } else {
            theme.primary
        };
        CardColors {
            card: animate_color(
                &mut self.card_color,
                card,
                now,
                COLOR_SHORT_DURATION,
                None,
            ),
            circle: animate_color(
                &mut self.circle_color,
                circle,
                now,
                COLOR_SHORT_DURATION,
                None,
            ),
            icon: animate_color(
                &mut self.icon_color,
                icon,
                now,
                COLOR_SHORT_DURATION,
                None,
            ),
            label: animate_color(
                &mut self.label_color,
                label,
                now,
                COLOR_SHORT_DURATION,
                None,
            ),
            slider_primary: animate_color(
                &mut self.slider_primary_color,
                theme.primary,
                now,
                COLOR_SLIDER_DURATION,
                Some(CURVE_SLIDER_EFFECTS),
            ),
            slider_remaining: animate_color(
                &mut self.slider_remaining_color,
                theme.secondary_container,
                now,
                COLOR_SLIDER_DURATION,
                Some(CURVE_SLIDER_EFFECTS),
            ),
        }
    }

    pub fn hit_at(&self, x: f32, y: f32) -> Option<OsdHit> {
        if (14.0..50.0).contains(&x) && (10.0..46.0).contains(&y) {
            Some(OsdHit::Icon)
        } else if (64.0..306.0).contains(&x) && (10.0..46.0).contains(&y) {
            Some(OsdHit::Slider)
        } else {
            None
        }
    }

    pub fn slider_shown(&self, value: f32, now: Instant) -> f32 {
        self.shown_from(value.clamp(0.0, 1.0), now)
    }

    pub fn slider_geometry(
        &self,
        width: f32,
        scale: f32,
        value: f32,
        now: Instant,
    ) -> SliderGeometry {
        let track_h = even(SLIDER_HEIGHT / 6.0, scale);
        let handle_w = even(SLIDER_HEIGHT / 9.0, scale);
        let handle_h = even(SLIDER_HEIGHT / 2.0, scale);
        let gap = snap(SLIDER_HEIGHT / 6.0, scale);
        let visual = self.visual_value(value, now);
        let clamped_x = (visual * width).clamp(0.0, width);
        let handle_x = snap(clamped_x - handle_w / 2.0, scale);
        let fill = (handle_x - gap).max(0.0);
        let remaining_x = handle_x + handle_w + gap;
        let remaining_opacity = (width - remaining_x).clamp(0.0, 16.0) / 16.0;
        SliderGeometry {
            track_h,
            handle_w,
            handle_h,
            gap,
            handle_x,
            fill,
            remaining_x,
            remaining_opacity,
        }
    }

    pub fn wave_amount(&self, now: Instant) -> f32 {
        if self.waving {
            if let Some(hold) = self.wave_hold_until {
                if now >= hold {
                    return wave_fall_eval(hold, 1.0, now);
                }
            }
            let elapsed = now.saturating_duration_since(self.wave_rise_start).as_secs_f32();
            let progress = (elapsed / WAVE_IN_DURATION.as_secs_f32()).clamp(0.0, 1.0);
            let eased = out_cubic(progress);
            return self.wave_rise_from + (1.0 - self.wave_rise_from) * eased;
        }
        self.wave_fall
            .map_or(0.0, |(start, from)| wave_fall_eval(start, from, now))
    }

    fn wave_phase(&self, now: Instant) -> f32 {
        if self.wave_amount(now) <= WAVE_THRESHOLD {
            return 0.0;
        }
        let origin = self.phase_origin.unwrap_or(self.wave_rise_start);
        let elapsed = now.saturating_duration_since(origin).as_secs_f32();
        let cycle = WAVE_CYCLE_DURATION.as_secs_f32();
        (elapsed / cycle).rem_euclid(1.0)
    }

    fn pointer_press(&mut self, x: f32, y: f32, value: f32, now: Instant) -> OsdOutcome {
        self.last_now = now;
        self.last_clamped = value.clamp(0.0, 1.0);
        match self.hit_at(x, y) {
            Some(OsdHit::Icon) => {
                self.pressed_icon = true;
                OsdOutcome::default()
            }
            Some(OsdHit::Slider) => {
                self.pressed_icon = false;
                self.drag_value = ((x - SLIDER_X) / SLIDER_WIDTH).clamp(0.0, 1.0);
                self.held = false;
                self.hold_until = None;
                self.dragging = true;
                self.hide_at = Some(now + HIDE_DELAY);
                self.raise_drag_wave(now);
                self.set_value_outcome(true, self.drag_value, 1)
            }
            None => {
                self.pressed_icon = false;
                OsdOutcome::default()
            }
        }
    }

    fn pointer_motion(&mut self, x: f32, value: f32, now: Instant) -> OsdOutcome {
        self.last_now = now;
        self.last_clamped = value.clamp(0.0, 1.0);
        if !self.dragging {
            return OsdOutcome::default();
        }
        self.drag_value = ((x - SLIDER_X) / SLIDER_WIDTH).clamp(0.0, 1.0);
        self.hide_at = Some(now + HIDE_DELAY);
        self.set_value_outcome(true, self.drag_value, 0)
    }

    fn pointer_release(&mut self, x: f32, y: f32, value: f32, now: Instant) -> OsdOutcome {
        self.last_now = now;
        let clamped = value.clamp(0.0, 1.0);
        self.last_clamped = clamped;
        if self.dragging {
            let drag = self.drag_value.clamp(0.0, 1.0);
            if (clamped - drag).abs() > HOLD_RELEASE {
                self.held = true;
                self.held_value = drag;
                self.hold_until = Some(now + HOLD_DURATION);
            } else {
                self.held = false;
                self.hold_until = None;
            }
            self.dragging = false;
            let target = self.shown_from(clamped, now);
            self.set_visual(drag, target, now);
            self.pulse(now);
            self.pressed_icon = false;
            OsdOutcome {
                redraw: true,
                slider_delta: -1,
                ..OsdOutcome::default()
            }
        } else {
            let clicked = self.pressed_icon && self.hit_at(x, y) == Some(OsdHit::Icon);
            self.pressed_icon = false;
            OsdOutcome {
                toggle_mute: clicked && self.kind == OsdKind::Volume,
                ..OsdOutcome::default()
            }
        }
    }

    pub fn pointer_cancel(&mut self) -> OsdOutcome {
        if self.dragging {
            let drag = self.drag_value.clamp(0.0, 1.0);
            self.dragging = false;
            self.drag_value = 0.0;
            self.held = false;
            self.held_value = 0.0;
            self.hold_until = None;
            let clamped = self.last_clamped;
            let target = self.shown_from(clamped, self.last_now);
            self.set_visual(drag, target, self.last_now);
            self.pulse(self.last_now);
            self.pressed_icon = false;
            OsdOutcome {
                redraw: true,
                slider_delta: -1,
                ..OsdOutcome::default()
            }
        } else {
            self.pressed_icon = false;
            OsdOutcome::default()
        }
    }

    fn wheel(&mut self, up: bool, value: f32, now: Instant) -> OsdOutcome {
        self.last_now = now;
        let clamped = value.clamp(0.0, 1.0);
        self.last_clamped = clamped;
        let from = self.visual_value(value, now);
        let base = if self.held_active(now) {
            self.held_value
        } else if self.dragging {
            self.drag_value
        } else {
            clamped
        };
        let delta = if up { WHEEL_STEP } else { -WHEEL_STEP };
        let next = (base + delta).clamp(0.0, 1.0);
        self.held = true;
        self.held_value = next;
        self.hold_until = Some(now + HOLD_DURATION);
        self.hide_at = Some(now + HIDE_DELAY);
        if !self.dragging {
            let target = self.shown_from(clamped, now);
            self.set_visual(from, target, now);
        }
        self.pulse(now);
        self.set_value_outcome(true, next, 0)
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn dismiss(&mut self, now: Instant) -> OsdOutcome {
        if !self.shown {
            return OsdOutcome::default();
        }
        self.shown = false;
        self.hide_at = None;
        self.exit_until = Some(now + EXIT_DURATION);
        self.card_margin
            .retarget(HIDDEN_MARGIN, now, CARD_ANIM_DURATION);
        self.card_opacity.retarget(0.0, now, CARD_ANIM_DURATION);
        self.card_scale
            .retarget(HIDDEN_SCALE, now, CARD_ANIM_DURATION);
        OsdOutcome {
            redraw: true,
            ..OsdOutcome::default()
        }
    }

    pub fn reset_hidden(&mut self, now: Instant) {
        self.shown = false;
        self.enter_pending = false;
        self.hide_at = None;
        self.exit_until = None;
        self.dragging = false;
        self.drag_value = 0.0;
        self.held = false;
        self.held_value = 0.0;
        self.hold_until = None;
        self.ready = false;
        self.pressed_icon = false;
        self.waving = false;
        self.wave_hold_until = None;
        self.wave_rise_from = 0.0;
        self.wave_rise_start = now;
        self.wave_fall = None;
        self.phase_origin = None;
        self.card_margin = ScalarAnim::fixed(HIDDEN_MARGIN, now);
        self.card_opacity = ScalarAnim::fixed(0.0, now);
        self.card_scale = ScalarAnim::fixed(HIDDEN_SCALE, now);
    }

    fn held_active(&self, now: Instant) -> bool {
        self.held && self.hold_until.map_or(true, |until| now < until)
    }

    fn shown_from(&self, clamped: f32, now: Instant) -> f32 {
        if self.dragging {
            self.drag_value.clamp(0.0, 1.0)
        } else if self.held_active(now) {
            self.held_value.clamp(0.0, 1.0)
        } else {
            clamped.clamp(0.0, 1.0)
        }
    }

    fn visual_value(&self, value: f32, now: Instant) -> f32 {
        if self.dragging {
            self.drag_value.clamp(0.0, 1.0)
        } else if !self.ready {
            self.shown_from(value.clamp(0.0, 1.0), now)
        } else {
            self.slider_visual.eval(now)
        }
    }

    fn set_visual(&mut self, from: f32, target: f32, now: Instant) {
        if self.ready {
            self.slider_visual = ScalarAnim {
                from,
                to: target,
                start: now,
                duration: SLIDER_ANIM_DURATION,
            };
        } else {
            self.slider_visual = ScalarAnim::fixed(target, now);
        }
    }

    fn pulse(&mut self, now: Instant) {
        let current = self.wave_amount(now);
        self.wave_rise_from = current;
        self.wave_rise_start = now;
        self.waving = true;
        self.wave_hold_until = Some(now + WAVE_HOLD_DURATION);
        self.wave_fall = None;
        if current <= WAVE_THRESHOLD || self.phase_origin.is_none() {
            self.phase_origin = Some(now);
        }
    }

    fn raise_drag_wave(&mut self, now: Instant) {
        let current = self.wave_amount(now);
        self.wave_rise_from = current;
        self.wave_rise_start = now;
        self.waving = true;
        self.wave_hold_until = None;
        self.wave_fall = None;
        if current <= WAVE_THRESHOLD || self.phase_origin.is_none() {
            self.phase_origin = Some(now);
        }
    }

    fn start_open(&mut self, now: Instant) {
        self.card_margin
            .retarget(SHOWN_MARGIN, now, CARD_ANIM_DURATION);
        self.card_opacity.retarget(1.0, now, CARD_ANIM_DURATION);
        self.card_scale.retarget(1.0, now, CARD_ANIM_DURATION);
    }
}

#[derive(Clone, Debug)]
pub struct VolumeOsd {
    inner: Osd,
}

impl VolumeOsd {
    pub fn new(now: Instant) -> Self {
        Self {
            inner: Osd::new(OsdKind::Volume, now),
        }
    }

    pub fn on_audio(
        &mut self,
        now: Instant,
        prev: &AudioState,
        next: &AudioState,
        locked: bool,
        control_open: bool,
        slider_drags: i64,
    ) -> VolumeOutcome {
        let prev_value = clamped_from_audio(prev);
        let next_value = clamped_from_audio(next);
        let changed = prev.vol != next.vol || prev.muted != next.muted;
        self.inner
            .on_change(now, prev_value, next_value, changed, locked, control_open, slider_drags)
    }

    pub fn pointer_press(
        &mut self,
        x: f32,
        y: f32,
        audio: &AudioState,
        now: Instant,
    ) -> VolumeOutcome {
        self.inner
            .pointer_press(x, y, clamped_from_audio(audio), now)
    }

    pub fn pointer_motion(
        &mut self,
        x: f32,
        audio: &AudioState,
        now: Instant,
    ) -> VolumeOutcome {
        self.inner.pointer_motion(x, clamped_from_audio(audio), now)
    }

    pub fn pointer_release(
        &mut self,
        x: f32,
        y: f32,
        audio: &AudioState,
        now: Instant,
    ) -> VolumeOutcome {
        self.inner
            .pointer_release(x, y, clamped_from_audio(audio), now)
    }

    pub fn wheel(&mut self, up: bool, audio: &AudioState, now: Instant) -> VolumeOutcome {
        self.inner.wheel(up, clamped_from_audio(audio), now)
    }

    #[cfg(test)]
    pub fn slider_shown(&self, audio: &AudioState, now: Instant) -> f32 {
        self.inner.slider_shown(clamped_from_audio(audio), now)
    }

    #[cfg(test)]
    pub fn slider_geometry(
        &self,
        width: f32,
        scale: f32,
        audio: &AudioState,
        now: Instant,
    ) -> SliderGeometry {
        self.inner
            .slider_geometry(width, scale, clamped_from_audio(audio), now)
    }
}

impl std::ops::Deref for VolumeOsd {
    type Target = Osd;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl std::ops::DerefMut for VolumeOsd {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

#[derive(Clone, Debug)]
pub struct BrightnessOsd {
    inner: Osd,
}

impl BrightnessOsd {
    pub fn new(now: Instant) -> Self {
        Self {
            inner: Osd::new(OsdKind::Brightness, now),
        }
    }

    pub fn on_brightness(
        &mut self,
        now: Instant,
        prev: f32,
        next: f32,
        available: bool,
        locked: bool,
        control_open: bool,
    ) -> OsdOutcome {
        let prev_value = clamped_brightness(prev);
        let next_value = clamped_brightness(next);
        let changed = available && (next_value - prev_value).abs() > 0.0005;
        self.inner
            .on_change(now, prev_value, next_value, changed, locked, control_open, 0)
    }

    pub fn pointer_press(
        &mut self,
        x: f32,
        y: f32,
        brightness: f32,
        now: Instant,
    ) -> OsdOutcome {
        self.inner
            .pointer_press(x, y, clamped_brightness(brightness), now)
    }

    pub fn pointer_motion(
        &mut self,
        x: f32,
        brightness: f32,
        now: Instant,
    ) -> OsdOutcome {
        self.inner
            .pointer_motion(x, clamped_brightness(brightness), now)
    }

    pub fn pointer_release(
        &mut self,
        x: f32,
        y: f32,
        brightness: f32,
        now: Instant,
    ) -> OsdOutcome {
        self.inner
            .pointer_release(x, y, clamped_brightness(brightness), now)
    }

    pub fn wheel(&mut self, up: bool, brightness: f32, now: Instant) -> OsdOutcome {
        self.inner
            .wheel(up, clamped_brightness(brightness), now)
    }
}

impl std::ops::Deref for BrightnessOsd {
    type Target = Osd;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl std::ops::DerefMut for BrightnessOsd {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

#[derive(Clone, Debug)]
pub struct KeyboardBrightnessOsd {
    inner: Osd,
}

impl KeyboardBrightnessOsd {
    pub fn new(now: Instant) -> Self {
        Self {
            inner: Osd::new(OsdKind::KeyboardBrightness, now),
        }
    }

    pub fn on_keyboard_brightness(
        &mut self,
        now: Instant,
        prev: f32,
        next: f32,
        available: bool,
        locked: bool,
        control_open: bool,
    ) -> OsdOutcome {
        let prev_value = clamped_brightness(prev);
        let next_value = clamped_brightness(next);
        let changed = available && (next_value - prev_value).abs() > 0.0005;
        self.inner
            .on_change(now, prev_value, next_value, changed, locked, control_open, 0)
    }

    pub fn pointer_press(
        &mut self,
        x: f32,
        y: f32,
        brightness: f32,
        now: Instant,
    ) -> OsdOutcome {
        self.inner
            .pointer_press(x, y, clamped_brightness(brightness), now)
    }

    pub fn pointer_motion(
        &mut self,
        x: f32,
        brightness: f32,
        now: Instant,
    ) -> OsdOutcome {
        self.inner
            .pointer_motion(x, clamped_brightness(brightness), now)
    }

    pub fn pointer_release(
        &mut self,
        x: f32,
        y: f32,
        brightness: f32,
        now: Instant,
    ) -> OsdOutcome {
        self.inner
            .pointer_release(x, y, clamped_brightness(brightness), now)
    }

    pub fn wheel(&mut self, up: bool, brightness: f32, now: Instant) -> OsdOutcome {
        self.inner
            .wheel(up, clamped_brightness(brightness), now)
    }
}

impl std::ops::Deref for KeyboardBrightnessOsd {
    type Target = Osd;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl std::ops::DerefMut for KeyboardBrightnessOsd {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

pub fn draw_volume_surface(
    audio: &AudioState,
    osd: &mut VolumeOsd,
    fonts: &Fonts,
    icons: &mut IconCache,
    theme: &Theme,
    surface_width: f32,
    surface_height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> Pixmap {
    let value = clamped_from_audio(audio);
    let alert = audio.muted || audio.vol <= 0;
    draw_osd_surface(
        value,
        audio.icon(),
        alert,
        &mut osd.inner,
        fonts,
        icons,
        theme,
        surface_width,
        surface_height,
        scale,
        now,
        reuse,
    )
}

pub fn draw_brightness_surface(
    brightness: f32,
    osd: &mut BrightnessOsd,
    fonts: &Fonts,
    icons: &mut IconCache,
    theme: &Theme,
    surface_width: f32,
    surface_height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> Pixmap {
    let value = clamped_brightness(brightness);
    let icon = crate::bar::control_center::brightness_icon(value);
    draw_osd_surface(
        value,
        icon,
        false,
        &mut osd.inner,
        fonts,
        icons,
        theme,
        surface_width,
        surface_height,
        scale,
        now,
        reuse,
    )
}

pub fn draw_keyboard_brightness_surface(
    brightness: f32,
    osd: &mut KeyboardBrightnessOsd,
    fonts: &Fonts,
    icons: &mut IconCache,
    theme: &Theme,
    surface_width: f32,
    surface_height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> Pixmap {
    let value = clamped_brightness(brightness);
    draw_osd_surface(
        value,
        "keyboard",
        false,
        &mut osd.inner,
        fonts,
        icons,
        theme,
        surface_width,
        surface_height,
        scale,
        now,
        reuse,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_osd_surface(
    value: f32,
    icon: &str,
    alert: bool,
    osd: &mut Osd,
    fonts: &Fonts,
    icons: &mut IconCache,
    theme: &Theme,
    surface_width: f32,
    surface_height: f32,
    scale: f32,
    now: Instant,
    reuse: Option<Pixmap>,
) -> Pixmap {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let pw = (surface_width * s).round().max(1.0) as u32;
    let ph = (surface_height * s).round().max(1.0) as u32;
    let mut surface = match reuse {
        Some(pixmap) if pixmap.width() == pw && pixmap.height() == ph => pixmap,
        _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
    };
    surface.fill(tiny_skia::Color::TRANSPARENT);
    let colors = osd.resolve_colors(alert, theme, now);
    let geometry = osd.slider_geometry(SLIDER_WIDTH, s, value, now);
    let wave_amount = osd.wave_amount(now);
    let wave_phase = osd.wave_phase(now);
    let shown = osd.slider_shown(value, now);
    let label = format!(
        "{}",
        (shown.clamp(0.0, 1.0) * 100.0).round().max(0.0) as i32
    );
    let cw = (CARD_WIDTH * s).round().max(1.0) as u32;
    let ch = (CARD_HEIGHT * s).round().max(1.0) as u32;
    let card_pixmap = Pixmap::new(cw, ch).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    let radius = theme.shape_extra_large();
    let mut painter = Painter::new_on_existing(card_pixmap, s, fonts, icons);
    painter.fill_rrect(
        0.0,
        0.0,
        CARD_WIDTH,
        CARD_HEIGHT,
        radius,
        colors.card,
    );
    painter.stroke_rrect(
        0.0,
        0.0,
        CARD_WIDTH,
        CARD_HEIGHT,
        radius,
        1.0 / s,
        theme.outline_variant_role,
    );
    let card_inner_w = (cw as f32 - 2.0).max(1.0);
    let card_inner_h = (ch as f32 - 2.0).max(1.0);
    painter.set_clip_rounded(
        1.0,
        1.0,
        card_inner_w,
        card_inner_h,
        1.0,
        1.0,
        card_inner_w,
        card_inner_h,
        (radius * s - 1.0).max(0.0),
    );
    painter.fill_rrect(14.0, 10.0, 36.0, 36.0, radius, colors.circle);
    painter.draw_material_icon(icon, 32.0, 28.0, 20.0, colors.icon);
    let cy = 10.0 + SLIDER_HEIGHT / 2.0;
    let rem_w = (SLIDER_WIDTH - geometry.remaining_x).max(0.0);
    if rem_w > 0.0 && geometry.remaining_opacity > 0.0 {
        let remaining = Color {
            a: (colors.slider_remaining.a as f32 * geometry.remaining_opacity)
                .round()
                .clamp(0.0, 255.0) as u8,
            ..colors.slider_remaining
        };
        painter.fill_rrect(
            SLIDER_X + geometry.remaining_x,
            cy - geometry.track_h / 2.0,
            rem_w,
            geometry.track_h,
            theme.shape_full(),
            remaining,
        );
    }
    if geometry.fill > 0.0 {
        if wave_amount >= 0.01 {
            let pad = geometry.track_h / 2.0;
            let end = geometry.fill - pad;
            let span = SLIDER_WIDTH.max(1.0);
            let amplitude = wave_amount * 2.2;
            let mut points: Vec<(f32, f32)> = Vec::new();
            if end <= pad {
                points.push((SLIDER_X + pad, cy));
            } else {
                let step = ((end - pad) / 40.0).clamp(2.0, 4.0);
                let mut px = pad;
                while px < end {
                    let angle = 5.0 * std::f32::consts::TAU * px / span
                        + wave_phase * std::f32::consts::TAU;
                    points.push((SLIDER_X + px, cy + amplitude * angle.sin()));
                    px += step;
                }
                let angle = 5.0 * std::f32::consts::TAU * end / span
                    + wave_phase * std::f32::consts::TAU;
                points.push((SLIDER_X + end, cy + amplitude * angle.sin()));
            }
            if points.len() >= 2 {
                painter.stroke_polyline(&points, geometry.track_h, theme.primary);
            }
        } else {
            painter.fill_rrect(
                SLIDER_X,
                cy - geometry.track_h / 2.0,
                geometry.fill,
                geometry.track_h,
                theme.shape_full(),
                colors.slider_primary,
            );
        }
    }
    painter.fill_rrect(
        SLIDER_X + geometry.handle_x,
        cy - geometry.handle_h / 2.0,
        geometry.handle_w,
        geometry.handle_h,
        theme.shape_full(),
        colors.slider_primary,
    );
    let label_w = painter.text_width(&label, 14.0);
    painter.draw_text_left(&label, 360.0 - label_w, 28.0, 14.0, colors.label);
    let card = painter.into_pixmap();
    let (card_x, card_y, _, _) = osd.card_rect(surface_width, surface_height, now);
    let k = osd.card_scale(theme.transparent, now);
    let opacity = osd.card_opacity(theme.transparent, now);
    let card_w = card.width() as f32;
    let card_h = card.height() as f32;
    let base_x = card_x * s + card_w / 2.0;
    let base_y = card_y * s + card_h;
    let tx = base_x - k * card_w / 2.0;
    let ty = base_y - k * card_h;
    let transform = Transform::from_row(k, 0.0, 0.0, k, tx, ty);
    let paint = PixmapPaint {
        opacity,
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    surface
        .as_mut()
        .draw_pixmap(0, 0, card.as_ref(), &paint, transform, None);
    surface
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(vol: i32, muted: bool) -> AudioState {
        AudioState { vol, muted, has_streams: true, ..Default::default() }
    }

    #[test]
    fn trigger_gates_and_change_kind_match_qml() {
        let t0 = Instant::now();
        let mut osd = VolumeOsd::new(t0);
        let armed = t0 + Duration::from_millis(1500);
        let mut out = osd.on_audio(
            armed - Duration::from_millis(1),
            &audio(50, false),
            &audio(55, false),
            false,
            false,
            0,
        );
        assert!(!out.show_surfaces && !out.redraw && !out.play_sound);
        out = osd.on_audio(armed, &audio(50, false), &audio(55, false), true, false, 0);
        assert!(!out.show_surfaces && !out.play_sound);
        out = osd.on_audio(armed, &audio(50, false), &audio(55, false), false, true, 0);
        assert!(!out.show_surfaces && !out.play_sound);
        let mut streams = audio(50, false);
        streams.has_streams = false;
        out = osd.on_audio(armed, &streams, &audio(50, false), false, false, 0);
        assert!(!out.show_surfaces && !out.play_sound);
        out = osd.on_audio(armed, &audio(50, false), &audio(55, false), false, false, 1);
        assert!(out.show_surfaces && out.redraw);
        assert!(osd.enter_pending());
        assert!(!out.play_sound);
    }

    #[test]
    fn trigger_cancels_exit_and_respects_1800_520_timers() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = VolumeOsd::new(t0);
        let out = osd.on_audio(start, &audio(10, false), &audio(20, false), false, false, 0);
        assert!(out.show_surfaces && out.play_sound);
        assert!(!osd.visible(start));
        osd.begin_enter(start);
        assert!(osd.visible(start));
        let hide_at = start + Duration::from_millis(1800);
        assert!(!osd.tick(hide_at - Duration::from_millis(1)).redraw);
        assert!(osd.tick(hide_at).redraw);
        assert!(osd.visible(hide_at));
        assert!(osd.visible(hide_at + Duration::from_millis(519)));
        let retrigger = hide_at + Duration::from_millis(100);
        let out = osd.on_audio(retrigger, &audio(20, false), &audio(30, false), false, false, 0);
        assert!(out.redraw);
        assert!(osd.tick(hide_at + Duration::from_millis(520)).destroy_surfaces == false);
        let new_hide = retrigger + Duration::from_millis(1800);
        assert!(osd.visible(new_hide));
        assert!(!osd.tick(new_hide).destroy_surfaces);
        let done = osd.tick(new_hide + Duration::from_millis(520));
        assert!(done.destroy_surfaces && done.redraw);
        assert!(!osd.visible(new_hide + Duration::from_millis(520)));
    }

    #[test]
    fn sound_debounces_150ms_and_rearms() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = VolumeOsd::new(t0);
        assert!(osd.on_audio(start, &audio(10, false), &audio(20, false), false, false, 0).play_sound);
        assert!(!osd.on_audio(start + Duration::from_millis(100), &audio(20, false), &audio(30, false), false, false, 0).play_sound);
        assert!(osd.on_audio(start + Duration::from_millis(150), &audio(30, false), &audio(40, false), false, false, 0).play_sound);
    }

    fn card_x_for_slider(v: f32) -> f32 {
        64.0 + v * 242.0
    }

    fn shown_osd(t0: Instant) -> VolumeOsd {
        let start = t0 + Duration::from_millis(1500);
        let mut osd = VolumeOsd::new(t0);
        osd.on_audio(start, &audio(49, false), &audio(50, false), false, false, 0);
        osd.begin_enter(start);
        osd.mark_ready();
        osd
    }

    #[test]
    fn slider_geometry_matches_cslider_36px_metrics() {
        let t0 = Instant::now();
        let osd = VolumeOsd::new(t0);
        let g = osd.slider_geometry(242.0, 1.0, &audio(50, false), t0);
        assert_eq!((g.track_h, g.handle_w, g.handle_h, g.gap), (6.0, 4.0, 18.0, 6.0));
        assert_eq!((g.handle_x, g.fill, g.remaining_x), (119.0, 113.0, 129.0));
        assert_eq!(g.remaining_opacity, 1.0);
        let scaled = osd.slider_geometry(242.0, 1.5, &audio(50, false), t0);
        assert!((scaled.track_h - 6.6667).abs() < 0.01);
        assert!((scaled.handle_h - 18.6667).abs() < 0.01);
        let end = osd.slider_geometry(242.0, 1.0, &audio(100, false), t0);
        assert_eq!(end.remaining_opacity, 0.0);
    }

    #[test]
    fn drag_motion_release_and_cancel_emit_ordered_commands() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = shown_osd(t0);
        let out = osd.pointer_press(card_x_for_slider(0.25), 28.0, &audio(50, false), start + Duration::from_millis(10));
        assert_eq!(out.set_volume, Some(25));
        assert_eq!(out.slider_delta, 1);
        assert!(out.redraw);
        assert_eq!(outcome_messages(&out), vec![
            serde_json::json!({"op": "ui.control.sliderDrags", "delta": 1}),
            serde_json::json!({"op": "audio.setVol", "value": 25})
        ]);
        let out = osd.pointer_motion(card_x_for_slider(0.75), &audio(50, false), start + Duration::from_millis(20));
        assert_eq!((out.set_volume, out.slider_delta), (Some(75), 0));
        let out = osd.pointer_release(card_x_for_slider(0.75), 28.0, &audio(50, false), start + Duration::from_millis(30));
        assert_eq!(out.slider_delta, -1);
        assert_eq!(outcome_messages(&out), vec![serde_json::json!({"op": "ui.control.sliderDrags", "delta": -1})]);
        assert!(!osd.is_dragging());
        assert_eq!(osd.slider_shown(&audio(50, false), start + Duration::from_millis(2500)), 0.75);
        assert_eq!(osd.slider_shown(&audio(50, false), start + Duration::from_millis(2530)), 0.5);
        osd.pointer_press(card_x_for_slider(0.4), 28.0, &audio(50, false), start + Duration::from_millis(3000));
        let cancel = osd.pointer_cancel();
        assert_eq!(cancel.slider_delta, -1);
        assert!(!osd.is_dragging());
    }

    #[test]
    fn icon_click_wheel_and_wave_timing_match_qml() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = shown_osd(t0);
        assert_eq!(osd.hit_at(30.0, 28.0), Some(VolumeHit::Icon));
        assert_eq!(osd.hit_at(card_x_for_slider(0.5), 28.0), Some(VolumeHit::Slider));
        assert_eq!(osd.hit_at(350.0, 28.0), None);
        assert!(!osd.pointer_press(30.0, 28.0, &audio(50, false), start).toggle_mute);
        assert!(osd.pointer_release(30.0, 28.0, &audio(50, false), start).toggle_mute);
        let no_click = osd.pointer_press(30.0, 28.0, &audio(50, false), start);
        assert!(!no_click.toggle_mute);
        assert!(!osd.pointer_release(90.0, 28.0, &audio(50, false), start).toggle_mute);
        let out = osd.wheel(true, &audio(50, false), start);
        assert_eq!(out.set_volume, Some(55));
        let out = osd.wheel(true, &audio(50, false), start);
        assert_eq!(out.set_volume, Some(60));
        let mut wave = shown_osd(t0);
        let change = start + Duration::from_millis(100);
        wave.on_audio(change, &audio(50, false), &audio(60, false), false, false, 0);
        assert!(wave.wave_amount(change + Duration::from_millis(180)) > 0.99);
        assert!(wave.wave_amount(change + Duration::from_millis(420)) > 0.99);
        assert!(wave.wave_amount(change + Duration::from_millis(600)) < 0.01);
        assert!(!wave.animating(change + Duration::from_millis(700)));
    }

    #[test]
    fn card_motion_and_scale_follow_500ms_default_spatial() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = VolumeOsd::new(t0);
        osd.on_audio(start, &audio(50, false), &audio(55, false), false, false, 0);
        assert_eq!(osd.card_rect(380.0, 200.0, start), (0.0, 220.0, 380.0, 56.0));
        osd.begin_enter(start);
        let (_x, y_start, _, _) = osd.card_rect(380.0, 200.0, start);
        assert!((y_start - 220.0).abs() < 0.01);
        assert_eq!(osd.card_opacity(false, start), 0.0);
        assert_eq!(osd.card_scale(false, start), 0.94);
        let (_x, y_mid, _, _) = osd.card_rect(380.0, 200.0, start + Duration::from_millis(250));
        assert!(y_mid < 80.0 && y_mid > 78.0);
        let (_x, y_end, _, _) = osd.card_rect(380.0, 200.0, start + Duration::from_millis(500));
        assert!((y_end - 80.0).abs() < 0.01);
        assert_eq!(osd.card_opacity(false, start + Duration::from_millis(500)), 1.0);
        assert_eq!(osd.card_scale(false, start + Duration::from_millis(500)), 1.0);
        assert_eq!(osd.card_opacity(true, start), 1.0);
        assert_eq!(osd.card_scale(true, start), 1.0);
    }

    #[test]
    fn card_exit_runs_500ms_before_surfaces_destroy_at_520() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = VolumeOsd::new(t0);
        osd.on_audio(start, &audio(50, false), &audio(55, false), false, false, 0);
        osd.begin_enter(start);
        let hide_at = start + Duration::from_millis(1800);
        assert!(osd.tick(hide_at).redraw);
        let (_, y0, _, _) = osd.card_rect(380.0, 200.0, hide_at);
        assert!((y0 - 80.0).abs() < 0.01);
        assert_eq!(osd.card_opacity(false, hide_at), 1.0);
        let (_, y_mid, _, _) = osd.card_rect(380.0, 200.0, hide_at + Duration::from_millis(250));
        assert!(y_mid > 220.0 && y_mid < 222.0);
        let (_, y_end, _, _) = osd.card_rect(380.0, 200.0, hide_at + Duration::from_millis(500));
        assert!((y_end - 220.0).abs() < 0.01);
        assert_eq!(osd.card_opacity(false, hide_at + Duration::from_millis(500)), 0.0);
        assert_eq!(osd.card_scale(false, hide_at + Duration::from_millis(500)), 0.94);
        assert!(osd.tick(hide_at + Duration::from_millis(520)).destroy_surfaces);
    }

    #[test]
    fn muted_zero_volume_draws_error_circle_with_low_icon_and_animates_colors() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let fonts = Fonts::load();
        let mut icons = IconCache::new("sharkshell-material".to_string());
        let mut osd = VolumeOsd::new(t0);
        let unmuted = audio(50, false);
        osd.on_audio(start, &audio(49, false), &unmuted, false, false, 0);
        osd.begin_enter(start);
        osd.mark_ready();
        let theme = Theme::default();
        let at = start + Duration::from_millis(500);
        let old = draw_volume_surface(&unmuted, &mut osd, &fonts, &mut icons, &theme, 380.0, 200.0, 1.0, at, None);
        let p = old.pixel(17, 108).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (0x4d, 0x4b, 0x4d));
        let changed = start + Duration::from_millis(501);
        let muted = audio(0, false);
        osd.on_audio(changed, &unmuted, &muted, false, false, 0);
        assert_eq!(muted.icon(), "audio-volume-low");
        let early = draw_volume_surface(&muted, &mut osd, &fonts, &mut icons, &theme, 380.0, 200.0, 1.0, changed, None);
        assert!(osd.animating(changed));
        let p = early.pixel(17, 108).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (0x4d, 0x4b, 0x4d));
        let done = changed + Duration::from_millis(150);
        let final_pix = draw_volume_surface(&muted, &mut osd, &fonts, &mut icons, &theme, 380.0, 200.0, 1.0, done, None);
        let p = final_pix.pixel(17, 108).unwrap();
        assert_eq!((p.red(), p.green(), p.blue()), (0x93, 0x00, 0x0a));
    }

    #[test]
    fn teardown_while_dragging_releases_slider_drag() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = shown_osd(t0);
        let press = osd.pointer_press(
            card_x_for_slider(0.4),
            28.0,
            &audio(50, false),
            start,
        );
        assert_eq!(press.slider_delta, 1);
        let hide_at = start + Duration::from_millis(1800);
        osd.tick(hide_at);
        let done = osd.tick(hide_at + Duration::from_millis(520));
        assert!(done.destroy_surfaces);
        assert_eq!(done.slider_delta, -1);
        assert!(!osd.is_dragging());
        assert_eq!(
            osd.tick(hide_at + Duration::from_millis(521)).slider_delta,
            0
        );
    }

    #[test]
    fn volume_sound_script_matches_qml_lookup() {
        assert!(VOLUME_SOUND_SCRIPT.contains("sounds/freedesktop/stereo/audio-volume-change.oga"));
        assert!(VOLUME_SOUND_SCRIPT.contains("XDG_DATA_DIRS"));
        assert!(VOLUME_SOUND_SCRIPT.contains("pw-play"));
        assert!(VOLUME_SOUND_SCRIPT.contains("paplay"));
    }

    #[test]
    fn brightness_trigger_drag_wheel_and_icon_click_are_silent() {
        let t0 = Instant::now();
        let armed = t0 + Duration::from_millis(1500);
        let mut osd = BrightnessOsd::new(t0);
        let out = osd.on_brightness(
            armed - Duration::from_millis(1),
            0.2,
            0.3,
            true,
            false,
            false,
        );
        assert!(!out.show_surfaces && !out.play_sound);
        let out = osd.on_brightness(armed, 0.2, 0.3, false, false, false);
        assert!(!out.show_surfaces);
        let out = osd.on_brightness(armed, 0.2, 0.3, true, true, false);
        assert!(!out.show_surfaces);
        let out = osd.on_brightness(armed, 0.2, 0.3, true, false, true);
        assert!(!out.show_surfaces);
        let out = osd.on_brightness(armed, 0.2, 0.3, true, false, false);
        assert!(out.show_surfaces && out.redraw && !out.play_sound);
        assert!(osd.enter_pending());
        osd.begin_enter(armed);
        osd.mark_ready();
        assert_eq!(osd.hit_at(30.0, 28.0), Some(OsdHit::Icon));
        let press = osd.pointer_press(30.0, 28.0, 0.3, armed);
        assert!(!press.toggle_mute && !press.redraw);
        let release = osd.pointer_release(30.0, 28.0, 0.3, armed);
        assert!(!release.toggle_mute && !release.redraw);
        let press = osd.pointer_press(
            card_x_for_slider(0.25),
            28.0,
            0.3,
            armed + Duration::from_millis(10),
        );
        assert_eq!(press.set_brightness, Some(0.25));
        assert_eq!(press.set_volume, None);
        assert_eq!(press.slider_delta, 1);
        assert_eq!(
            outcome_messages(&press),
            vec![
                serde_json::json!({"op": "ui.control.sliderDrags", "delta": 1}),
                serde_json::json!({"op": "brightness.set", "value": 0.25})
            ]
        );
        let motion = osd.pointer_motion(
            card_x_for_slider(0.6),
            0.3,
            armed + Duration::from_millis(20),
        );
        assert!((motion.set_brightness.unwrap() - 0.6).abs() < 0.001);
        let release = osd.pointer_release(
            card_x_for_slider(0.6),
            28.0,
            0.3,
            armed + Duration::from_millis(30),
        );
        assert_eq!(release.slider_delta, -1);
        let wheel = osd.wheel(true, 0.3, armed + Duration::from_millis(40));
        assert!((wheel.set_brightness.unwrap() - 0.65).abs() < 0.001);
    }

    #[test]
    fn keyboard_brightness_trigger_drag_wheel_and_icon_click_are_silent() {
        let t0 = Instant::now();
        let armed = t0 + Duration::from_millis(1500);
        let mut osd = KeyboardBrightnessOsd::new(t0);
        let out = osd.on_keyboard_brightness(
            armed - Duration::from_millis(1),
            0.0,
            0.5,
            true,
            false,
            false,
        );
        assert!(!out.show_surfaces && !out.play_sound);
        let out = osd.on_keyboard_brightness(armed, 0.0, 0.5, false, false, false);
        assert!(!out.show_surfaces);
        let out = osd.on_keyboard_brightness(armed, 0.0, 0.5, true, true, false);
        assert!(!out.show_surfaces);
        let out = osd.on_keyboard_brightness(armed, 0.0, 0.5, true, false, true);
        assert!(!out.show_surfaces);
        let out = osd.on_keyboard_brightness(armed, 0.0, 0.5, true, false, false);
        assert!(out.show_surfaces && out.redraw && !out.play_sound);
        assert!(osd.enter_pending());
        osd.begin_enter(armed);
        osd.mark_ready();
        assert_eq!(osd.hit_at(30.0, 28.0), Some(OsdHit::Icon));
        let press = osd.pointer_press(30.0, 28.0, 0.5, armed);
        assert!(!press.toggle_mute && !press.redraw);
        let release = osd.pointer_release(30.0, 28.0, 0.5, armed);
        assert!(!release.toggle_mute && !release.redraw);
        let press = osd.pointer_press(
            card_x_for_slider(0.25),
            28.0,
            0.5,
            armed + Duration::from_millis(10),
        );
        assert_eq!(press.set_keyboard_brightness, Some(0.25));
        assert_eq!(press.set_brightness, None);
        assert_eq!(press.set_volume, None);
        assert_eq!(press.slider_delta, 1);
        assert_eq!(
            outcome_messages(&press),
            vec![
                serde_json::json!({"op": "ui.control.sliderDrags", "delta": 1}),
                serde_json::json!({"op": "keyboard_brightness.set", "value": 0.25})
            ]
        );
        let motion = osd.pointer_motion(
            card_x_for_slider(0.6),
            0.5,
            armed + Duration::from_millis(20),
        );
        assert!((motion.set_keyboard_brightness.unwrap() - 0.6).abs() < 0.001);
        let release = osd.pointer_release(
            card_x_for_slider(0.6),
            28.0,
            0.5,
            armed + Duration::from_millis(30),
        );
        assert_eq!(release.slider_delta, -1);
        let wheel = osd.wheel(true, 0.5, armed + Duration::from_millis(40));
        assert!((wheel.set_keyboard_brightness.unwrap() - 0.65).abs() < 0.001);
    }

    #[test]
    fn lock_osd_dismiss_and_reset_hide_without_surfaces() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_millis(1500);
        let mut osd = VolumeOsd::new(t0);
        let out = osd.on_audio(start, &audio(10, false), &audio(20, false), false, false, 0);
        assert!(out.show_surfaces);
        osd.begin_enter(start);
        assert!(osd.visible(start));
        let out = osd.dismiss(start);
        assert!(out.redraw && !out.destroy_surfaces);
        assert!(osd.visible(start));
        let done = osd.tick(start + Duration::from_millis(520));
        assert!(done.destroy_surfaces && done.redraw);
        assert!(!osd.visible(start + Duration::from_millis(520)));
        let out = osd.on_audio(start + Duration::from_millis(600), &audio(20, false), &audio(30, false), false, false, 0);
        assert!(out.show_surfaces);
        osd.reset_hidden(start + Duration::from_millis(600));
        assert!(!osd.visible(start + Duration::from_millis(600)));
        assert!(!osd.animating(start + Duration::from_millis(600)));
    }

}
