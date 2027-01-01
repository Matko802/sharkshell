use std::fs;
use std::process::Child;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use calloop::channel;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

use super::render::lock_background;
use super::super::draw::Painter;
use super::super::icons::{Fonts, IconCache};
use super::super::model::{Color, DaemonState};
use super::super::AppEvent;
use crate::gpu::{self, Command as GpuCommand, TextureKey};
use crate::wallpaper_media::{
    blur_pixmap, current_source, draw_pixmap_cover, load_media_without_overviews,
    push_pixmap_scene, rgba_into_pixmap, spawn_video, video_decode_size, LoadedMedia, Media,
    MediaKind, StaticSource, VideoEvent,
};

pub(crate) const MAX_BLUR_RADIUS: f32 = 32.0;
pub(crate) const BLUR_DURATION: Duration = Duration::from_millis(400);
pub(crate) const SCRIM_ALPHA: u8 = 64;
pub(crate) const LIQUID_TICK_MS: f64 = 66.0;
pub(crate) const LIQUID_CROSSFADE_MS: f64 = 1000.0;
pub(crate) const LIQUID_ROTATION_PERIOD_MS: f64 = 8_190_000.0;
const BLUR_REFRESH_INTERVAL: Duration = Duration::from_millis(200);
const PERIOD_A_MS: f64 = 130_000.0;
const PERIOD_B_MS: f64 = 90_000.0;
const PERIOD_C_MS: f64 = 70_000.0;
const BLUR_EPSILON: f32 = 0.01;
const SHARP_LAYER_ID: u64 = 0;
const BLURRED_LAYER_ID: u64 = 1;
const BLURRED_FROM_LAYER_ID: u64 = 2;

pub(crate) fn effective_path(state: &DaemonState) -> &str {
    if !state.wallpaper_lock_path.is_empty() {
        &state.wallpaper_lock_path
    } else {
        &state.wallpaper_path
    }
}

pub(crate) fn effective_position(state: &DaemonState) -> (f32, f32) {
    (
        (state.wallpaper_lock_pos_x as f32).clamp(0.0, 1.0),
        (state.wallpaper_lock_pos_y as f32).clamp(0.0, 1.0),
    )
}

pub(crate) fn scrim_alpha(state: &DaemonState) -> u8 {
    if effective_path(state).is_empty() {
        0
    } else {
        SCRIM_ALPHA
    }
}

pub(crate) fn liquid_active(state: &DaemonState) -> bool {
    state.vis_follow_music
        && !state.theme.cover_path.is_empty()
        && state.wallpaper_lock_path.is_empty()
}

pub(crate) fn media_playing(state: &DaemonState) -> bool {
    state
        .media_current
        .as_ref()
        .map(|media| media.is_playing)
        .unwrap_or(false)
}

pub(crate) fn clamp_blur_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        radius.clamp(0.0, MAX_BLUR_RADIUS)
    } else {
        0.0
    }
}

pub(crate) fn blur_size(width: u32, height: u32) -> (u32, u32) {
    (
        ((width as f32 / 2.0).round() as u32).max(1),
        ((height as f32 / 2.0).round() as u32).max(1),
    )
}

pub(crate) fn blur_sigma(radius: f32) -> f32 {
    let radius = clamp_blur_radius(radius);
    if radius <= 0.0 {
        0.0
    } else {
        (radius + 1.0) / 3.3333
    }
}

pub(crate) fn out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub(crate) fn liquid_ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let mut t = x;
    for _ in 0..8 {
        let mt = 1.0 - t;
        let cx = 3.0 * mt * mt * t * 0.4 + 3.0 * mt * t * t * 0.2 + t * t * t;
        let dx =
            3.0 * mt * mt * 0.4 + 6.0 * mt * t * (0.2 - 0.4) + 3.0 * t * t * (1.0 - 0.2);
        if dx.abs() < 0.00001 {
            break;
        }
        t = (t - (cx - x) / dx).clamp(0.0, 1.0);
    }
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn liquid_trig(rotation_ms: f64) -> ([f32; 3], [f32; 3]) {
    let t = rotation_ms.rem_euclid(LIQUID_ROTATION_PERIOD_MS);
    let a0 = -2.0 * std::f64::consts::PI * (t % PERIOD_A_MS) / PERIOD_A_MS;
    let a1 = 2.0 * std::f64::consts::PI * (t % PERIOD_B_MS) / PERIOD_B_MS;
    let a2 = 2.0 * std::f64::consts::PI * (t % PERIOD_C_MS) / PERIOD_C_MS;
    (
        [a0.cos() as f32, a1.cos() as f32, a2.cos() as f32],
        [a0.sin() as f32, a1.sin() as f32, a2.sin() as f32],
    )
}

pub(crate) fn liquid_rotation_advance(rotation_ms: f64, dt_ms: f64) -> f64 {
    let dt = dt_ms.clamp(0.0, 100.0);
    (rotation_ms + dt).rem_euclid(LIQUID_ROTATION_PERIOD_MS)
}

pub(crate) fn liquid_timer_running(
    paused: bool,
    playing: bool,
    ready: bool,
    crossfade_active: bool,
) -> bool {
    !paused && (crossfade_active || (playing && ready))
}

