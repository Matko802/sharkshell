use std::time::{Duration, Instant};

use crate::bar::model::AudioState;

pub const CARD_WIDTH: f32 = 380.0;
pub const CARD_HEIGHT: f32 = 56.0;
pub const SURFACE_WIDTH: f32 = 380.0;
pub const SURFACE_HEIGHT: f32 = 200.0;

const ARM_DELAY: Duration = Duration::from_millis(1500);
const HIDE_DELAY: Duration = Duration::from_millis(1800);
const EXIT_DURATION: Duration = Duration::from_millis(520);
const SOUND_DEBOUNCE: Duration = Duration::from_millis(150);
const CARD_ANIM_DURATION: Duration = Duration::from_millis(500);
const CURVE_DEFAULT_SPATIAL: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];
const SHOWN_MARGIN: f32 = 64.0;
const HIDDEN_MARGIN: f32 = -(CARD_HEIGHT + 20.0);
const HIDDEN_SCALE: f32 = 0.94;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeHit {
    Icon,
    Slider,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeOutcome {
    pub redraw: bool,
    pub show_surfaces: bool,
    pub destroy_surfaces: bool,
    pub play_sound: bool,
    pub set_volume: Option<i32>,
    pub toggle_mute: bool,
    pub slider_delta: i64,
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

#[derive(Clone, Debug)]
pub struct VolumeOsd {
    arm_at: Instant,
    shown: bool,
    enter_pending: bool,
    hide_at: Option<Instant>,
    exit_until: Option<Instant>,
    last_sound: Option<Instant>,
    card_margin: ScalarAnim,
    card_opacity: ScalarAnim,
    card_scale: ScalarAnim,
}

impl VolumeOsd {
    pub fn new(now: Instant) -> Self {
        VolumeOsd {
            arm_at: now + ARM_DELAY,
            shown: false,
            enter_pending: false,
            hide_at: None,
            exit_until: None,
            last_sound: None,
            card_margin: ScalarAnim::fixed(HIDDEN_MARGIN, now),
            card_opacity: ScalarAnim::fixed(0.0, now),
            card_scale: ScalarAnim::fixed(HIDDEN_SCALE, now),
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
        let changed = prev.vol != next.vol || prev.muted != next.muted;
        if now < self.arm_at || locked || control_open || !changed {
            return VolumeOutcome::default();
        }
        let was_visible = self.visible(now);
        self.shown = true;
        self.hide_at = Some(now + HIDE_DELAY);
        self.exit_until = None;
        if !was_visible {
            self.enter_pending = true;
        } else {
            self.start_open(now);
        }
        let play_sound = slider_drags == 0
            && self
                .last_sound
                .map_or(true, |last| now.saturating_duration_since(last) >= SOUND_DEBOUNCE);
        if play_sound {
            self.last_sound = Some(now);
        }
        VolumeOutcome {
            redraw: true,
            show_surfaces: true,
            play_sound,
            ..VolumeOutcome::default()
        }
    }

    pub fn tick(&mut self, now: Instant) -> VolumeOutcome {
        let mut outcome = VolumeOutcome::default();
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
        if let Some(exit_until) = self.exit_until {
            if now >= exit_until {
                self.exit_until = None;
                self.card_margin = ScalarAnim::fixed(HIDDEN_MARGIN, now);
                self.card_opacity = ScalarAnim::fixed(0.0, now);
                self.card_scale = ScalarAnim::fixed(HIDDEN_SCALE, now);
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
        best
    }

    pub fn mark_ready(&mut self) {}

    fn start_open(&mut self, now: Instant) {
        self.card_margin
            .retarget(SHOWN_MARGIN, now, CARD_ANIM_DURATION);
        self.card_opacity.retarget(1.0, now, CARD_ANIM_DURATION);
        self.card_scale.retarget(1.0, now, CARD_ANIM_DURATION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(vol: i32, muted: bool) -> AudioState {
        AudioState { vol, muted, has_streams: true }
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
}