pub(crate) fn linearize_channel(value: u8) -> f32 {
    let v = value as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn is_light_rgb(r: u8, g: u8, b: u8) -> bool {
    let lum = 0.2126 * linearize_channel(r)
        + 0.7152 * linearize_channel(g)
        + 0.0722 * linearize_channel(b);
    lum >= 0.5
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlurAnimation {
    from: f32,
    to: f32,
    start: Option<Instant>,
    duration: Duration,
    pending_final: bool,
}

impl Default for BlurAnimation {
    fn default() -> Self {
        Self {
            from: 0.0,
            to: 0.0,
            start: None,
            duration: BLUR_DURATION,
            pending_final: false,
        }
    }
}

impl BlurAnimation {
    pub(crate) fn value(&self, now: Instant) -> f32 {
        match self.start {
            Some(start) => {
                let elapsed = now.saturating_duration_since(start);
                if elapsed >= self.duration || self.duration.is_zero() {
                    self.to
                } else {
                    let t = elapsed.as_secs_f32() / self.duration.as_secs_f32();
                    self.from + (self.to - self.from) * out_cubic(t)
                }
            }
            None => self.to,
        }
    }

    pub(crate) fn set_target(&mut self, target: f32, now: Instant) -> bool {
        let target = clamp_blur_radius(target);
        if (target - self.to).abs() <= f32::EPSILON {
            return false;
        }
        self.from = self.value(now);
        self.to = target;
        self.start = if (self.to - self.from).abs() <= 0.0001 {
            None
        } else {
            Some(now)
        };
        self.pending_final = self.start.is_some();
        true
    }

    pub(crate) fn snap(&mut self, target: f32) -> bool {
        let target = clamp_blur_radius(target);
        if (self.to - target).abs() <= f32::EPSILON
            && self.start.is_none()
            && !self.pending_final
        {
            return false;
        }
        self.from = target;
        self.to = target;
        self.start = None;
        self.pending_final = false;
        true
    }

    pub(crate) fn from_value(&self) -> f32 {
        self.from
    }

    pub(crate) fn target_value(&self) -> f32 {
        self.to
    }

    pub(crate) fn progress(&self, now: Instant) -> f32 {
        match self.start {
            Some(start) => {
                let elapsed = now.saturating_duration_since(start);
                if elapsed >= self.duration || self.duration.is_zero() {
                    1.0
                } else {
                    out_cubic(elapsed.as_secs_f32() / self.duration.as_secs_f32())
                }
            }
            None => 1.0,
        }
    }

    pub(crate) fn animating(&self, now: Instant) -> bool {
        matches!(self.start, Some(start) if now.saturating_duration_since(start) < self.duration)
    }

    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        if self.pending_final && !self.animating(now) {
            self.pending_final = false;
            self.start = None;
            return true;
        }
        false
    }

    pub(crate) fn next_deadline(&self, now: Instant) -> Option<Instant> {
        if self.animating(now) {
            self.start.map(|start| start + self.duration)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LiquidState {
    pub active_path: String,
    pub active_ratio: f32,
    pub previous_path: String,
    pub previous_ratio: f32,
    pub active_ready: bool,
    pub crossfade_active: bool,
    pub crossfade: f32,
    pub crossfade_elapsed_ms: f64,
    pub rotation_ms: f64,
    pub active_tex: Option<Rc<Pixmap>>,
    pub previous_tex: Option<Rc<Pixmap>>,
}

impl Default for LiquidState {
    fn default() -> Self {
        Self {
            active_path: String::new(),
            active_ratio: 1.0,
            previous_path: String::new(),
            previous_ratio: 1.0,
            active_ready: false,
            crossfade_active: false,
            crossfade: 1.0,
            crossfade_elapsed_ms: 0.0,
            rotation_ms: 0.0,
            active_tex: None,
            previous_tex: None,
        }
    }
}

impl LiquidState {
    pub(crate) fn is_ready(&self) -> bool {
        !self.active_path.is_empty() && (self.active_ready || !self.previous_path.is_empty())
    }

    pub(crate) fn set_path(&mut self, path: &str, ratio: f32) -> bool {
        let path = path.to_string();
        let ratio = if ratio > 0.0 { ratio } else { 1.0 };
        if path == self.active_path && (ratio - self.active_ratio).abs() <= f32::EPSILON {
            return false;
        }
        if path.is_empty() {
            self.cleared();
            return true;
        }
        if self.active_ready && !self.active_path.is_empty() && self.active_path != path {
            self.previous_path = self.active_path.clone();
            self.previous_ratio = self.active_ratio;
            self.previous_tex = self.active_tex.take();
        } else if self.previous_path == path {
            self.previous_path.clear();
            self.previous_ratio = 1.0;
            self.previous_tex = None;
        }
        self.active_path = path;
        self.active_ratio = ratio;
        self.active_ready = false;
        self.active_tex = None;
        self.crossfade_active = false;
        self.crossfade = if !self.previous_path.is_empty() {
            0.0
        } else {
            1.0
        };
        self.crossfade_elapsed_ms = 0.0;
        true
    }

    pub(crate) fn update_ratio(&mut self, path: &str, ratio: f32) -> bool {
        let ratio = if ratio > 0.0 { ratio } else { 1.0 };
        if self.active_path == path && (self.active_ratio - ratio).abs() > f32::EPSILON {
            self.active_ratio = ratio;
            true
        } else {
            false
        }
    }

    pub(crate) fn cleared(&mut self) {
        self.active_path.clear();
        self.active_ratio = 1.0;
        self.previous_path.clear();
        self.previous_ratio = 1.0;
        self.active_ready = false;
        self.crossfade_active = false;
        self.crossfade = 1.0;
        self.crossfade_elapsed_ms = 0.0;
        self.rotation_ms = 0.0;
        self.active_tex = None;
        self.previous_tex = None;
    }

    pub(crate) fn handle_active_ready(&mut self, path: &str, texture: Rc<Pixmap>) -> bool {
        if self.active_ready || self.active_path.is_empty() || self.active_path != path {
            return false;
        }
        self.active_ready = true;
        self.active_tex = Some(texture);
        if !self.previous_path.is_empty() && self.previous_path != self.active_path {
            self.crossfade = 0.0;
            self.crossfade_elapsed_ms = 0.0;
            self.crossfade_active = true;
        } else {
            self.previous_path.clear();
            self.previous_ratio = 1.0;
            self.previous_tex = None;
            self.crossfade = 1.0;
            self.crossfade_active = false;
        }
        true
    }

    pub(crate) fn handle_active_error(&mut self, path: &str) -> bool {
        if self.active_path.is_empty() || self.active_path != path {
            return false;
        }
        if !self.previous_path.is_empty() {
            self.active_path = std::mem::take(&mut self.previous_path);
            self.active_ratio = self.previous_ratio;
            self.previous_ratio = 1.0;
            self.active_tex = self.previous_tex.take();
            self.active_ready = self.active_tex.is_some();
            self.crossfade = 1.0;
            self.crossfade_active = false;
            self.crossfade_elapsed_ms = 0.0;
            if !self.active_ready {
                self.player_clear_active();
            }
            return true;
        }
        self.cleared();
        true
    }

    fn player_clear_active(&mut self) {
        self.active_path.clear();
        self.active_ratio = 1.0;
    }

    pub(crate) fn tick(&mut self, dt_ms: f64) -> bool {
        let dt = dt_ms.clamp(0.0, 100.0);
        self.rotation_ms = liquid_rotation_advance(self.rotation_ms, dt);
        if !self.crossfade_active {
            return true;
        }
        self.crossfade_elapsed_ms += dt;
        let progress = (self.crossfade_elapsed_ms / LIQUID_CROSSFADE_MS).clamp(0.0, 1.0);
        self.crossfade = liquid_ease(progress as f32);
        if progress >= 1.0 {
            self.crossfade = 1.0;
            self.crossfade_active = false;
            self.previous_path.clear();
            self.previous_ratio = 1.0;
            self.previous_tex = None;
        }
        true
    }

    pub(crate) fn frame(&self, state: &DaemonState, viewport: [f32; 2]) -> Option<LiquidFrame> {
        let surface = state.theme.surface;
        self.frame_background([surface.r, surface.g, surface.b, 255], viewport)
    }

    pub(crate) fn frame_background(
        &self,
        background: [u8; 4],
        viewport: [f32; 2],
    ) -> Option<LiquidFrame> {
        if !self.is_ready() {
            return None;
        }
        let active = self
            .active_tex
            .as_ref()
            .or(self.previous_tex.as_ref())?
            .clone();
        let previous = self
            .previous_tex
            .as_ref()
            .unwrap_or(&active)
            .clone();
        let previous_ratio = if !self.previous_path.is_empty() {
            self.previous_ratio
        } else {
            self.active_ratio
        };
        let (cosines, sines) = liquid_trig(self.rotation_ms);
        Some(LiquidFrame {
            active,
            previous,
            viewport,
            ratios: [self.active_ratio, previous_ratio],
            cosines,
            sines,
            crossfade: self.crossfade,
            background,
            light: is_light_rgb(background[0], background[1], background[2]),
        })
    }
}

#[derive(Clone)]
pub(crate) struct LiquidFrame {
    pub active: Rc<Pixmap>,
    pub previous: Rc<Pixmap>,
    pub viewport: [f32; 2],
    pub ratios: [f32; 2],
    pub cosines: [f32; 3],
    pub sines: [f32; 3],
    pub crossfade: f32,
    pub background: [u8; 4],
    pub light: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlurSourceKey {
    Wallpaper {
        serial: u64,
        source: usize,
        pos_x: u32,
        pos_y: u32,
    },
    Liquid {
        serial: u64,
        active: usize,
        previous: usize,
        viewport: [u32; 2],
        ratios: [u32; 2],
        background: [u8; 4],
        light: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlurKey {
    pub source: BlurSourceKey,
    pub width: u32,
    pub height: u32,
    pub radius: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PrewarmBlurKey {
    source_path: String,
    media_generation: u64,
    width: u32,
    height: u32,
    pos_x: u32,
    pos_y: u32,
    radius: u32,
}

pub(crate) struct BlurCache {
    pub key: BlurKey,
    pub pixmap: Rc<Pixmap>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SharpKey {
    source: Option<BlurSourceKey>,
    width: u32,
    height: u32,
    px_w: u32,
    px_h: u32,
    background: [u8; 4],
    scrim: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BlurredBaseKey {
    blur: BlurKey,
    width: u32,
    height: u32,
    px_w: u32,
    px_h: u32,
    background: [u8; 4],
    scrim: u8,
}

#[derive(Default)]
pub(crate) struct BackgroundCache {
    sharp: Option<(SharpKey, Rc<Pixmap>, u64)>,
    blurred: Option<(BlurredBaseKey, Rc<Pixmap>, u64)>,
    blurred_from: Option<(BlurredBaseKey, Rc<Pixmap>, u64)>,
    sharp_revision: u64,
    blurred_revision: u64,
    blurred_from_revision: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BaseSlot {
    Sharp,
    Blurred,
    BlurredFrom,
}

#[derive(Clone, Copy)]
enum BaseMode {
    Sharp,
    Blurred(f32),
}

enum BasePlan {
    None,
    Commands(Vec<GpuCommand>),
    Layer(BaseSlot),
    Crossfade {
        from: BaseSlot,
        to: BaseSlot,
        progress: f32,
    },
}

struct BackgroundVideo {
    child: Child,
    paused: Arc<AtomicBool>,
    kill: Arc<AtomicBool>,
}

pub(crate) struct LockBackground {
    load_generation: u64,
    media_generation: u64,
    requested_path: String,
    media_path: String,
    media: Option<Media>,
    video: Option<BackgroundVideo>,
    cover_generation: u64,
    requested_cover_path: String,
    requested_cover_ratio: f32,
    pub liquid: LiquidState,
    liquid_last_tick: Option<Instant>,
    liquid_running: bool,
    blur: BlurAnimation,
    media_serial: u64,
    liquid_serial: u64,
    blur_serial: u64,
    blur_refreshed_at: Option<Instant>,
    prewarm_generation: u64,
    prewarm_keys: Vec<PrewarmBlurKey>,
    prewarm_pending: Vec<PrewarmBlurKey>,
    prewarm_failed: Vec<PrewarmBlurKey>,
    prewarm_cache: Vec<(PrewarmBlurKey, Rc<Pixmap>)>,
    output_visible: bool,
    was_locked: bool,
    was_content_shown: bool,
    video_size: Option<(u32, u32)>,
    video_attempted: Option<u64>,
}

impl Default for LockBackground {
    fn default() -> Self {
        Self {
            load_generation: 0,
            media_generation: 0,
            requested_path: String::new(),
            media_path: String::new(),
            media: None,
            video: None,
            cover_generation: 0,
            requested_cover_path: String::new(),
            requested_cover_ratio: 1.0,
            liquid: LiquidState::default(),
            liquid_last_tick: None,
            liquid_running: false,
            blur: BlurAnimation::default(),
            media_serial: 0,
            liquid_serial: 0,
            blur_serial: 0,
            blur_refreshed_at: None,
            prewarm_generation: 0,
            prewarm_keys: Vec::new(),
            prewarm_pending: Vec::new(),
            prewarm_failed: Vec::new(),
            prewarm_cache: Vec::new(),
            output_visible: false,
            was_locked: false,
            was_content_shown: false,
            video_size: None,
            video_attempted: None,
        }
    }
}

impl LockBackground {
    pub(crate) fn reset(&mut self) {
        self.load_generation += 1;
        self.media_generation += 1;
        self.stop_video();
        self.requested_path.clear();
        self.media_path.clear();
        self.media = None;
        self.cover_generation += 1;
        self.requested_cover_path.clear();
        self.requested_cover_ratio = 1.0;
        self.liquid.cleared();
        self.liquid_last_tick = None;
        self.liquid_running = false;
        self.blur = BlurAnimation::default();
        self.media_serial = self.media_serial.wrapping_add(1);
        self.liquid_serial = self.liquid_serial.wrapping_add(1);
        self.invalidate_blur();
        self.prewarm_generation = self.prewarm_generation.wrapping_add(1);
        self.prewarm_keys.clear();
        self.prewarm_pending.clear();
        self.prewarm_failed.clear();
        self.prewarm_cache.clear();
        self.output_visible = false;
    }

    fn invalidate_blur(&mut self) {
        self.blur_serial = self.blur_serial.wrapping_add(1);
        self.blur_refreshed_at = None;
    }

    fn note_blur_frame(&mut self, now: Instant) -> bool {
        let due = match self.blur_refreshed_at {
            Some(last) => now.saturating_duration_since(last) >= BLUR_REFRESH_INTERVAL,
            None => true,
        };
        if !due {
            return false;
        }
        self.blur_serial = self.blur_serial.wrapping_add(1);
        self.blur_refreshed_at = Some(now);
        true
    }

    fn stop_video(&mut self) {
        if let Some(mut video) = self.video.take() {
            video.kill.store(true, Ordering::Relaxed);
            let _ = video.child.kill();
            let _ = video.child.wait();
        }
    }

    fn wallpaper_paused(&self, state: &DaemonState) -> bool {
        !self.output_visible || (liquid_active(state) && self.liquid.is_ready())
    }

    fn blurred_visible(&self, state: &DaemonState, content_shown: bool, now: Instant) -> bool {
        content_shown && state.lock_blur_enabled && self.blur.value(now) > BLUR_EPSILON
    }

    fn update_video_pause(&self, state: &DaemonState) {
        if let Some(video) = self.video.as_ref() {
            video
                .paused
                .store(self.wallpaper_paused(state), Ordering::Relaxed);
        }
    }

    fn start_video(
        &mut self,
        generation: u64,
        path: &str,
        width: u32,
        height: u32,
        paused: bool,
        tx: &channel::Sender<AppEvent>,
    ) {
        let paused = Arc::new(AtomicBool::new(paused));
        let kill = Arc::new(AtomicBool::new(false));
        let tx = tx.clone();
        match spawn_video(
            path,
            width,
            height,
            generation,
            tx,
            |event| match event {
                VideoEvent::Frame(generation, width, height, data) => {
                    AppEvent::LockVideoFrame(generation, width, height, data)
                }
                VideoEvent::Exit(generation) => AppEvent::LockVideoExit(generation),
            },
            paused.clone(),
            kill.clone(),
        ) {
            Ok(child) => {
                self.video = Some(BackgroundVideo {
                    child,
                    paused,
                    kill,
                });
            }
            Err(err) => {
                eprintln!("sharkshelld: lock wallpaper video failed: {}", err);
            }
        }
    }

    pub(crate) fn sync(
        &mut self,
        state: &DaemonState,
        content_shown: bool,
        locked: bool,
        output_visible: bool,
        now: Instant,
        tx: &channel::Sender<AppEvent>,
    ) -> bool {
        let was_locked = self.was_locked;
        let was_content_shown = self.was_content_shown;
        self.was_locked = locked;
        self.was_content_shown = content_shown;
        let output_visible = locked && output_visible;
        let visibility_changed = self.output_visible != output_visible;
        self.output_visible = output_visible;
        let mut dirty = visibility_changed && locked;
        let path = effective_path(state).to_string();
        if path != self.requested_path {
            self.requested_path = path.clone();
            self.media_path = path.clone();
            self.media_generation += 1;
            self.stop_video();
            self.video_size = None;
            self.video_attempted = None;
            self.media = None;
            self.load_generation += 1;
            self.media_serial = self.media_serial.wrapping_add(1);
            self.invalidate_blur();
            if !path.is_empty() {
                let generation = self.load_generation;
                let tx = tx.clone();
                thread::spawn(move || {
                    let result = load_media_without_overviews(&path);
                    let _ = tx.send(AppEvent::LockMediaLoaded(generation, result));
                });
            }
            dirty = true;
        }
        let want_cover = if liquid_active(state) {
            state.theme.cover_path.clone()
        } else {
            String::new()
        };
        let ratio = if state.theme.cover_ratio > 0.0 {
            state.theme.cover_ratio as f32
        } else {
            1.0
        };
        if want_cover != self.requested_cover_path {
            self.requested_cover_path = want_cover.clone();
            self.requested_cover_ratio = ratio;
            self.cover_generation += 1;
            self.liquid_serial = self.liquid_serial.wrapping_add(1);
            self.invalidate_blur();
            if want_cover.is_empty() {
                self.liquid.cleared();
            } else {
                self.liquid.set_path(&want_cover, ratio);
                let generation = self.cover_generation;
                let path = want_cover.clone();
                let tx = tx.clone();
                thread::spawn(move || {
                    let result = load_cover_pixmap(&path);
                    let _ = tx.send(AppEvent::LockCoverLoaded(generation, path, result));
                });
            }
            dirty = true;
        } else if !want_cover.is_empty() {
            self.requested_cover_ratio = ratio;
            if self.liquid.update_ratio(&want_cover, ratio) {
                self.liquid_serial = self.liquid_serial.wrapping_add(1);
                self.invalidate_blur();
                dirty = true;
            }
        }
        if locked && content_shown {
            let target = clamp_blur_radius(state.blur_radius);
            let changed = if !was_locked || !was_content_shown {
                self.blur.snap(target)
            } else {
                self.blur.set_target(target, now)
            };
            if changed {
                dirty = true;
            }
        } else if self.blur.snap(0.0) {
            dirty = true;
        }
        if locked {
            if self.video.is_none() && self.video_attempted != Some(self.media_generation) {
                if let Some((decode_w, decode_h)) = self.video_size {
                    self.video_attempted = Some(self.media_generation);
                    let paused = self.wallpaper_paused(state);
                    let path = self.media_path.clone();
                    let generation = self.media_generation;
                    self.start_video(generation, &path, decode_w, decode_h, paused, tx);
                }
            }
        } else if self.video.is_some() {
            self.stop_video();
            self.video_attempted = None;
        }
        self.update_video_pause(state);
        dirty
    }

    pub(crate) fn on_media_loaded(
        &mut self,
        generation: u64,
        result: Result<LoadedMedia, String>,
        state: &DaemonState,
    ) -> bool {
        if generation != self.load_generation {
            return false;
        }
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(err) => {
                eprintln!("sharkshelld: lock wallpaper load failed: {}", err);
                self.media = None;
                self.invalidate_blur();
                return true;
            }
        };
        self.media_generation += 1;
        self.stop_video();
        self.video_attempted = None;
        match loaded {
            LoadedMedia::Static {
                pixmap,
                overview: _,
                cache_path,
                source_path,
            } => {
                self.media = Some(Media {
                    kind: MediaKind::Static(StaticSource {
                        source: Some(Rc::new(pixmap)),
                        cache_path,
                        source_path,
                    }),
                    overview: None,
                });
            }
            LoadedMedia::Animated { frames, delays } => {
                let next_at = Instant::now()
                    + delays
                        .first()
                        .copied()
                        .unwrap_or(Duration::from_millis(100))
                        .max(Duration::from_millis(10));
                self.media = Some(Media {
                    kind: MediaKind::Animated {
                        frames: frames.into_iter().map(Rc::new).collect(),
                        delays,
                        index: 0,
                        next_at,
                    },
                    overview: None,
                });
            }
            LoadedMedia::Video { width, height } => {
                let (decode_w, decode_h) = video_decode_size(width, height);
                self.media = Some(Media {
                    kind: MediaKind::Video { frame: None },
                    overview: None,
                });
                self.video_size = Some((decode_w, decode_h));
                self.video_attempted = None;
            }
        }
        self.media_serial = self.media_serial.wrapping_add(1);
        self.invalidate_blur();
        self.update_video_pause(state);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn on_video_frame(
        &mut self,
        generation: u64,
        width: u32,
        height: u32,
        data: Vec<u8>,
        paused: bool,
        state: &DaemonState,
        content_shown: bool,
        now: Instant,
    ) -> bool {
        if generation != self.media_generation || paused {
            return false;
        }
        let Some(size) = tiny_skia::IntSize::from_wh(width, height) else {
            return false;
        };
        let Some(pixmap) = Pixmap::from_vec(data, size) else {
            return false;
        };
        let mut accepted = false;
        if let Some(media) = self.media.as_mut() {
            if let MediaKind::Video { frame } = &mut media.kind {
                *frame = Some(Rc::new(pixmap));
                accepted = true;
            }
        }
        if accepted {
            self.media_serial = self.media_serial.wrapping_add(1);
            let refreshed = self.note_blur_frame(now);
            return refreshed || !self.blurred_visible(state, content_shown, now);
        }
        false
    }

    pub(crate) fn on_video_exit(&mut self, generation: u64) -> bool {
        if generation != self.media_generation {
            return false;
        }
        false
    }

    pub(crate) fn on_cover_loaded(
        &mut self,
        generation: u64,
        path: String,
        result: Result<Pixmap, String>,
    ) -> bool {
        if generation != self.cover_generation {
            return false;
        }
        let changed = match result {
            Ok(pixmap) => self.liquid.handle_active_ready(&path, Rc::new(pixmap)),
            Err(err) => {
                eprintln!("sharkshelld: lock cover load failed: {}", err);
                self.liquid.handle_active_error(&path)
            }
        };
        if changed {
            self.liquid_serial = self.liquid_serial.wrapping_add(1);
            self.invalidate_blur();
        }
        changed
    }

    fn static_prewarm_source(&self) -> Option<(&str, &Rc<Pixmap>)> {
        let media = self.media.as_ref()?;
        match &media.kind {
            MediaKind::Static(state) => {
                let source = state.source.as_ref()?;
                Some((state.source_path.as_str(), source))
            }
            _ => None,
        }
    }

    fn prewarm_key(
        &self,
        source_path: &str,
        state: &DaemonState,
        width: u32,
        height: u32,
        radius: f32,
    ) -> PrewarmBlurKey {
        let (pos_x, pos_y) = effective_position(state);
        PrewarmBlurKey {
            source_path: source_path.to_string(),
            media_generation: self.media_generation,
            width,
            height,
            pos_x: pos_x.to_bits(),
            pos_y: pos_y.to_bits(),
            radius: radius.to_bits(),
        }
    }

    fn render_prewarm_key(
        &self,
        state: &DaemonState,
        liquid_ready: bool,
        px_w: u32,
        px_h: u32,
        radius: f32,
    ) -> Option<PrewarmBlurKey> {
        if liquid_ready {
            return None;
        }
        let (source_path, _) = self.static_prewarm_source()?;
        let (half_w, half_h) = blur_size(px_w, px_h);
        Some(self.prewarm_key(source_path, state, half_w, half_h, radius))
    }

    pub(crate) fn sync_prewarm(
        &mut self,
        state: &DaemonState,
        targets: &[(u32, u32)],
        tx: &channel::Sender<AppEvent>,
    ) {
        let radius = clamp_blur_radius(state.blur_radius);
        let mut keys = Vec::new();
        if state.lock_blur_enabled && radius > BLUR_EPSILON && !liquid_active(state) {
            if let Some((source_path, _)) = self.static_prewarm_source() {
                let source_path = source_path.to_string();
                for &(px_w, px_h) in targets {
                    if px_w == 0 || px_h == 0 {
                        continue;
                    }
                    let (half_w, half_h) = blur_size(px_w, px_h);
                    keys.push(self.prewarm_key(&source_path, state, half_w, half_h, radius));
                }
            }
        }
        keys.sort();
        keys.dedup();
        if keys != self.prewarm_keys {
            self.prewarm_keys = keys;
            self.prewarm_generation = self.prewarm_generation.wrapping_add(1);
            self.prewarm_pending.clear();
            self.prewarm_failed.clear();
            {
                let keys = &self.prewarm_keys;
                self.prewarm_cache
                    .retain(|(key, _)| keys.binary_search(key).is_ok());
            }
        }
        if self.prewarm_keys.is_empty() {
            return;
        }
        let missing: Vec<PrewarmBlurKey> = self
            .prewarm_keys
            .iter()
            .filter(|key| {
                !self.prewarm_cache.iter().any(|(cached, _)| cached == *key)
                    && !self.prewarm_pending.iter().any(|pending| pending == *key)
                    && !self.prewarm_failed.iter().any(|failed| failed == *key)
            })
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let source = self
            .static_prewarm_source()
            .map(|(_, source)| Arc::new(source.as_ref().clone()));
        let Some(source) = source else {
            return;
        };
        let (pos_x, pos_y) = effective_position(state);
        let generation = self.prewarm_generation;
        for key in missing {
            self.prewarm_pending.push(key.clone());
            let source = Arc::clone(&source);
            let tx = tx.clone();
            thread::spawn(move || {
                let result = prewarm_blur(&source, &key, pos_x, pos_y, radius);
                let _ = tx.send(AppEvent::LockBlurPrewarmed(generation, key, result));
            });
        }
    }

    pub(crate) fn on_blur_prewarmed(
        &mut self,
        generation: u64,
        key: PrewarmBlurKey,
        result: Option<Pixmap>,
    ) -> bool {
        if generation != self.prewarm_generation {
            return false;
        }
        self.prewarm_pending.retain(|pending| pending != &key);
        if self.prewarm_keys.binary_search(&key).is_err() {
            return false;
        }
        match result {
            Some(pixmap) => {
                let pixmap = Rc::new(pixmap);
                if let Some((_, cached)) = self
                    .prewarm_cache
                    .iter_mut()
                    .find(|(cached, _)| cached == &key)
                {
                    *cached = pixmap;
                } else {
                    self.prewarm_cache.push((key, pixmap));
                }
                true
            }
            None => {
                if self.prewarm_failed.iter().all(|failed| failed != &key) {
                    self.prewarm_failed.push(key);
                }
                false
            }
        }
    }

    pub(crate) fn liquid_wallpaper_paused(&self, state: &DaemonState) -> bool {
        self.wallpaper_paused(state)
    }

    pub(crate) fn tick(
        &mut self,
        state: &DaemonState,
        content_shown: bool,
        now: Instant,
    ) -> bool {
        let mut dirty = false;
        let paused = self.wallpaper_paused(state);
        if !paused {
            let advanced = self
                .media
                .as_mut()
                .is_some_and(|media| media.advance_animation(now));
            if advanced {
                self.media_serial = self.media_serial.wrapping_add(1);
                let refreshed = self.note_blur_frame(now);
                if refreshed || !self.blurred_visible(state, content_shown, now) {
                    dirty = true;
                }
            }
        }
        let ready = liquid_active(state) && self.liquid.is_ready();
        let playing = media_playing(state);
        let running = liquid_timer_running(
            content_shown,
            playing,
            ready,
            self.liquid.crossfade_active,
        );
        if running {
            if !self.liquid_running {
                self.liquid.tick(LIQUID_TICK_MS);
                self.liquid_last_tick = Some(now);
                dirty = true;
            } else {
                let dt = self
                    .liquid_last_tick
                    .map(|last| now.saturating_duration_since(last).as_secs_f64() * 1000.0)
                    .unwrap_or(LIQUID_TICK_MS);
                self.liquid_last_tick = Some(now);
                self.liquid.tick(dt);
                dirty = true;
            }
        } else {
            self.liquid_last_tick = None;
        }
        if running {
            self.liquid_serial = self.liquid_serial.wrapping_add(1);
            self.note_blur_frame(now);
        }
        self.liquid_running = running;
        if self.blur.tick(now) {
            dirty = true;
        }
        dirty
    }

    pub(crate) fn next_deadline(&self, state: &DaemonState, content_shown: bool, now: Instant) -> Option<Instant> {
        let mut deadline: Option<Instant> = None;
        let mut merge = |candidate: Instant| {
            deadline = Some(match deadline {
                Some(existing) => existing.min(candidate),
                None => candidate,
            });
        };
        if !self.wallpaper_paused(state) {
            if let Some(next_at) = self.media.as_ref().and_then(Media::next_frame_at) {
                merge(next_at);
            }
        }
        if let Some(blur_deadline) = self.blur.next_deadline(now) {
            merge(blur_deadline);
        }
        let ready = liquid_active(state) && self.liquid.is_ready();
        let playing = media_playing(state);
        let running = liquid_timer_running(
            content_shown,
            playing,
            ready,
            self.liquid.crossfade_active,
        );
        if running {
            let next = match self.liquid_last_tick {
                Some(last) => last + Duration::from_millis(LIQUID_TICK_MS as u64),
                None => now,
            };
            merge(next);
        }
        deadline
    }

    pub(crate) fn blur_animating(&self, now: Instant) -> bool {
        self.blur.animating(now)
    }

    #[allow(clippy::too_many_arguments)]
    fn source_key(
        &self,
        state: &DaemonState,
        liquid_ready: bool,
        width: f32,
        height: f32,
    ) -> Option<BlurSourceKey> {
        if liquid_ready {
            let frame = self.liquid.frame(state, [width, height])?;
            return Some(liquid_source_key(self.liquid_serial, &frame));
        }
        let source = self.media.as_ref().and_then(current_source)?;
        let (pos_x, pos_y) = effective_position(state);
        Some(BlurSourceKey::Wallpaper {
            serial: self.media_serial,
            source: Rc::as_ptr(source) as usize,
            pos_x: pos_x.to_bits(),
            pos_y: pos_y.to_bits(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn blur_source_key(
        &self,
        state: &DaemonState,
        liquid_ready: bool,
        width: f32,
        height: f32,
    ) -> Option<BlurSourceKey> {
        if liquid_ready {
            let frame = self.liquid.frame(state, [width, height])?;
            return Some(liquid_source_key(self.blur_serial, &frame));
        }
        self.media.as_ref().and_then(current_source)?;
        let (pos_x, pos_y) = effective_position(state);
        Some(BlurSourceKey::Wallpaper {
            serial: self.blur_serial,
            source: self.media_generation as usize,
            pos_x: pos_x.to_bits(),
            pos_y: pos_y.to_bits(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn blurred_base_key(
        &self,
        source: &BlurSourceKey,
        radius: f32,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        background: [u8; 4],
        scrim: u8,
    ) -> BlurredBaseKey {
        let (half_w, half_h) = blur_size(px_w, px_h);
        BlurredBaseKey {
            blur: BlurKey {
                source: source.clone(),
                width: half_w,
                height: half_h,
                radius: radius.to_bits(),
            },
            width: width.to_bits(),
            height: height.to_bits(),
            px_w,
            px_h,
            background,
            scrim,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_base(
        &self,
        painter: &mut Painter<'_>,
        state: &DaemonState,
        liquid_ready: bool,
        mode: BaseMode,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        blur_cache: &mut Option<BlurCache>,
    ) {
        let theme = &state.theme;
        painter.fill_rect(0.0, 0.0, width, height, lock_background(theme));
        match mode {
            BaseMode::Sharp => self.draw_sharp(painter, state, liquid_ready, width, height),
            BaseMode::Blurred(radius) => {
                if let Some(blurred) = self.blurred_layer(
                    state,
                    liquid_ready,
                    width,
                    height,
                    px_w,
                    px_h,
                    radius,
                    blur_cache,
                ) {
                    painter.draw_background_image(&blurred);
                } else {
                    self.draw_sharp(painter, state, liquid_ready, width, height);
                }
            }
        }
        let scrim = scrim_alpha(state);
        if scrim > 0 {
            painter.fill_rect(0.0, 0.0, width, height, Color::rgba(0, 0, 0, scrim));
        }
    }

    fn draw_sharp(
        &self,
        painter: &mut Painter<'_>,
        state: &DaemonState,
        liquid_ready: bool,
        width: f32,
        height: f32,
    ) {
        if liquid_ready {
            if let Some(frame) = self.liquid.frame(state, [width, height]) {
                painter.draw_liquid_background(&frame);
                return;
            }
        }
        if let Some(source) = self.media.as_ref().and_then(current_source) {
            let (pos_x, pos_y) = effective_position(state);
            painter.draw_cover_background(source, pos_x, pos_y);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_base(
        &self,
        old: Option<Pixmap>,
        state: &DaemonState,
        liquid_ready: bool,
        mode: BaseMode,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        scale: f32,
        blur_cache: &mut Option<BlurCache>,
        fonts: &Fonts,
        icons: &mut IconCache,
    ) -> Option<Pixmap> {
        let mut pixmap = match old {
            Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
            _ => Pixmap::new(px_w, px_h)?,
        };
        pixmap.fill(tiny_skia::Color::TRANSPARENT);
        let mut painter = Painter::new(pixmap, scale, fonts, icons);
        self.draw_base(
            &mut painter,
            state,
            liquid_ready,
            mode,
            width,
            height,
            px_w,
            px_h,
            blur_cache,
        );
        Some(painter.into_pixmap())
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_slot(
        &self,
        cache: &mut BackgroundCache,
        slot: BaseSlot,
        mode: BaseMode,
        sharp_key: &SharpKey,
        blurred_key: Option<&BlurredBaseKey>,
        state: &DaemonState,
        liquid_ready: bool,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        scale: f32,
        blur_cache: &mut Option<BlurCache>,
        fonts: &Fonts,
        icons: &mut IconCache,
    ) -> bool {
        match slot {
            BaseSlot::Sharp => {
                if cache.sharp.as_ref().is_some_and(|(key, _, _)| key == sharp_key) {
                    return true;
                }
            }
            BaseSlot::Blurred => {
                if blurred_key.is_some_and(|blurred_key| {
                    cache
                        .blurred
                        .as_ref()
                        .is_some_and(|(key, _, _)| key == blurred_key)
                }) {
                    return true;
                }
            }
            BaseSlot::BlurredFrom => {
                if blurred_key.is_some_and(|blurred_key| {
                    cache
                        .blurred_from
                        .as_ref()
                        .is_some_and(|(key, _, _)| key == blurred_key)
                }) {
                    return true;
                }
            }
        }
        let old = match slot {
            BaseSlot::Sharp => cache
                .sharp
                .take()
                .and_then(|(_, pixmap, _)| Rc::try_unwrap(pixmap).ok()),
            BaseSlot::Blurred => cache
                .blurred
                .take()
                .and_then(|(_, pixmap, _)| Rc::try_unwrap(pixmap).ok()),
            BaseSlot::BlurredFrom => cache
                .blurred_from
                .take()
                .and_then(|(_, pixmap, _)| Rc::try_unwrap(pixmap).ok()),
        };
        let Some(pixmap) = self.build_base(
            old,
            state,
            liquid_ready,
            mode,
            width,
            height,
            px_w,
            px_h,
            scale,
            blur_cache,
            fonts,
            icons,
        ) else {
            return false;
        };
        let pixmap = Rc::new(pixmap);
        match slot {
            BaseSlot::Sharp => {
                cache.sharp_revision = cache.sharp_revision.wrapping_add(1).max(1);
                cache.sharp = Some((sharp_key.clone(), pixmap, cache.sharp_revision));
            }
            BaseSlot::Blurred => {
                if let Some(blurred_key) = blurred_key {
                    cache.blurred_revision = cache.blurred_revision.wrapping_add(1).max(1);
                    cache.blurred =
                        Some((blurred_key.clone(), pixmap, cache.blurred_revision));
                }
            }
            BaseSlot::BlurredFrom => {
                if let Some(blurred_key) = blurred_key {
                    cache.blurred_from_revision =
                        cache.blurred_from_revision.wrapping_add(1).max(1);
                    cache.blurred_from =
                        Some((blurred_key.clone(), pixmap, cache.blurred_from_revision));
                }
            }
        }
        true
    }

    fn slot_pixmap<'a>(cache: &'a BackgroundCache, slot: BaseSlot) -> Option<&'a Pixmap> {
        match slot {
            BaseSlot::Sharp => cache.sharp.as_ref().map(|(_, pixmap, _)| pixmap.as_ref()),
            BaseSlot::Blurred => cache
                .blurred
                .as_ref()
                .map(|(_, pixmap, _)| pixmap.as_ref()),
            BaseSlot::BlurredFrom => cache
                .blurred_from
                .as_ref()
                .map(|(_, pixmap, _)| pixmap.as_ref()),
        }
    }

    fn slot_source(
        cache: &BackgroundCache,
        slot: BaseSlot,
        layer_base: u64,
    ) -> Option<(&Rc<Pixmap>, TextureKey)> {
        match slot {
            BaseSlot::Sharp => cache.sharp.as_ref().map(|(_, pixmap, revision)| {
                (
                    pixmap,
                    TextureKey {
                        id: layer_base + SHARP_LAYER_ID,
                        revision: *revision,
                    },
                )
            }),
            BaseSlot::Blurred => cache.blurred.as_ref().map(|(_, pixmap, revision)| {
                (
                    pixmap,
                    TextureKey {
                        id: layer_base + BLURRED_LAYER_ID,
                        revision: *revision,
                    },
                )
            }),
            BaseSlot::BlurredFrom => {
                cache
                    .blurred_from
                    .as_ref()
                    .map(|(_, pixmap, revision)| {
                        (
                            pixmap,
                            TextureKey {
                                id: layer_base + BLURRED_FROM_LAYER_ID,
                                revision: *revision,
                            },
                        )
                    })
            }
        }
    }

    fn push_slot_texture(
        scene: &mut gpu::Scene,
        cache: &BackgroundCache,
        slot: BaseSlot,
        layer_base: u64,
        px_w: u32,
        px_h: u32,
        opacity: f32,
    ) {
        let Some((pixmap, key)) = Self::slot_source(cache, slot, layer_base) else {
            return;
        };
        scene.commands.push(GpuCommand::Texture {
            x: 0.0,
            y: 0.0,
            w: px_w as f32,
            h: px_h as f32,
            pixmap: Rc::clone(pixmap),
            key,
            opacity,
            filter: gpu::Filter::Nearest,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_base(
        &self,
        cache: &mut BackgroundCache,
        blur_cache: &mut Option<BlurCache>,
        state: &DaemonState,
        content_shown: bool,
        now: Instant,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        scale: f32,
        fonts: &Fonts,
        icons: &mut IconCache,
    ) -> BasePlan {
        let liquid_ready = liquid_active(state) && self.liquid.is_ready();
        let background = lock_background(&state.theme);
        let background = [background.r, background.g, background.b, background.a];
        let scrim = scrim_alpha(state);
        let blur_enabled = state.lock_blur_enabled && content_shown;
        if liquid_ready && !blur_enabled {
            if let Some(frame) = self.liquid.frame(state, [width, height]) {
                let full_w = (width * scale).round().max(1.0);
                let full_h = (height * scale).round().max(1.0);
                let mut commands = Vec::with_capacity(3);
                commands.push(GpuCommand::Rect {
                    x: 0.0,
                    y: 0.0,
                    w: full_w,
                    h: full_h,
                    color: background,
                });
                commands.push(GpuCommand::Liquid {
                    active: frame.active,
                    previous: frame.previous,
                    viewport: frame.viewport,
                    ratios: frame.ratios,
                    cosines: frame.cosines,
                    sines: frame.sines,
                    crossfade: frame.crossfade,
                    background: frame.background,
                    light: frame.light,
                });
                if scrim > 0 {
                    commands.push(GpuCommand::Rect {
                        x: 0.0,
                        y: 0.0,
                        w: full_w,
                        h: full_h,
                        color: [0, 0, 0, scrim],
                    });
                }
                return BasePlan::Commands(commands);
            }
        }
        let source = self.source_key(state, liquid_ready, width, height);
        let sharp_key = SharpKey {
            source: source.clone(),
            width: width.to_bits(),
            height: height.to_bits(),
            px_w,
            px_h,
            background,
            scrim,
        };
        let blur_source = blur_enabled
            .then(|| self.blur_source_key(state, liquid_ready, width, height))
            .flatten();
        if let Some(blur_source) = blur_source.as_ref() {
            if self.blur.animating(now) {
                let target = self.blur.target_value();
                let from = self.blur.from_value();
                let progress = self.blur.progress(now);
                let target_blur = target > BLUR_EPSILON;
                let from_blur = from > BLUR_EPSILON;
                if !target_blur && !from_blur {
                    if self.ensure_slot(
                        cache,
                        BaseSlot::Sharp,
                        BaseMode::Sharp,
                        &sharp_key,
                        None,
                        state,
                        liquid_ready,
                        width,
                        height,
                        px_w,
                        px_h,
                        scale,
                        blur_cache,
                        fonts,
                        icons,
                    ) && Self::slot_pixmap(cache, BaseSlot::Sharp).is_some()
                    {
                        return BasePlan::Layer(BaseSlot::Sharp);
                    }
                    return BasePlan::None;
                }
                if progress >= 0.9995 && target_blur {
                    let key = self.blurred_base_key(
                        blur_source,
                        target,
                        width,
                        height,
                        px_w,
                        px_h,
                        background,
                        scrim,
                    );
                    if self.ensure_slot(
                        cache,
                        BaseSlot::Blurred,
                        BaseMode::Blurred(target),
                        &sharp_key,
                        Some(&key),
                        state,
                        liquid_ready,
                        width,
                        height,
                        px_w,
                        px_h,
                        scale,
                        blur_cache,
                        fonts,
                        icons,
                    ) && Self::slot_pixmap(cache, BaseSlot::Blurred).is_some()
                    {
                        return BasePlan::Layer(BaseSlot::Blurred);
                    }
                    return BasePlan::None;
                }
                let from_slot = if from_blur {
                    BaseSlot::BlurredFrom
                } else {
                    BaseSlot::Sharp
                };
                let to_slot = if target_blur {
                    BaseSlot::Blurred
                } else {
                    BaseSlot::Sharp
                };
                let from_key = from_blur.then(|| {
                    self.blurred_base_key(
                        blur_source,
                        from,
                        width,
                        height,
                        px_w,
                        px_h,
                        background,
                        scrim,
                    )
                });
                let to_key = target_blur.then(|| {
                    self.blurred_base_key(
                        blur_source,
                        target,
                        width,
                        height,
                        px_w,
                        px_h,
                        background,
                        scrim,
                    )
                });
                let from_mode = if from_blur {
                    BaseMode::Blurred(from)
                } else {
                    BaseMode::Sharp
                };
                let to_mode = if target_blur {
                    BaseMode::Blurred(target)
                } else {
                    BaseMode::Sharp
                };
                let _ = self.ensure_slot(
                    cache,
                    from_slot,
                    from_mode,
                    &sharp_key,
                    from_key.as_ref(),
                    state,
                    liquid_ready,
                    width,
                    height,
                    px_w,
                    px_h,
                    scale,
                    blur_cache,
                    fonts,
                    icons,
                );
                if progress <= 0.0005 {
                    if Self::slot_pixmap(cache, from_slot).is_some() {
                        return BasePlan::Layer(from_slot);
                    }
                    return BasePlan::None;
                }
                let _ = self.ensure_slot(
                    cache,
                    to_slot,
                    to_mode,
                    &sharp_key,
                    to_key.as_ref(),
                    state,
                    liquid_ready,
                    width,
                    height,
                    px_w,
                    px_h,
                    scale,
                    blur_cache,
                    fonts,
                    icons,
                );
                let Some(from_base) = Self::slot_pixmap(cache, from_slot) else {
                    return BasePlan::None;
                };
                let Some(to_base) = Self::slot_pixmap(cache, to_slot) else {
                    return BasePlan::Layer(from_slot);
                };
                if std::ptr::eq(from_base, to_base) {
                    return BasePlan::Layer(from_slot);
                }
                if progress > 0.0 {
                    return BasePlan::Crossfade {
                        from: from_slot,
                        to: to_slot,
                        progress,
                    };
                }
                return BasePlan::Layer(from_slot);
            }
            let radius = self.blur.value(now);
            if radius > BLUR_EPSILON {
                let key = self.blurred_base_key(
                    blur_source,
                    radius,
                    width,
                    height,
                    px_w,
                    px_h,
                    background,
                    scrim,
                );
                if self.ensure_slot(
                    cache,
                    BaseSlot::Blurred,
                    BaseMode::Blurred(radius),
                    &sharp_key,
                    Some(&key),
                    state,
                    liquid_ready,
                    width,
                    height,
                    px_w,
                    px_h,
                    scale,
                    blur_cache,
                    fonts,
                    icons,
                ) && Self::slot_pixmap(cache, BaseSlot::Blurred).is_some()
                {
                    return BasePlan::Layer(BaseSlot::Blurred);
                }
            }
        }
        if self.ensure_slot(
            cache,
            BaseSlot::Sharp,
            BaseMode::Sharp,
            &sharp_key,
            None,
            state,
            liquid_ready,
            width,
            height,
            px_w,
            px_h,
            scale,
            blur_cache,
            fonts,
            icons,
        ) && Self::slot_pixmap(cache, BaseSlot::Sharp).is_some()
        {
            return BasePlan::Layer(BaseSlot::Sharp);
        }
        BasePlan::None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_cached(
        &self,
        dest: &mut Pixmap,
        cache: &mut BackgroundCache,
        blur_cache: &mut Option<BlurCache>,
        state: &DaemonState,
        content_shown: bool,
        now: Instant,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        scale: f32,
        fonts: &Fonts,
        icons: &mut IconCache,
    ) {
        if dest.width() != px_w || dest.height() != px_h {
            return;
        }
        let plan = self.resolve_base(
            cache,
            blur_cache,
            state,
            content_shown,
            now,
            width,
            height,
            px_w,
            px_h,
            scale,
            fonts,
            icons,
        );
        match plan {
            BasePlan::None => {}
            BasePlan::Commands(commands) => {
                let scene = gpu::Scene { commands };
                gpu::draw_scene(&scene, dest);
            }
            BasePlan::Layer(slot) => {
                if let Some(base) = Self::slot_pixmap(cache, slot) {
                    dest.data_mut().copy_from_slice(base.data());
                }
            }
            BasePlan::Crossfade {
                from,
                to,
                progress,
            } => {
                let Some(from_base) = Self::slot_pixmap(cache, from) else {
                    return;
                };
                let Some(to_base) = Self::slot_pixmap(cache, to) else {
                    dest.data_mut().copy_from_slice(from_base.data());
                    return;
                };
                if std::ptr::eq(from_base, to_base) {
                    dest.data_mut().copy_from_slice(from_base.data());
                    return;
                }
                dest.data_mut().copy_from_slice(from_base.data());
                if progress > 0.0 {
                    let paint = PixmapPaint {
                        quality: tiny_skia::FilterQuality::Nearest,
                        opacity: progress,
                        ..Default::default()
                    };
                    dest.as_mut().draw_pixmap(
                        0,
                        0,
                        to_base.as_ref(),
                        &paint,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_cached_scene(
        &self,
        scene: &mut gpu::Scene,
        cache: &mut BackgroundCache,
        blur_cache: &mut Option<BlurCache>,
        state: &DaemonState,
        content_shown: bool,
        now: Instant,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        scale: f32,
        fonts: &Fonts,
        icons: &mut IconCache,
        layer_base: u64,
    ) {
        let plan = self.resolve_base(
            cache,
            blur_cache,
            state,
            content_shown,
            now,
            width,
            height,
            px_w,
            px_h,
            scale,
            fonts,
            icons,
        );
        match plan {
            BasePlan::None => {}
            BasePlan::Commands(commands) => {
                scene.commands.extend(commands);
            }
            BasePlan::Layer(slot) => {
                Self::push_slot_texture(scene, cache, slot, layer_base, px_w, px_h, 1.0);
            }
            BasePlan::Crossfade {
                from,
                to,
                progress,
            } => {
                Self::push_slot_texture(scene, cache, from, layer_base, px_w, px_h, 1.0);
                Self::push_slot_texture(scene, cache, to, layer_base, px_w, px_h, progress);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blurred_layer(
        &self,
        state: &DaemonState,
        liquid_ready: bool,
        width: f32,
        height: f32,
        px_w: u32,
        px_h: u32,
        radius: f32,
        cache: &mut Option<BlurCache>,
    ) -> Option<Rc<Pixmap>> {
        let frame = if liquid_ready {
            self.liquid.frame(state, [width, height])
        } else {
            None
        };
        let source_key = self.blur_source_key(state, liquid_ready, width, height)?;
        let (half_w, half_h) = blur_size(px_w, px_h);
        let key = BlurKey {
            source: source_key,
            width: half_w,
            height: half_h,
            radius: radius.to_bits(),
        };
        if let Some(cached) = cache.as_ref() {
            if cached.key == key {
                return Some(Rc::clone(&cached.pixmap));
            }
        }
        if let Some(prewarm_key) =
            self.render_prewarm_key(state, liquid_ready, px_w, px_h, radius)
        {
            if let Some((_, pixmap)) = self
                .prewarm_cache
                .iter()
                .find(|(cached, _)| cached == &prewarm_key)
            {
                let blurred = Rc::clone(pixmap);
                *cache = Some(BlurCache {
                    key,
                    pixmap: Rc::clone(&blurred),
                });
                return Some(blurred);
            }
        }
        let mut scene = gpu::Scene::new();
        if let Some(frame) = frame {
            scene.commands.push(GpuCommand::Liquid {
                active: frame.active,
                previous: frame.previous,
                viewport: frame.viewport,
                ratios: frame.ratios,
                cosines: frame.cosines,
                sines: frame.sines,
                crossfade: frame.crossfade,
                background: frame.background,
                light: frame.light,
            });
        } else {
            let source = self.media.as_ref().and_then(current_source)?;
            let (pos_x, pos_y) = effective_position(state);
            push_pixmap_scene(
                &mut scene,
                half_w as f32,
                half_h as f32,
                source,
                pos_x,
                pos_y,
                1.0,
            );
        }
        let mut pixmap = Pixmap::new(half_w, half_h)?;
        gpu::draw_scene(&scene, &mut pixmap);
        let blurred = blur_pixmap(&pixmap, half_w.max(half_h), blur_sigma(radius));
        let blurred = Rc::new(blurred);
        *cache = Some(BlurCache {
            key,
            pixmap: Rc::clone(&blurred),
        });
        Some(blurred)
    }
}

fn prewarm_blur(
    source: &Pixmap,
    key: &PrewarmBlurKey,
    pos_x: f32,
    pos_y: f32,
    radius: f32,
) -> Option<Pixmap> {
    let mut base = Pixmap::new(key.width, key.height)?;
    let mut canvas = base.as_mut();
    draw_pixmap_cover(&mut canvas, source, pos_x, pos_y, 1.0);
    Some(blur_pixmap(
        &base,
        key.width.max(key.height),
        blur_sigma(radius),
    ))
}

fn liquid_source_key(serial: u64, frame: &LiquidFrame) -> BlurSourceKey {
    BlurSourceKey::Liquid {
        serial,
        active: Rc::as_ptr(&frame.active) as usize,
        previous: Rc::as_ptr(&frame.previous) as usize,
        viewport: [frame.viewport[0].to_bits(), frame.viewport[1].to_bits()],
        ratios: [frame.ratios[0].to_bits(), frame.ratios[1].to_bits()],
        background: frame.background,
        light: frame.light,
    }
}

pub(crate) const MAX_COVER_DIMENSION: u32 = 512;

fn fit_cover_size(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (width, height);
    }
    let max = width.max(height);
    if max <= MAX_COVER_DIMENSION {
        return (width, height);
    }
    let scale = f64::from(MAX_COVER_DIMENSION) / f64::from(max);
    (
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    )
}

pub(crate) fn load_cover_pixmap(path: &str) -> Result<Pixmap, String> {
    let bytes = fs::read(path).map_err(|err| err.to_string())?;
    let mut image = crate::artwork::decode_rgba(&bytes, true).map_err(|err| err.to_string())?;
    let (width, height) = fit_cover_size(image.width(), image.height());
    if (width, height) != image.dimensions() {
        image = image::imageops::resize(
            &image,
            width,
            height,
            image::imageops::FilterType::Triangle,
        );
    }
    rgba_into_pixmap(image).ok_or_else(|| "invalid cover image".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> DaemonState {
        DaemonState::default()
    }

    #[test]
    fn effective_path_prefers_lock_then_desktop() {
        let mut s = state();
        assert_eq!(effective_path(&s), "");
        assert_eq!(scrim_alpha(&s), 0);
        s.wallpaper_path = "/desktop.png".into();
        assert_eq!(effective_path(&s), "/desktop.png");
        assert_eq!(scrim_alpha(&s), SCRIM_ALPHA);
        s.wallpaper_lock_path = "/lock.png".into();
        assert_eq!(effective_path(&s), "/lock.png");
        s.wallpaper_path.clear();
        assert_eq!(effective_path(&s), "/lock.png");
    }

    #[test]
    fn position_clamps_to_unit_range() {
        let mut s = state();
        s.wallpaper_lock_pos_x = -2.0;
        s.wallpaper_lock_pos_y = 3.0;
        assert_eq!(effective_position(&s), (0.0, 1.0));
        s.wallpaper_lock_pos_x = 0.25;
        s.wallpaper_lock_pos_y = 0.75;
        assert_eq!(effective_position(&s), (0.25, 0.75));
    }

    #[test]
    fn blur_size_rounds_half_and_keeps_minimum() {
        assert_eq!(blur_size(1920, 1080), (960, 540));
        assert_eq!(blur_size(1, 1), (1, 1));
        assert_eq!(blur_size(1919, 1079), (960, 540));
        assert_eq!(blur_size(3, 2), (2, 1));
    }

    #[test]
    fn cover_size_preserves_aspect_and_caps_512() {
        assert_eq!(fit_cover_size(200, 100), (200, 100));
        assert_eq!(fit_cover_size(512, 512), (512, 512));
        assert_eq!(fit_cover_size(1024, 512), (512, 256));
        assert_eq!(fit_cover_size(512, 1024), (256, 512));
        assert_eq!(fit_cover_size(1000, 333), (512, 170));
        assert_eq!(fit_cover_size(0, 1000), (0, 1000));
    }

    #[test]
    fn blur_radius_clamps_and_sigma_scales() {
        assert_eq!(clamp_blur_radius(-5.0), 0.0);
        assert_eq!(clamp_blur_radius(99.0), 32.0);
        assert_eq!(clamp_blur_radius(f32::NAN), 0.0);
        assert_eq!(blur_sigma(0.0), 0.0);
        assert!(blur_sigma(16.0) > blur_sigma(4.0));
        assert!(blur_sigma(64.0) <= blur_sigma(32.0) + f32::EPSILON);
    }

    #[test]
    fn blur_animation_uses_out_cubic_and_deadline() {
        let start = Instant::now();
        let mut anim = BlurAnimation::default();
        assert!(anim.set_target(16.0, start));
        assert!(!anim.set_target(16.0, start));
        assert!(anim.animating(start));
        assert_eq!(anim.next_deadline(start), Some(start + BLUR_DURATION));
        let half = start + Duration::from_millis(200);
        assert!((anim.value(half) - 14.0).abs() < 0.001);
        let end = start + BLUR_DURATION;
        assert_eq!(anim.value(end), 16.0);
        assert!(!anim.animating(end));
        assert!(anim.tick(end));
        assert!(!anim.tick(end));
        assert_eq!(anim.next_deadline(end), None);
        assert!(!anim.snap(16.0));
        assert!(anim.snap(0.0));
        assert_eq!(anim.value(end), 0.0);
        assert!(!anim.snap(0.0));
    }

    #[test]
    fn liquid_activation_requires_follow_cover_and_no_lock_path() {
        let mut s = state();
        s.vis_follow_music = true;
        s.theme.cover_path = "/cover.png".into();
        assert!(liquid_active(&s));
        s.wallpaper_lock_path = "/lock.png".into();
        assert!(!liquid_active(&s));
        s.wallpaper_lock_path.clear();
        s.vis_follow_music = false;
        assert!(!liquid_active(&s));
        s.vis_follow_music = true;
        s.theme.cover_path.clear();
        assert!(!liquid_active(&s));
    }

    #[test]
    fn liquid_ease_matches_curve_endpoints_and_monotonic() {
        assert_eq!(liquid_ease(0.0), 0.0);
        assert!((liquid_ease(1.0) - 1.0).abs() < 1e-5);
        assert!(liquid_ease(-1.0) == 0.0);
        assert!(liquid_ease(2.0) >= 0.9999);
        let mut last = 0.0;
        for i in 0..=20 {
            let value = liquid_ease(i as f32 / 20.0);
            assert!(value >= last - 1e-5);
            last = value;
        }
        assert!(liquid_ease(0.5) > 0.5);
    }

    #[test]
    fn liquid_trig_periods_match_qml() {
        let (cos, sin) = liquid_trig(0.0);
        assert!((cos[0] - 1.0).abs() < 1e-5);
        assert!(sin[0].abs() < 1e-5);
        let (cos, _) = liquid_trig(130_000.0);
        assert!((cos[0] - 1.0).abs() < 1e-5);
        let (cos, sin) = liquid_trig(90_000.0);
        assert!((cos[1] - 1.0).abs() < 1e-5);
        assert!(sin[1].abs() < 1e-5);
        let (cos, _) = liquid_trig(70_000.0);
        assert!((cos[2] - 1.0).abs() < 1e-5);
        assert_eq!(
            liquid_rotation_advance(LIQUID_ROTATION_PERIOD_MS - 10.0, 20.0),
            10.0
        );
        assert_eq!(liquid_rotation_advance(5.0, 500.0), 105.0);
        assert_eq!(liquid_rotation_advance(5.0, -10.0), 5.0);
    }

    #[test]
    fn liquid_timer_pause_and_playing_rules() {
        assert!(!liquid_timer_running(true, true, true, true));
        assert!(!liquid_timer_running(false, false, true, false));
        assert!(!liquid_timer_running(false, true, false, false));
        assert!(liquid_timer_running(false, true, true, false));
        assert!(liquid_timer_running(false, false, true, true));
        assert!(liquid_timer_running(false, true, false, true));
    }

    #[test]
    fn liquid_set_path_crossfade_and_tick_completion() {
        let mut liquid = LiquidState::default();
        assert!(liquid.set_path("/a.png", 1.5));
        assert!(!liquid.is_ready());
        assert_eq!(liquid.crossfade, 1.0);
        assert!(liquid.handle_active_ready("/a.png", Rc::new(Pixmap::new(2, 2).unwrap())));
        assert!(liquid.is_ready());
        assert!(!liquid.handle_active_ready("/a.png", Rc::new(Pixmap::new(2, 2).unwrap())));
        assert!(liquid.set_path("/b.png", 0.5));
        assert_eq!(liquid.previous_path, "/a.png");
        assert_eq!(liquid.previous_ratio, 1.5);
        assert_eq!(liquid.active_path, "/b.png");
        assert_eq!(liquid.crossfade, 0.0);
        assert!(liquid.is_ready());
        liquid.handle_active_ready("/b.png", Rc::new(Pixmap::new(2, 2).unwrap()));
        assert!(liquid.crossfade_active);
        assert_eq!(liquid.crossfade, 0.0);
        for _ in 0..5 {
            liquid.tick(100.0);
        }
        assert!(liquid.crossfade > 0.5 && liquid.crossfade < 1.0);
        assert!(liquid.crossfade_active);
        for _ in 0..5 {
            liquid.tick(100.0);
        }
        assert_eq!(liquid.crossfade, 1.0);
        assert!(!liquid.crossfade_active);
        assert_eq!(liquid.previous_path, "");
        assert_eq!(liquid.rotation_ms, 1000.0);
    }

    #[test]
    fn liquid_error_falls_back_to_previous_then_clears() {
        let mut liquid = LiquidState::default();
        liquid.set_path("/a.png", 1.0);
        liquid.handle_active_ready("/a.png", Rc::new(Pixmap::new(2, 2).unwrap()));
        liquid.set_path("/b.png", 1.0);
        assert!(liquid.handle_active_error("/b.png"));
        assert_eq!(liquid.active_path, "/a.png");
        assert!(liquid.active_ready);
        assert!(liquid.is_ready());
        assert_eq!(liquid.previous_path, "");
        assert!(liquid.set_path("/c.png", 1.0));
        assert_eq!(liquid.previous_path, "/a.png");
        assert!(liquid.handle_active_error("/c.png"));
        assert_eq!(liquid.active_path, "/a.png");
        let mut fresh = LiquidState::default();
        assert!(fresh.set_path("/x.png", 1.0));
        assert!(fresh.handle_active_error("/x.png"));
        assert_eq!(fresh.active_path, "");
        assert!(!fresh.is_ready());
    }

    #[test]
    fn liquid_frame_uses_supplied_background() {
        let mut liquid = LiquidState::default();
        assert!(liquid.set_path("/a.png", 2.0));
        assert!(liquid.handle_active_ready("/a.png", Rc::new(Pixmap::new(2, 2).unwrap())));
        let light = liquid
            .frame_background([255, 255, 255, 255], [100.0, 50.0])
            .unwrap();
        assert_eq!(light.background, [255, 255, 255, 255]);
        assert_eq!(light.viewport, [100.0, 50.0]);
        assert!(light.light);
        let dark = liquid
            .frame_background([20, 19, 19, 255], [10.0, 20.0])
            .unwrap();
        assert_eq!(dark.background, [20, 19, 19, 255]);
        assert!(!dark.light);
    }

    #[test]
    fn light_theme_uses_linearized_luminance() {
        assert!(!is_light_rgb(0, 0, 0));
        assert!(is_light_rgb(255, 255, 255));
        assert!(is_light_rgb(200, 200, 200));
        assert!(!is_light_rgb(128, 128, 128));
        assert!(!is_light_rgb(20, 19, 19));
    }

    #[test]
    fn blur_refresh_throttles_animated_sources() {
        let mut bg = LockBackground::default();
        let start = Instant::now();
        assert!(bg.note_blur_frame(start));
        let first = bg.blur_serial;
        assert!(!bg.note_blur_frame(start + Duration::from_millis(100)));
        assert_eq!(bg.blur_serial, first);
        assert!(bg.note_blur_frame(start + BLUR_REFRESH_INTERVAL));
        let second = bg.blur_serial;
        assert_ne!(second, first);
        bg.invalidate_blur();
        assert!(bg.blur_refreshed_at.is_none());
        assert!(bg.note_blur_frame(start + Duration::from_millis(300)));
        assert_ne!(bg.blur_serial, second);
    }

    #[test]
    fn liquid_blur_key_stays_stable_until_blur_refresh() {
        let mut bg = LockBackground::default();
        let mut s = state();
        s.vis_follow_music = true;
        s.theme.cover_path = "/cover.png".into();
        assert!(bg.liquid.set_path("/cover.png", 1.0));
        assert!(bg
            .liquid
            .handle_active_ready("/cover.png", Rc::new(Pixmap::new(2, 2).unwrap())));
        let key = bg.blur_source_key(&s, true, 100.0, 100.0).unwrap();
        bg.liquid.tick(66.0);
        bg.liquid_serial = bg.liquid_serial.wrapping_add(1);
        assert_eq!(bg.blur_source_key(&s, true, 100.0, 100.0).unwrap(), key);
        bg.blur_serial = bg.blur_serial.wrapping_add(1);
        assert_ne!(bg.blur_source_key(&s, true, 100.0, 100.0).unwrap(), key);
    }

    #[test]
    fn blurred_visibility_requires_shown_enabled_radius() {
        let mut bg = LockBackground::default();
        let mut s = state();
        let start = Instant::now();
        s.lock_blur_enabled = true;
        assert!(!bg.blurred_visible(&s, true, start));
        assert!(bg.blur.set_target(16.0, start));
        let done = start + BLUR_DURATION;
        assert!(bg.blurred_visible(&s, true, done));
        assert!(!bg.blurred_visible(&s, false, done));
        s.lock_blur_enabled = false;
        assert!(!bg.blurred_visible(&s, true, done));
    }

    #[test]
    fn lock_entry_snaps_blur_without_animation() {
        let mut bg = LockBackground::default();
        let mut s = state();
        s.lock_blur_enabled = true;
        s.blur_radius = 16.0;
        let start = Instant::now();
        let (tx, _rx) = channel::channel();
        bg.sync(&s, true, true, true, start, &tx);
        assert_eq!(bg.blur.value(start), 16.0);
        assert!(!bg.blur.animating(start));
        assert!(bg.blurred_visible(&s, true, start));
    }

    #[test]
    fn unlock_keeps_preloaded_media() {
        let mut bg = LockBackground::default();
        let mut s = state();
        s.wallpaper_path = "/wall.png".into();
        bg.requested_path = s.wallpaper_path.clone();
        bg.media = Some(Media::still(Rc::new(Pixmap::new(2, 2).unwrap())));
        let (tx, _rx) = channel::channel();
        let now = Instant::now();
        bg.sync(&s, true, false, false, now, &tx);
        assert!(bg.media.is_some());
        assert!(bg.blur.value(now) == 0.0);
    }

    #[test]
    fn blurred_video_redraws_are_throttled() {
        let mut bg = LockBackground::default();
        let mut s = state();
        let start = Instant::now();
        s.lock_blur_enabled = true;
        assert!(bg.blur.set_target(16.0, start));
        let now = start + BLUR_DURATION;
        bg.media_generation = 1;
        bg.media = Some(Media {
            kind: MediaKind::Video { frame: None },
            overview: None,
        });
        let frame = || vec![0u8; 16];
        assert!(bg.on_video_frame(1, 2, 2, frame(), false, &s, true, now));
        assert!(!bg.on_video_frame(
            1,
            2,
            2,
            frame(),
            false,
            &s,
            true,
            now + Duration::from_millis(100)
        ));
        assert!(bg.on_video_frame(
            1,
            2,
            2,
            frame(),
            false,
            &s,
            true,
            now + BLUR_REFRESH_INTERVAL
        ));
        assert!(bg.on_video_frame(
            1,
            2,
            2,
            frame(),
            false,
            &s,
            false,
            now + BLUR_REFRESH_INTERVAL
        ));
    }

    fn static_prewarm_media(path: &str, width: u32, height: u32) -> Media {
        Media {
            kind: MediaKind::Static(StaticSource {
                source: Some(Rc::new(Pixmap::new(width, height).unwrap())),
                cache_path: None,
                source_path: path.to_string(),
            }),
            overview: None,
        }
    }

    fn prewarm_background(media: Media) -> LockBackground {
        let mut bg = LockBackground::default();
        bg.media_generation = 7;
        bg.media = Some(media);
        bg
    }

    #[test]
    fn prewarm_key_tracks_source_position_size_and_radius() {
        let bg = prewarm_background(static_prewarm_media("/a.png", 8, 8));
        let mut s = state();
        let base = bg.prewarm_key("/a.png", &s, 4, 2, 16.0);
        assert_ne!(base, bg.prewarm_key("/b.png", &s, 4, 2, 16.0));
        assert_ne!(base, bg.prewarm_key("/a.png", &s, 4, 2, 8.0));
        assert_ne!(base, bg.prewarm_key("/a.png", &s, 4, 3, 16.0));
        s.wallpaper_lock_pos_x = 0.25;
        assert_ne!(base, bg.prewarm_key("/a.png", &s, 4, 2, 16.0));
        s.wallpaper_lock_pos_x = 0.5;
        let mut other = prewarm_background(static_prewarm_media("/a.png", 8, 8));
        other.media_generation += 1;
        assert_ne!(base, other.prewarm_key("/a.png", &s, 4, 2, 16.0));
    }

    #[test]
    fn prewarm_skips_disabled_liquid_and_dynamic_media() {
        let (tx, _rx) = channel::channel();
        let mut s = state();
        let mut bg = prewarm_background(static_prewarm_media("/a.png", 8, 8));
        s.lock_blur_enabled = false;
        bg.sync_prewarm(&s, &[(16, 16)], &tx);
        assert!(bg.prewarm_keys.is_empty());
        s.lock_blur_enabled = true;
        s.blur_radius = 0.0;
        bg.sync_prewarm(&s, &[(16, 16)], &tx);
        assert!(bg.prewarm_keys.is_empty());
        s.blur_radius = 16.0;
        s.vis_follow_music = true;
        s.theme.cover_path = "/cover.png".into();
        bg.sync_prewarm(&s, &[(16, 16)], &tx);
        assert!(bg.prewarm_keys.is_empty());
        s.vis_follow_music = false;
        s.theme.cover_path.clear();
        let mut animated = prewarm_background(Media {
            kind: MediaKind::Animated {
                frames: vec![Rc::new(Pixmap::new(8, 8).unwrap())],
                delays: vec![Duration::from_millis(100)],
                index: 0,
                next_at: Instant::now(),
            },
            overview: None,
        });
        animated.sync_prewarm(&s, &[(16, 16)], &tx);
        assert!(animated.prewarm_keys.is_empty());
        let mut video = prewarm_background(Media {
            kind: MediaKind::Video { frame: None },
            overview: None,
        });
        video.sync_prewarm(&s, &[(16, 16)], &tx);
        assert!(video.prewarm_keys.is_empty());
    }

    #[test]
    fn prewarm_result_is_reused_by_blurred_layer() {
        let (tx, rx) = channel::channel();
        let mut bg = prewarm_background(static_prewarm_media("/a.png", 8, 8));
        let s = state();
        bg.sync_prewarm(&s, &[(8, 8)], &tx);
        let started = Instant::now();
        let event = loop {
            match rx.try_recv() {
                Ok(event) => break event,
                Err(_) if started.elapsed() < Duration::from_secs(2) => {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(err) => panic!("prewarm event missing: {:?}", err),
            }
        };
        let AppEvent::LockBlurPrewarmed(generation, key, result) = event else {
            panic!("unexpected prewarm event");
        };
        let pixmap = result.expect("prewarm result");
        assert_eq!((pixmap.width(), pixmap.height()), (4, 4));
        assert!(bg.on_blur_prewarmed(generation, key, Some(pixmap)));
        let cached = Rc::clone(&bg.prewarm_cache[0].1);
        let mut cache = None;
        let blurred = bg
            .blurred_layer(&s, false, 8.0, 8.0, 8, 8, 16.0, &mut cache)
            .unwrap();
        assert!(Rc::ptr_eq(&blurred, &cached));
        assert_eq!(cache.as_ref().unwrap().key.width, 4);
        assert_eq!(cache.as_ref().unwrap().key.height, 4);
    }

    #[test]
    fn stale_prewarm_result_is_ignored() {
        let mut bg = prewarm_background(static_prewarm_media("/a.png", 8, 8));
        let s = state();
        let key = bg.prewarm_key("/a.png", &s, 4, 4, 16.0);
        bg.prewarm_keys = vec![key.clone()];
        bg.prewarm_generation = 2;
        assert!(!bg.on_blur_prewarmed(
            1,
            key.clone(),
            Some(Pixmap::new(4, 4).unwrap())
        ));
        assert!(bg.prewarm_cache.is_empty());
        assert!(bg.on_blur_prewarmed(2, key, Some(Pixmap::new(4, 4).unwrap())));
        assert_eq!(bg.prewarm_cache.len(), 1);
    }

    #[test]
    fn prewarm_keys_change_invalidates_cache_and_pending() {
        let (tx, _rx) = channel::channel();
        let mut bg = prewarm_background(static_prewarm_media("/a.png", 8, 8));
        let mut s = state();
        bg.sync_prewarm(&s, &[(8, 8)], &tx);
        assert_eq!(bg.prewarm_pending.len(), 1);
        let key = bg.prewarm_keys[0].clone();
        let generation = bg.prewarm_generation;
        assert!(bg.on_blur_prewarmed(
            generation,
            key,
            Some(Pixmap::new(4, 4).unwrap())
        ));
        assert_eq!(bg.prewarm_cache.len(), 1);
        bg.sync_prewarm(&s, &[(8, 8)], &tx);
        assert_eq!(bg.prewarm_generation, generation);
        assert_eq!(bg.prewarm_cache.len(), 1);
        assert!(bg.prewarm_pending.is_empty());
        s.blur_radius = 8.0;
        bg.sync_prewarm(&s, &[(8, 8)], &tx);
        assert_ne!(bg.prewarm_generation, generation);
        assert!(bg.prewarm_cache.is_empty());
        assert_eq!(bg.prewarm_pending.len(), 1);
    }
}
