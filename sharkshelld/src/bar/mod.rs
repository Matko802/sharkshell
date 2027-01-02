mod clock_menu;
mod control_center;
mod draw;
mod icons;
mod launcher;
mod lock;
mod model;
mod osd;
mod power;
pub(crate) mod settings_menu;
mod toast;
mod tray;

pub(crate) use lock::background::{
    liquid_timer_running, load_cover_pixmap, LiquidFrame, LiquidState, LIQUID_TICK_MS,
};

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use calloop::channel;
use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use serde_json::Value;
use smithay_client_toolkit::background_effect::{
    BackgroundEffectHandler, BackgroundEffectState,
};
use smithay_client_toolkit::compositor::{
    CompositorHandler, CompositorState, Region,
};
use smithay_client_toolkit::delegate_dispatch2;
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::pointer::{
    CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer,
};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use tiny_skia::Pixmap;
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::Capability as BackgroundEffectCapability;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{self, WpFractionalScaleV1};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use crate::gpu;
use clock_menu::{
    draw_clock_menu, draw_clock_progress_patch, draw_clock_stats_patch, draw_clock_vis_patch,
    ClockHit, ClockHub, ClockLayout, ClockOutcome,
};
use control_center::{
    apply_slider_drag_delta, drag_passed_threshold, draw_control_center, hit_has_ripple, hit_key,
    map_action, scan_message, slider_target, wheel_slider_target, ActionOutcome, CardAction,
    ControlCenter, ControlHit, ControlLayout, ControlSlider, PasswordKey, SliderQueue,
};
use draw::{
    bar_clock_patch_rect, draw_bar, draw_bar_clock_patch, draw_tray_menu,
    draw_visualizer_region, tray_menu_card_size, BarData, HitKind, Layout, Painter, TrayEntry,
    TrayMenuData, TrayMenuLayout,
};
use icons::{Fonts, IconCache};
use settings_menu::{
    draw_settings_menu, send_daemon, spawn_ipc, SettingsHit, SettingsHub,
    SettingsLayout, SettingsOutcome, CARD_HEIGHT, CARD_SURFACE_HEIGHT, CARD_WIDTH,
};
use model::{trim_wave_history, AudioState, BatteryState, DaemonState, VisMode, VisSettings};
use tray::{MenuEntry, TrayItem};
use osd::{
    draw_brightness_surface, draw_keyboard_brightness_surface, draw_volume_surface,
    outcome_messages, BrightnessOsd, KeyboardBrightnessOsd, OsdHit, OsdKind, OsdOutcome,
    VolumeOsd, VOLUME_SOUND_SCRIPT,
};

const BAR_HEIGHT: f32 = 30.0;

fn snap_px(value: f32, dpr: f32) -> f32 {
    let d = if dpr > 0.0 { dpr } else { 1.0 };
    (value * d).round() / d
}

fn control_max_card_height(screen_height: f32) -> f32 {
    320.0_f32.max(640.0_f32.min(screen_height - 80.0))
}

fn control_surface_size(dpr: f32, screen_height: f32) -> (u32, u32) {
    let card_width = snap_px(CARD_WIDTH, dpr);
    let width = (card_width + snap_px(8.0, dpr) + 2.0).ceil().max(1.0) as u32;
    let height = (control_max_card_height(screen_height) + 12.0).ceil().max(1.0) as u32;
    (width, height)
}

fn control_sequence_seed() -> i64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let max_ms = i64::MAX as u128 / 1000;
    (ms.min(max_ms) as i64 * 1000).max(1)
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct BlurShape {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: i32,
}

impl BlurShape {
    fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Self> {
        let x = x.round() as i32;
        let y = y.round() as i32;
        let w = w.round() as i32;
        let h = h.round() as i32;
        if w <= 0 || h <= 0 {
            return None;
        }
        let radius = (radius.round() as i32).clamp(0, w.min(h) / 2);
        Some(Self { x, y, w, h, radius })
    }
}

fn rounded_rect_spans(shape: BlurShape) -> Vec<(i32, i32, i32, i32)> {
    let left = shape.x;
    let top = shape.y;
    let right = shape.x + shape.w;
    let bottom = shape.y + shape.h;
    let radius = shape.radius.clamp(0, shape.w.min(shape.h) / 2);
    if radius <= 0 {
        return vec![(left, top, shape.w, shape.h)];
    }
    let radius_f = radius as f64;
    let top_center = top as f64 + radius_f;
    let bottom_center = bottom as f64 - radius_f;
    let span = |row: i32| -> (i32, i32) {
        let yc = row as f64 + 0.5;
        let dy = if yc < top_center {
            top_center - yc
        } else if yc > bottom_center {
            yc - bottom_center
        } else {
            0.0
        };
        if dy <= 0.0 {
            return (left, right);
        }
        let inset = radius_f - (radius_f * radius_f - dy * dy).max(0.0).sqrt();
        let xl = (left as f64 + inset).ceil() as i32;
        let xr = (right as f64 - inset).floor() as i32;
        (xl, xr)
    };
    let mut spans = Vec::new();
    let mut row = top;
    while row < bottom {
        let (xl, xr) = span(row);
        let mut end = row + 1;
        while end < bottom && span(end) == (xl, xr) {
            end += 1;
        }
        if xr > xl {
            spans.push((xl, row, xr - xl, end - row));
        }
        row = end;
    }
    spans
}

fn set_blur_shape(
    compositor: &CompositorState,
    background: &ExtBackgroundEffectSurfaceV1,
    shape: Option<BlurShape>,
) {
    let Some(shape) = shape else {
        background.set_blur_region(None);
        return;
    };
    let Ok(region) = Region::new(compositor) else {
        return;
    };
    for (x, y, w, h) in rounded_rect_spans(shape) {
        region.add(x, y, w, h);
    }
    background.set_blur_region(Some(region.wl_region()));
}

pub(crate) enum AppEvent {
    Daemon(Value),
    Audio(AudioState),
    Battery(BatteryState),
    VisFrame(u64),
    VisExit(u64),
    Tray(Vec<TrayItem>),
    SettingsInfo(settings_menu::InfoData, u64),
    SettingsAudio(settings_menu::AudioData, u64),
    SettingsPerf(settings_menu::PerfData, u64),
    ClockArt(u64, Option<Pixmap>),
    AuthResult(lock::auth::AuthResult),
    LockMediaLoaded(u64, Result<crate::wallpaper_media::LoadedMedia, String>),
    LockBlurPrewarmed(u64, lock::background::PrewarmBlurKey, Option<Pixmap>),
    LockVideoFrame(u64, u32, u32, Vec<u8>),
    LockVideoExit(u64),
    LockCoverLoaded(u64, String, Result<Pixmap, String>),
    LockAvatarLoaded(u64, (String, u32), Option<Pixmap>),
    LauncherClipboard(u64, Option<String>),
}

struct ScaleState {
    scale_factor: i32,
    preferred: Arc<AtomicU32>,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
}

impl ScaleState {
    fn render_scale(&self) -> f32 {
        if self.viewport.is_some() {
            let preferred = self.preferred.load(Ordering::Relaxed);
            if preferred > 0 {
                return preferred as f32 / 120.0;
            }
        }
        self.scale_factor.max(1) as f32
    }

    fn set_output_scale(&mut self, factor: i32) -> bool {
        let factor = factor.max(1);
        let mut changed = self.scale_factor != factor;
        self.scale_factor = factor;
        if self.fractional.is_none() {
            let next = (factor * 120) as u32;
            if self.preferred.load(Ordering::Relaxed) != next {
                self.preferred.store(next, Ordering::Relaxed);
                changed = true;
            }
        }
        changed
    }
}

struct PreferredScale {
    preferred: Arc<AtomicU32>,
}

impl Dispatch2<WpFractionalScaleV1, App> for PreferredScale {
    fn event(
        &self,
        state: &mut App,
        _proxy: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _conn: &Connection,
        _qh: &QueueHandle<App>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            self.preferred.store(scale, Ordering::Relaxed);
            state.fractional_scale_changed();
        }
    }
}

struct BarSurface {
    output: wl_output::WlOutput,
    name: Option<String>,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    pending: bool,
    width: u32,
    height: u32,
    scale: ScaleState,
    configured: bool,
    layout: Layout,
    hover: Option<HitKind>,
    pointer: (f32, f32),
    scratch: Option<Pixmap>,
    clock_patch: Option<Pixmap>,
    synced: [bool; 2],
    applied_scale: Option<(u32, u32, i32, bool)>,
    applied_input: Option<(bool, u32, u32)>,
    applied_zone: Option<i32>,
}

struct TrayMenuState {
    owner_key: String,
    bus: String,
    menu_path: String,
    entries: Vec<MenuEntry>,
    expanded: HashSet<i32>,
    scroll: f32,
    anchor_x: f32,
}

struct TrayMenuSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    width: u32,
    height: u32,
    requested_width: u32,
    requested_height: u32,
    requested_x: i32,
    requested_y: i32,
    scale: ScaleState,
    configured: bool,
    layout: TrayMenuLayout,
    hover: Option<usize>,
    pointer: (f32, f32),
}

struct SettingsSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    buffer_dirty: [Option<(i32, i32, i32, i32)>; 2],
    width: u32,
    height: u32,
    card_x: f32,
    card_y: f32,
    margin_x: i32,
    scale: ScaleState,
    configured: bool,
    layout: SettingsLayout,
    card_cache: Option<Pixmap>,
    cache_clean: bool,
    pointer: (f32, f32),
    hover: Option<SettingsHit>,
    blur_shape: Option<BlurShape>,
}

const CLOCK_CARD_CURVE: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];
const POWER_CARD_SURFACE_TOP: f32 = 10.0;
const POWER_CARD_SURFACE_PAD: f32 = 22.0;

#[derive(Clone, Copy)]
struct ClockCardAnim {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl ClockCardAnim {
    fn new(from: f32, to: f32, start: Instant, duration: Duration) -> Self {
        ClockCardAnim {
            from,
            to,
            start,
            duration,
        }
    }

    fn eval(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress <= 0.0 {
            return self.from;
        }
        if progress >= 1.0 {
            return self.to;
        }
        let x1 = CLOCK_CARD_CURVE[0];
        let y1 = CLOCK_CARD_CURVE[1];
        let x2 = CLOCK_CARD_CURVE[2];
        let y2 = CLOCK_CARD_CURVE[3];
        let x3 = CLOCK_CARD_CURVE[4];
        let y3 = CLOCK_CARD_CURVE[5];
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..24 {
            let t = (lo + hi) * 0.5;
            let mt = 1.0 - t;
            let x = 3.0 * mt * mt * t * x1 + 3.0 * mt * t * t * x2 + t * t * t * x3;
            if x < progress {
                lo = t;
            } else {
                hi = t;
            }
        }
        let t = (lo + hi) * 0.5;
        let mt = 1.0 - t;
        let eased = 3.0 * mt * mt * t * y1 + 3.0 * mt * t * t * y2 + t * t * t * y3;
        self.from + (self.to - self.from) * eased
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
            && (self.to - self.from).abs() > 0.0001
    }

    fn finished(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.duration
    }
}

struct ControlSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    buffer_dirty: [Option<(i32, i32, i32, i32)>; 2],
    width: u32,
    height: u32,
    requested_width: u32,
    requested_height: u32,
    scale: ScaleState,
    configured: bool,
    layout: ControlLayout,
    card_x: f32,
    card_y: f32,
    card_cache: Option<Pixmap>,
    cache_clean: bool,
    pointer: (f32, f32),
    hover: Option<ControlHit>,
    blur_shape: Option<BlurShape>,
    card_offset: f32,
    card_anim: Option<ClockCardAnim>,
    open_pending: bool,
    closing: bool,
    anim_active_last: bool,
    net_panel_open: bool,
    applied_input: Option<(bool, i32, i32, i32, i32, u32, u32)>,
}

impl ControlSurface {
    fn card_offset(&self, now: Instant) -> f32 {
        self.card_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(self.card_offset)
    }

    fn fresh_open(&mut self) {
        self.card_anim = None;
        self.card_offset = 1.0;
        self.open_pending = true;
        self.closing = false;
    }

    fn begin_pending_open(&mut self, now: Instant) {
        if self.open_pending {
            self.start_open(now);
        }
    }

    fn start_open(&mut self, now: Instant) {
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = false;
        self.card_offset = from;
        self.card_anim = Some(ClockCardAnim::new(
            from,
            0.0,
            now,
            Duration::from_millis(500),
        ));
    }

    fn start_close(&mut self, now: Instant) {
        if self.closing {
            return;
        }
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = true;
        self.card_offset = from;
        self.card_anim = Some(ClockCardAnim::new(
            from,
            1.0,
            now,
            Duration::from_millis(500),
        ));
    }

    fn card_animating(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.active(now))
            .unwrap_or(false)
    }

    fn close_anim_finished(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.finished(now))
            .unwrap_or(true)
    }
}

struct PowerSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    blur_shape: Option<BlurShape>,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    buffer_dirty: [Option<(i32, i32, i32, i32)>; 2],
    width: u32,
    height: u32,
    card_width: f32,
    margin_x: i32,
    scale: ScaleState,
    configured: bool,
    card_cache: Option<Pixmap>,
    cache_clean: bool,
    card_offset: f32,
    card_anim: Option<ClockCardAnim>,
    open_pending: bool,
    closing: bool,
}

impl PowerSurface {
    fn card_offset(&self, now: Instant) -> f32 {
        self.card_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(self.card_offset)
    }

    fn has_card_anim(&self) -> bool {
        self.card_anim.is_some()
    }

    fn begin_pending_open(&mut self, now: Instant) {
        if self.open_pending {
            self.start_open(now);
        }
    }

    fn start_open(&mut self, now: Instant) {
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = false;
        self.card_offset = from;
        self.card_anim = Some(ClockCardAnim::new(
            from,
            0.0,
            now,
            Duration::from_millis(500),
        ));
    }

    fn start_close(&mut self, now: Instant) {
        if self.closing {
            return;
        }
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = true;
        self.card_offset = from;
        self.card_anim = Some(ClockCardAnim::new(
            from,
            1.0,
            now,
            Duration::from_millis(500),
        ));
    }

    fn card_animating(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.active(now))
            .unwrap_or(false)
    }

    fn close_anim_finished(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.finished(now))
            .unwrap_or(true)
    }
}

struct LauncherSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    blur_shape: Option<BlurShape>,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    buffer_dirty: [Option<(i32, i32, i32, i32)>; 2],
    width: u32,
    height: u32,
    scale: ScaleState,
    configured: bool,
    layout: launcher::render::LauncherLayout,
    card_cache: Option<Pixmap>,
    cache_clean: bool,
    pointer: (f32, f32),
    hover: Option<launcher::render::LauncherHit>,
    applied_input: Option<(bool, i32, i32, i32, i32, u32, u32)>,
    keyboard_focused: bool,
}

struct OsdSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    blur_shape: Option<BlurShape>,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    scratch: Option<Pixmap>,
    width: u32,
    height: u32,
    scale: ScaleState,
    configured: bool,
    pending: bool,
    hover: Option<OsdHit>,
    pointer: (f32, f32),
    applied_input: Option<(bool, i32, i32, i32, i32, u32, u32)>,
}

struct ToastSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    blur_shape: Option<BlurShape>,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    scratch: Option<Pixmap>,
    width: u32,
    height: u32,
    scale: ScaleState,
    configured: bool,
    pending: bool,
    applied_input: Option<(bool, i32, i32, i32, i32)>,
    notif_id: i64,
}

struct ClockSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    background: Option<ExtBackgroundEffectSurfaceV1>,
    blur_applied: bool,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    buffer_dirty: [Option<(i32, i32, i32, i32)>; 2],
    width: u32,
    height: u32,
    card_x: f32,
    card_y: f32,
    margin_x: i32,
    scale: ScaleState,
    configured: bool,
    layout: ClockLayout,
    card_cache: Option<Pixmap>,
    vis_patch: Option<Pixmap>,
    cache_clean: bool,
    pointer: (f32, f32),
    hover: Option<ClockHit>,
    blur_shape: Option<BlurShape>,
    card_offset: f32,
    card_anim: Option<ClockCardAnim>,
    open_pending: bool,
    closing: bool,
}

impl ClockSurface {
    fn card_offset(&self, now: Instant) -> f32 {
        self.card_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(self.card_offset)
    }

    fn has_card_anim(&self) -> bool {
        self.card_anim.is_some()
    }

    fn fresh_open(&mut self) {
        self.card_anim = None;
        self.card_offset = 1.0;
        self.open_pending = true;
        self.closing = false;
    }

    fn begin_pending_open(&mut self, now: Instant) {
        if self.open_pending {
            self.start_open(now);
        }
    }

    fn start_open(&mut self, now: Instant) {
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = false;
        self.card_offset = from;
        self.card_anim = Some(ClockCardAnim::new(
            from,
            0.0,
            now,
            Duration::from_millis(500),
        ));
    }

    fn start_close(&mut self, now: Instant) {
        if self.closing {
            return;
        }
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = true;
        self.card_offset = from;
        self.card_anim = Some(ClockCardAnim::new(
            from,
            1.0,
            now,
            Duration::from_millis(500),
        ));
    }

    fn card_animating(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.active(now))
            .unwrap_or(false)
    }

    fn close_anim_finished(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.finished(now))
            .unwrap_or(true)
    }
}

#[inline]
fn swizzle_rgba_to_bgra(dst: &mut [u8], src: &[u8]) {
    let bytes = dst.len().min(src.len()) & !3;
    let dst = &mut dst[..bytes];
    let src = &src[..bytes];
    let (sp, sw, ss) = unsafe { src.align_to::<u32>() };
    let (dp, dw, ds) = unsafe { dst.align_to_mut::<u32>() };
    if sp.is_empty() && ss.is_empty() && dp.is_empty() && ds.is_empty() {
        for (s, d) in sw.iter().zip(dw.iter_mut()) {
            let v = u32::from_le_bytes(s.to_ne_bytes());
            let out = (v & 0xFF00_FF00)
                | ((v & 0x00FF_0000) >> 16)
                | ((v & 0x0000_00FF) << 16);
            *d = u32::from_ne_bytes(out.to_le_bytes());
        }
    } else {
        for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
    }
}

fn clear_shm_rect(canvas: &mut [u8], width: u32, height: u32, rect: (i32, i32, i32, i32)) {
    let x0 = rect.0.max(0).min(width as i32) as usize;
    let x1 = rect.2.max(0).min(width as i32) as usize;
    let y0 = rect.1.max(0).min(height as i32) as usize;
    let y1 = rect.3.max(0).min(height as i32) as usize;
    if x1 <= x0 {
        return;
    }
    for y in y0..y1 {
        let row = y * width as usize;
        let start = (row + x0) * 4;
        let end = (row + x1) * 4;
        if end <= canvas.len() {
            canvas[start..end].fill(0);
        }
    }
}

fn sync_launcher_results(
    launcher: &mut launcher::LauncherRuntime,
    results: &[model::LauncherResult],
    pinned_ids: &[String],
    now: Instant,
) -> bool {
    launcher.state.results_changed(results, pinned_ids, now)
}

fn card_blit_rect(
    width: u32,
    height: u32,
    src_w: u32,
    src_h: u32,
    dx: i32,
    dy: i32,
    opacity: f32,
) -> Option<(i32, i32, i32, i32)> {
    if opacity <= 0.0 || src_w == 0 || src_h == 0 {
        return None;
    }
    let x0 = dx.max(0);
    let y0 = dy.max(0);
    let x1 = (dx + src_w as i32).min(width as i32);
    let y1 = (dy + src_h as i32).min(height as i32);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some((x0, y0, x1, y1))
}

fn clear_before_card_blit(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    old_rect: Option<(i32, i32, i32, i32)>,
    src_w: u32,
    src_h: u32,
    dx: i32,
    dy: i32,
    opacity: f32,
) {
    let Some(rect) = old_rect else {
        return;
    };
    if opacity >= 0.999 {
        if let Some(next) = card_blit_rect(width, height, src_w, src_h, dx, dy, opacity) {
            if next.0 <= rect.0 && next.1 <= rect.1 && next.2 >= rect.2 && next.3 >= rect.3 {
                return;
            }
            if rect.1 < next.1 {
                clear_shm_rect(
                    canvas,
                    width,
                    height,
                    (rect.0, rect.1, rect.2, next.1.min(rect.3)),
                );
            }
            if rect.3 > next.3 {
                clear_shm_rect(
                    canvas,
                    width,
                    height,
                    (rect.0, next.3.max(rect.1), rect.2, rect.3),
                );
            }
            let y0 = rect.1.max(next.1);
            let y1 = rect.3.min(next.3);
            if y1 > y0 {
                if rect.0 < next.0 {
                    clear_shm_rect(
                        canvas,
                        width,
                        height,
                        (rect.0, y0, next.0.min(rect.2), y1),
                    );
                }
                if rect.2 > next.2 {
                    clear_shm_rect(
                        canvas,
                        width,
                        height,
                        (next.2.max(rect.0), y0, rect.2, y1),
                    );
                }
            }
            return;
        }
    }
    clear_shm_rect(canvas, width, height, rect);
}

fn blit_card_to_shm(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    src: &Pixmap,
    dx: i32,
    dy: i32,
    opacity: f32,
) -> Option<(i32, i32, i32, i32)> {
    let (x0, y0, x1, y1) =
        card_blit_rect(width, height, src.width(), src.height(), dx, dy, opacity)?;
    let sx0 = (x0 - dx) as usize;
    let sy0 = (y0 - dy) as usize;
    let src_w = src.width() as usize;
    let src_data = src.data();
    let op = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    let cols = (x1 - x0) as usize;
    let rows = (y1 - y0) as usize;
    if op == 255 {
        for row in 0..rows {
            let s_base = (sy0 + row) * src_w + sx0;
            let src_row = &src_data[s_base * 4..(s_base + cols) * 4];
            let d_start = (((y0 as usize) + row) * width as usize + x0 as usize) * 4;
            let dst_row = &mut canvas[d_start..d_start + cols * 4];
            swizzle_rgba_to_bgra(dst_row, src_row);
        }
    } else {
        let mut lut = [0u8; 256];
        for i in 0..256 {
            lut[i] = ((i as u32 * op + 127) / 255) as u8;
        }
        for row in 0..rows {
            let s_base = (sy0 + row) * src_w + sx0;
            let src_row = &src_data[s_base * 4..(s_base + cols) * 4];
            let d_start = (((y0 as usize) + row) * width as usize + x0 as usize) * 4;
            let dst_row = &mut canvas[d_start..d_start + cols * 4];
            for (s, d) in src_row
                .chunks_exact(4)
                .zip(dst_row.chunks_exact_mut(4))
            {
                d[0] = lut[s[2] as usize];
                d[1] = lut[s[1] as usize];
                d[2] = lut[s[0] as usize];
                d[3] = lut[s[3] as usize];
            }
        }
    }
    Some((x0, y0, x1, y1))
}

pub(crate) struct SurfaceBuffers {
    slots: [Option<Buffer>; 2],
    dmabuf: crate::dmabuf::DmabufBuffers,
    dmabuf_active: bool,
    dmabuf_enabled: bool,
    size: (u32, u32),
    next: usize,
    recent: Option<usize>,
    slot_generation: u64,
}

impl SurfaceBuffers {
    pub(crate) fn new() -> Self {
        SurfaceBuffers {
            slots: [None, None],
            dmabuf: crate::dmabuf::DmabufBuffers::new(),
            dmabuf_active: false,
            dmabuf_enabled: false,
            size: (0, 0),
            next: 0,
            recent: None,
            slot_generation: 0,
        }
    }

    fn bump_slot_generation(&mut self) {
        self.slot_generation = self.slot_generation.wrapping_add(1).max(1);
    }

    pub(crate) fn slot_generation(&self) -> u64 {
        self.slot_generation
    }

    pub(crate) fn new_dmabuf() -> Self {
        let mut buffers = Self::new();
        buffers.dmabuf_enabled = true;
        buffers
    }

    pub(crate) fn acquire(&mut self, pool: &mut SlotPool, width: u32, height: u32) -> Option<usize> {
        self.acquire_with(pool, width, height, wl_shm::Format::Argb8888)
    }

    pub(crate) fn acquire_with(
        &mut self,
        pool: &mut SlotPool,
        width: u32,
        height: u32,
        format: wl_shm::Format,
    ) -> Option<usize> {
        if width == 0 || height == 0 {
            return None;
        }
        if self.dmabuf_enabled {
            if let Some(state) = crate::dmabuf::current() {
                let swap = format != wl_shm::Format::Abgr8888;
                match self.dmabuf.acquire(&state, width, height, swap) {
                    crate::dmabuf::DmabufAcquire::Acquired(index) => {
                        if !self.dmabuf_active {
                            self.slots = [None, None];
                            self.recent = None;
                            self.dmabuf_active = true;
                            self.bump_slot_generation();
                        }
                        return Some(index);
                    }
                    crate::dmabuf::DmabufAcquire::Busy => return None,
                    crate::dmabuf::DmabufAcquire::Unavailable => {
                        if self.dmabuf_active {
                            self.dmabuf_active = false;
                            self.dmabuf.clear();
                            self.bump_slot_generation();
                        }
                    }
                }
            } else if self.dmabuf_active {
                self.dmabuf_active = false;
                self.dmabuf.clear();
                self.bump_slot_generation();
            }
        } else if self.dmabuf_active {
            self.dmabuf_active = false;
            self.dmabuf.clear();
            self.bump_slot_generation();
        }
        if self.size != (width, height) {
            self.slots = [None, None];
            self.size = (width, height);
            self.next = 0;
            self.recent = None;
            self.bump_slot_generation();
        }
        if self.slots.iter().any(|b| b.is_none()) {
            let slot_len = width as usize * height as usize * 4;
            let aligned = (slot_len + 63) & !63;
            let want = aligned.saturating_mul(2);
            if pool.len() < want && pool.resize(want).is_err() {
                return None;
            }
            let stride = (width * 4) as i32;
            for idx in 0..2 {
                match pool.create_buffer(
                    width as i32,
                    height as i32,
                    stride,
                    format,
                ) {
                    Ok((buffer, _)) => self.slots[idx] = Some(buffer),
                    Err(_) => {
                        self.slots = [None, None];
                        self.recent = None;
                        return None;
                    }
                }
            }
            self.bump_slot_generation();
        }
        if let Some(idx) = self.recent {
            let free = self.slots[idx]
                .as_ref()
                .map_or(false, |b| !b.slot().has_active_buffers());
            if free {
                self.next = (idx + 1) % 2;
                return Some(idx);
            }
        }
        for offset in 0..2 {
            let idx = (self.next + offset) % 2;
            let free = self.slots[idx]
                .as_ref()
                .map_or(false, |b| !b.slot().has_active_buffers());
            if free {
                self.recent = Some(idx);
                self.next = (idx + 1) % 2;
                return Some(idx);
            }
        }
        None
    }

    pub(crate) fn canvas<'a>(&'a mut self, index: usize, pool: &'a mut SlotPool) -> Option<&'a mut [u8]> {
        if self.dmabuf_active {
            return self.dmabuf.canvas(index);
        }
        self.slots.get_mut(index)?.as_mut()?.canvas(pool)
    }

    pub(crate) fn attach(&mut self, index: usize, wl: &wl_surface::WlSurface) -> bool {
        if self.dmabuf_active {
            return self.dmabuf.attach(index, wl);
        }
        self.slots
            .get_mut(index)
            .and_then(|b| b.as_mut())
            .map_or(false, |b| b.attach_to(wl).is_ok())
    }

    pub(crate) fn render_scene(&mut self, index: usize, scene: &gpu::Scene) -> bool {
        if !self.dmabuf_active {
            return false;
        }
        self.dmabuf.render_scene(index, scene)
    }

    pub(crate) fn render_scene_partial(
        &mut self,
        index: usize,
        scene: &gpu::Scene,
        rects: &[(i32, i32, u32, u32)],
    ) -> bool {
        if !self.dmabuf_active {
            return false;
        }
        self.dmabuf.render_scene_partial(index, scene, rects)
    }

    pub(crate) fn partial_ready(&self, index: usize) -> bool {
        !self.dmabuf_active || self.dmabuf.slot_initialized(index)
    }

    pub(crate) fn uses_dmabuf(&self) -> bool {
        self.dmabuf_active
    }
}

struct TrayMenuBackdrop {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    viewport: Option<WpViewport>,
    width: u32,
    height: u32,
    configured: bool,
}

const VIS_FRAME_MAX: usize = 256;

struct VisFrameSlot {
    data: [f64; VIS_FRAME_MAX],
    len: usize,
    pending: bool,
}

struct VisLatest {
    frame: Mutex<VisFrameSlot>,
    pending: AtomicBool,
}

impl VisLatest {
    fn new() -> Self {
        VisLatest {
            frame: Mutex::new(VisFrameSlot {
                data: [0.0; VIS_FRAME_MAX],
                len: 0,
                pending: false,
            }),
            pending: AtomicBool::new(false),
        }
    }

    fn store(&self, frame: &[f64], tx: &channel::Sender<AppEvent>, generation: u64) {
        let len = frame.len().min(VIS_FRAME_MAX);
        let notify = {
            let mut slot = self.frame.lock().unwrap_or_else(|error| error.into_inner());
            slot.data[..len].copy_from_slice(&frame[..len]);
            slot.len = len;
            slot.pending = true;
            !self.pending.swap(true, Ordering::AcqRel)
        };
        if notify {
            let _ = tx.send(AppEvent::VisFrame(generation));
        }
    }

    fn take_into(&self, out: &mut Vec<f64>) -> bool {
        let mut slot = self.frame.lock().unwrap_or_else(|error| error.into_inner());
        if !slot.pending {
            return false;
        }
        out.clear();
        out.extend_from_slice(&slot.data[..slot.len]);
        slot.pending = false;
        self.pending.store(false, Ordering::Release);
        true
    }
}

struct VisWorker {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    latest: Arc<VisLatest>,
}

impl VisWorker {
    fn is_finished(&self) -> bool {
        self.handle
            .as_ref()
            .map_or(true, |handle| handle.is_finished())
    }
}

struct VisRuntime {
    settings: VisSettings,
    levels: Vec<f64>,
    frame_scratch: Vec<f64>,
    wave_levels: Vec<f64>,
    wave_scratch: Vec<f64>,
    wave_history: Vec<f64>,
    has_audio: bool,
    last_active: Option<Instant>,
    last_sound: Option<Instant>,
    last_frame: Option<Instant>,
    last_restart: Option<Instant>,
    hide_deadline: Option<Instant>,
    restart_deadline: Option<Instant>,
    worker: Option<VisWorker>,
    generation: u64,
    wanted: bool,
    visualizer_available: bool,
}

impl VisRuntime {
    fn new() -> Self {
        let mut settings = VisSettings::default();
        settings.load_from_settings();
        let visualizer_available = backend_available();
        VisRuntime {
            settings,
            levels: Vec::new(),
            frame_scratch: Vec::new(),
            wave_levels: Vec::new(),
            wave_scratch: Vec::new(),
            wave_history: Vec::new(),
            has_audio: false,
            last_active: None,
            last_sound: None,
            last_frame: None,
            last_restart: None,
            hide_deadline: None,
            restart_deadline: None,
            worker: None,
            generation: 0,
            wanted: false,
            visualizer_available,
        }
    }

    fn clear_visual(&mut self) {
        self.levels.clear();
        self.wave_levels.clear();
        self.wave_history.clear();
    }

    fn topbar_visible(&self, locked: bool, media_menu_open: bool) -> bool {
        self.settings.topbar && self.has_audio && !locked && !media_menu_open
    }
}

fn backend_available() -> bool {
    true
}

#[derive(Default)]
struct PendingRedraws {
    bar: bool,
    clock: bool,
    clock_progress: bool,
    clock_stats: bool,
    control: bool,
    settings: bool,
    power: bool,
    launcher: bool,
    menu: bool,
    lock: bool,
    volume_osd: bool,
    brightness_osd: bool,
    keyboard_osd: bool,
    toasts: bool,
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    compositor_state: CompositorState,
    background_effect: BackgroundEffectState,
    layer_shell: LayerShell,
    shm: Shm,
    viewporter: Option<WpViewporter>,
    fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    themed_pointer: Option<ThemedPointer<()>>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    cursor_icon: CursorIcon,
    surfaces: Vec<BarSurface>,
    menu: Option<TrayMenuState>,
    menu_surface: Option<TrayMenuSurface>,
    menu_backdrop: Option<TrayMenuBackdrop>,
    settings: SettingsHub,
    settings_surface: Option<SettingsSurface>,
    settings_backdrop: Option<TrayMenuBackdrop>,
    settings_last_reload: Instant,
    clock: ClockHub,
    clock_surface: Option<ClockSurface>,
    clock_backdrop: Option<TrayMenuBackdrop>,
    control: ControlCenter,
    control_surface: Option<ControlSurface>,
    control_backdrop: Option<TrayMenuBackdrop>,
    control_sliders: SliderQueue,
    control_last_scan: Instant,
    control_scan_active: bool,
    power: power::PowerMenu,
    power_surface: Option<PowerSurface>,
    power_backdrop: Option<TrayMenuBackdrop>,
    power_pressed: Option<usize>,
    power_anim_active_last: bool,
    launcher: launcher::LauncherRuntime,
    launcher_surface: Option<LauncherSurface>,
    launcher_backdrop: Option<TrayMenuBackdrop>,
    launcher_clipboard_gen: u64,
    lock: lock::LockRuntime,
    volume_osd: VolumeOsd,
    volume_surfaces: Vec<OsdSurface>,
    brightness_osd: BrightnessOsd,
    brightness_surfaces: Vec<OsdSurface>,
    keyboard_osd: KeyboardBrightnessOsd,
    keyboard_surfaces: Vec<OsdSurface>,
    toasts: toast::ToastManager,
    toast_surfaces: Vec<ToastSurface>,
    settings_info_gen: u64,
    settings_audio_gen: u64,
    settings_perf_gen: u64,
    modifiers: Modifiers,
    state: DaemonState,
    audio: AudioState,
    battery: BatteryState,
    vis: VisRuntime,
    vis_points: Vec<(f32, f32)>,
    fonts: Fonts,
    icons: IconCache,
    tray_items: Vec<TrayItem>,
    tray_views: Vec<TrayEntry>,
    clock_text: String,
    last_clock: Option<(u8, u8, u8)>,
    last_settings_gen: u64,
    last_idle_check: Instant,
    last_process_check: Instant,
    last_tray_resolve_scale: f32,
    last_tray_retry: Instant,
    exit: bool,
    event_tx: channel::Sender<AppEvent>,
    pending: PendingRedraws,
    anim_frame_at: Option<Instant>,
    anim_frame_due: bool,
}

impl App {
    fn new(
        registry_state: RegistryState,
        output_state: OutputState,
        seat_state: SeatState,
        compositor_state: CompositorState,
        background_effect: BackgroundEffectState,
        layer_shell: LayerShell,
        shm: Shm,
        viewporter: Option<WpViewporter>,
        fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
        session_lock_manager: Option<ExtSessionLockManagerV1>,
        event_tx: channel::Sender<AppEvent>,
    ) -> Self {
        let icons = IconCache::new();
        let mut app = App {
            registry_state,
            output_state,
            seat_state,
            compositor_state,
            background_effect,
            layer_shell,
            shm,
            viewporter,
            fractional_scale_manager,
            themed_pointer: None,
            keyboard: None,
            cursor_icon: CursorIcon::Default,
            surfaces: Vec::new(),
            menu: None,
            menu_surface: None,
            menu_backdrop: None,
            settings: SettingsHub::new(),
            settings_surface: None,
            settings_backdrop: None,
            settings_last_reload: Instant::now(),
            clock: ClockHub::new(),
            clock_surface: None,
            clock_backdrop: None,
            control: ControlCenter::default(),
            control_surface: None,
            control_backdrop: None,
            control_sliders: SliderQueue::new(control_sequence_seed()),
            control_last_scan: Instant::now(),
            control_scan_active: false,
            power: power::PowerMenu::default(),
            power_surface: None,
            power_backdrop: None,
            power_pressed: None,
            power_anim_active_last: false,
            launcher: launcher::LauncherRuntime::new(),
            launcher_surface: None,
            launcher_backdrop: None,
            launcher_clipboard_gen: 0,
            lock: lock::LockRuntime::new(session_lock_manager),
            volume_osd: VolumeOsd::new(Instant::now()),
            volume_surfaces: Vec::new(),
            brightness_osd: BrightnessOsd::new(Instant::now()),
            brightness_surfaces: Vec::new(),
            keyboard_osd: KeyboardBrightnessOsd::new(Instant::now()),
            keyboard_surfaces: Vec::new(),
            toasts: toast::ToastManager::new(),
            toast_surfaces: Vec::new(),
            settings_info_gen: 0,
            settings_audio_gen: 0,
            settings_perf_gen: 0,
            modifiers: Modifiers::default(),
            state: DaemonState::default(),
            audio: AudioState::default(),
            battery: BatteryState::default(),
            vis: VisRuntime::new(),
            vis_points: Vec::new(),
            fonts: Fonts::load(),
            icons,
            tray_items: Vec::new(),
            tray_views: Vec::new(),
            clock_text: String::new(),
            last_clock: None,
            last_settings_gen: u64::MAX,
            last_idle_check: Instant::now(),
            last_process_check: Instant::now(),
            last_tray_resolve_scale: 0.0,
            last_tray_retry: Instant::now(),
            exit: false,
            event_tx,
            pending: PendingRedraws::default(),
            anim_frame_at: None,
            anim_frame_due: true,
        };
        app.update_clock();
        app
    }

    fn update_clock(&mut self) -> bool {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as libc::time_t)
            .unwrap_or(0);
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
        if !ok {
            return false;
        }
        let key = (tm.tm_hour as u8, tm.tm_min as u8, tm.tm_sec as u8);
        if self.last_clock == Some(key) {
            return false;
        }
        self.last_clock = Some(key);
        self.clock_text = format!("{:02}:{:02}:{:02}", key.0, key.1, key.2);
        true
    }

    fn max_scale(&self) -> f32 {
        self.surfaces
            .iter()
            .map(|s| s.scale.render_scale())
            .fold(0.0_f32, f32::max)
            .max(1.0)
    }

    fn create_scale_state(
        &self,
        surface: &wl_surface::WlSurface,
        qh: &QueueHandle<App>,
        scale_factor: i32,
    ) -> ScaleState {
        let scale_factor = scale_factor.max(1);
        let preferred = Arc::new(AtomicU32::new((scale_factor * 120) as u32));
        let viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(surface, qh, ()));
        let fractional = if viewport.is_some() {
            self.fractional_scale_manager.as_ref().map(|manager| {
                manager.get_fractional_scale(
                    surface,
                    qh,
                    PreferredScale {
                        preferred: preferred.clone(),
                    },
                )
            })
        } else {
            None
        };
        surface.set_buffer_scale(if viewport.is_some() { 1 } else { scale_factor });
        ScaleState {
            scale_factor,
            preferred,
            viewport,
            fractional,
        }
    }

    fn fractional_scale_changed(&mut self) {
        self.sync_tray_scale();
        self.redraw_all();
        if self.menu.is_some() {
            self.redraw_menu_and_refresh();
        }
        if self.settings_surface.is_some() {
            self.redraw_settings();
        }
        if self.clock_surface.is_some() {
            self.redraw_clock();
        }
        if self.control_surface.is_some() {
            self.redraw_control();
        }
        if self.power_surface.is_some() {
            self.redraw_power();
        }
        if self.launcher_surface.is_some() {
            self.redraw_launcher();
        }
        if !self.volume_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::Volume);
        }
        if !self.brightness_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::Brightness);
        }
        if !self.keyboard_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::KeyboardBrightness);
        }
        if !self.toast_surfaces.is_empty() {
            self.redraw_toast_surfaces();
        }
        self.lock_fractional_scale_changed();
    }

    fn sync_tray_scale(&mut self) -> bool {
        let desired = self.max_scale();
        if (desired - self.last_tray_resolve_scale).abs() > 0.001 && !self.tray_items.is_empty() {
            self.resolve_tray_views();
            return true;
        }
        false
    }

    fn resolve_tray_views(&mut self) {
        let scale = self.max_scale();
        let px = (16.0 * scale).round().max(1.0) as u32;
        let mut views = Vec::new();
        for item in &self.tray_items {
            if item.passive {
                continue;
            }
            let pixmap = self.icons.tray_pixmap(&item.icon, px);
            views.push(TrayEntry {
                key: item.key.clone(),
                pixmap,
            });
        }
        self.tray_views = views;
        self.last_tray_resolve_scale = scale;
    }

    fn set_cursor_icon(&mut self, conn: &Connection, icon: CursorIcon, force: bool) {
        if !force && self.cursor_icon == icon {
            return;
        }
        self.cursor_icon = icon;
        if let Some(pointer) = self.themed_pointer.as_ref() {
            let _ = pointer.set_cursor(conn, icon);
        }
    }

    fn close_tray_menu(&mut self) {
        self.menu_surface = None;
        self.menu_backdrop = None;
        self.menu = None;
    }

    fn pick_settings_output(&self, screen: Option<&str>) -> Option<wl_output::WlOutput> {
        if let Some(name) = screen.filter(|name| !name.is_empty()) {
            if let Some(surface) = self.surfaces.iter().find(|s| s.name.as_deref() == Some(name)) {
                return Some(surface.output.clone());
            }
        }
        self.surfaces
            .first()
            .map(|s| s.output.clone())
            .or_else(|| self.output_state.outputs().next())
    }

    fn open_settings_menu(
        &mut self,
        qh: &QueueHandle<App>,
        screen: Option<&str>,
        tab: usize,
    ) {
        let Some(output) = self.pick_settings_output(screen) else {
            return;
        };
        if !self.toasts.cards().is_empty()
            || !self.toast_surfaces.is_empty()
            || !self.state.notif_popups.is_empty()
        {
            self.hide_toasts(true);
        }
        self.close_clock_menu(false);
        self.close_control_center(false);
        let now = Instant::now();
        if let Some(surface) = self.settings_surface.as_ref() {
            if surface.output == output {
                let mut outcome = SettingsOutcome::default();
                if self.settings.state.closing {
                    self.settings.state.start_open(now);
                    outcome.redraw = true;
                } else if tab != self.settings.state.tab {
                    self.settings.state.set_tab(tab, now);
                    outcome.redraw = true;
                } else if self.settings.reload() {
                    outcome.redraw = true;
                }
                outcome.refresh_audio = tab == 1;
                outcome.refresh_perf = tab == 4;
                outcome.refresh_info = tab == 6;
                self.apply_settings_outcome(outcome);
                return;
            }
        }
        self.finish_close_settings_menu();
        self.close_tray_menu();
        let info = self.output_state.info(&output);
        let scale_factor = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let screen_w = info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(w, _)| w.max(1) as f32)
            .unwrap_or(1280.0);
        let margin_x = ((screen_w - CARD_WIDTH) / 2.0).round().max(0.0) as i32;
        let backdrop_surface = self.compositor_state.create_surface(qh);
        let backdrop_viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&backdrop_surface, qh, ()));
        backdrop_surface.set_buffer_scale(1);
        let backdrop_layer = self.layer_shell.create_layer_surface(
            qh,
            backdrop_surface,
            Layer::Top,
            Some("sharkshell-settings-backdrop"),
            Some(&output),
        );
        backdrop_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        backdrop_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        backdrop_layer.set_exclusive_zone(-1);
        backdrop_layer.set_size(0, 0);
        backdrop_layer.commit();
        let Ok(backdrop_pool) = SlotPool::new(64, &self.shm) else {
            return;
        };
        self.settings_backdrop = Some(TrayMenuBackdrop {
            output: output.clone(),
            layer: backdrop_layer,
            pool: backdrop_pool,
            buffers: SurfaceBuffers::new(),
            viewport: backdrop_viewport,
            width: 0,
            height: 0,
            configured: false,
        });
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, scale_factor);
        let background = self.background_effect.get_background_effect(&surface, qh).ok();
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("sharkshell-settings-menu"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_exclusive_zone(-1);
        layer.set_size(
            CARD_WIDTH.round() as u32,
            CARD_SURFACE_HEIGHT.round() as u32,
        );
        layer.set_margin(BAR_HEIGHT as i32, 0, 0, margin_x);
        layer.commit();
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            return;
        };
        self.settings_surface = Some(SettingsSurface {
            output,
            layer,
            background,
            blur_applied: false,
            pool,
            buffers: SurfaceBuffers::new(),
            buffer_dirty: [None, None],
            width: 0,
            height: 0,
            card_x: 0.0,
            card_y: 0.0,
            margin_x,
            scale,
            configured: false,
            layout: SettingsLayout::default(),
            card_cache: None,
            cache_clean: false,
            pointer: (-1.0, -1.0),
            hover: None,
            blur_shape: None,
        });
        let outcome = self.settings.open(tab);
        self.settings.state.fresh_open();
        self.apply_settings_outcome(outcome);
    }

    fn finish_close_settings_menu(&mut self) {
        self.settings_surface = None;
        self.settings_backdrop = None;
        self.settings.state.reset_closed_card();
        self.settings.state.dragging = None;
        self.settings.state.clear_slider_waves();
        self.settings.state.search_focus = false;
        self.settings.state.hover = None;
        self.settings.state.end_tab_repeat();
        self.settings.data.avatar_pixmap = None;
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn close_settings_menu(&mut self, notify: bool) {
        if self.settings_surface.is_none() || self.settings.state.closing {
            return;
        }
        let now = Instant::now();
        self.settings.state.start_close(now);
        if notify {
            send_daemon(serde_json::json!({"op": "settings.set", "open": false}));
        }
        self.redraw_settings();
    }

    fn apply_settings_outcome(&mut self, outcome: SettingsOutcome) {
        if outcome.renderer_changed {
            self.redraw_all();
        }
        if let Some(id) = outcome.audio_default {
            self.spawn_settings_audio_set(id);
        } else if outcome.refresh_audio {
            self.spawn_settings_audio();
        }
        if outcome.perf_invalidate {
            self.next_perf_gen();
        } else if outcome.refresh_perf {
            self.spawn_settings_perf();
        }
        if outcome.refresh_info {
            self.spawn_settings_info();
        }
        if outcome.close {
            self.close_settings_menu(true);
            if let Some(picker) = outcome.picker {
                match picker {
                    "wallpaper" => spawn_ipc("wallpaper", "toggle"),
                    "avatar" => spawn_ipc("avatar", "toggle"),
                    _ => {}
                }
            }
        } else if outcome.redraw {
            self.redraw_settings();
        }
    }

    fn osd_surfaces(&self, kind: OsdKind) -> &[OsdSurface] {
        match kind {
            OsdKind::Volume => &self.volume_surfaces,
            OsdKind::Brightness => &self.brightness_surfaces,
            OsdKind::KeyboardBrightness => &self.keyboard_surfaces,
        }
    }

    fn ensure_osd_surfaces(&mut self, qh: &QueueHandle<App>, kind: OsdKind) {
        if self.state.locked {
            return;
        }
        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        let mut created = Vec::new();
        for output in outputs {
            if self.osd_surfaces(kind).iter().any(|s| s.output == output) {
                continue;
            }
            let Some(info) = self.output_state.info(&output) else {
                continue;
            };
            let output_scale = info.scale_factor.max(1);
            let surface = self.compositor_state.create_surface(qh);
            let scale = self.create_scale_state(&surface, qh, output_scale);
            let background = self.background_effect.get_background_effect(&surface, qh).ok();
            let layer = self.layer_shell.create_layer_surface(
                qh,
                surface,
                Layer::Overlay,
                Some("quickshell-modal"),
                Some(&output),
            );
            layer.set_anchor(Anchor::BOTTOM);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer.set_exclusive_zone(-1);
            layer.set_size(
                osd::SURFACE_WIDTH as u32,
                osd::SURFACE_HEIGHT as u32,
            );
            layer.commit();
            let Ok(pool) = SlotPool::new(256, &self.shm) else {
                continue;
            };
            created.push(OsdSurface {
                output,
                layer,
                background,
                blur_applied: false,
                blur_shape: None,
                pool,
                buffers: SurfaceBuffers::new(),
                scratch: None,
                width: 0,
                height: 0,
                scale,
                configured: false,
                pending: false,
                hover: None,
                pointer: (-1.0, -1.0),
                applied_input: None,
            });
        }
        match kind {
            OsdKind::Volume => self.volume_surfaces.extend(created),
            OsdKind::Brightness => self.brightness_surfaces.extend(created),
            OsdKind::KeyboardBrightness => self.keyboard_surfaces.extend(created),
        }
    }

    fn update_osd_blur(&mut self, kind: OsdKind, index: usize, shape: Option<BlurShape>) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let (shape, background) = {
            let Some(surface) = self.osd_surfaces(kind).get(index) else {
                return;
            };
            let shape = if supported { shape } else { None };
            let want = shape.is_some();
            if surface.blur_applied == want && surface.blur_shape == shape {
                return;
            }
            let Some(background) = surface.background.clone() else {
                return;
            };
            (shape, background)
        };
        if shape.is_some() {
            set_blur_shape(&self.compositor_state, &background, shape);
        } else {
            background.set_blur_region(None);
        }
        let surface = match kind {
            OsdKind::Volume => self.volume_surfaces.get_mut(index),
            OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
            OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
        };
        if let Some(surface) = surface {
            surface.blur_applied = shape.is_some();
            surface.blur_shape = shape;
        }
    }

    fn redraw_osd_surfaces(&mut self, kind: OsdKind) {
        let len = self.osd_surfaces(kind).len();
        for i in 0..len {
            self.redraw_osd_surface(kind, i);
        }
    }

    fn redraw_osd_surface(&mut self, kind: OsdKind, index: usize) -> bool {
        let now = Instant::now();
        let Some((logical_w, logical_h, scale, px_w, px_h)) =
            self.osd_surfaces(kind).get(index).and_then(|s| {
                if !s.configured || s.width == 0 || s.height == 0 {
                    None
                } else {
                    let scale = s.scale.render_scale();
                    let logical_w = s.width.max(1);
                    let logical_h = s.height.max(1);
                    let px_w = (logical_w as f32 * scale).round().max(1.0) as u32;
                    let px_h = (logical_h as f32 * scale).round().max(1.0) as u32;
                    Some((logical_w, logical_h, scale, px_w, px_h))
                }
            })
        else {
            return false;
        };
        let buffer_index = {
            let surface = match kind {
                OsdKind::Volume => self.volume_surfaces.get_mut(index),
                OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
                OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
            };
            let Some(surface) = surface else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, px_w, px_h) {
                Some(index) => index,
                None => {
                    surface.pending = true;
                    return false;
                }
            }
        };
        let reuse = match kind {
            OsdKind::Volume => self.volume_surfaces.get_mut(index),
            OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
            OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
        }
        .and_then(|s| s.scratch.take());
        let pixmap = match kind {
            OsdKind::Volume => draw_volume_surface(
                &self.audio,
                &mut self.volume_osd,
                &self.fonts,
                &mut self.icons,
                &self.state.theme,
                logical_w as f32,
                logical_h as f32,
                scale,
                now,
                reuse,
            ),
            OsdKind::Brightness => draw_brightness_surface(
                self.state.brightness,
                &mut self.brightness_osd,
                &self.fonts,
                &mut self.icons,
                &self.state.theme,
                logical_w as f32,
                logical_h as f32,
                scale,
                now,
                reuse,
            ),
            OsdKind::KeyboardBrightness => draw_keyboard_brightness_surface(
                self.state.keyboard_brightness,
                &mut self.keyboard_osd,
                &self.fonts,
                &mut self.icons,
                &self.state.theme,
                logical_w as f32,
                logical_h as f32,
                scale,
                now,
                reuse,
            ),
        };
        let wrote = {
            let surface = match kind {
                OsdKind::Volume => self.volume_surfaces.get_mut(index),
                OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
                OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
            };
            let Some(surface) = surface else {
                return false;
            };
            match surface.buffers.canvas(buffer_index, &mut surface.pool) {
                Some(canvas) => {
                    swizzle_rgba_to_bgra(canvas, pixmap.data());
                    true
                }
                None => false,
            }
        };
        let surface = match kind {
            OsdKind::Volume => self.volume_surfaces.get_mut(index),
            OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
            OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
        };
        if let Some(surface) = surface {
            surface.scratch = Some(pixmap);
        }
        if !wrote {
            let surface = match kind {
                OsdKind::Volume => self.volume_surfaces.get_mut(index),
                OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
                OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
            };
            if let Some(surface) = surface {
                surface.pending = true;
            }
            return false;
        }
        let width = logical_w as f32;
        let height = logical_h as f32;
        let (visible, card_x, card_y, card_w, card_h) = match kind {
            OsdKind::Volume => {
                let visible = self.volume_osd.visible(now);
                let (x, y, w, h) = self.volume_osd.card_rect(width, height, now);
                (visible, x, y, w, h)
            }
            OsdKind::Brightness => {
                let visible = self.brightness_osd.visible(now);
                let (x, y, w, h) = self.brightness_osd.card_rect(width, height, now);
                (visible, x, y, w, h)
            }
            OsdKind::KeyboardBrightness => {
                let visible = self.keyboard_osd.visible(now);
                let (x, y, w, h) = self.keyboard_osd.card_rect(width, height, now);
                (visible, x, y, w, h)
            }
        };
        let x0 = card_x.round().clamp(0.0, width) as i32;
        let y0 = card_y.round().clamp(0.0, height) as i32;
        let x1 = (card_x + card_w).round().clamp(0.0, width) as i32;
        let y1 = (card_y + card_h).round().clamp(0.0, height) as i32;
        let input_key = (
            visible,
            x0,
            y0,
            (x1 - x0).max(0),
            (y1 - y0).max(0),
            logical_w,
            logical_h,
        );
        let blur_shape = if self.state.theme.transparent && visible {
            BlurShape::rounded(
                card_x + 1.0,
                card_y + 1.0,
                card_w - 2.0,
                card_h - 2.0,
                self.state.theme.shape_extra_large() - 1.0,
            )
        } else {
            None
        };
        self.update_osd_blur(kind, index, blur_shape);
        let surface = match kind {
            OsdKind::Volume => self.volume_surfaces.get_mut(index),
            OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
            OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
        };
        let Some(surface) = surface else {
            return false;
        };
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(logical_w as i32, logical_h as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        if surface.applied_input != Some(input_key) {
            if let Ok(region) = Region::new(&self.compositor_state) {
                if visible && x1 > x0 && y1 > y0 {
                    region.add(x0, y0, x1 - x0, y1 - y0);
                }
                wl.set_input_region(Some(region.wl_region()));
                surface.applied_input = Some(input_key);
            }
        }
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !surface.buffers.attach(buffer_index, &wl) {
            surface.pending = true;
            return false;
        }
        surface.layer.commit();
        surface.pending = false;
        match kind {
            OsdKind::Volume => self.volume_osd.mark_ready(),
            OsdKind::Brightness => self.brightness_osd.mark_ready(),
            OsdKind::KeyboardBrightness => self.keyboard_osd.mark_ready(),
        }
        true
    }

    fn apply_osd_outcome(&mut self, qh: &QueueHandle<App>, kind: OsdKind, outcome: OsdOutcome) {
        if outcome.slider_delta != 0 {
            self.state.control_slider_drags = apply_slider_drag_delta(
                self.state.control_slider_drags,
                outcome.slider_delta,
            );
        }
        for message in outcome_messages(&outcome) {
            send_daemon(message);
        }
        if outcome.play_sound {
            spawn_volume_sound();
        }
        if outcome.show_surfaces {
            self.ensure_osd_surfaces(qh, kind);
            let enter_pending = match kind {
                OsdKind::Volume => self.volume_osd.enter_pending(),
                OsdKind::Brightness => self.brightness_osd.enter_pending(),
                OsdKind::KeyboardBrightness => self.keyboard_osd.enter_pending(),
            };
            let configured = self.osd_surfaces(kind).iter().any(|s| s.configured);
            if enter_pending && configured {
                match kind {
                    OsdKind::Volume => self.volume_osd.begin_enter(Instant::now()),
                    OsdKind::Brightness => self.brightness_osd.begin_enter(Instant::now()),
                    OsdKind::KeyboardBrightness => self.keyboard_osd.begin_enter(Instant::now()),
                }
                self.redraw_osd_surfaces(kind);
            }
        }
        if outcome.destroy_surfaces {
            match kind {
                OsdKind::Volume => self.volume_surfaces.clear(),
                OsdKind::Brightness => self.brightness_surfaces.clear(),
                OsdKind::KeyboardBrightness => self.keyboard_surfaces.clear(),
            }
            self.cursor_icon = CursorIcon::Default;
        }
        if outcome.redraw {
            self.redraw_osd_surfaces(kind);
        }
    }

    fn apply_volume_outcome(&mut self, qh: &QueueHandle<App>, outcome: OsdOutcome) {
        self.apply_osd_outcome(qh, OsdKind::Volume, outcome);
    }

    fn apply_brightness_outcome(&mut self, qh: &QueueHandle<App>, outcome: OsdOutcome) {
        self.apply_osd_outcome(qh, OsdKind::Brightness, outcome);
    }

    fn apply_keyboard_outcome(&mut self, qh: &QueueHandle<App>, outcome: OsdOutcome) {
        self.apply_osd_outcome(qh, OsdKind::KeyboardBrightness, outcome);
    }

    fn toast_menu_open(&self) -> bool {
        self.state.ui.control_open
            || self.state.ui.clock_open
            || self.state.ui.settings_open
            || self.state.ui.launcher_open
            || self.state.ui.launcher_close_pending
    }

    fn hide_toasts(&mut self, notify: bool) {
        self.toasts.hide();
        self.toast_surfaces.clear();
        self.state.notif_popups.clear();
        if notify {
            send_daemon(serde_json::json!({"op": "notif.hidePopups"}));
        }
    }

    fn sync_toasts(&mut self, qh: &QueueHandle<App>) {
        if self.toast_menu_open() || self.state.locked {
            return;
        }
        let now = Instant::now();
        let changed = self.toasts.sync(&self.state.notif_popups, now);
        self.ensure_toast_surfaces(qh);
        if changed {
            self.redraw_toast_surfaces();
        }
    }

    fn ensure_toast_surfaces(&mut self, qh: &QueueHandle<App>) {
        let Some(output) = self.pick_settings_output(None) else {
            return;
        };
        let ids: Vec<i64> = self
            .toasts
            .cards()
            .iter()
            .map(|card| card.notif_id())
            .collect();
        self.toast_surfaces
            .retain(|s| s.output == output && ids.contains(&s.notif_id));
        let info = self.output_state.info(&output);
        let output_scale = info
            .as_ref()
            .map(|i| i.scale_factor)
            .unwrap_or(1)
            .max(1);
        for id in ids {
            if self.toast_surfaces.iter().any(|s| s.notif_id == id) {
                continue;
            }
            let surface = self.compositor_state.create_surface(qh);
            let scale = self.create_scale_state(&surface, qh, output_scale);
            let background = self.background_effect.get_background_effect(&surface, qh).ok();
            let layer = self.layer_shell.create_layer_surface(
                qh,
                surface,
                Layer::Overlay,
                Some("quickshell-modal"),
                Some(&output),
            );
            layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::RIGHT);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer.set_exclusive_zone(-1);
            layer.set_margin(0, toast::SURFACE_RIGHT_MARGIN, 0, 0);
            layer.set_size(toast::CARD_WIDTH.round() as u32, 0);
            layer.commit();
            let Ok(pool) = SlotPool::new(256, &self.shm) else {
                continue;
            };
            self.toast_surfaces.push(ToastSurface {
                output: output.clone(),
                layer,
                background,
                blur_applied: false,
                blur_shape: None,
                pool,
                buffers: SurfaceBuffers::new(),
                scratch: None,
                width: 0,
                height: 0,
                scale,
                configured: false,
                pending: false,
                applied_input: None,
                notif_id: id,
            });
        }
    }

    fn update_toast_blur(&mut self, index: usize, shape: Option<BlurShape>) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let Some(surface) = self.toast_surfaces.get(index) else {
            return;
        };
        let shape = if supported { shape } else { None };
        let want = shape.is_some();
        if surface.blur_applied == want && surface.blur_shape == shape {
            return;
        }
        let Some(background) = surface.background.clone() else {
            return;
        };
        if want {
            set_blur_shape(&self.compositor_state, &background, shape);
        } else {
            background.set_blur_region(None);
        }
        if let Some(surface) = self.toast_surfaces.get_mut(index) {
            surface.blur_applied = want;
            surface.blur_shape = if want { shape } else { None };
        }
    }

    fn redraw_toast_surfaces(&mut self) {
        for i in 0..self.toast_surfaces.len() {
            self.redraw_toast_surface(i);
        }
    }

    fn redraw_toast_surface(&mut self, index: usize) -> bool {
        let now = Instant::now();
        let Some((logical_w, logical_h, scale, px_w, px_h, notif_id)) =
            self.toast_surfaces.get(index).and_then(|s| {
                if !s.configured || s.width == 0 || s.height == 0 {
                    None
                } else {
                    let scale = s.scale.render_scale();
                    let logical_w = s.width.max(1);
                    let logical_h = s.height.max(1);
                    let px_w = (logical_w as f32 * scale).round().max(1.0) as u32;
                    let px_h = (logical_h as f32 * scale).round().max(1.0) as u32;
                    Some((logical_w, logical_h, scale, px_w, px_h, s.notif_id))
                }
            })
        else {
            return false;
        };
        let buffer_index = {
            let Some(surface) = self.toast_surfaces.get_mut(index) else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, px_w, px_h) {
                Some(index) => index,
                None => {
                    surface.pending = true;
                    return false;
                }
            }
        };
        let reuse = self
            .toast_surfaces
            .get_mut(index)
            .and_then(|s| s.scratch.take());
        let Some(card) = self.toasts.card_mut(notif_id) else {
            if let Some(surface) = self.toast_surfaces.get_mut(index) {
                surface.pending = true;
            }
            return false;
        };
        let (pixmap, frame) = toast::draw_toast_surface(
            card,
            &self.fonts,
            &mut self.icons,
            &self.state.theme,
            logical_w as f32,
            logical_h as f32,
            scale,
            now,
            reuse,
        );
        let wrote = {
            let Some(surface) = self.toast_surfaces.get_mut(index) else {
                return false;
            };
            match surface.buffers.canvas(buffer_index, &mut surface.pool) {
                Some(canvas) => {
                    swizzle_rgba_to_bgra(canvas, pixmap.data());
                    true
                }
                None => false,
            }
        };
        if let Some(surface) = self.toast_surfaces.get_mut(index) {
            surface.scratch = Some(pixmap);
        }
        if !wrote {
            if let Some(surface) = self.toast_surfaces.get_mut(index) {
                surface.pending = true;
            }
            return false;
        }
        let width = logical_w as f32;
        let height = logical_h as f32;
        let x0 = frame.card_x.round().clamp(0.0, width) as i32;
        let y0 = frame.card_y.round().clamp(0.0, height) as i32;
        let x1 = (frame.card_x + toast::CARD_WIDTH)
            .round()
            .clamp(0.0, width) as i32;
        let y1 = (frame.card_y + frame.card_h)
            .round()
            .clamp(0.0, height) as i32;
        let rect = if x1 > x0 && y1 > y0 {
            Some((x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        };
        let input_key = match rect {
            Some((x, y, w, h)) => (true, x, y, w, h),
            None => (false, 0, 0, 0, 0),
        };
        let blur_shape = if self.state.theme.transparent && frame.entered && rect.is_some() {
            BlurShape::rounded(
                frame.card_x,
                frame.card_y,
                toast::CARD_WIDTH,
                frame.card_h,
                self.state.theme.shape_large(),
            )
        } else {
            None
        };
        self.update_toast_blur(index, blur_shape);
        let Some(surface) = self.toast_surfaces.get_mut(index) else {
            return false;
        };
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(logical_w as i32, logical_h as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        if surface.applied_input != Some(input_key) {
            if let Ok(region) = Region::new(&self.compositor_state) {
                if let Some((x, y, w, h)) = rect {
                    region.add(x, y, w, h);
                }
                wl.set_input_region(Some(region.wl_region()));
                surface.applied_input = Some(input_key);
            }
        }
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !surface.buffers.attach(buffer_index, &wl) {
            surface.pending = true;
            return false;
        }
        surface.layer.commit();
        surface.pending = false;
        true
    }

    fn handle_toast_pointer(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<App>,
        event: &PointerEvent,
    ) {
        let Some(index) = self
            .toast_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == &event.surface)
        else {
            return;
        };
        let notif_id = self.toast_surfaces[index].notif_id;
        let now = Instant::now();
        let kind = match event.kind {
            PointerEventKind::Enter { .. } => toast::ToastPointerKind::Enter,
            PointerEventKind::Motion { .. } => toast::ToastPointerKind::Motion,
            PointerEventKind::Leave { .. } => toast::ToastPointerKind::Leave,
            PointerEventKind::Press { button, .. } => toast::ToastPointerKind::Press(button),
            PointerEventKind::Release { button, .. } => toast::ToastPointerKind::Release(button),
            PointerEventKind::Axis { .. } => return,
        };
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        let outcome = {
            let Some(card) = self.toasts.card_mut(notif_id) else {
                return;
            };
            card.handle_pointer(&self.fonts, now, kind, x, y)
        };
        for message in outcome.messages {
            send_daemon(message);
        }
        if outcome.redraw {
            self.redraw_toast_surface(index);
        }
        match event.kind {
            PointerEventKind::Leave { .. } => {
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                let icon = if outcome.cursor_pointer {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, icon, force);
            }
            _ => {
                let icon = if outcome.cursor_pointer {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, icon, false);
            }
        }
    }

    fn clock_tab_visible(&self, tab: usize) -> bool {
        self.state.ui.clock_open
            && self
                .clock_surface
                .as_ref()
                .map_or(false, |s| !s.closing)
            && self.clock.state.tab == tab
    }

    fn clock_media_visible(&self) -> bool {
        self.clock_tab_visible(2)
    }

    fn open_clock_menu(
        &mut self,
        qh: &QueueHandle<App>,
        screen: Option<&str>,
        tab: usize,
    ) {
        let Some(output) = self.pick_settings_output(screen) else {
            return;
        };
        let tab = tab.min(2);
        let now = Instant::now();
        if let Some(surface) = self.clock_surface.as_ref() {
            if surface.output == output {
                self.clock.set_screen(screen.map(str::to_string));
                if surface.closing {
                    if let Some(surface) = self.clock_surface.as_mut() {
                        surface.start_open(now);
                    }
                    self.apply_clock_outcome(ClockOutcome {
                        redraw: true,
                        ..Default::default()
                    });
                } else if self.clock.state.tab != tab {
                    self.clock.state.set_tab(tab, now);
                    self.apply_clock_outcome(ClockOutcome {
                        redraw: true,
                        ..Default::default()
                    });
                }
                return;
            }
        }
        self.finish_close_clock_menu();
        self.close_settings_menu(false);
        self.close_control_center(false);
        self.close_tray_menu();
        let info = self.output_state.info(&output);
        let scale_factor = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let screen_w = info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(w, _)| w.max(1) as f32)
            .unwrap_or(1280.0);
        let margin_x = ((screen_w - CARD_WIDTH) / 2.0).round().max(0.0) as i32;
        let backdrop_surface = self.compositor_state.create_surface(qh);
        let backdrop_viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&backdrop_surface, qh, ()));
        backdrop_surface.set_buffer_scale(1);
        let backdrop_layer = self.layer_shell.create_layer_surface(
            qh,
            backdrop_surface,
            Layer::Top,
            Some("sharkshell-clock-backdrop"),
            Some(&output),
        );
        backdrop_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        backdrop_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        backdrop_layer.set_exclusive_zone(-1);
        backdrop_layer.set_size(0, 0);
        backdrop_layer.commit();
        let Ok(backdrop_pool) = SlotPool::new(64, &self.shm) else {
            return;
        };
        self.clock_backdrop = Some(TrayMenuBackdrop {
            output: output.clone(),
            layer: backdrop_layer,
            pool: backdrop_pool,
            buffers: SurfaceBuffers::new(),
            viewport: backdrop_viewport,
            width: 0,
            height: 0,
            configured: false,
        });
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, scale_factor);
        let background = self.background_effect.get_background_effect(&surface, qh).ok();
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("sharkshell-clock-menu"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_exclusive_zone(-1);
        layer.set_size(
            CARD_WIDTH.round() as u32,
            CARD_SURFACE_HEIGHT.round() as u32,
        );
        layer.set_margin(BAR_HEIGHT as i32, 0, 0, margin_x);
        layer.commit();
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            return;
        };
        self.clock_surface = Some(ClockSurface {
            output,
            layer,
            background,
            blur_applied: false,
            pool,
            buffers: SurfaceBuffers::new(),
            buffer_dirty: [None, None],
            width: 0,
            height: 0,
            card_x: 0.0,
            card_y: 0.0,
            margin_x,
            scale,
            configured: false,
            layout: ClockLayout::default(),
            card_cache: None,
            vis_patch: None,
            cache_clean: false,
            pointer: (-1.0, -1.0),
            hover: None,
            blur_shape: None,
            card_offset: 1.0,
            card_anim: None,
            open_pending: true,
            closing: false,
        });
        self.clock.set_screen(screen.map(str::to_string));
        let outcome = self.clock.prepare(tab, now);
        if let Some(surface) = self.clock_surface.as_mut() {
            surface.fresh_open();
        }
        self.apply_clock_outcome(outcome);
    }

    fn finish_close_clock_menu(&mut self) {
        self.clock_surface = None;
        self.clock_backdrop = None;
        self.clock.reset_closed();
        self.clock.reset_vis();
        self.clock.set_screen(None);
        self.update_vis_wanted();
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn close_clock_menu(&mut self, notify: bool) {
        if self.clock_surface.is_none() {
            self.clock_backdrop = None;
            return;
        }
        if self
            .clock_surface
            .as_ref()
            .map_or(false, |s| s.closing)
        {
            return;
        }
        let now = Instant::now();
        if let Some(surface) = self.clock_surface.as_mut() {
            surface.start_close(now);
        }
        if notify {
            send_daemon(serde_json::json!({"op": "ui.clock.close"}));
        }
        self.redraw_clock();
        self.update_vis_wanted();
    }

    fn apply_clock_outcome(&mut self, outcome: ClockOutcome) {
        if outcome.close {
            self.close_clock_menu(outcome.close_notify);
        } else if outcome.redraw {
            self.redraw_clock();
        }
        self.update_vis_wanted();
    }

    fn sync_clock_menu(&mut self, qh: &QueueHandle<App>) {
        let tab = self.state.ui.clock_tab.clamp(0, 2) as usize;
        let screen = self.state.ui.clock_screen.clone();
        if self.state.ui.clock_open {
            let desired = self.pick_settings_output(screen.as_deref());
            let same_output = match (&self.clock_surface, desired.as_ref()) {
                (Some(surface), Some(output)) => &surface.output == output,
                _ => false,
            };
            if same_output {
                let now = Instant::now();
                let mut redraw = false;
                if let Some(surface) = self.clock_surface.as_mut() {
                    if surface.closing {
                        surface.start_open(now);
                        redraw = true;
                    }
                }
                if self.clock.state.tab != tab {
                    self.clock.state.set_tab(tab, now);
                    redraw = true;
                }
                if redraw {
                    self.apply_clock_outcome(ClockOutcome {
                        redraw: true,
                        ..Default::default()
                    });
                }
            } else {
                self.open_clock_menu(qh, screen.as_deref(), tab);
            }
        } else if self.clock_surface.is_some() || self.clock_backdrop.is_some() {
            self.close_clock_menu(false);
        }
    }

    fn update_clock_blur(&mut self, shape: Option<BlurShape>) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let Some(surface) = self.clock_surface.as_ref() else {
            return;
        };
        let shape = if supported { shape } else { None };
        let want = shape.is_some();
        if surface.blur_applied == want && surface.blur_shape == shape {
            return;
        }
        let Some(background) = surface.background.clone() else {
            return;
        };
        if want {
            set_blur_shape(&self.compositor_state, &background, shape);
        } else {
            background.set_blur_region(None);
        }
        if let Some(surface) = self.clock_surface.as_mut() {
            surface.blur_applied = want;
            surface.blur_shape = if want { shape } else { None };
        }
    }

    fn redraw_clock(&mut self) -> bool {
        self.redraw_clock_inner(false)
    }

    fn redraw_clock_animation(&mut self) -> bool {
        if !self.anim_frame_due {
            return false;
        }
        let at = Instant::now();
        let drew = self.redraw_clock_inner(true);
        if drew {
            self.anim_frame_at = Some(at);
        }
        drew
    }

    fn clock_patch_layout(&self, now: Instant, tab: usize) -> Option<(ClockLayout, f32)> {
        let surface = self.clock_surface.as_ref()?;
        if !surface.configured
            || surface.width == 0
            || surface.height == 0
            || surface.closing
            || surface.card_animating(now)
            || surface.card_offset(now).abs() > 0.001
            || !surface.cache_clean
            || surface.card_cache.is_none()
            || self.clock.state.tab != tab
            || self.clock.animating(now)
        {
            return None;
        }
        let scale = surface.scale.render_scale();
        Some((surface.layout.clone(), scale))
    }

    fn commit_clock_patch(
        &mut self,
        patch: Pixmap,
        x0: u32,
        y0: u32,
        patch_w: u32,
        patch_h: u32,
    ) -> bool {
        let Some(surface) = self.clock_surface.as_mut() else {
            return false;
        };
        let scale = surface.scale.render_scale();
        let full_w = (surface.width as f32 * scale).round().max(1.0) as u32;
        let full_h = (surface.height as f32 * scale).round().max(1.0) as u32;
        let index = match surface.buffers.acquire(&mut surface.pool, full_w, full_h) {
            Some(index) => index,
            None => {
                surface.vis_patch = Some(patch);
                return false;
            }
        };
        let src = patch.data();
        let patch_stride = patch_w as usize * 4;
        {
            let Some(cache) = surface.card_cache.as_mut() else {
                surface.vis_patch = Some(patch);
                return false;
            };
            if x0 + patch_w > cache.width() || y0 + patch_h > cache.height() {
                surface.vis_patch = Some(patch);
                return false;
            }
            let cache_stride = cache.width() as usize * 4;
            let dst = cache.data_mut();
            for row in 0..patch_h as usize {
                let so = row * patch_stride;
                let doff = (y0 as usize + row) * cache_stride + x0 as usize * 4;
                dst[doff..doff + patch_stride].copy_from_slice(&src[so..so + patch_stride]);
            }
        }
        let abs_x = (surface.card_x * scale).round() as i32 + x0 as i32;
        let abs_y = (surface.card_y * scale).round() as i32 + y0 as i32;
        if abs_x < 0
            || abs_y < 0
            || abs_x + patch_w as i32 > full_w as i32
            || abs_y + patch_h as i32 > full_h as i32
        {
            surface.vis_patch = Some(patch);
            return false;
        }
        let card_px_x = (surface.card_x * scale).round() as i32;
        let card_px_y = (surface.card_y * scale).round() as i32;
        let stale = surface.buffer_dirty[index].is_none();
        let mut full_dirty = None;
        let wrote = {
            let wl = surface.layer.wl_surface();
            let ClockSurface {
                buffers,
                pool,
                card_cache,
                ..
            } = surface;
            match buffers.canvas(index, pool) {
                Some(canvas) => {
                    if stale {
                        let Some(cache) = card_cache.as_ref() else {
                            return false;
                        };
                        canvas.fill(0);
                        let Some(rect) = blit_card_to_shm(
                            canvas,
                            full_w,
                            full_h,
                            cache,
                            card_px_x,
                            card_px_y,
                            1.0,
                        ) else {
                            return false;
                        };
                        full_dirty = Some(rect);
                        wl.damage_buffer(0, 0, full_w as i32, full_h as i32);
                    } else {
                        let full_stride = full_w as usize * 4;
                        for row in 0..patch_h as usize {
                            let so = row * patch_stride;
                            let off = (abs_y as usize + row) * full_stride + abs_x as usize * 4;
                            let row_slice = &mut canvas[off..off + patch_stride];
                            swizzle_rgba_to_bgra(row_slice, &src[so..so + patch_stride]);
                        }
                        wl.damage_buffer(abs_x, abs_y, patch_w as i32, patch_h as i32);
                    }
                    true
                }
                None => false,
            }
        };
        surface.vis_patch = Some(patch);
        if !wrote {
            return false;
        }
        let wl = surface.layer.wl_surface();
        if !surface.buffers.attach(index, &wl) {
            return false;
        }
        surface.layer.commit();
        if let Some(rect) = full_dirty {
            surface.buffer_dirty[index] = Some(rect);
        }
        surface.buffer_dirty[1 - index] = None;
        true
    }

    fn redraw_clock_vis(&mut self) -> bool {
        let now = Instant::now();
        let mode = VisMode::parse(&self.state.vis_mode).unwrap_or(VisMode::Bars);
        let Some((layout, scale)) = self.clock_patch_layout(now, 2) else {
            return self.redraw_clock_inner(false);
        };
        let Some(vis_layout) = layout.vis_layout else {
            return self.redraw_clock_inner(false);
        };
        if vis_layout.mode != mode {
            return self.redraw_clock_inner(false);
        }
        let (rx, ry, rw, rh) = vis_layout.rect;
        let x0 = (rx * scale).floor().max(0.0) as u32;
        let y0 = (ry * scale).floor().max(0.0) as u32;
        let x1 = ((rx + rw) * scale).ceil().max(0.0) as u32;
        let y1 = ((ry + rh) * scale).ceil().max(0.0) as u32;
        let Some((cache_w, cache_h)) = self
            .clock_surface
            .as_ref()
            .and_then(|s| s.card_cache.as_ref().map(|c| (c.width(), c.height())))
        else {
            return self.redraw_clock_inner(false);
        };
        let x1 = x1.min(cache_w);
        let y1 = y1.min(cache_h);
        if x1 <= x0 || y1 <= y0 {
            return self.redraw_clock_inner(false);
        }
        let patch_w = x1 - x0;
        let patch_h = y1 - y0;
        let reuse = self
            .clock_surface
            .as_mut()
            .and_then(|surface| surface.vis_patch.take());
        let Some(patch) = draw_clock_vis_patch(
            &self.state,
            &self.clock,
            &self.fonts,
            &mut self.icons,
            scale,
            vis_layout,
            x0 as f32,
            y0 as f32,
            patch_w,
            patch_h,
            reuse,
        ) else {
            return self.redraw_clock_inner(false);
        };
        if self.commit_clock_patch(patch, x0, y0, patch_w, patch_h) {
            return true;
        }
        false
    }

    fn redraw_clock_progress_patch(&mut self) -> bool {
        let now = Instant::now();
        let Some((layout, scale)) = self.clock_patch_layout(now, 2) else {
            return false;
        };
        let Some((rx, ry, rw, rh)) = layout.progress_rect else {
            return false;
        };
        let Some((cache_w, cache_h)) = self
            .clock_surface
            .as_ref()
            .and_then(|s| s.card_cache.as_ref().map(|c| (c.width(), c.height())))
        else {
            return false;
        };
        let pad = 2.0;
        let x0 = ((rx - pad) * scale).floor().max(0.0) as u32;
        let y0 = ((ry - pad) * scale).floor().max(0.0) as u32;
        let x1 = (((rx + rw + pad) * scale).ceil().max(0.0) as u32).min(cache_w);
        let y1 = (((ry + rh + pad) * scale).ceil().max(0.0) as u32).min(cache_h);
        if x1 <= x0 || y1 <= y0 {
            return false;
        }
        let patch_w = x1 - x0;
        let patch_h = y1 - y0;
        let reuse = self
            .clock_surface
            .as_mut()
            .and_then(|surface| surface.vis_patch.take());
        let Some(patch) = draw_clock_progress_patch(
            &self.state,
            &mut self.clock,
            &self.fonts,
            &mut self.icons,
            scale,
            &layout,
            x0 as f32,
            y0 as f32,
            patch_w,
            patch_h,
            now,
            reuse,
        ) else {
            return false;
        };
        self.commit_clock_patch(patch, x0, y0, patch_w, patch_h)
    }

    fn redraw_clock_stats_patch(&mut self) -> bool {
        let now = Instant::now();
        let Some((layout, scale)) = self.clock_patch_layout(now, 1) else {
            return false;
        };
        let Some((rx, ry, rw, rh)) = layout.stats_rect else {
            return false;
        };
        let Some((cache_w, cache_h)) = self
            .clock_surface
            .as_ref()
            .and_then(|s| s.card_cache.as_ref().map(|c| (c.width(), c.height())))
        else {
            return false;
        };
        let pad = 2.0;
        let x0 = ((rx - pad) * scale).floor().max(0.0) as u32;
        let y0 = ((ry - pad) * scale).floor().max(0.0) as u32;
        let x1 = (((rx + rw + pad) * scale).ceil().max(0.0) as u32).min(cache_w);
        let y1 = (((ry + rh + pad) * scale).ceil().max(0.0) as u32).min(cache_h);
        if x1 <= x0 || y1 <= y0 {
            return false;
        }
        let patch_w = x1 - x0;
        let patch_h = y1 - y0;
        let reuse = self
            .clock_surface
            .as_mut()
            .and_then(|surface| surface.vis_patch.take());
        let Some(patch) = draw_clock_stats_patch(
            &self.state,
            &self.clock,
            &self.fonts,
            &mut self.icons,
            scale,
            x0 as f32,
            y0 as f32,
            patch_w,
            patch_h,
            reuse,
        ) else {
            return false;
        };
        self.commit_clock_patch(patch, x0, y0, patch_w, patch_h)
    }

    fn redraw_clock_inner(&mut self, allow_cache: bool) -> bool {
        let now = Instant::now();
        let Some((surface_w, scale, full_w, full_h)) = self.clock_surface.as_ref().and_then(|s| {
            if !s.configured || s.width == 0 || s.height == 0 {
                None
            } else {
                let scale = s.scale.render_scale();
                let full_w = (s.width as f32 * scale).round().max(1.0) as u32;
                let full_h = (s.height as f32 * scale).round().max(1.0) as u32;
                Some((s.width as f32, scale, full_w, full_h))
            }
        }) else {
            return false;
        };
        let index = {
            let Some(surface) = self.clock_surface.as_mut() else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, full_w, full_h) {
                Some(index) => index,
                None => return false,
            }
        };
        if let Some(surface) = self.clock_surface.as_mut() {
            surface.begin_pending_open(now);
        }
        if self.clock.state.tab == 2 {
            if let Some((generation, raw, target_px)) =
                self.clock.request_media_art(&self.state, scale)
            {
                let tx = self.event_tx.clone();
                thread::spawn(move || {
                    let pix = clock_menu::load_media_art(&raw, target_px);
                    let _ = tx.send(AppEvent::ClockArt(generation, pix));
                });
            }
        }
        let content_active = self.clock.animating(now);
        let reuse_cache = allow_cache
            && self.clock_surface.as_ref().map_or(false, |s| {
                s.has_card_anim()
                    && !content_active
                    && s.card_cache.is_some()
                    && s.cache_clean
            });
        let rendered = if reuse_cache {
            None
        } else {
            let reuse = self
                .clock_surface
                .as_mut()
                .and_then(|s| s.card_cache.take());
            Some(draw_clock_menu(
                &self.state,
                &mut self.clock,
                &self.fonts,
                &mut self.icons,
                CARD_WIDTH,
                CARD_HEIGHT,
                scale,
                now,
                reuse,
            ))
        };
        let offset = self
            .clock_surface
            .as_ref()
            .map(|s| s.card_offset(now))
            .unwrap_or(0.0);
        let card_x = ((surface_w - CARD_WIDTH) / 2.0).round().max(0.0);
        let card_y = 10.0 - (CARD_HEIGHT + 22.0) * offset;
        let opacity = 1.0;
        let blur_shape = if self.state.theme.transparent && !self.state.locked {
            BlurShape::rounded(
                card_x + 1.0,
                card_y + 1.0,
                CARD_WIDTH - 2.0,
                CARD_HEIGHT - 2.0,
                self.state.theme.shape_extra_large() - 1.0,
            )
        } else {
            None
        };
        self.update_clock_blur(blur_shape);
        let Some(surface) = self.clock_surface.as_mut() else {
            return false;
        };
        if let Some((card_pix, layout)) = rendered {
            surface.layout = layout;
            surface.card_cache = Some(card_pix);
            surface.cache_clean = !content_active;
        }
        let old_rect = surface.buffer_dirty[index];
        let card_px_x = (card_x * scale).round() as i32;
        let card_px_y = (card_y * scale).round() as i32;
        let patch = {
            let ClockSurface {
                buffers,
                pool,
                card_cache,
                ..
            } = surface;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return false;
            };
            let Some(card_pix) = card_cache.as_ref() else {
                return false;
            };
            if old_rect.is_none() {
                canvas.fill(0);
            }
            clear_before_card_blit(
                canvas,
                full_w,
                full_h,
                old_rect,
                card_pix.width(),
                card_pix.height(),
                card_px_x,
                card_px_y,
                opacity,
            );
            blit_card_to_shm(
                canvas,
                full_w,
                full_h,
                card_pix,
                card_px_x,
                card_px_y,
                opacity,
            )
        };
        let damage = if old_rect.is_none() {
            Some((0, 0, full_w as i32, full_h as i32))
        } else {
            match (old_rect, patch) {
                (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
        };
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(surface.width.max(1) as i32, surface.height.max(1) as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        wl.set_input_region(None);
        if let Some((x0, y0, x1, y1)) = damage {
            if x1 > x0 && y1 > y0 {
                wl.damage_buffer(x0, y0, x1 - x0, y1 - y0);
            }
        }
        if !surface.buffers.attach(index, &wl) {
            return false;
        }
        surface.layer.commit();
        surface.buffer_dirty[index] = patch;
        surface.buffer_dirty[1 - index] = None;
        surface.card_x = card_x;
        surface.card_y = card_y;
        true
    }

    fn redraw_clock_backdrop(&mut self) {
        let Some(backdrop) = self.clock_backdrop.as_mut() else {
            return;
        };
        if !backdrop.configured {
            return;
        }
        let width = backdrop.width.max(1);
        let height = backdrop.height.max(1);
        let (px_w, px_h) = if backdrop.viewport.is_some() {
            (1, 1)
        } else {
            (width, height)
        };
        let Some(index) = backdrop.buffers.acquire(&mut backdrop.pool, px_w, px_h) else {
            return;
        };
        {
            let TrayMenuBackdrop { buffers, pool, .. } = backdrop;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return;
            };
            canvas.fill(0);
        }
        let wl = backdrop.layer.wl_surface();
        if let Some(viewport) = &backdrop.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        wl.set_buffer_scale(1);
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !backdrop.buffers.attach(index, &wl) {
            return;
        }
        backdrop.layer.commit();
    }

    fn open_control_center(&mut self, qh: &QueueHandle<App>, screen: Option<&str>) {
        let Some(output) = self.pick_settings_output(screen) else {
            return;
        };
        if self.control_surface.is_some() || self.control_backdrop.is_some() {
            self.finish_close_control_center();
        }
        if !self.toasts.cards().is_empty()
            || !self.toast_surfaces.is_empty()
            || !self.state.notif_popups.is_empty()
        {
            self.hide_toasts(true);
        }
        self.close_clock_menu(false);
        self.close_settings_menu(false);
        self.close_tray_menu();
        let info = self.output_state.info(&output);
        let scale_factor = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let screen_h = info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(_, h)| h.max(1) as f32)
            .unwrap_or(900.0);
        let backdrop_surface = self.compositor_state.create_surface(qh);
        let backdrop_viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&backdrop_surface, qh, ()));
        backdrop_surface.set_buffer_scale(1);
        let backdrop_layer = self.layer_shell.create_layer_surface(
            qh,
            backdrop_surface,
            Layer::Top,
            Some("sharkshell-control-backdrop"),
            Some(&output),
        );
        backdrop_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        backdrop_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        backdrop_layer.set_exclusive_zone(-1);
        backdrop_layer.set_size(0, 0);
        backdrop_layer.commit();
        let Ok(backdrop_pool) = SlotPool::new(64, &self.shm) else {
            return;
        };
        self.control_backdrop = Some(TrayMenuBackdrop {
            output: output.clone(),
            layer: backdrop_layer,
            pool: backdrop_pool,
            buffers: SurfaceBuffers::new(),
            viewport: backdrop_viewport,
            width: 0,
            height: 0,
            configured: false,
        });
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, scale_factor);
        let dpr = scale.render_scale();
        let (req_w, req_h) = control_surface_size(dpr, screen_h);
        let background = self.background_effect.get_background_effect(&surface, qh).ok();
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("sharkshell-control-center"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_exclusive_zone(-1);
        layer.set_size(req_w, req_h);
        layer.set_margin(BAR_HEIGHT as i32, 0, 0, 0);
        layer.commit();
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            return;
        };
        self.control.set_active(true);
        self.control.sync_from_daemon(&self.state);
        if self.state.settings_ready {
            self.control.load_tiles(&self.state.settings_data);
        }
        let layout = self.control.layout(&self.state, screen_h, dpr);
        self.control.scroll = layout.scroll;
        self.control.net_scroll = layout.net_scroll;
        self.control_surface = Some(ControlSurface {
            output,
            layer,
            background,
            blur_applied: false,
            pool,
            buffers: SurfaceBuffers::new(),
            buffer_dirty: [None, None],
            width: 0,
            height: 0,
            requested_width: req_w,
            requested_height: req_h,
            scale,
            configured: false,
            layout,
            card_x: 0.0,
            card_y: 10.0,
            card_cache: None,
            cache_clean: false,
            pointer: (-1.0, -1.0),
            hover: None,
            blur_shape: None,
            card_offset: 1.0,
            card_anim: None,
            open_pending: true,
            closing: false,
            anim_active_last: false,
            net_panel_open: false,
            applied_input: None,
        });
        if let Some(surface) = self.control_surface.as_mut() {
            surface.fresh_open();
        }
        let now = Instant::now();
        self.request_control_scan(now);
        self.redraw_control();
    }

    fn finish_close_control_center(&mut self) {
        self.control_surface = None;
        self.control_backdrop = None;
        self.control.set_active(false);
        self.control.cancel_tile_drag();
        self.control.password_cancel();
        self.control.pressed = None;
        self.control.press_pos = None;
        self.control.hover = None;
        self.control.clear_ripples();
        let now = Instant::now();
        self.finish_control_slider_drag(now, true);
        for message in self.control_sliders.flush_all() {
            send_daemon(message);
        }
        self.control_scan_active = false;
        self.cursor_icon = CursorIcon::Default;
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn request_control_scan(&mut self, now: Instant) {
        self.control_last_scan = now;
        if let Some(message) = scan_message(&self.state) {
            send_daemon(message);
            self.control_scan_active = true;
        } else {
            self.control_scan_active = false;
        }
    }

    fn sync_control_net_scan_panel(&mut self, now: Instant) {
        let open = self.control.net_expanded;
        let opened = self.control_surface.as_mut().map_or(false, |surface| {
            let opened = !surface.net_panel_open && open;
            surface.net_panel_open = open;
            opened
        });
        if opened {
            self.request_control_scan(now);
        }
    }

    fn apply_control_outcome(&mut self, outcome: ActionOutcome) {
        for message in outcome.messages {
            send_daemon(message);
        }
        if outcome.spawn_power {
            send_daemon(serde_json::json!({"op": "ui.power.toggle"}));
        }
        let now = Instant::now();
        self.sync_control_net_scan_panel(now);
        self.redraw_control();
    }

    fn control_slider_delta(&mut self, delta: i64) {
        if delta == 0 {
            return;
        }
        self.state.control_slider_drags =
            apply_slider_drag_delta(self.state.control_slider_drags, delta);
        let outcome = map_action(CardAction::SliderDrag { delta }, &self.state, None);
        for message in outcome.messages {
            send_daemon(message);
        }
        if outcome.spawn_power {
            send_daemon(serde_json::json!({"op": "ui.power.toggle"}));
        }
    }

    fn flush_control_sliders(&mut self, now: Instant) -> Option<Duration> {
        for message in self.control_sliders.flush_due(now) {
            send_daemon(message);
        }
        self.control_sliders.next_due().map(|deadline| {
            deadline
                .saturating_duration_since(now)
                .max(Duration::from_millis(1))
        })
    }

    fn finish_control_slider_drag(&mut self, now: Instant, cancel: bool) -> bool {
        let Some(id) = self.control.slider_dragging else {
            return false;
        };
        let value = self.control.slider_drag_value.clamp(0.0, 1.0);
        self.control_sliders.queue(id, value, now);
        if cancel {
            self.control.cancel_slider_drag(now);
        } else {
            let target = slider_target(&self.state, id);
            self.control.end_slider_drag(id, target, now);
        }
        self.control_slider_delta(-1);
        true
    }

    fn dismiss_control_network_panel(&mut self) {
        if !self.control.net_expanded {
            return;
        }
        self.control.close_network_panel();
        let now = Instant::now();
        self.sync_control_net_scan_panel(now);
        self.redraw_control();
    }

    fn close_control_center(&mut self, notify: bool) {
        if self.control_surface.is_none() {
            self.control_backdrop = None;
            return;
        }
        if self
            .control_surface
            .as_ref()
            .map_or(false, |s| s.closing)
        {
            return;
        }
        let now = Instant::now();
        self.finish_control_slider_drag(now, true);
        if let Some(surface) = self.control_surface.as_mut() {
            surface.start_close(now);
        }
        if notify {
            send_daemon(serde_json::json!({"op": "ui.control.close"}));
        }
        self.redraw_control();
    }

    fn sync_control_center(&mut self, qh: &QueueHandle<App>) {
        let screen = self.state.ui.control_screen.clone();
        if self.state.ui.control_open && !self.state.locked {
            let desired = self.pick_settings_output(screen.as_deref());
            let same_output = match (&self.control_surface, desired.as_ref()) {
                (Some(surface), Some(output)) => &surface.output == output,
                _ => false,
            };
            if same_output {
                let now = Instant::now();
                let mut redraw = false;
                if let Some(surface) = self.control_surface.as_mut() {
                    if surface.closing {
                        surface.start_open(now);
                        redraw = true;
                    }
                }
                if redraw {
                    self.redraw_control();
                }
            } else {
                self.open_control_center(qh, screen.as_deref());
            }
        } else if self.control_surface.is_some() || self.control_backdrop.is_some() {
            self.close_control_center(false);
        }
    }

    fn open_power_surface(&mut self, qh: &QueueHandle<App>) {
        let Some(output) = self.pick_settings_output(None) else {
            return;
        };
        if self.control_surface.is_some() || self.control_backdrop.is_some() {
            self.finish_close_control_center();
        }
        if !self.toasts.cards().is_empty()
            || !self.toast_surfaces.is_empty()
            || !self.state.notif_popups.is_empty()
        {
            self.hide_toasts(true);
        }
        self.close_clock_menu(false);
        self.close_settings_menu(false);
        self.close_tray_menu();
        let info = self.output_state.info(&output);
        let output_scale = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let screen_w = info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(w, _)| w.max(1) as f32)
            .unwrap_or(1280.0);
        let card_width = power::card_width(self.power.entries().len());
        let card_height = power::card_height();
        let margin_x = ((screen_w - card_width) / 2.0).round().max(0.0) as i32;
        let backdrop_surface = self.compositor_state.create_surface(qh);
        let backdrop_viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&backdrop_surface, qh, ()));
        backdrop_surface.set_buffer_scale(1);
        let backdrop_layer = self.layer_shell.create_layer_surface(
            qh,
            backdrop_surface,
            Layer::Top,
            Some("sharkshell-power-backdrop"),
            Some(&output),
        );
        backdrop_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        backdrop_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        backdrop_layer.set_exclusive_zone(-1);
        backdrop_layer.set_size(0, 0);
        backdrop_layer.commit();
        let Ok(backdrop_pool) = SlotPool::new(64, &self.shm) else {
            return;
        };
        self.power_backdrop = Some(TrayMenuBackdrop {
            output: output.clone(),
            layer: backdrop_layer,
            pool: backdrop_pool,
            buffers: SurfaceBuffers::new(),
            viewport: backdrop_viewport,
            width: 0,
            height: 0,
            configured: false,
        });
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, output_scale);
        let background = self.background_effect.get_background_effect(&surface, qh).ok();
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("sharkshell-power-menu"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_exclusive_zone(-1);
        layer.set_size(
            card_width.round().max(1.0) as u32,
            (card_height + POWER_CARD_SURFACE_PAD).round().max(1.0) as u32,
        );
        layer.set_margin(BAR_HEIGHT as i32, 0, 0, margin_x);
        layer.commit();
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            self.power_backdrop = None;
            return;
        };
        self.power_pressed = None;
        self.power_anim_active_last = false;
        self.power_surface = Some(PowerSurface {
            output,
            layer,
            background,
            blur_applied: false,
            blur_shape: None,
            pool,
            buffers: SurfaceBuffers::new(),
            buffer_dirty: [None, None],
            width: 0,
            height: 0,
            card_width,
            margin_x,
            scale,
            configured: false,
            card_cache: None,
            cache_clean: false,
            card_offset: 1.0,
            card_anim: None,
            open_pending: true,
            closing: false,
        });
    }

    fn finish_close_power_menu(&mut self) {
        self.power_surface = None;
        self.power_backdrop = None;
        self.power_pressed = None;
        self.power_anim_active_last = false;
        self.power.sync(false, false, Instant::now());
        self.cursor_icon = CursorIcon::Default;
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn redraw_power_backdrop(&mut self) {
        let Some(backdrop) = self.power_backdrop.as_mut() else {
            return;
        };
        if !backdrop.configured {
            return;
        }
        let width = backdrop.width.max(1);
        let height = backdrop.height.max(1);
        let (px_w, px_h) = if backdrop.viewport.is_some() {
            (1, 1)
        } else {
            (width, height)
        };
        let Some(index) = backdrop.buffers.acquire(&mut backdrop.pool, px_w, px_h) else {
            return;
        };
        {
            let TrayMenuBackdrop { buffers, pool, .. } = backdrop;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return;
            };
            canvas.fill(0);
        }
        let wl = backdrop.layer.wl_surface();
        if let Some(viewport) = &backdrop.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        wl.set_buffer_scale(1);
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !backdrop.buffers.attach(index, &wl) {
            return;
        }
        backdrop.layer.commit();
    }

    fn update_power_blur(&mut self, shape: Option<BlurShape>) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let Some(surface) = self.power_surface.as_ref() else {
            return;
        };
        let shape = if supported { shape } else { None };
        let want = shape.is_some();
        if surface.blur_applied == want && surface.blur_shape == shape {
            return;
        }
        let Some(background) = surface.background.clone() else {
            return;
        };
        if want {
            set_blur_shape(&self.compositor_state, &background, shape);
        } else {
            background.set_blur_region(None);
        }
        if let Some(surface) = self.power_surface.as_mut() {
            surface.blur_applied = want;
            surface.blur_shape = shape;
        }
    }

    fn redraw_power(&mut self) -> bool {
        self.redraw_power_inner(false)
    }

    fn redraw_power_animation(&mut self) -> bool {
        if !self.anim_frame_due {
            return false;
        }
        let at = Instant::now();
        let drew = self.redraw_power_inner(true);
        if drew {
            self.anim_frame_at = Some(at);
        }
        drew
    }

    fn redraw_power_inner(&mut self, allow_cache: bool) -> bool {
        let now = Instant::now();
        let Some((surface_w, card_w, card_h, scale, full_w, full_h)) =
            self.power_surface.as_ref().and_then(|s| {
                if !s.configured || s.width == 0 || s.height == 0 {
                    None
                } else {
                    let scale = s.scale.render_scale();
                    let full_w = (s.width as f32 * scale).round().max(1.0) as u32;
                    let full_h = (s.height as f32 * scale).round().max(1.0) as u32;
                    Some((
                        s.width as f32,
                        s.card_width,
                        power::card_height(),
                        scale,
                        full_w,
                        full_h,
                    ))
                }
            })
        else {
            return false;
        };
        let index = {
            let Some(surface) = self.power_surface.as_mut() else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, full_w, full_h) {
                Some(index) => index,
                None => return false,
            }
        };
        if let Some(surface) = self.power_surface.as_mut() {
            surface.begin_pending_open(now);
        }
        let reuse_cache = allow_cache
            && self.power_surface.as_ref().map_or(false, |s| {
                s.has_card_anim() && s.card_cache.is_some() && s.cache_clean
            });
        let rendered = if reuse_cache {
            None
        } else {
            let reuse = self
                .power_surface
                .as_mut()
                .and_then(|s| s.card_cache.take());
            let pw = (card_w * scale).round().max(1.0) as u32;
            let ph = (card_h * scale).round().max(1.0) as u32;
            let mut pixmap = match reuse {
                Some(pixmap) if pixmap.width() == pw && pixmap.height() == ph => pixmap,
                _ => Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
            };
            pixmap.fill(tiny_skia::Color::TRANSPARENT);
            {
                let mut painter = Painter::new(pixmap, scale, &self.fonts, &mut self.icons);
                power::draw_power_card(
                    &mut painter,
                    &self.power,
                    lock::input::Rect::new(0.0, 0.0, card_w, card_h),
                    1.0,
                    &self.state.theme,
                );
                pixmap = painter.into_pixmap();
            }
            Some(pixmap)
        };
        let offset = self
            .power_surface
            .as_ref()
            .map(|s| s.card_offset(now))
            .unwrap_or(1.0);
        let card_x = ((surface_w - card_w) / 2.0).round().max(0.0);
        let card_y = POWER_CARD_SURFACE_TOP - (card_h + POWER_CARD_SURFACE_PAD) * offset;
        let opacity = 1.0;
        let blur_shape = if self.state.theme.transparent && !self.state.locked {
            BlurShape::rounded(
                card_x + 1.0,
                card_y + 1.0,
                card_w - 2.0,
                card_h - 2.0,
                self.state.theme.shape_extra_large() - 1.0,
            )
        } else {
            None
        };
        self.update_power_blur(blur_shape);
        let Some(surface) = self.power_surface.as_mut() else {
            return false;
        };
        if let Some(card_pix) = rendered {
            surface.card_cache = Some(card_pix);
            surface.cache_clean = true;
        }
        let old_rect = surface.buffer_dirty[index];
        let card_px_x = (card_x * scale).round() as i32;
        let card_px_y = (card_y * scale).round() as i32;
        let patch = {
            let PowerSurface {
                buffers,
                pool,
                card_cache,
                ..
            } = surface;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return false;
            };
            let Some(card_pix) = card_cache.as_ref() else {
                return false;
            };
            clear_before_card_blit(
                canvas,
                full_w,
                full_h,
                old_rect,
                card_pix.width(),
                card_pix.height(),
                card_px_x,
                card_px_y,
                opacity,
            );
            blit_card_to_shm(
                canvas,
                full_w,
                full_h,
                card_pix,
                card_px_x,
                card_px_y,
                opacity,
            )
        };
        let damage = if old_rect.is_none() {
            Some((0, 0, full_w as i32, full_h as i32))
        } else {
            match (old_rect, patch) {
                (Some(a), Some(b)) => {
                    Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
        };
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(surface.width.max(1) as i32, surface.height.max(1) as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        wl.set_input_region(None);
        if let Some((x0, y0, x1, y1)) = damage {
            if x1 > x0 && y1 > y0 {
                wl.damage_buffer(x0, y0, x1 - x0, y1 - y0);
            }
        }
        if !surface.buffers.attach(index, &wl) {
            return false;
        }
        surface.layer.commit();
        surface.buffer_dirty[index] = patch;
        true
    }

    fn sync_power_menu(&mut self, qh: &QueueHandle<App>, now: Instant) -> bool {
        let unlocked = !self.state.locked;
        let open = self.state.ui.power_open && unlocked;
        let pending = self.state.ui.power_close_pending && unlocked;
        if open {
            if self.power_surface.is_none() {
                self.power.sync(true, false, now);
                self.open_power_surface(qh);
                if self.power_surface.is_none() {
                    return false;
                }
            } else if self
                .power_surface
                .as_ref()
                .map_or(false, |s| s.closing)
            {
                if let Some(surface) = self.power_surface.as_mut() {
                    surface.start_open(now);
                }
                self.power.sync(true, false, now);
            } else {
                self.power.sync(true, pending, now);
            }
            let active = self
                .power_surface
                .as_ref()
                .map_or(false, |s| s.open_pending || s.card_animating(now));
            let mut skipped = false;
            if active || self.power_anim_active_last {
                if !self.redraw_power_animation() && self.power_surface.is_some() {
                    skipped = true;
                }
            }
            let still = self
                .power_surface
                .as_ref()
                .map_or(false, |s| s.open_pending || s.card_animating(now));
            self.power_anim_active_last = still || skipped;
            active || still || skipped
        } else if self.power_surface.is_some() {
            let closing = self
                .power_surface
                .as_ref()
                .map_or(false, |s| s.closing);
            if pending || closing {
                if !closing {
                    if let Some(surface) = self.power_surface.as_mut() {
                        surface.start_close(now);
                    }
                    self.power.sync(false, true, now);
                }
                let done = self
                    .power_surface
                    .as_ref()
                    .map_or(true, |s| s.close_anim_finished(now));
                if done {
                    self.finish_close_power_menu();
                    return false;
                }
                let _ = self.redraw_power_animation();
                self.power_anim_active_last = true;
                self.power_surface.is_some()
            } else {
                self.finish_close_power_menu();
                false
            }
        } else {
            self.power_anim_active_last = false;
            false
        }
    }

    fn power_card(&self, now: Instant) -> Option<(lock::input::Rect, usize)> {
        let surface = self.power_surface.as_ref()?;
        if !surface.configured || surface.width == 0 {
            return None;
        }
        let count = self.power.entries().len();
        if count == 0 {
            return None;
        }
        let card_w = power::card_width(count);
        let card_h = power::card_height();
        let card_x = ((surface.width as f32 - card_w) / 2.0).round().max(0.0);
        let card_y =
            POWER_CARD_SURFACE_TOP - (card_h + POWER_CARD_SURFACE_PAD) * surface.card_offset(now);
        Some((
            lock::input::Rect::new(card_x, card_y, card_w, card_h),
            count,
        ))
    }

    fn power_activate(&mut self, kind: power::PowerKind) {
        send_daemon(serde_json::json!({"op": "ui.power.forceClose"}));
        spawn_reap(power::command(kind));
        self.redraw_power();
    }

    fn handle_power_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        let now = Instant::now();
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                if !self.state.ui.power_open || !self.power.visible() {
                    self.set_cursor_icon(conn, CursorIcon::Default, force);
                    return;
                }
                let Some((card, count)) = self.power_card(now) else {
                    self.set_cursor_icon(conn, CursorIcon::Default, force);
                    return;
                };
                let tile = power::hit(card, count, x, y);
                if self.power.hover != tile {
                    self.power.select_hover(tile);
                    self.redraw_power();
                }
                let cursor = if tile.is_some() {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, force);
            }
            PointerEventKind::Leave { .. } => {
                if self.power.hover.is_some() {
                    self.power.select_hover(None);
                    self.redraw_power();
                }
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Press { button, .. } => {
                if button != 272 || !self.state.ui.power_open || !self.power.visible() {
                    return;
                }
                let Some((card, count)) = self.power_card(now) else {
                    return;
                };
                if power::outside_click(card, x, y) {
                    send_daemon(serde_json::json!({"op": "ui.power.requestClose"}));
                } else if let Some(tile) = power::hit(card, count, x, y) {
                    self.power.select_hover(Some(tile));
                    self.power.selected = tile;
                    self.power_pressed = Some(tile);
                    self.redraw_power();
                }
            }
            PointerEventKind::Release { .. } => {
                let Some(tile) = self.power_pressed.take() else {
                    return;
                };
                let Some((card, count)) = self.power_card(now) else {
                    return;
                };
                if power::hit(card, count, x, y) == Some(tile) {
                    let entries = self.power.entries();
                    if let Some(entry) = entries.get(tile) {
                        let kind = entry.kind;
                        self.power_activate(kind);
                    }
                } else {
                    self.redraw_power();
                }
            }
            PointerEventKind::Axis { .. } => {}
        }
    }

    fn handle_power_key(&mut self, event: &KeyEvent) {
        if !self.state.ui.power_open
            || self
                .power_surface
                .as_ref()
                .map_or(false, |s| s.closing)
        {
            return;
        }
        if event.keysym == Keysym::Escape {
            send_daemon(serde_json::json!({"op": "ui.power.requestClose"}));
            return;
        }
        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if let Some(kind) = self.power.activate_selected() {
                self.power_activate(kind);
            }
            return;
        }
        let step = if event.keysym == Keysym::Left
            || event.keysym == Keysym::Up
            || event.keysym == Keysym::ISO_Left_Tab
            || (event.keysym == Keysym::Tab && self.modifiers.shift)
        {
            -1
        } else if event.keysym == Keysym::Right
            || event.keysym == Keysym::Down
            || event.keysym == Keysym::Tab
        {
            1
        } else if self.modifiers.ctrl && event.keysym == Keysym::N {
            1
        } else if self.modifiers.ctrl && event.keysym == Keysym::P {
            -1
        } else {
            return;
        };
        self.power.move_selection(step);
        self.redraw_power();
    }

    fn update_control_blur(&mut self, shape: Option<BlurShape>) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let Some(surface) = self.control_surface.as_ref() else {
            return;
        };
        let shape = if supported { shape } else { None };
        let want = shape.is_some();
        if surface.blur_applied == want && surface.blur_shape == shape {
            return;
        }
        let Some(background) = surface.background.clone() else {
            return;
        };
        if want {
            set_blur_shape(&self.compositor_state, &background, shape);
        } else {
            background.set_blur_region(None);
        }
        if let Some(surface) = self.control_surface.as_mut() {
            surface.blur_applied = want;
            surface.blur_shape = if want { shape } else { None };
        }
    }

    fn redraw_control(&mut self) -> bool {
        self.redraw_control_inner(false)
    }

    fn redraw_control_animation(&mut self) -> bool {
        if !self.anim_frame_due {
            return false;
        }
        let at = Instant::now();
        let drew = self.redraw_control_inner(true);
        if drew {
            self.anim_frame_at = Some(at);
        }
        drew
    }

    fn redraw_control_inner(&mut self, allow_cache: bool) -> bool {
        let now = Instant::now();
        let Some((surface_w, surface_h, scale, full_w, full_h)) =
            self.control_surface.as_ref().and_then(|s| {
                if !s.configured || s.width == 0 || s.height == 0 {
                    None
                } else {
                    let scale = s.scale.render_scale();
                    let full_w = (s.width as f32 * scale).round().max(1.0) as u32;
                    let full_h = (s.height as f32 * scale).round().max(1.0) as u32;
                    Some((s.width as f32, s.height as f32, scale, full_w, full_h))
                }
            })
        else {
            return false;
        };
        let index = {
            let Some(surface) = self.control_surface.as_mut() else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, full_w, full_h) {
                Some(index) => index,
                None => return false,
            }
        };
        if let Some(surface) = self.control_surface.as_mut() {
            surface.begin_pending_open(now);
        }
        let content_active =
            self.control.animating(now) || self.control.connecting_animating(&self.state);
        let reuse_cache = allow_cache
            && !content_active
            && self.control_surface.as_ref().map_or(false, |s| {
                s.card_cache.is_some() && s.cache_clean
            });
        let (rendered, layout) = if reuse_cache {
            let layout = self
                .control_surface
                .as_ref()
                .map(|s| s.layout.clone())
                .unwrap_or_default();
            (None, layout)
        } else {
            let screen_h = self
                .control_surface
                .as_ref()
                .and_then(|s| self.output_state.info(&s.output))
                .and_then(|info| info.logical_size)
                .map(|(_, h)| h.max(1) as f32)
                .unwrap_or(900.0);
            let reuse = self
                .control_surface
                .as_mut()
                .and_then(|s| s.card_cache.take());
            let (pixmap, layout) = draw_control_center(
                &self.state,
                &mut self.control,
                &self.state.theme,
                &self.fonts,
                &mut self.icons,
                screen_h,
                scale,
                now,
                reuse,
            );
            self.control.scroll = layout.scroll;
            self.control.net_scroll = layout.net_scroll;
            (Some(pixmap), layout)
        };
        let offset = self
            .control_surface
            .as_ref()
            .map(|s| s.card_offset(now))
            .unwrap_or(0.0);
        let card_w = layout.card_width;
        let card_h = layout.card_height;
        let card_x = (surface_w - snap_px(8.0, scale) - card_w).max(0.0);
        let card_y = 10.0 - (card_h + 18.0) * offset;
        let opacity = 1.0;
        let blur_shape = if self.state.theme.transparent && !self.state.locked && offset < 1.0 {
            BlurShape::rounded(
                card_x + 1.0,
                card_y + 1.0,
                card_w - 2.0,
                card_h - 2.0,
                self.state.theme.shape_extra_large() - 1.0,
            )
        } else {
            None
        };
        let cache_clean =
            !(self.control.animating(now) || self.control.connecting_animating(&self.state));
        self.update_control_blur(blur_shape);
        let Some(surface) = self.control_surface.as_mut() else {
            return false;
        };
        surface.layout = layout;
        if let Some(card_pix) = rendered {
            surface.card_cache = Some(card_pix);
        }
        surface.cache_clean = cache_clean;
        let old_rect = surface.buffer_dirty[index];
        let card_px_x = (card_x * scale).round() as i32;
        let card_px_y = (card_y * scale).round() as i32;
        let patch = {
            let ControlSurface {
                buffers,
                pool,
                card_cache,
                ..
            } = surface;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return false;
            };
            let Some(card_pix) = card_cache.as_ref() else {
                return false;
            };
            clear_before_card_blit(
                canvas,
                full_w,
                full_h,
                old_rect,
                card_pix.width(),
                card_pix.height(),
                card_px_x,
                card_px_y,
                opacity,
            );
            blit_card_to_shm(
                canvas,
                full_w,
                full_h,
                card_pix,
                card_px_x,
                card_px_y,
                opacity,
            )
        };
        let damage = if old_rect.is_none() {
            Some((0, 0, full_w as i32, full_h as i32))
        } else {
            match (old_rect, patch) {
                (Some(a), Some(b)) => {
                    Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
        };
        let input_x0 = card_x.round().clamp(0.0, surface_w) as i32;
        let input_y0 = card_y.round().clamp(0.0, surface_h) as i32;
        let input_x1 = (card_x + card_w).round().clamp(0.0, surface_w) as i32;
        let input_y1 = (card_y + card_h).round().clamp(0.0, surface_h) as i32;
        let input_visible = card_h > 0.0 && offset < 1.0;
        let input_key = (
            input_visible,
            input_x0,
            input_y0,
            (input_x1 - input_x0).max(0),
            (input_y1 - input_y0).max(0),
            surface.width,
            surface.height,
        );
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(surface.width.max(1) as i32, surface.height.max(1) as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        if surface.applied_input != Some(input_key) {
            if let Ok(region) = Region::new(&self.compositor_state) {
                if input_visible && input_x1 > input_x0 && input_y1 > input_y0 {
                    region.add(
                        input_x0,
                        input_y0,
                        input_x1 - input_x0,
                        input_y1 - input_y0,
                    );
                }
                wl.set_input_region(Some(region.wl_region()));
                surface.applied_input = Some(input_key);
            }
        }
        if let Some((x0, y0, x1, y1)) = damage {
            if x1 > x0 && y1 > y0 {
                wl.damage_buffer(x0, y0, x1 - x0, y1 - y0);
            }
        }
        if !surface.buffers.attach(index, &wl) {
            return false;
        }
        surface.layer.commit();
        surface.buffer_dirty[index] = patch;
        surface.card_x = card_x;
        surface.card_y = card_y;
        true
    }

    fn finish_close_launcher(&mut self) {
        self.launcher_surface = None;
        self.launcher_backdrop = None;
        self.launcher = launcher::LauncherRuntime::new();
        self.launcher_clipboard_gen = self.launcher_clipboard_gen.wrapping_add(1);
        self.cursor_icon = CursorIcon::Default;
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn force_close_launcher_for_panel(&mut self) {
        let active = self.launcher_surface.is_some()
            || self.launcher_backdrop.is_some()
            || self.state.ui.launcher_open
            || self.state.ui.launcher_close_pending;
        if !active {
            return;
        }
        self.state.ui.launcher_open = false;
        self.state.ui.launcher_close_pending = false;
        self.finish_close_launcher();
        send_daemon(launcher::LauncherCommand::ForceClose.message());
    }

    fn launcher_input_open(&self) -> bool {
        self.state.ui.launcher_open
            && !self.state.locked
            && !self.launcher.closing
            && !self.launcher.state.closing
            && self.launcher_surface.is_some()
    }

    fn launcher_keyboard_active(&self) -> bool {
        self.launcher_input_open()
            && self
                .launcher_surface
                .as_ref()
                .is_some_and(|surface| surface.keyboard_focused && surface.configured)
    }

    fn launcher_copy_clipboard(&mut self, text: String) {
        thread::spawn(move || {
            let mut command = Command::new("wl-copy");
            let command = command
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let Ok(mut child) = command.spawn() else {
                return;
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
        });
    }

    fn launcher_request_paste(&mut self) {
        self.launcher_clipboard_gen = self.launcher_clipboard_gen.wrapping_add(1);
        let generation = self.launcher_clipboard_gen;
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            let output = Command::new("wl-paste")
                .arg("--no-newline")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output();
            let text = output.ok().filter(|result| result.status.success()).map(|result| {
                String::from_utf8_lossy(&result.stdout).into_owned()
            });
            let _ = tx.send(AppEvent::LauncherClipboard(generation, text));
        });
    }

    fn apply_launcher_key_outcome(&mut self, outcome: launcher::KeyOutcome) {
        if let Some(text) = outcome.clipboard_copy {
            self.launcher_copy_clipboard(text);
        }
        if outcome.clipboard_paste {
            self.launcher_request_paste();
        }
        for command in outcome.commands {
            send_daemon(command.message());
        }
        if outcome.redraw {
            self.redraw_launcher();
        }
    }

    fn apply_launcher_pointer_outcome(&mut self, outcome: launcher::PointerOutcome) {
        for command in outcome.commands {
            send_daemon(command.message());
        }
        if outcome.redraw {
            self.redraw_launcher();
        }
    }

    fn handle_launcher_key(&mut self, event: &KeyEvent, repeat: bool) {
        let modifiers = launcher::KeyModifiers {
            ctrl: self.modifiers.ctrl,
            shift: self.modifiers.shift,
            alt: self.modifiers.alt,
            logo: self.modifiers.logo,
        };
        let key = launcher::classify_key(event.keysym, modifiers, event.utf8.as_deref());
        let now = Instant::now();
        let outcome = if repeat {
            self.launcher.repeat_key(key, modifiers.shift, now)
        } else {
            self.launcher.press_key(key, modifiers.shift, now)
        };
        self.apply_launcher_key_outcome(outcome);
    }

    fn handle_launcher_key_release(&mut self, event: &KeyEvent) {
        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            let outcome = self.launcher.release_enter();
            self.apply_launcher_key_outcome(outcome);
        }
    }

    fn handle_launcher_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        let Some(layout) = self
            .launcher_surface
            .as_ref()
            .map(|surface| surface.layout.clone())
        else {
            return;
        };
        let closing = self.launcher.closing || self.launcher.state.closing;
        if closing {
            if matches!(event.kind, PointerEventKind::Leave { .. }) {
                if let Some(surface) = self.launcher_surface.as_mut() {
                    surface.pointer = (-1.0, -1.0);
                    surface.hover = None;
                }
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            return;
        }
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                if let Some(surface) = self.launcher_surface.as_mut() {
                    surface.pointer = (x, y);
                }
                let hit = layout.hit(x, y);
                let hover_changed = self.launcher.hover_hit(hit);
                let surface_changed = self.launcher_surface.as_mut().map_or(false, |surface| {
                    let changed = surface.hover != Some(hit);
                    surface.hover = Some(hit);
                    changed
                });
                if hover_changed || surface_changed {
                    self.redraw_launcher();
                }
                let cursor = if launcher::hit_uses_pointer(hit) {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, force);
            }
            PointerEventKind::Leave { .. } => {
                let had_mouse_hold = self
                    .launcher
                    .state
                    .hold
                    .as_ref()
                    .is_some_and(|hold| hold.source == launcher::state::HoldSource::Mouse);
                let hover_changed = self.launcher.state.clear_hover();
                let surface_changed = self.launcher_surface.as_mut().map_or(false, |surface| {
                    let changed = surface.hover.is_some() || surface.pointer != (-1.0, -1.0);
                    surface.pointer = (-1.0, -1.0);
                    surface.hover = None;
                    changed
                });
                if hover_changed || had_mouse_hold || surface_changed {
                    self.redraw_launcher();
                }
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Press { button, .. } => {
                if button != 272 {
                    return;
                }
                if let Some(surface) = self.launcher_surface.as_mut() {
                    surface.pointer = (x, y);
                }
                let hit = layout.hit(x, y);
                if hit == launcher::render::LauncherHit::Search {
                    let scale = self
                        .launcher_surface
                        .as_ref()
                        .map(|surface| surface.scale.render_scale())
                        .unwrap_or(1.0);
                    let text_rect = layout.search_text;
                    let scroll = launcher::render::search_text_scroll(
                        &self.fonts,
                        scale,
                        &self.launcher.state,
                        text_rect.w,
                    );
                    let local_x = x - text_rect.x + scroll;
                    let scale = if scale.is_finite() && scale > 0.0 {
                        scale
                    } else {
                        1.0
                    };
                    let changed = {
                        let fonts = &self.fonts;
                        self.launcher.state.set_cursor_from_x(local_x, |ch| {
                            launcher::render::text_char_advance(fonts, scale, ch)
                        })
                    };
                    if changed {
                        self.redraw_launcher();
                    }
                }
                let outcome = self.launcher.press_hit(hit, Instant::now());
                self.apply_launcher_pointer_outcome(outcome);
            }
            PointerEventKind::Release { button, .. } => {
                if button != 272 {
                    return;
                }
                let hit = layout.hit(x, y);
                let outcome = self.launcher.release_hit(hit);
                self.apply_launcher_pointer_outcome(outcome);
            }
            PointerEventKind::Axis { vertical, .. } => {
                if vertical.is_none() || !layout.list.contains(x, y) {
                    return;
                }
                let notches = if vertical.value120 != 0 {
                    vertical.value120 as f32 / 120.0
                } else if vertical.discrete != 0 {
                    vertical.discrete as f32
                } else if vertical.absolute != 0.0 {
                    vertical.absolute as f32 / 10.0
                } else {
                    0.0
                };
                let delta = notches * 40.0;
                if delta == 0.0 {
                    return;
                }
                let now = Instant::now();
                if !self.launcher.wheel_scroll(delta, now) {
                    return;
                }
                self.redraw_launcher();
                let layout = self
                    .launcher_surface
                    .as_ref()
                    .map(|surface| surface.layout.clone())
                    .unwrap_or_default();
                let hit = layout.hit(x, y);
                let hover_changed = self.launcher.hover_hit(hit);
                if let Some(surface) = self.launcher_surface.as_mut() {
                    surface.pointer = (x, y);
                    surface.hover = Some(hit);
                }
                if hover_changed {
                    self.redraw_launcher();
                }
                let cursor = if launcher::hit_uses_pointer(hit) {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, false);
            }
        }
    }

    fn close_other_overlays_for_launcher(&mut self) {
        if self.clock_surface.is_some() || self.clock_backdrop.is_some() {
            self.finish_close_clock_menu();
            send_daemon(serde_json::json!({"op": "ui.clock.close"}));
        }
        if self.control_surface.is_some() || self.control_backdrop.is_some() {
            self.finish_close_control_center();
            send_daemon(serde_json::json!({"op": "ui.control.close"}));
        }
        if self.settings_surface.is_some() || self.settings_backdrop.is_some() {
            self.finish_close_settings_menu();
            send_daemon(serde_json::json!({"op": "settings.set", "open": false}));
        }
        if self.power_surface.is_some() || self.power_backdrop.is_some() {
            self.finish_close_power_menu();
            send_daemon(serde_json::json!({"op": "ui.power.forceClose"}));
        }
        if self.menu.is_some() || self.menu_surface.is_some() || self.menu_backdrop.is_some() {
            self.close_tray_menu();
        }
        if !self.toasts.cards().is_empty()
            || !self.toast_surfaces.is_empty()
            || !self.state.notif_popups.is_empty()
        {
            self.hide_toasts(true);
        }
    }

    fn create_launcher_surface(&mut self, qh: &QueueHandle<App>) -> bool {
        let Some(output) = self.pick_settings_output(None) else {
            return false;
        };
        let info = self.output_state.info(&output);
        let output_scale = info
            .as_ref()
            .map(|i| i.scale_factor)
            .unwrap_or(1)
            .max(1);
        let backdrop_surface = self.compositor_state.create_surface(qh);
        let backdrop_viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&backdrop_surface, qh, ()));
        backdrop_surface.set_buffer_scale(1);
        let backdrop_layer = self.layer_shell.create_layer_surface(
            qh,
            backdrop_surface,
            Layer::Top,
            Some("sharkshell-launcher-backdrop"),
            Some(&output),
        );
        backdrop_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        backdrop_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        backdrop_layer.set_exclusive_zone(-1);
        backdrop_layer.set_size(0, 0);
        backdrop_layer.commit();
        let Ok(backdrop_pool) = SlotPool::new(64, &self.shm) else {
            return false;
        };
        self.launcher_backdrop = Some(TrayMenuBackdrop {
            output: output.clone(),
            layer: backdrop_layer,
            pool: backdrop_pool,
            buffers: SurfaceBuffers::new(),
            viewport: backdrop_viewport,
            width: 0,
            height: 0,
            configured: false,
        });
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, output_scale);
        let background = self.background_effect.get_background_effect(&surface, qh).ok();
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("sharkshell-launcher"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_exclusive_zone(-1);
        layer.set_size(0, 0);
        layer.commit();
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            self.launcher_backdrop = None;
            return false;
        };
        self.launcher_surface = Some(LauncherSurface {
            output,
            layer,
            background,
            blur_applied: false,
            blur_shape: None,
            pool,
            buffers: SurfaceBuffers::new(),
            buffer_dirty: [None, None],
            width: 0,
            height: 0,
            scale,
            configured: false,
            layout: launcher::render::LauncherLayout::default(),
            card_cache: None,
            cache_clean: false,
            pointer: (-1.0, -1.0),
            hover: None,
            applied_input: None,
            keyboard_focused: false,
        });
        true
    }

    fn redraw_launcher_backdrop(&mut self) {
        let Some(backdrop) = self.launcher_backdrop.as_mut() else {
            return;
        };
        if !backdrop.configured {
            return;
        }
        let width = backdrop.width.max(1);
        let height = backdrop.height.max(1);
        let (px_w, px_h) = if backdrop.viewport.is_some() {
            (1, 1)
        } else {
            (width, height)
        };
        let Some(index) = backdrop.buffers.acquire(&mut backdrop.pool, px_w, px_h) else {
            return;
        };
        {
            let TrayMenuBackdrop { buffers, pool, .. } = backdrop;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return;
            };
            canvas.fill(0);
        }
        let wl = backdrop.layer.wl_surface();
        if let Some(viewport) = &backdrop.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        wl.set_buffer_scale(1);
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !backdrop.buffers.attach(index, &wl) {
            return;
        }
        backdrop.layer.commit();
    }

    fn update_launcher_blur(&mut self, shape: Option<BlurShape>) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let Some(surface) = self.launcher_surface.as_ref() else {
            return;
        };
        let shape = if supported { shape } else { None };
        let want = shape.is_some();
        if surface.blur_applied == want && surface.blur_shape == shape {
            return;
        }
        let Some(background) = surface.background.clone() else {
            return;
        };
        if want {
            set_blur_shape(&self.compositor_state, &background, shape);
        } else {
            background.set_blur_region(None);
        }
        if let Some(surface) = self.launcher_surface.as_mut() {
            surface.blur_applied = want;
            surface.blur_shape = if want { shape } else { None };
        }
    }

    fn sync_launcher_results(&mut self, now: Instant) -> bool {
        sync_launcher_results(
            &mut self.launcher,
            &self.state.launcher_results,
            &self.state.launcher_pinned_ids,
            now,
        )
    }

    fn redraw_launcher(&mut self) -> bool {
        self.redraw_launcher_inner(false)
    }

    fn redraw_launcher_animation(&mut self) -> bool {
        if !self.anim_frame_due {
            return false;
        }
        let at = Instant::now();
        let drew = self.redraw_launcher_inner(true);
        if drew {
            self.anim_frame_at = Some(at);
        }
        drew
    }

    fn redraw_launcher_inner(&mut self, allow_cache: bool) -> bool {
        let now = Instant::now();
        let Some((surface_w, surface_h, scale, full_w, full_h)) =
            self.launcher_surface.as_ref().and_then(|s| {
                if !s.configured || s.width == 0 || s.height == 0 {
                    None
                } else {
                    let scale = s.scale.render_scale();
                    let full_w = (s.width as f32 * scale).round().max(1.0) as u32;
                    let full_h = (s.height as f32 * scale).round().max(1.0) as u32;
                    Some((s.width as f32, s.height as f32, scale, full_w, full_h))
                }
            })
        else {
            return false;
        };
        let index = {
            let Some(surface) = self.launcher_surface.as_mut() else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, full_w, full_h) {
                Some(index) => index,
                None => return false,
            }
        };
        if self
            .launcher_surface
            .as_ref()
            .is_some_and(|s| s.configured)
            && self.launcher.open_pending
        {
            self.launcher.surface_ready(now);
        }
        let offset = self.launcher.card_offset(now);
        let content_active = self.launcher.state.has_active_animation(now);
        let reuse_cache = allow_cache
            && !content_active
            && self
                .launcher_surface
                .as_ref()
                .is_some_and(|s| s.card_cache.is_some() && s.cache_clean);
        let reuse = self
            .launcher_surface
            .as_mut()
            .and_then(|s| s.card_cache.take());
        let focused = !self.launcher.closing && !self.state.locked;
        let (pixmap, layout) = if reuse_cache {
            launcher::render::draw_launcher_cached(
                &self.launcher.state,
                &self.state.theme,
                &self.fonts,
                &mut self.icons,
                surface_w,
                surface_h,
                scale,
                now,
                offset,
                focused,
                reuse,
            )
        } else {
            launcher::render::draw_launcher(
                &self.launcher.state,
                &self.state.theme,
                &self.fonts,
                &mut self.icons,
                surface_w,
                surface_h,
                scale,
                now,
                offset,
                focused,
                reuse,
            )
        };
        let blur = launcher::launcher_blur(
            self.state.theme.transparent,
            self.state.locked,
            offset,
            &layout,
            self.state.theme.shape_extra_large(),
        )
        .and_then(|blur| BlurShape::rounded(blur.x, blur.y, blur.w, blur.h, blur.radius));
        self.update_launcher_blur(blur);
        let card_bounds = launcher::render::card_pixel_bounds(&layout, scale);
        let Some(surface) = self.launcher_surface.as_mut() else {
            return false;
        };
        surface.layout = layout;
        surface.card_cache = Some(pixmap);
        surface.cache_clean = !content_active;
        let old_rect = surface.buffer_dirty[index];
        let patch = {
            let LauncherSurface {
                buffers,
                pool,
                card_cache,
                ..
            } = surface;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return false;
            };
            let Some(frame) = card_cache.as_ref() else {
                return false;
            };
            let Some((card_x, card_y, _, _)) = card_bounds else {
                return false;
            };
            if old_rect.is_none() {
                canvas.fill(0);
            }
            clear_before_card_blit(
                canvas,
                full_w,
                full_h,
                old_rect,
                frame.width(),
                frame.height(),
                card_x,
                card_y,
                1.0,
            );
            blit_card_to_shm(canvas, full_w, full_h, frame, card_x, card_y, 1.0)
        };
        let damage = if old_rect.is_none() {
            Some((0, 0, full_w as i32, full_h as i32))
        } else {
            match (old_rect, patch) {
                (Some(a), Some(b)) => {
                    Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
        };
        let card = surface.layout.card;
        let input_x0 = card.x.round().clamp(0.0, surface_w) as i32;
        let input_y0 = card.y.round().clamp(0.0, surface_h) as i32;
        let input_x1 = (card.x + card.w).round().clamp(0.0, surface_w) as i32;
        let input_y1 = (card.y + card.h).round().clamp(0.0, surface_h) as i32;
        let input_visible =
            card.w > 0.0 && card.h > 0.0 && input_x1 > input_x0 && input_y1 > input_y0;
        let input_key = (
            input_visible,
            input_x0,
            input_y0,
            (input_x1 - input_x0).max(0),
            (input_y1 - input_y0).max(0),
            surface.width,
            surface.height,
        );
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(surface.width.max(1) as i32, surface.height.max(1) as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        if surface.applied_input != Some(input_key) {
            if let Ok(region) = Region::new(&self.compositor_state) {
                if input_visible {
                    region.add(
                        input_x0,
                        input_y0,
                        input_x1 - input_x0,
                        input_y1 - input_y0,
                    );
                }
                wl.set_input_region(Some(region.wl_region()));
                surface.applied_input = Some(input_key);
            }
        }
        if let Some((x0, y0, x1, y1)) = damage {
            if x1 > x0 && y1 > y0 {
                wl.damage_buffer(x0, y0, x1 - x0, y1 - y0);
            }
        }
        if !surface.buffers.attach(index, &wl) {
            return false;
        }
        surface.layer.commit();
        surface.buffer_dirty[index] = patch;
        true
    }

    fn sync_launcher(&mut self, qh: &QueueHandle<App>) {
        let now = Instant::now();
        let open = self.state.ui.launcher_open;
        let pending = self.state.ui.launcher_close_pending;
        if self.state.locked {
            self.finish_close_launcher();
            if open || pending {
                send_daemon(serde_json::json!({"op": "ui.launcher.forceClose"}));
            }
            return;
        }
        if !open && !pending {
            if self.launcher_surface.is_some()
                || self.launcher_backdrop.is_some()
                || self.launcher.closing
            {
                self.finish_close_launcher();
            }
            return;
        }
        if self.launcher_surface.is_none() {
            if open {
                self.close_other_overlays_for_launcher();
            }
            if !self.create_launcher_surface(qh) {
                return;
            }
            if open {
                self.launcher.open_fresh(now);
                self.sync_launcher_results(now);
                send_daemon(serde_json::json!({"op": "launcher.search", "query": ""}));
            } else {
                self.launcher.reset_for_close(now);
            }
            if self
                .launcher_surface
                .as_ref()
                .is_some_and(|s| s.configured)
            {
                self.launcher.surface_ready(now);
            }
            self.redraw_launcher();
            return;
        }
        if open {
            if self.launcher.closing || self.launcher.state.closing {
                let ready = self
                    .launcher_surface
                    .as_ref()
                    .is_some_and(|s| s.configured);
                self.launcher.reopen(now, ready);
                self.sync_launcher_results(now);
                send_daemon(serde_json::json!({"op": "launcher.search", "query": ""}));
                self.redraw_launcher();
            }
        } else if pending && !self.launcher.closing {
            self.launcher.request_close(now);
            self.redraw_launcher();
        }
    }

    fn tick_launcher(&mut self, qh: &QueueHandle<App>, now: Instant) -> (bool, Option<Duration>) {
        let wants_sync = if self.state.locked {
            self.launcher_surface.is_some()
        } else {
            self.state.ui.launcher_open
                || self.state.ui.launcher_close_pending
                || self.launcher_surface.is_some()
        };
        if wants_sync {
            self.sync_launcher(qh);
        }
        if self.launcher_surface.is_none() {
            return (false, None);
        }
        if self
            .launcher_surface
            .as_ref()
            .is_some_and(|s| s.configured)
            && self.launcher.open_pending
        {
            self.launcher.surface_ready(now);
        }
        let outcome = self.launcher.state.tick(now);
        for command in launcher::tick_commands(&outcome) {
            send_daemon(command.message());
        }
        let mut animating = false;
        if self.launcher.closing {
            let done = self.launcher.close_anim_finished(now);
            if done {
                if !self.state.ui.launcher_open && !self.state.ui.launcher_close_pending {
                    self.finish_close_launcher();
                    return (false, None);
                }
            } else {
                self.redraw_launcher_animation();
                animating = self.launcher_surface.is_some();
            }
        } else {
            let ready = self
                .launcher_surface
                .as_ref()
                .is_some_and(|s| s.configured);
            let spatial_active =
                ready && (self.launcher.open_pending || self.launcher.card_animating(now));
            let content_active = self.launcher.state.has_active_animation(now);
            let hold_active = self.launcher.state.hold.as_ref().is_some_and(|hold| {
                !hold.fired
                    && matches!(
                        hold.source,
                        launcher::state::HoldSource::Kbd | launcher::state::HoldSource::Mouse
                    )
            });
            let animation_active = content_active || hold_active;
            if outcome.redraw || content_active {
                if !animation_active || self.anim_frame_due {
                    let drew = self.redraw_launcher_inner(false);
                    if drew && animation_active {
                        self.anim_frame_at = Some(now);
                    }
                }
            } else if spatial_active {
                self.redraw_launcher_animation();
            }
            let still_spatial = self
                .launcher_surface
                .as_ref()
                .is_some_and(|s| s.configured)
                && (self.launcher.open_pending || self.launcher.card_animating(now));
            animating = still_spatial || animation_active;
        }
        let delay = outcome.deadline.map(|deadline| {
            deadline
                .saturating_duration_since(now)
                .max(Duration::from_millis(1))
        });
        (animating, delay)
    }

    fn redraw_control_backdrop(&mut self) {
        let Some(backdrop) = self.control_backdrop.as_mut() else {
            return;
        };
        if !backdrop.configured {
            return;
        }
        let width = backdrop.width.max(1);
        let height = backdrop.height.max(1);
        let (px_w, px_h) = if backdrop.viewport.is_some() {
            (1, 1)
        } else {
            (width, height)
        };
        let Some(index) = backdrop.buffers.acquire(&mut backdrop.pool, px_w, px_h) else {
            return;
        };
        {
            let TrayMenuBackdrop { buffers, pool, .. } = backdrop;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return;
            };
            canvas.fill(0);
        }
        let wl = backdrop.layer.wl_surface();
        if let Some(viewport) = &backdrop.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        wl.set_buffer_scale(1);
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !backdrop.buffers.attach(index, &wl) {
            return;
        }
        backdrop.layer.commit();
    }

    fn handle_control_backdrop_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                self.set_cursor_icon(conn, CursorIcon::Default, force);
            }
            PointerEventKind::Press { button, .. } => {
                if button == 272 {
                    if self.control.net_expanded {
                        self.dismiss_control_network_panel();
                    } else {
                        self.close_control_center(true);
                    }
                }
            }
            _ => {}
        }
    }

    fn set_control_hover(&mut self, hit: Option<ControlHit>) -> bool {
        let changed = self.control.hover != hit
            || self
                .control_surface
                .as_ref()
                .map_or(false, |surface| surface.hover != hit);
        self.control.hover = hit.clone();
        if let Some(surface) = self.control_surface.as_mut() {
            surface.hover = hit;
        }
        changed
    }

    fn handle_control_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        let (card_x, card_y, layout, closing) = match self.control_surface.as_ref() {
            Some(surface) => (
                surface.card_x,
                surface.card_y,
                surface.layout.clone(),
                surface.closing,
            ),
            None => return,
        };
        let cx = x - card_x;
        let cy = y - card_y;
        let inside = cx >= 0.0 && cx < layout.card_width && cy >= 0.0 && cy < layout.card_height;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                if closing {
                    return;
                }
                if let Some(surface) = self.control_surface.as_mut() {
                    surface.pointer = (x, y);
                }
                if let Some(id) = self.control.slider_dragging {
                    if let Some(value) = layout.slider_fraction(id, cx) {
                        let before = self.control.slider_drag_value;
                        self.control.update_slider_drag(value);
                        if (self.control.slider_drag_value - before).abs() > 0.0001 {
                            let now = Instant::now();
                            self.control_sliders
                                .queue(id, self.control.slider_drag_value, now);
                            self.pending.control = true;
                        }
                    }
                    self.set_cursor_icon(conn, CursorIcon::Pointer, force);
                    return;
                }
                if self.control.drag_tile.is_some() {
                    let before = (
                        self.control.drag_pointer,
                        self.control.drag_target_slot,
                    );
                    self.control.update_tile_drag(
                        cx,
                        cy,
                        layout.tile_slot_size,
                        layout.tile_step - layout.tile_slot_size,
                    );
                    if before
                        != (
                            self.control.drag_pointer,
                            self.control.drag_target_slot,
                        )
                    {
                        self.redraw_control();
                    }
                    self.set_cursor_icon(conn, CursorIcon::Pointer, force);
                    return;
                }
                let tile_drag = match self.control.pressed.as_ref() {
                    Some(ControlHit::TileDrag(id)) => Some(*id),
                    _ => None,
                };
                if self.control.editing {
                    if let (Some(id), Some((press_x, press_y))) =
                        (tile_drag, self.control.press_pos)
                    {
                        if drag_passed_threshold(cx - press_x, cy - press_y) {
                            self.control.begin_tile_drag(id, press_x, press_y);
                            self.control.update_tile_drag(
                                cx,
                                cy,
                                layout.tile_slot_size,
                                layout.tile_step - layout.tile_slot_size,
                            );
                            self.set_control_hover(None);
                            self.redraw_control();
                            self.set_cursor_icon(conn, CursorIcon::Pointer, force);
                            return;
                        }
                    }
                }
                let hit = if inside { layout.hit_at(cx, cy) } else { None };
                let changed = self.set_control_hover(hit.clone());
                if changed {
                    self.redraw_control();
                }
                let active = self.control.drag_tile.is_some() || hit.is_some();
                let cursor = if active {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, force);
            }
            PointerEventKind::Leave { .. } => {
                let now = Instant::now();
                let had_slider = self.finish_control_slider_drag(now, true);
                let had_drag = self.control.drag_tile.is_some();
                if had_drag {
                    self.control.cancel_tile_drag();
                }
                let had_ripples = self.control.clear_ripples();
                let had_hover = self.control.hover.is_some()
                    || self
                        .control_surface
                        .as_ref()
                        .map_or(false, |surface| surface.hover.is_some());
                let had_pressed = self.control.pressed.take().is_some();
                let had_press_pos = self.control.press_pos.take().is_some();
                self.control.hover = None;
                if let Some(surface) = self.control_surface.as_mut() {
                    surface.hover = None;
                    surface.pointer = (-1.0, -1.0);
                }
                if had_hover
                    || had_pressed
                    || had_press_pos
                    || had_drag
                    || had_ripples
                    || had_slider
                {
                    self.redraw_control();
                }
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Press { button, .. } => {
                if closing || button != 272 {
                    return;
                }
                if let Some(surface) = self.control_surface.as_mut() {
                    surface.pointer = (x, y);
                }
                if !inside {
                    if self.control.net_expanded {
                        self.dismiss_control_network_panel();
                    } else {
                        self.close_control_center(true);
                    }
                    return;
                }
                let Some((hit, rect)) = layout.hit_rect_at(cx, cy) else {
                    return;
                };
                if let ControlHit::Slider(id) = hit {
                    if let Some(value) = layout.slider_fraction(id, cx) {
                        let now = Instant::now();
                        self.set_control_hover(Some(ControlHit::Slider(id)));
                        self.control.pressed = Some(ControlHit::Slider(id));
                        self.control.press_pos = Some((cx, cy));
                        self.control.begin_slider_drag(id, value, now);
                        self.control_sliders
                            .queue(id, self.control.slider_drag_value, now);
                        self.control_slider_delta(1);
                        self.redraw_control();
                    }
                    return;
                }
                self.control.pressed = Some(hit.clone());
                self.control.press_pos = Some((cx, cy));
                if hit_has_ripple(&hit) {
                    let now = Instant::now();
                    self.control.start_ripple(
                        &hit_key(&hit),
                        cx - rect.x,
                        cy - rect.y,
                        now,
                    );
                }
                self.redraw_control();
            }
            PointerEventKind::Release { .. } => {
                if self.control.slider_dragging.is_some() {
                    let now = Instant::now();
                    if inside {
                        if let Some(id) = self.control.slider_dragging {
                            if let Some(value) = layout.slider_fraction(id, cx) {
                                self.control.update_slider_drag(value);
                            }
                        }
                    }
                    self.finish_control_slider_drag(now, false);
                    self.control.pressed = None;
                    self.control.press_pos = None;
                    self.redraw_control();
                    return;
                }
                let pressed = self.control.pressed.take();
                self.control.press_pos = None;
                if closing {
                    return;
                }
                if self.control.drag_tile.is_some() {
                    let changed = self.control.end_tile_drag();
                    let message = self.control.persist_tiles_message();
                    if changed {
                        send_daemon(message);
                    }
                    self.redraw_control();
                    return;
                }
                if let Some(hit) = pressed {
                    if inside && layout.hit_at(cx, cy) == Some(hit.clone()) {
                        let screen = self
                            .control_surface
                            .as_ref()
                            .and_then(|surface| self.output_state.info(&surface.output))
                            .and_then(|info| info.name);
                        let outcome = self
                            .control
                            .activate_hit(&hit, &self.state, screen.as_deref());
                        self.apply_control_outcome(outcome);
                    } else {
                        self.redraw_control();
                    }
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                if vertical.is_none()
                    || !inside
                    || closing
                    || self.control.drag_tile.is_some()
                {
                    return;
                }
                let notches = if vertical.value120 != 0 {
                    vertical.value120 as f32 / 120.0
                } else if vertical.discrete != 0 {
                    vertical.discrete as f32
                } else if vertical.absolute != 0.0 {
                    vertical.absolute as f32 / 10.0
                } else {
                    0.0
                };
                if notches == 0.0 {
                    return;
                }
                if let Some(ControlHit::Slider(id)) = layout.hit_at(cx, cy) {
                    let now = Instant::now();
                    let wavy = matches!(id, ControlSlider::Volume | ControlSlider::Mic);
                    let target = slider_target(&self.state, id);
                    let (shown, _) = self.control.slider_values(id, target, now, wavy);
                    let next = wheel_slider_target(shown, -notches);
                    self.control.wheel_slider(id, next, now);
                    self.control_sliders.queue(id, next, now);
                    self.set_control_hover(Some(ControlHit::Slider(id)));
                    self.redraw_control();
                    return;
                }
                let mut scrolled = false;
                let in_net = layout
                    .net_list_rect
                    .map_or(false, |rect| rect.contains(cx, cy));
                if in_net && layout.net_max_scroll > 0.0 {
                    let next = (self.control.net_scroll + notches * 28.0)
                        .clamp(0.0, layout.net_max_scroll);
                    if (next - self.control.net_scroll).abs() > 0.001 {
                        self.control.net_scroll = next;
                        scrolled = true;
                    }
                } else if !self.control.net_expanded && layout.max_scroll > 0.0 {
                    let next = (self.control.scroll + notches * 42.0)
                        .clamp(0.0, layout.max_scroll);
                    if (next - self.control.scroll).abs() > 0.001 {
                        self.control.scroll = next;
                        scrolled = true;
                    }
                }
                if scrolled {
                    self.redraw_control();
                    let hit = self
                        .control_surface
                        .as_ref()
                        .map(|surface| {
                            if inside {
                                surface.layout.hit_at(cx, cy)
                            } else {
                                None
                            }
                        })
                        .unwrap_or(None);
                    if self.set_control_hover(hit) {
                        self.redraw_control();
                    }
                }
            }
        }
    }

    fn handle_control_key(&mut self, event: &KeyEvent) {
        let closing = self
            .control_surface
            .as_ref()
            .map_or(false, |s| s.closing);
        if closing {
            return;
        }
        if !self.control.password_for.is_empty() {
            let key = if event.keysym == Keysym::Escape {
                Some(PasswordKey::Escape)
            } else if event.keysym == Keysym::BackSpace {
                Some(PasswordKey::Backspace)
            } else if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
                Some(PasswordKey::Enter)
            } else {
                None
            };
            if let Some(key) = key {
                if let Some(message) = self.control.password_key(&self.state, key) {
                    send_daemon(message);
                }
                self.redraw_control();
                return;
            }
            if self.modifiers.ctrl || self.modifiers.alt || self.modifiers.logo {
                return;
            }
            if let Some(text) = event.utf8.as_deref() {
                let mut changed = false;
                for ch in text.chars() {
                    if !ch.is_control() {
                        self.control.password_push(ch);
                        changed = true;
                    }
                }
                if changed {
                    self.redraw_control();
                }
            }
            return;
        }
        if event.keysym == Keysym::Escape {
            self.close_control_center(true);
        }
    }

    fn next_audio_gen(&mut self) -> u64 {
        self.settings_audio_gen = self.settings_audio_gen.wrapping_add(1);
        self.settings_audio_gen
    }

    fn next_perf_gen(&mut self) -> u64 {
        self.settings_perf_gen = self.settings_perf_gen.wrapping_add(1);
        self.settings_perf_gen
    }

    fn next_info_gen(&mut self) -> u64 {
        self.settings_info_gen = self.settings_info_gen.wrapping_add(1);
        self.settings_info_gen
    }

    fn spawn_settings_audio(&mut self) {
        let generation = self.next_audio_gen();
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            let data = settings_menu::collect_audio();
            let _ = tx.send(AppEvent::SettingsAudio(data, generation));
        });
    }

    fn spawn_settings_audio_set(&mut self, id: i64) {
        let generation = self.next_audio_gen();
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            crate::audio_watch::set_default(id);
            let data = settings_menu::collect_audio();
            let _ = tx.send(AppEvent::SettingsAudio(data, generation));
        });
    }

    fn spawn_settings_perf(&mut self) {
        let generation = self.next_perf_gen();
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            let data = settings_menu::collect_perf();
            let _ = tx.send(AppEvent::SettingsPerf(data, generation));
        });
    }

    fn spawn_settings_info(&mut self) {
        let generation = self.next_info_gen();
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            let data = settings_menu::collect_info();
            let _ = tx.send(AppEvent::SettingsInfo(data, generation));
        });
    }

    fn update_settings_blur(&mut self, shape: Option<BlurShape>) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let Some(surface) = self.settings_surface.as_ref() else {
            return;
        };
        let shape = if supported { shape } else { None };
        let want = shape.is_some();
        if surface.blur_applied == want && surface.blur_shape == shape {
            return;
        }
        let Some(background) = surface.background.clone() else {
            return;
        };
        if want {
            set_blur_shape(&self.compositor_state, &background, shape);
        } else {
            background.set_blur_region(None);
        }
        if let Some(surface) = self.settings_surface.as_mut() {
            surface.blur_applied = want;
            surface.blur_shape = if want { shape } else { None };
        }
    }

    fn redraw_settings(&mut self) -> bool {
        self.redraw_settings_inner(false)
    }

    fn redraw_settings_animation(&mut self) -> bool {
        if !self.anim_frame_due {
            return false;
        }
        let at = Instant::now();
        let drew = self.redraw_settings_inner(true);
        if drew {
            self.anim_frame_at = Some(at);
        }
        drew
    }

    fn redraw_settings_inner(&mut self, allow_cache: bool) -> bool {
        let now = Instant::now();
        let Some((surface_w, scale, full_w, full_h)) = self.settings_surface.as_ref().and_then(|s| {
            if !s.configured || s.width == 0 || s.height == 0 {
                None
            } else {
                let scale = s.scale.render_scale();
                let full_w = (s.width as f32 * scale).round().max(1.0) as u32;
                let full_h = (s.height as f32 * scale).round().max(1.0) as u32;
                Some((s.width as f32, scale, full_w, full_h))
            }
        }) else {
            return false;
        };
        let index = {
            let Some(surface) = self.settings_surface.as_mut() else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, full_w, full_h) {
                Some(index) => index,
                None => return false,
            }
        };
        self.settings.state.begin_pending_open(now);
        let content_active = self.settings.state.content_animating(now);
        let reuse_cache = allow_cache
            && self.settings.state.has_card_anim()
            && !content_active
            && self
                .settings_surface
                .as_ref()
                .map_or(false, |s| s.card_cache.is_some() && s.cache_clean);
        let rendered = if reuse_cache {
            None
        } else {
            let reuse = self
                .settings_surface
                .as_mut()
                .and_then(|s| s.card_cache.take());
            Some(draw_settings_menu(
                &self.settings.data,
                &mut self.settings.state,
                &self.state.theme,
                &self.fonts,
                &mut self.icons,
                CARD_WIDTH,
                CARD_HEIGHT,
                scale,
                now,
                reuse,
            ))
        };
        let offset = self.settings.state.card_offset(now);
        let card_x = ((surface_w - CARD_WIDTH) / 2.0).round().max(0.0);
        let card_y = 10.0 - (CARD_HEIGHT + 22.0) * offset;
        let opacity = 1.0;
        let blur_shape = if self.state.theme.transparent && !self.state.locked {
            BlurShape::rounded(
                card_x + 1.0,
                card_y + 1.0,
                CARD_WIDTH - 2.0,
                CARD_HEIGHT - 2.0,
                self.state.theme.shape_extra_large() - 1.0,
            )
        } else {
            None
        };
        self.update_settings_blur(blur_shape);
        let Some(surface) = self.settings_surface.as_mut() else {
            return false;
        };
        if let Some((card_pix, layout)) = rendered {
            surface.layout = layout;
            surface.card_cache = Some(card_pix);
            surface.cache_clean = !content_active;
        }
        let old_rect = surface.buffer_dirty[index];
        let card_px_x = (card_x * scale).round() as i32;
        let card_px_y = (card_y * scale).round() as i32;
        let patch = {
            let SettingsSurface {
                buffers,
                pool,
                card_cache,
                ..
            } = surface;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return false;
            };
            let Some(card_pix) = card_cache.as_ref() else {
                return false;
            };
            clear_before_card_blit(
                canvas,
                full_w,
                full_h,
                old_rect,
                card_pix.width(),
                card_pix.height(),
                card_px_x,
                card_px_y,
                opacity,
            );
            blit_card_to_shm(
                canvas,
                full_w,
                full_h,
                card_pix,
                card_px_x,
                card_px_y,
                opacity,
            )
        };
        let damage = if old_rect.is_none() {
            Some((0, 0, full_w as i32, full_h as i32))
        } else {
            match (old_rect, patch) {
                (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
        };
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(surface.width.max(1) as i32, surface.height.max(1) as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        wl.set_input_region(None);
        if let Some((x0, y0, x1, y1)) = damage {
            if x1 > x0 && y1 > y0 {
                wl.damage_buffer(x0, y0, x1 - x0, y1 - y0);
            }
        }
        if !surface.buffers.attach(index, &wl) {
            return false;
        }
        surface.layer.commit();
        surface.buffer_dirty[index] = patch;
        surface.card_x = card_x;
        surface.card_y = card_y;
        true
    }

    fn open_tray_menu(
        &mut self,
        qh: &QueueHandle<App>,
        index: usize,
        item: &TrayItem,
        anchor_x: f32,
    ) {
        self.force_close_launcher_for_panel();
        self.close_tray_menu();
        self.close_control_center(false);
        if item.menu_path.is_empty() {
            return;
        }
        let entries = tray::fetch_menu(item.bus.clone(), item.menu_path.clone()).unwrap_or_default();
        let Some(bar) = self.surfaces.get(index) else {
            return;
        };
        let output = bar.output.clone();
        let bar_scale = bar.scale.scale_factor;
        let output_info = self.output_state.info(&output);
        let output_scale = output_info
            .as_ref()
            .map(|i| i.scale_factor)
            .unwrap_or(bar_scale)
            .max(1);
        let screen_w = output_info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(w, _)| w.max(1) as f32)
            .unwrap_or(1280.0);
        let backdrop_surface = self.compositor_state.create_surface(qh);
        let backdrop_viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&backdrop_surface, qh, ()));
        backdrop_surface.set_buffer_scale(1);
        let backdrop_layer = self.layer_shell.create_layer_surface(
            qh,
            backdrop_surface,
            Layer::Top,
            Some("sharkshell-tray-menu-backdrop"),
            Some(&output),
        );
        backdrop_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        backdrop_layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        backdrop_layer.set_exclusive_zone(-1);
        backdrop_layer.set_size(0, 0);
        backdrop_layer.commit();
        let Ok(backdrop_pool) = SlotPool::new(64, &self.shm) else {
            return;
        };
        self.menu_backdrop = Some(TrayMenuBackdrop {
            output: output.clone(),
            layer: backdrop_layer,
            pool: backdrop_pool,
            buffers: SurfaceBuffers::new(),
            viewport: backdrop_viewport,
            width: 0,
            height: 0,
            configured: false,
        });
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, output_scale);
        let (card_w, card_h) = tray_menu_card_size(
            &self.fonts,
            &entries,
            &HashSet::new(),
            scale.render_scale(),
        );
        let req_w = card_w.round().max(1.0) as u32;
        let req_h = card_h.ceil().max(1.0) as u32;
        let (req_x, req_y) = menu_card_origin(anchor_x, card_w, screen_w);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("sharkshell-tray-menu"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(-1);
        layer.set_size(req_w, req_h);
        layer.set_margin(req_y, 0, 0, req_x);
        layer.commit();
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            return;
        };
        self.menu_surface = Some(TrayMenuSurface {
            output,
            layer,
            pool,
            buffers: SurfaceBuffers::new(),
            width: 0,
            height: 0,
            requested_width: req_w,
            requested_height: req_h,
            requested_x: req_x,
            requested_y: req_y,
            scale,
            configured: false,
            layout: TrayMenuLayout::default(),
            hover: None,
            pointer: (-1.0, -1.0),
        });
        self.menu = Some(TrayMenuState {
            owner_key: item.key.clone(),
            bus: item.bus.clone(),
            menu_path: item.menu_path.clone(),
            entries,
            expanded: HashSet::new(),
            scroll: 0.0,
            anchor_x,
        });
    }

    fn sync_menu_geometry(&mut self) -> bool {
        let (req_w, req_h, req_x, req_y) = {
            let Some(surface) = self.menu_surface.as_ref() else {
                return false;
            };
            let Some(menu) = self.menu.as_ref() else {
                return false;
            };
            let scale = surface.scale.render_scale();
            let (card_w, card_h) =
                tray_menu_card_size(&self.fonts, &menu.entries, &menu.expanded, scale);
            let screen_w = self
                .menu_backdrop
                .as_ref()
                .filter(|b| b.configured && b.width > 0)
                .map(|b| b.width as f32)
                .or_else(|| {
                    self.output_state
                        .info(&surface.output)
                        .and_then(|i| i.logical_size)
                        .map(|(w, _)| w.max(1) as f32)
                })
                .unwrap_or(1280.0);
            let (x, y) = menu_card_origin(menu.anchor_x, card_w, screen_w);
            (
                card_w.round().max(1.0) as u32,
                card_h.ceil().max(1.0) as u32,
                x,
                y,
            )
        };
        let Some(surface) = self.menu_surface.as_mut() else {
            return false;
        };
        if surface.requested_width == req_w
            && surface.requested_height == req_h
            && surface.requested_x == req_x
            && surface.requested_y == req_y
        {
            return false;
        }
        surface.requested_width = req_w;
        surface.requested_height = req_h;
        surface.requested_x = req_x;
        surface.requested_y = req_y;
        surface.configured = false;
        surface.layer.set_size(req_w, req_h);
        surface.layer.set_margin(req_y, 0, 0, req_x);
        surface.layer.commit();
        true
    }

    fn toggle_tray_menu(
        &mut self,
        qh: &QueueHandle<App>,
        index: usize,
        item: &TrayItem,
        anchor_x: f32,
    ) {
        let same = self
            .menu
            .as_ref()
            .map(|m| m.owner_key == item.key)
            .unwrap_or(false);
        if same {
            self.close_tray_menu();
        } else {
            self.open_tray_menu(qh, index, item, anchor_x);
        }
    }

    fn refresh_menu_hover(&mut self) -> bool {
        let hover = {
            let Some(surface) = self.menu_surface.as_ref() else {
                return false;
            };
            let (x, y) = surface.pointer;
            surface.layout.row_at(x, y).and_then(|idx| {
                let row = &surface.layout.rows[idx];
                if row.enabled && !row.separator {
                    Some(idx)
                } else {
                    None
                }
            })
        };
        let Some(surface) = self.menu_surface.as_mut() else {
            return false;
        };
        if surface.hover == hover {
            return false;
        }
        surface.hover = hover;
        true
    }

    fn redraw_backdrop(&mut self) {
        let Some(backdrop) = self.menu_backdrop.as_mut() else {
            return;
        };
        if !backdrop.configured {
            return;
        }
        let width = backdrop.width.max(1);
        let height = backdrop.height.max(1);
        let (px_w, px_h) = if backdrop.viewport.is_some() {
            (1, 1)
        } else {
            (width, height)
        };
        let Some(index) = backdrop.buffers.acquire(&mut backdrop.pool, px_w, px_h) else {
            return;
        };
        {
            let TrayMenuBackdrop { buffers, pool, .. } = backdrop;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return;
            };
            canvas.fill(0);
        }
        let wl = backdrop.layer.wl_surface();
        if let Some(viewport) = &backdrop.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        wl.set_buffer_scale(1);
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !backdrop.buffers.attach(index, &wl) {
            return;
        }
        backdrop.layer.commit();
    }

    fn redraw_settings_backdrop(&mut self) {
        let Some(backdrop) = self.settings_backdrop.as_mut() else {
            return;
        };
        if !backdrop.configured {
            return;
        }
        let width = backdrop.width.max(1);
        let height = backdrop.height.max(1);
        let (px_w, px_h) = if backdrop.viewport.is_some() {
            (1, 1)
        } else {
            (width, height)
        };
        let Some(index) = backdrop.buffers.acquire(&mut backdrop.pool, px_w, px_h) else {
            return;
        };
        {
            let TrayMenuBackdrop { buffers, pool, .. } = backdrop;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return;
            };
            canvas.fill(0);
        }
        let wl = backdrop.layer.wl_surface();
        if let Some(viewport) = &backdrop.viewport {
            viewport.set_destination(width as i32, height as i32);
        }
        wl.set_buffer_scale(1);
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !backdrop.buffers.attach(index, &wl) {
            return;
        }
        backdrop.layer.commit();
    }

    fn redraw_menu(&mut self) {
        let Some(surface) = self.menu_surface.as_mut() else {
            return;
        };
        if !surface.configured {
            return;
        }
        let width = surface.width.max(1) as f32;
        let height = surface.height.max(1) as f32;
        let scale = surface.scale.render_scale();
        let px_w = (width * scale).round().max(1.0) as u32;
        let px_h = (height * scale).round().max(1.0) as u32;
        let Some(index) = surface.buffers.acquire(&mut surface.pool, px_w, px_h) else {
            return;
        };
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        let data = TrayMenuData {
            state: &self.state,
            entries: &menu.entries,
            expanded: &menu.expanded,
            scroll: menu.scroll,
            hover: surface.hover,
        };
        let (pixmap, layout) =
            draw_tray_menu(&data, &self.fonts, &mut self.icons, width, height, scale);
        menu.scroll = layout.scroll;
        let src = pixmap.data();
        let Some(surface) = self.menu_surface.as_mut() else {
            return;
        };
        {
            let TrayMenuSurface { buffers, pool, .. } = surface;
            let Some(canvas) = buffers.canvas(index, pool) else {
                return;
            };
            swizzle_rgba_to_bgra(canvas, src);
        }
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.scale.viewport {
            viewport.set_destination(surface.width.max(1) as i32, surface.height.max(1) as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.scale_factor.max(1));
        }
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !surface.buffers.attach(index, &wl) {
            return;
        }
        surface.layer.commit();
        surface.layout = layout;
    }

    fn redraw_menu_and_refresh(&mut self) {
        if self.sync_menu_geometry() {
            return;
        }
        self.redraw_menu();
        if self.refresh_menu_hover() {
            self.redraw_menu();
        }
    }

    fn ensure_surface(&mut self, qh: &QueueHandle<App>, output: &wl_output::WlOutput) {
        if self
            .surfaces
            .iter()
            .any(|s| &s.output == output)
        {
            if let Some(info) = self.output_state.info(output) {
                for s in &mut self.surfaces {
                    if &s.output == output {
                        s.scale.set_output_scale(info.scale_factor);
                        if s.name != info.name {
                            s.name = info.name.clone();
                        }
                    }
                }
            }
            return;
        }
        let info = self.output_state.info(output);
        let output_scale = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let name = info.as_ref().and_then(|i| i.name.clone());
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, output_scale);
        let background = self.background_effect.get_background_effect(&surface, qh).ok();
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("sharkshell-bar"),
            Some(output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(31);
        layer.set_size(0, BAR_HEIGHT as u32);
        layer.commit();
        let pool = SlotPool::new(256, &self.shm).expect("shm pool");
        self.surfaces.push(BarSurface {
            output: output.clone(),
            name,
            layer,
            background,
            blur_applied: false,
            pool,
            buffers: SurfaceBuffers::new(),
            pending: false,
            width: 0,
            height: BAR_HEIGHT as u32,
            scale,
            configured: false,
            layout: Layout::default(),
            hover: None,
            pointer: (-1.0, -1.0),
            scratch: None,
            clock_patch: None,
            synced: [false, false],
            applied_scale: None,
            applied_input: None,
            applied_zone: None,
        });
    }

    fn sync_outputs(&mut self, qh: &QueueHandle<App>) {
        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        for output in outputs {
            self.ensure_surface(qh, &output);
        }
        let existing: Vec<wl_output::WlOutput> = self.surfaces.iter().map(|s| s.output.clone()).collect();
        let alive: Vec<wl_output::WlOutput> = existing
            .into_iter()
            .filter(|output| self.output_state.info(output).is_some())
            .collect();
        self.surfaces.retain(|s| alive.contains(&s.output));
    }

    fn update_vis_wanted(&mut self) -> bool {
        let media_menu_open = self.clock_media_visible();
        let topbar_wanted = self.vis.settings.topbar
            && self.state.ui.bar_shown
            && !media_menu_open;
        let wanted = self.vis.visualizer_available
            && self.audio.has_streams
            && !self.state.locked
            && (topbar_wanted || media_menu_open);
        if wanted != self.vis.wanted {
            self.vis.wanted = wanted;
            if !wanted {
                self.vis.hide_deadline = None;
                self.vis.clear_visual();
                self.vis.has_audio = false;
                self.vis.last_sound = None;
                self.stop_vis_process();
                self.clock.reset_vis();
                if self.clock_surface.is_some() {
                    self.redraw_clock();
                }
            }
            return true;
        }
        false
    }

    fn stop_vis_process(&mut self) {
        self.vis.generation += 1;
        self.vis.restart_deadline = None;
        if let Some(worker) = self.vis.worker.take() {
            worker.stop.store(true, Ordering::SeqCst);
        }
    }

    fn restart_vis(&mut self) {
        self.vis.hide_deadline = None;
        self.vis.clear_visual();
        self.vis.last_sound = None;
        self.vis.last_frame = None;
        self.vis.last_restart = Some(Instant::now());
        self.stop_vis_process();
        self.vis.restart_deadline = Some(Instant::now() + Duration::from_millis(200));
        self.clock.reset_vis();
        if self.clock_surface.is_some() {
            self.redraw_clock();
        }
    }

    fn spawn_vis_process(&mut self) {
        self.vis.generation += 1;
        let generation = self.vis.generation;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let mode = crate::vis_audio::parse_mode(self.vis.settings.mode.as_str());
        let bars = self.vis.settings.bars.max(1) as usize;
        let fps = self.vis.settings.render_fps().clamp(1, 60) as u32;
        let latest = Arc::new(VisLatest::new());
        let worker_latest = latest.clone();
        let tx = self.event_tx.clone();
        let handle = thread::spawn(move || {
            crate::vis_audio::run(mode, bars, fps, &worker_stop, |arr| {
                worker_latest.store(arr, &tx, generation);
            });
            let _ = tx.send(AppEvent::VisExit(generation));
        });
        self.vis.worker = Some(VisWorker {
            stop,
            handle: Some(handle),
            latest,
        });
        self.vis.last_restart = Some(Instant::now());
        self.vis.last_frame = Some(Instant::now());
        self.vis.restart_deadline = None;
    }

    fn handle_vis_exit(&mut self, generation: u64) {
        if generation != self.vis.generation {
            return;
        }
        if let Some(worker) = self.vis.worker.take() {
            if let Some(handle) = worker.handle {
                let _ = handle.join();
            }
        }
        self.vis.hide_deadline = None;
        self.vis.clear_visual();
        self.clock.reset_vis();
        if self.clock_surface.is_some() {
            self.redraw_clock();
        }
        self.redraw_all();
    }

    fn handle_vis_frame(&mut self, generation: u64) {
        if generation != self.vis.generation {
            return;
        }
        let Some(latest) = self.vis.worker.as_ref().map(|worker| worker.latest.clone()) else {
            return;
        };
        if !latest.take_into(&mut self.vis.frame_scratch) {
            return;
        }
        let now = Instant::now();
        self.vis.last_frame = Some(now);
        let silent = frame_silent(&self.vis.frame_scratch, self.vis.settings.mode);
        if silent && !self.vis.has_audio {
            return;
        }
        if silent {
            if let Some(last_sound) = self.vis.last_sound {
                if now.duration_since(last_sound) > Duration::from_millis(1500)
                    && self.vis.hide_deadline.is_none()
                {
                    self.vis.hide_deadline = Some(now + Duration::from_millis(400));
                }
            }
            return;
        }
        self.vis.hide_deadline = None;
        self.vis.last_sound = Some(now);
        self.vis.last_active = Some(now);
        self.vis.has_audio = true;
        let mut clock_changed = false;
        if self.clock_media_visible()
            && self
                .clock
                .push_vis_frame(&self.state, &self.vis.frame_scratch)
        {
            clock_changed = true;
        }
        if self.vis.settings.mode == VisMode::Wave {
            let VisRuntime {
                settings,
                wave_levels,
                frame_scratch,
                wave_scratch,
                wave_history,
                ..
            } = &mut self.vis;
            settings.stabilize_into(wave_levels, frame_scratch, wave_scratch);
            wave_history.extend_from_slice(wave_scratch);
            trim_wave_history(wave_history);
            std::mem::swap(wave_levels, wave_scratch);
        } else {
            let VisRuntime {
                levels,
                frame_scratch,
                ..
            } = &mut self.vis;
            levels.clear();
            levels.extend_from_slice(frame_scratch);
        }
        self.redraw_vis_surfaces();
        if clock_changed {
            self.redraw_clock_vis();
        }
    }

    fn handle_event(&mut self, qh: &QueueHandle<App>, event: AppEvent) {
        match event {
            AppEvent::Daemon(value) => {
                let filtered = self.settings.filter_feedback(&value);
                let value = filtered.as_ref().unwrap_or(&value);
                let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
                let theme_like = matches!(kind, "theme" | "transparency" | "corner");
                let old_launcher_open = self.state.ui.launcher_open;
                let old_launcher_pending = self.state.ui.launcher_close_pending;
                let old_theme = theme_like.then(|| self.state.theme.clone());
                let old_ui = (kind == "bar_ui").then(|| self.state.ui.clone());
                let old_net = (kind == "net").then(|| self.state.net_fingerprint());
                let old_media = (kind == "media").then(|| {
                    (
                        self.state.media_players,
                        self.state.media_index,
                        self.state.media_current.clone(),
                        self.state.media_position,
                    )
                });
                let old_notif_count =
                    matches!(kind, "notifications" | "bar_notif").then_some(self.state.notif_count);
                let old_notif_dnd =
                    (kind == "notifications").then_some(self.state.notif_dnd);
                let old_bluetooth =
                    (kind == "bluetooth").then(|| self.state.bluetooth.clone());
                let old_perf = (kind == "perf").then(|| {
                    (
                        self.state.perf_mode.clone(),
                        self.state.perf_has_performance,
                        self.state.perf_degraded,
                    )
                });
                let old_rgb = (kind == "rgb")
                    .then_some((self.state.rgb_enabled, self.state.rgb_available));
                let old_wallpaper_pause_mode = (kind == "wallpaper_state")
                    .then(|| self.state.wallpaper_pause_mode.clone());
                let old_idle_stay_awake =
                    (kind == "idle").then_some(self.state.idle_stay_awake);
                let old_lock = self.state.locked;
                let old_menu_open = self.toast_menu_open();
                let old_brightness = self.state.brightness;
                let old_keyboard_brightness = self.state.keyboard_brightness;
                let old_brightness_available = self.state.brightness_available;
                let old_keyboard_brightness_available = self.state.keyboard_brightness_available;
                let old_language = self.state.language_label();
                let old_audio = self.state.audio.clone();
                let old_playing = self
                    .state
                    .media_current
                    .as_ref()
                    .map(|media| media.is_playing)
                    .unwrap_or(false);
                let old_vis_follow = self.state.vis_follow_music;
                let settings_changed = self.settings.apply_message(value);
                let state_changed = self.state.apply_message(value);
                let launcher_ui_changed = old_launcher_open != self.state.ui.launcher_open
                    || old_launcher_pending != self.state.ui.launcher_close_pending;
                let theme_changed = old_theme
                    .as_ref()
                    .is_some_and(|old| old != &self.state.theme);
                let ui_changed = old_ui
                    .as_ref()
                    .is_some_and(|old| old != &self.state.ui);
                let net_changed = old_net
                    .as_ref()
                    .is_some_and(|old| old != &self.state.net_fingerprint());
                let media_content_changed = old_media.as_ref().is_some_and(
                    |(players, index, current, _)| {
                        *players != self.state.media_players
                            || *index != self.state.media_index
                            || match (current, self.state.media_current.as_ref()) {
                                (Some(previous), Some(next)) => !previous.same_content(next),
                                (None, None) => false,
                                _ => true,
                            }
                    },
                );
                let media_position_changed = old_media.as_ref().is_some_and(
                    |(_, _, _, position)| *position != self.state.media_position,
                );
                let notif_count_changed =
                    old_notif_count.is_some_and(|old| old != self.state.notif_count);
                let notif_dnd_changed =
                    old_notif_dnd.is_some_and(|old| old != self.state.notif_dnd);
                let bluetooth_changed = old_bluetooth
                    .as_ref()
                    .is_some_and(|old| old != &self.state.bluetooth);
                let perf_changed = old_perf.as_ref().is_some_and(
                    |(mode, has_performance, degraded)| {
                        *mode != self.state.perf_mode
                            || *has_performance != self.state.perf_has_performance
                            || *degraded != self.state.perf_degraded
                    },
                );
                let rgb_changed = old_rgb.is_some_and(|old| {
                    old != (self.state.rgb_enabled, self.state.rgb_available)
                });
                let wallpaper_pause_changed = old_wallpaper_pause_mode
                    .as_ref()
                    .is_some_and(|old| *old != self.state.wallpaper_pause_mode);
                let idle_stay_awake_changed = old_idle_stay_awake
                    .is_some_and(|old| old != self.state.idle_stay_awake);
                let audio_changed = old_audio != self.state.audio;
                let brightness_available_changed =
                    old_brightness_available != self.state.brightness_available;
                let brightness_changed = (kind == "stats" || kind == "brightness")
                    && self.state.brightness_available
                    && (self.state.brightness - old_brightness).abs() > 0.0005;
                let keyboard_changed = (kind == "stats" || kind == "keyboard_brightness")
                    && self.state.keyboard_brightness_available
                    && (self.state.keyboard_brightness - old_keyboard_brightness).abs() > 0.0005;
                let keyboard_available_changed =
                    old_keyboard_brightness_available != self.state.keyboard_brightness_available;
                let playing_changed = self
                    .state
                    .media_current
                    .as_ref()
                    .map(|media| media.is_playing)
                    .unwrap_or(false)
                    != old_playing;
                let lock_signals = lock::LockDaemonSignals {
                    language_changed: self.state.language_label() != old_language,
                    audio_changed,
                    playing_changed,
                    brightness_changed: brightness_available_changed || brightness_changed,
                    keyboard_brightness_changed: keyboard_available_changed || keyboard_changed,
                    liquid_settings_changed: self.state.vis_follow_music != old_vis_follow,
                };
                let mut control_changed = theme_changed
                    || (kind == "net" && net_changed)
                    || (kind == "notifications" && notif_dnd_changed)
                    || ((kind == "stats" || kind == "brightness")
                        && (brightness_changed || brightness_available_changed))
                    || (kind == "audio" && audio_changed)
                    || (kind == "bluetooth" && bluetooth_changed)
                    || (kind == "perf" && perf_changed)
                    || (kind == "rgb" && rgb_changed)
                    || (kind == "wallpaper_state" && wallpaper_pause_changed)
                    || (kind == "idle" && idle_stay_awake_changed)
                    || (kind == "visualizer" && state_changed);
                let bar_changed = theme_changed
                    || matches!(kind, "snapshot" | "niri" | "niri_status")
                    || (kind == "bar_ui" && ui_changed)
                    || ((kind == "notifications" || kind == "bar_notif") && notif_count_changed)
                    || (kind == "net" && net_changed)
                    || (kind == "visualizer" && state_changed)
                    || (matches!(kind, "bar_lock" | "ui_state") && old_lock != self.state.locked);
                let clock_full = theme_changed
                    || (kind == "notifications"
                        && state_changed
                        && (notif_dnd_changed || self.clock_tab_visible(0)))
                    || (kind == "idle" && idle_stay_awake_changed)
                    || (kind == "visualizer" && state_changed && self.clock_tab_visible(2));
                let menu_open = self.toast_menu_open();
                if menu_open && !old_menu_open {
                    self.hide_toasts(true);
                } else if !menu_open && old_menu_open {
                    self.sync_toasts(qh);
                }
                let media_position_only = kind == "media" && !media_content_changed;
                if kind == "launcher" {
                    let now = Instant::now();
                    if self.sync_launcher_results(now) && self.launcher_surface.is_some() {
                        self.pending.launcher = true;
                    }
                }
                if state_changed && !media_position_only {
                    if self.state.locked != old_lock {
                        self.lock_sync_state(qh);
                        self.update_vis_wanted();
                        if self.state.locked {
                            self.finish_close_power_menu();
                            self.finish_close_settings_menu();
                            self.finish_close_clock_menu();
                            self.finish_close_control_center();
                            self.close_tray_menu();
                            self.hide_toasts(false);
                            if !self.volume_surfaces.is_empty() {
                                self.volume_surfaces.clear();
                                if self.volume_osd.is_dragging() {
                                    let outcome = self.volume_osd.pointer_cancel();
                                    self.apply_volume_outcome(qh, outcome);
                                }
                            }
                            if !self.brightness_surfaces.is_empty() {
                                self.brightness_surfaces.clear();
                                if self.brightness_osd.is_dragging() {
                                    let outcome = self.brightness_osd.pointer_cancel();
                                    self.apply_brightness_outcome(qh, outcome);
                                }
                            }
                            if !self.keyboard_surfaces.is_empty() {
                                self.keyboard_surfaces.clear();
                                if self.keyboard_osd.is_dragging() {
                                    let outcome = self.keyboard_osd.pointer_cancel();
                                    self.apply_keyboard_outcome(qh, outcome);
                                }
                            }
                            self.cursor_icon = CursorIcon::Default;
                        }
                    }
                    self.control.sync_from_daemon(&self.state);
                    self.lock.control.sync_from_daemon(&self.state);
                    if kind == "settings_state" && self.state.settings_ready {
                        if self.control.load_tiles(&self.state.settings_data) {
                            control_changed = true;
                        }
                        self.lock.control.load_tiles(&self.state.settings_data);
                    }
                    if !self.state.locked {
                        self.sync_power_menu(qh, Instant::now());
                    }
                    if theme_changed && self.power_surface.is_some() {
                        self.pending.power = true;
                    }
                    self.update_vis_wanted();
                    if self.menu.is_some() && (!self.state.ui.bar_shown || self.state.locked) {
                        self.close_tray_menu();
                    }
                    let now = Instant::now();
                    let mut lock_redraw = false;
                    if self.state.locked {
                        lock_redraw = self.lock_sync_daemon_ui(now, true);
                    } else {
                        let _ = self.lock_sync_background(now);
                    }
                    let lock_menu_visible =
                        self.state.locked && self.lock.ui.menu_visible(now);
                    lock_redraw |= lock::lock_daemon_redraw_needed(
                        kind,
                        lock_menu_visible,
                        &lock_signals,
                    );
                    if lock_redraw {
                        self.pending.lock = true;
                    }
                    if theme_changed && self.menu.is_some() {
                        self.pending.menu = true;
                    }
                }
                if ((kind == "ui_state" || kind == "bar_ui")
                    && (launcher_ui_changed || old_lock != self.state.locked))
                    || (kind == "bar_lock" && old_lock != self.state.locked)
                {
                    self.sync_launcher(qh);
                }
                if theme_changed {
                    if self.launcher_surface.is_some() {
                        self.pending.launcher = true;
                    }
                    if !self.volume_surfaces.is_empty() {
                        self.pending.volume_osd = true;
                    }
                    if !self.brightness_surfaces.is_empty() {
                        self.pending.brightness_osd = true;
                    }
                    if !self.keyboard_surfaces.is_empty() {
                        self.pending.keyboard_osd = true;
                    }
                    if !self.toast_surfaces.is_empty() {
                        self.pending.toasts = true;
                    }
                }
                if audio_changed && !self.volume_surfaces.is_empty() {
                    self.pending.volume_osd = true;
                }
                if brightness_changed {
                    let now = Instant::now();
                    let outcome = self.brightness_osd.on_brightness(
                        now,
                        old_brightness,
                        self.state.brightness,
                        self.state.brightness_available,
                        self.state.locked,
                        self.state.ui.control_open,
                    );
                    self.apply_brightness_outcome(qh, outcome);
                    if self.state.locked {
                        if self.lock.ui.content_shown() {
                            let outcome = self.lock.brightness_osd.on_brightness(
                                now,
                                old_brightness,
                                self.state.brightness,
                                self.state.brightness_available,
                                false,
                                false,
                            );
                            self.apply_lock_brightness_outcome(outcome, now);
                        } else {
                            self.lock.brightness_osd.reset_hidden(now);
                        }
                    }
                }
                if keyboard_changed {
                    let now = Instant::now();
                    let outcome = self.keyboard_osd.on_keyboard_brightness(
                        now,
                        old_keyboard_brightness,
                        self.state.keyboard_brightness,
                        self.state.keyboard_brightness_available,
                        self.state.locked,
                        self.state.ui.control_open,
                    );
                    self.apply_keyboard_outcome(qh, outcome);
                    if self.state.locked {
                        if self.lock.ui.content_shown() {
                            let outcome = self.lock.keyboard_osd.on_keyboard_brightness(
                                now,
                                old_keyboard_brightness,
                                self.state.keyboard_brightness,
                                self.state.keyboard_brightness_available,
                                false,
                                false,
                            );
                            self.apply_lock_keyboard_outcome(outcome, now);
                        } else {
                            self.lock.keyboard_osd.reset_hidden(now);
                        }
                    }
                }
                if kind == "notifications" && !menu_open {
                    self.sync_toasts(qh);
                }
                if kind == "bar_ui" {
                    self.sync_clock_menu(qh);
                    self.sync_control_center(qh);
                }
                if kind == "stats" {
                    let visible = self.clock_tab_visible(1);
                    if self.clock.on_stats(&self.state, visible) {
                        self.pending.clock_stats = true;
                    }
                }
                if kind == "media" && self.clock_tab_visible(2) {
                    if media_content_changed {
                        self.pending.clock = true;
                    } else if media_position_changed {
                        self.pending.clock_progress = true;
                    }
                }
                if kind == "settings" {
                    let open = value.get("open").and_then(Value::as_bool).unwrap_or(false);
                    if open {
                        let tab = value.get("tab").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let screen = value.get("screen").and_then(Value::as_str);
                        self.open_settings_menu(qh, screen, tab);
                    } else if self.settings_surface.is_some() || self.settings_backdrop.is_some() {
                        self.close_settings_menu(false);
                    }
                    return;
                }
                if bar_changed {
                    self.pending.bar = true;
                }
                if control_changed && self.control_surface.is_some() {
                    self.pending.control = true;
                }
                if self.clock_surface.is_some() && clock_full {
                    self.pending.clock = true;
                }
                if self.settings_surface.is_some() && (settings_changed || theme_changed) {
                    self.pending.settings = true;
                }
            }
            AppEvent::Audio(audio) => {
                if self.audio != audio {
                    let prev = self.audio.clone();
                    self.audio = audio.clone();
                    let now = Instant::now();
                    let outcome = self.volume_osd.on_audio(
                        now,
                        &prev,
                        &audio,
                        self.state.locked,
                        self.state.ui.control_open,
                        self.state.control_slider_drags,
                    );
                    self.apply_volume_outcome(qh, outcome);
                    if self.state.locked {
                        if self.lock.ui.content_shown() {
                            let outcome = self.lock.volume_osd.on_audio(
                                now,
                                &prev,
                                &audio,
                                false,
                                false,
                                self.state.control_slider_drags,
                            );
                            self.apply_lock_volume_outcome(outcome, now);
                        } else {
                            self.lock.volume_osd.reset_hidden(now);
                        }
                    }
                    self.update_vis_wanted();
                    self.redraw_all();
                    self.lock_redraw_all();
                }
            }
            AppEvent::Battery(battery) => {
                if self.battery != battery {
                    self.battery = battery;
                    self.redraw_all();
                    self.lock_redraw_all();
                }
            }
            AppEvent::VisFrame(generation) => self.handle_vis_frame(generation),
            AppEvent::VisExit(generation) => self.handle_vis_exit(generation),
            AppEvent::Tray(items) => {
                self.tray_items = items;
                self.resolve_tray_views();
                let still_valid = self.menu.as_ref().map_or(false, |menu| {
                    self.tray_items.iter().any(|item| {
                        !item.passive
                            && item.key == menu.owner_key
                            && item.has_menu
                            && item.menu_path == menu.menu_path
                    })
                });
                if self.menu.is_some() && !still_valid {
                    self.close_tray_menu();
                }
                self.redraw_all();
            }
            AppEvent::SettingsInfo(info, generation) => {
                if generation == self.settings_info_gen {
                    self.settings.data.info = info;
                    if self.settings_surface.is_some() {
                        self.redraw_settings();
                    }
                }
            }
            AppEvent::SettingsAudio(audio, generation) => {
                if generation == self.settings_audio_gen {
                    self.settings.data.audio = audio;
                    if self.settings_surface.is_some() {
                        self.redraw_settings();
                    }
                }
            }
            AppEvent::SettingsPerf(perf, generation) => {
                if generation == self.settings_perf_gen {
                    self.settings.data.perf = perf;
                    if self.settings_surface.is_some() {
                        self.redraw_settings();
                    }
                }
            }
            AppEvent::ClockArt(generation, pixmap) => {
                if self.clock.apply_media_art(generation, pixmap) && self.clock_surface.is_some() {
                    self.redraw_clock();
                }
            }
            AppEvent::AuthResult(result) => {
                self.lock_on_auth_result(qh, result);
            }
            AppEvent::LockMediaLoaded(generation, result) => {
                self.lock_handle_media_loaded(generation, result);
            }
            AppEvent::LockBlurPrewarmed(generation, key, result) => {
                self.lock_handle_blur_prewarmed(generation, key, result);
            }
            AppEvent::LockVideoFrame(generation, width, height, data) => {
                self.lock_handle_video_frame(generation, width, height, data);
            }
            AppEvent::LockVideoExit(generation) => {
                self.lock_handle_video_exit(generation);
            }
            AppEvent::LockCoverLoaded(generation, path, result) => {
                self.lock_handle_cover_loaded(generation, path, result);
            }
            AppEvent::LockAvatarLoaded(generation, key, result) => {
                self.lock_handle_avatar_loaded(generation, key, result);
            }
            AppEvent::LauncherClipboard(generation, text) => {
                if !launcher::accept_clipboard_result(
                    generation,
                    self.launcher_clipboard_gen,
                    self.launcher_input_open(),
                ) {
                    return;
                }
                let Some(text) = text else {
                    return;
                };
                let now = Instant::now();
                if self.launcher.state.paste_text(&text, now) {
                    self.redraw_launcher();
                }
            }
        }
    }

    fn flush_pending_redraws(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        if pending.bar {
            for index in 0..self.surfaces.len() {
                self.redraw_surface(index);
            }
        }
        if pending.clock {
            self.redraw_clock();
        } else {
            let mut full_clock = false;
            if pending.clock_progress && !self.redraw_clock_progress_patch() {
                full_clock = true;
            }
            if pending.clock_stats && !full_clock && !self.redraw_clock_stats_patch() {
                full_clock = true;
            }
            if full_clock {
                self.redraw_clock();
            }
        }
        if pending.control {
            self.redraw_control();
        }
        if pending.settings {
            self.redraw_settings();
        }
        if pending.power {
            self.redraw_power();
        }
        if pending.launcher {
            self.redraw_launcher();
        }
        if pending.menu && self.menu.is_some() {
            self.redraw_menu_and_refresh();
        }
        if pending.lock {
            self.lock_redraw_all();
        }
        if pending.volume_osd && !self.volume_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::Volume);
        }
        if pending.brightness_osd && !self.brightness_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::Brightness);
        }
        if pending.keyboard_osd && !self.keyboard_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::KeyboardBrightness);
        }
        if pending.toasts && !self.toast_surfaces.is_empty() {
            self.redraw_toast_surfaces();
        }
    }

    fn tick(&mut self, qh: &QueueHandle<App>) -> Duration {
        let mut dirty = false;
        let clock_tick = self.update_clock();
        let tick_start = Instant::now();
        let now = tick_start;
        self.anim_frame_due = self.anim_frame_at.map_or(true, |at| {
            now.saturating_duration_since(at) >= Duration::from_millis(16)
        });
        self.flush_pending_redraws();
        let lock_delay = self.lock_tick(qh, now);
        let control_slider_delay = self.flush_control_sliders(now);
        let mut outcome = self.volume_osd.tick(now);
        if self.volume_osd.animating(now) {
            outcome.redraw = true;
        }
        self.apply_volume_outcome(qh, outcome);
        let mut brightness_outcome = self.brightness_osd.tick(now);
        if self.brightness_osd.animating(now) {
            brightness_outcome.redraw = true;
        }
        self.apply_brightness_outcome(qh, brightness_outcome);
        let mut keyboard_outcome = self.keyboard_osd.tick(now);
        if self.keyboard_osd.animating(now) {
            keyboard_outcome.redraw = true;
        }
        self.apply_keyboard_outcome(qh, keyboard_outcome);
        let toast_out = self.toasts.tick(&self.fonts, now);
        for message in toast_out.messages {
            send_daemon(message);
        }
        if toast_out.redraw {
            self.redraw_toast_surfaces();
        }
        let toast_animating = toast_out.animating;
        let toast_deadline = toast_out.next_deadline;
        let mut settings_delay: Option<Duration> = None;
        let mut settings_animating = false;
        let mut clock_animating = false;
        let mut control_animating = false;
        let mut power_animating = false;
        let mut control_scan_delay: Option<Duration> = None;
        let mut control_connect_delay: Option<Duration> = None;
        if self.settings_surface.is_some() {
            if self.settings.state.advance_tab_repeat(now) {
                match self.settings.state.tab {
                    1 => self.spawn_settings_audio(),
                    4 => self.spawn_settings_perf(),
                    6 => self.spawn_settings_info(),
                    _ => {}
                }
            }
            if let Some(until) = self.settings.state.scroll_active_until {
                if now >= until {
                    self.settings.state.release_scrollbar(now);
                }
            }
            if self.settings.state.closing {
                let done = self.settings.state.close_anim_finished(now);
                if done {
                    self.finish_close_settings_menu();
                } else {
                    self.redraw_settings_animation();
                    settings_animating = self.settings_surface.is_some();
                }
            } else {
                let active = self.settings.state.animating(now);
                let mut skipped = false;
                if active || self.settings.state.anim_active_last {
                    if !self.redraw_settings_animation() && self.settings_surface.is_some() {
                        skipped = true;
                    }
                }
                let still = self.settings.state.animating(now);
                self.settings.state.anim_active_last = still || skipped;
                if active || still || skipped {
                    settings_animating = self.settings_surface.is_some();
                }
            }
            if self.settings_surface.is_some()
                && self.settings.state.dragging.is_none()
                && now.duration_since(self.settings_last_reload) >= Duration::from_millis(400)
            {
                self.settings_last_reload = now;
                if self.settings.reload() {
                    self.redraw_settings();
                }
            }
            if self.settings_surface.is_some() && !settings_animating {
                let reload_due = (self.settings_last_reload + Duration::from_millis(400))
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(16));
                let mut delay = reload_due;
                if self.settings.state.tab_repeat_dir.is_some() {
                    delay = delay.min(Duration::from_millis(50));
                }
                if let Some(at) = self.settings.state.tab_repeat_at {
                    delay = delay.min(
                        at.saturating_duration_since(now)
                            .max(Duration::from_millis(16)),
                    );
                }
                if let Some(at) = self.settings.state.scroll_active_until {
                    delay = delay.min(
                        at.saturating_duration_since(now)
                            .max(Duration::from_millis(16)),
                    );
                }
                settings_delay = Some(delay);
            }
        }
        if self.clock_surface.is_some() {
            let closing = self.clock_surface.as_ref().map_or(false, |s| s.closing);
            if closing {
                let done = self
                    .clock_surface
                    .as_ref()
                    .map_or(true, |s| s.close_anim_finished(now));
                if done {
                    self.finish_close_clock_menu();
                } else {
                    self.redraw_clock_animation();
                    clock_animating = self.clock_surface.is_some();
                }
            } else {
                let outcome = self.clock.tick(&self.state, now);
                if outcome.close {
                    self.close_clock_menu(outcome.close_notify);
                    clock_animating = self.clock_surface.is_some();
                } else {
                    let active = self
                        .clock_surface
                        .as_ref()
                        .map_or(false, |s| s.card_animating(now))
                        || self.clock.animating(now);
                    let mut skipped = false;
                    let mut drew = false;
                    if active || self.clock.state.anim_active_last {
                        if !self.redraw_clock_animation() && self.clock_surface.is_some() {
                            skipped = true;
                        }
                        drew = true;
                    }
                    let still = self
                        .clock_surface
                        .as_ref()
                        .map_or(false, |s| s.card_animating(now))
                        || self.clock.animating(now);
                    self.clock.state.anim_active_last = still || skipped;
                    if !drew && outcome.redraw {
                        self.redraw_clock();
                    }
                    if active || still || skipped || outcome.redraw {
                        clock_animating = self.clock_surface.is_some();
                    }
                }
            }
        }
        if self.control_surface.is_some() {
            let closing = self
                .control_surface
                .as_ref()
                .map_or(false, |s| s.closing);
            if closing {
                let done = self
                    .control_surface
                    .as_ref()
                    .map_or(true, |s| s.close_anim_finished(now));
                if done {
                    self.finish_close_control_center();
                } else {
                    self.redraw_control_animation();
                    control_animating = self.control_surface.is_some();
                }
            } else {
                self.sync_control_net_scan_panel(now);
                if let Some(message) = scan_message(&self.state) {
                    if !self.control_scan_active {
                        self.control_scan_active = true;
                        send_daemon(message.clone());
                        self.control_last_scan = now;
                    } else if now.saturating_duration_since(self.control_last_scan)
                        >= Duration::from_secs(15)
                    {
                        send_daemon(message);
                        self.control_last_scan = now;
                    }
                    control_scan_delay = Some(
                        (self.control_last_scan + Duration::from_secs(15))
                            .saturating_duration_since(now)
                            .max(Duration::from_millis(1)),
                    );
                } else {
                    self.control_scan_active = false;
                }
                let spatial_active = self
                    .control_surface
                    .as_ref()
                    .map_or(false, |s| s.open_pending || s.card_animating(now));
                let content_active = self.control.animating(now);
                let connecting_due = self.control.connecting_redraw_needed(&self.state, now);
                let active = spatial_active || content_active || connecting_due;
                let mut skipped = false;
                if active
                    || self
                        .control_surface
                        .as_ref()
                        .map_or(false, |s| s.anim_active_last)
                {
                    if !self.redraw_control_animation() && self.control_surface.is_some() {
                        skipped = true;
                    }
                }
                let still_spatial = self
                    .control_surface
                    .as_ref()
                    .map_or(false, |s| s.open_pending || s.card_animating(now));
                let still_content = self.control.animating(now);
                if let Some(surface) = self.control_surface.as_mut() {
                    surface.anim_active_last = still_spatial || still_content || skipped;
                }
                if spatial_active || content_active || still_spatial || still_content || skipped {
                    control_animating = self.control_surface.is_some();
                }
                if self.control_surface.is_some() && self.control.connecting_animating(&self.state) {
                    control_connect_delay = self.control.connecting_next_step_delay(now);
                }
            }
        }
        if self.power_surface.is_some()
            || (!self.state.locked
                && (self.state.ui.power_open || self.state.ui.power_close_pending))
        {
            power_animating = self.sync_power_menu(qh, now);
        }
        let (launcher_animating, launcher_delay) = self.tick_launcher(qh, now);
        let settings_gen = crate::settings::generation();
        if settings_gen != self.last_settings_gen {
            self.last_settings_gen = settings_gen;
            let old_mode = self.vis.settings.mode;
            let old_bars = self.vis.settings.bars;
            let old_fps = self.vis.settings.fps;
            let old_width = self.vis.settings.width;
            let old_thickness = self.vis.settings.thickness;
            let old_topbar = self.vis.settings.topbar;
            if self.vis.settings.load_from_settings() {
                let mode_changed = old_mode != self.vis.settings.mode;
                let bars_changed = old_bars != self.vis.settings.bars;
                let fps_changed = old_fps != self.vis.settings.fps;
                if mode_changed || bars_changed || fps_changed {
                    self.restart_vis();
                }
                if old_width != self.vis.settings.width
                    || old_thickness != self.vis.settings.thickness
                    || old_topbar != self.vis.settings.topbar
                {
                    dirty = true;
                }
            }
        }
        if self.update_vis_wanted() {
            dirty = true;
        }
        if let Some(deadline) = self.vis.restart_deadline {
            if now >= deadline {
                self.vis.restart_deadline = None;
                if self.vis.wanted && self.vis.worker.is_none() {
                    self.spawn_vis_process();
                }
            }
        }
        if let Some(deadline) = self.vis.hide_deadline {
            if now >= deadline {
                self.vis.hide_deadline = None;
                self.vis.last_sound = None;
                self.vis.has_audio = false;
                self.vis.clear_visual();
                self.clock.reset_vis();
                if self.clock_surface.is_some() {
                    self.redraw_clock();
                }
                dirty = true;
            }
        }
        if self.vis.has_audio {
            if let Some(last_active) = self.vis.last_active {
                if now.duration_since(last_active) > Duration::from_secs(20)
                    && now.duration_since(self.last_idle_check) >= Duration::from_millis(500)
                {
                    self.vis.hide_deadline = None;
                    self.vis.has_audio = false;
                    self.vis.clear_visual();
                    self.clock.reset_vis();
                    if self.clock_surface.is_some() {
                        self.redraw_clock();
                    }
                    self.last_idle_check = now;
                    dirty = true;
                }
            }
        }
        if self.vis.wanted {
            if self.vis.worker.is_none() {
                if now.duration_since(self.last_process_check) >= Duration::from_millis(100) {
                    self.last_process_check = now;
                    let throttled = self
                        .vis
                        .last_restart
                        .map(|t| now.duration_since(t) < Duration::from_millis(1000))
                        .unwrap_or(false);
                    if !throttled && self.vis.restart_deadline.is_none() {
                        self.spawn_vis_process();
                    }
                }
            } else {
                if self
                    .vis
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.is_finished())
                {
                    self.vis.worker = None;
                    self.vis.hide_deadline = None;
                    self.vis.clear_visual();
                    self.clock.reset_vis();
                    if self.clock_surface.is_some() {
                        self.redraw_clock();
                    }
                    dirty = true;
                }
                if let Some(last_frame) = self.vis.last_frame {
                    let since_frame = now.duration_since(last_frame);
                    let since_restart = self
                        .vis
                        .last_restart
                        .map(|t| now.duration_since(t))
                        .unwrap_or(Duration::ZERO);
                    if since_frame > Duration::from_secs(5) && since_restart > Duration::from_secs(5) {
                        self.restart_vis();
                    }
                }
            }
        }
        if self.sync_tray_scale() {
            dirty = true;
        }
        if now.duration_since(self.last_tray_retry) >= Duration::from_millis(1000) {
            let expected = self.tray_items.iter().filter(|i| !i.passive).count();
            let missing = self.tray_views.len() != expected
                || self.tray_views.iter().any(|entry| entry.pixmap.is_none());
            if missing {
                self.last_tray_retry = now;
                self.resolve_tray_views();
                dirty = true;
            }
        }
        if dirty {
            self.redraw_all();
        } else if clock_tick && !self.redraw_bar_clock() {
            self.redraw_all();
        }
        let mut pending_redraw = false;
        for i in 0..self.surfaces.len() {
            if self.surfaces[i].pending {
                self.redraw_surface(i);
            }
            if self.surfaces[i].pending {
                pending_redraw = true;
            }
        }
        let subsec_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_millis())
            .unwrap_or(0);
        let until_second = Duration::from_millis(
            1000u64
                .saturating_sub(subsec_ms as u64)
                .max(16),
        );
        let mut delay = until_second;
        if let Some(deadline) = self.vis.restart_deadline {
            delay = delay.min(
                deadline
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(16)),
            );
        }
        if let Some(deadline) = self.vis.hide_deadline {
            delay = delay.min(
                deadline
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(16)),
            );
        }
        if self.vis.wanted {
            if self.vis.worker.is_none() {
                delay = delay.min(Duration::from_millis(100));
            } else {
                delay = delay.min(Duration::from_millis(500));
            }
        }
        if self.vis.has_audio {
            delay = delay.min(Duration::from_millis(500));
        }
        if let Some(settings_delay) = settings_delay {
            delay = delay.min(settings_delay);
        }
        for i in 0..self.volume_surfaces.len() {
            if self.volume_surfaces[i].pending {
                self.redraw_osd_surface(OsdKind::Volume, i);
            }
        }
        for i in 0..self.brightness_surfaces.len() {
            if self.brightness_surfaces[i].pending {
                self.redraw_osd_surface(OsdKind::Brightness, i);
            }
        }
        for i in 0..self.keyboard_surfaces.len() {
            if self.keyboard_surfaces[i].pending {
                self.redraw_osd_surface(OsdKind::KeyboardBrightness, i);
            }
        }
        for i in 0..self.toast_surfaces.len() {
            if self.toast_surfaces[i].pending {
                self.redraw_toast_surface(i);
            }
        }
        let toast_active =
            toast_animating || self.toast_surfaces.iter().any(|s| s.pending);
        if let Some(deadline) = toast_deadline {
            delay = delay.min(
                deadline
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(1)),
            );
        }
        let volume_active = self.volume_osd.animating(now)
            || self.volume_surfaces.iter().any(|s| s.pending);
        let volume_deadline = if !self.volume_surfaces.is_empty()
            || self.volume_osd.visible(now)
            || self.volume_osd.enter_pending()
        {
            self.volume_osd.next_deadline(now)
        } else {
            None
        };
        if let Some(deadline) = volume_deadline {
            delay = delay.min(deadline.max(Duration::from_millis(1)));
        }
        let brightness_active = self.brightness_osd.animating(now)
            || self.brightness_surfaces.iter().any(|s| s.pending);
        let brightness_deadline = if !self.brightness_surfaces.is_empty()
            || self.brightness_osd.visible(now)
            || self.brightness_osd.enter_pending()
        {
            self.brightness_osd.next_deadline(now)
        } else {
            None
        };
        if let Some(deadline) = brightness_deadline {
            delay = delay.min(deadline.max(Duration::from_millis(1)));
        }
        let keyboard_active = self.keyboard_osd.animating(now)
            || self.keyboard_surfaces.iter().any(|s| s.pending);
        let keyboard_deadline = if !self.keyboard_surfaces.is_empty()
            || self.keyboard_osd.visible(now)
            || self.keyboard_osd.enter_pending()
        {
            self.keyboard_osd.next_deadline(now)
        } else {
            None
        };
        if let Some(deadline) = keyboard_deadline {
            delay = delay.min(deadline.max(Duration::from_millis(1)));
        }
        let anim_frame_at = self.anim_frame_at;
        let frame_delay = || {
            let now = Instant::now();
            match anim_frame_at {
                Some(at) if now < at + Duration::from_millis(16) => {
                    (at + Duration::from_millis(16))
                        .saturating_duration_since(now)
                        .max(Duration::from_millis(1))
                }
                _ => Duration::from_millis(16)
                    .saturating_sub(tick_start.elapsed())
                    .max(Duration::from_millis(1)),
            }
        };
        if settings_animating {
            delay = delay.min(frame_delay());
        }
        if clock_animating {
            delay = delay.min(frame_delay());
        }
        if control_animating {
            delay = delay.min(frame_delay());
        }
        if power_animating {
            delay = delay.min(frame_delay());
        }
        if let Some(launcher_delay) = launcher_delay {
            delay = delay.min(launcher_delay);
        }
        if launcher_animating {
            delay = delay.min(frame_delay());
        }
        if let Some(scan_delay) = control_scan_delay {
            delay = delay.min(scan_delay);
        }
        if let Some(connect_delay) = control_connect_delay {
            delay = delay.min(connect_delay.max(Duration::from_millis(1)));
        }
        if let Some(slider_delay) = control_slider_delay {
            delay = delay.min(slider_delay);
        }
        if let Some(lock_delay) = lock_delay {
            delay = delay.min(lock_delay);
        }
        if volume_active || brightness_active || keyboard_active {
            delay = delay.min(frame_delay());
        }
        if toast_active {
            delay = delay.min(frame_delay());
        }
        if pending_redraw {
            delay = delay.min(frame_delay());
        }
        delay.max(Duration::from_millis(1))
    }

    fn redraw_all(&mut self) {
        for i in 0..self.surfaces.len() {
            self.redraw_surface(i);
        }
    }

    fn redraw_bar_clock(&mut self) -> bool {
        if !self.state.ui.bar_shown {
            return true;
        }
        for index in 0..self.surfaces.len() {
            let (width, height, scale, px_w, px_h, old_rect) = {
                let surface = &self.surfaces[index];
                if !surface.configured {
                    return false;
                }
                if surface.pending {
                    return false;
                }
                let width = surface.width.max(1) as f32;
                let height = surface.height.max(1) as f32;
                let scale = surface.scale.render_scale();
                let px_w = (width * scale).round().max(1.0) as u32;
                let px_h = (height * scale).round().max(1.0) as u32;
                let Some(old_rect) = surface.layout.clock_rect else {
                    return false;
                };
                if surface.scratch.is_none() {
                    return false;
                }
                (width, height, scale, px_w, px_h, old_rect)
            };
            let new_rect =
                bar_clock_patch_rect(&self.fonts, &self.state, &self.clock_text, width, height, scale);
            let x0_logical = old_rect.0.min(new_rect.0);
            let x1_logical = (old_rect.0 + old_rect.2).max(new_rect.0 + new_rect.2);
            let x0 = (x0_logical * scale).floor().max(0.0) as u32;
            let x1 = ((x1_logical * scale).ceil().max(0.0) as u32).min(px_w);
            if x1 <= x0 {
                return false;
            }
            let patch_w = x1 - x0;
            let hover = self.surfaces[index].hover.clone();
            let reuse = self.surfaces[index].clock_patch.take();
            let data = BarData {
                state: &self.state,
                audio: &self.audio,
                battery: &self.battery,
                vis: &self.vis.settings,
                vis_visible: self.vis.topbar_visible(
                    self.state.locked,
                    self.state.ui.clock_open && self.state.ui.clock_tab == 2,
                ),
                vis_levels: &self.vis.levels,
                vis_wave: &self.vis.wave_history,
                tray: &self.tray_views,
                clock_text: &self.clock_text,
            };
            let (patch, hit, rect) = draw_bar_clock_patch(
                &data,
                &self.fonts,
                &mut self.icons,
                width,
                height,
                scale,
                hover.as_ref(),
                x0,
                patch_w,
                reuse,
            );
            let surface = &mut self.surfaces[index];
            let index_buf = match surface.buffers.acquire(&mut surface.pool, px_w, px_h) {
                Some(index_buf) => index_buf,
                None => {
                    surface.clock_patch = Some(patch);
                    surface.pending = true;
                    return false;
                }
            };
            let patch_stride = patch_w as usize * 4;
            let full_stride = px_w as usize * 4;
            {
                let Some(scratch) = surface.scratch.as_mut() else {
                    surface.clock_patch = Some(patch);
                    return false;
                };
                if scratch.width() != px_w || scratch.height() != px_h {
                    surface.clock_patch = Some(patch);
                    return false;
                }
                let src = patch.data();
                let dst = scratch.data_mut();
                for row in 0..px_h as usize {
                    let so = row * patch_stride;
                    let doff = row * full_stride + x0 as usize * 4;
                    dst[doff..doff + patch_stride].copy_from_slice(&src[so..so + patch_stride]);
                }
            }
            let need_full = !surface.synced[index_buf];
            let wrote = {
                let Some(scratch) = surface.scratch.as_ref() else {
                    surface.clock_patch = Some(patch);
                    return false;
                };
                let BarSurface { buffers, pool, .. } = surface;
                match buffers.canvas(index_buf, pool) {
                    Some(canvas) => {
                        if need_full {
                            swizzle_rgba_to_bgra(canvas, scratch.data());
                        } else {
                            let src = scratch.data();
                            for row in 0..px_h as usize {
                                let off = row * full_stride + x0 as usize * 4;
                                let row_slice = &mut canvas[off..off + patch_stride];
                                swizzle_rgba_to_bgra(row_slice, &src[off..off + patch_stride]);
                            }
                        }
                        true
                    }
                    None => false,
                }
            };
            surface.clock_patch = Some(patch);
            if !wrote {
                surface.pending = true;
                return false;
            }
            surface.synced[index_buf] = true;
            surface.synced[1 - index_buf] = false;
            surface.layout.clock_rect = Some(rect);
            if let Some(existing) = surface
                .layout
                .hits
                .iter_mut()
                .find(|hit| matches!(hit.kind, HitKind::Clock))
            {
                *existing = hit;
            } else {
                surface.layout.hits.push(hit);
            }
            let wl = surface.layer.wl_surface();
            if need_full {
                wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
            } else {
                wl.damage_buffer(x0 as i32, 0, patch_w as i32, px_h as i32);
            }
            if !surface.buffers.attach(index_buf, &wl) {
                surface.pending = true;
                return false;
            }
            surface.layer.commit();
            surface.pending = false;
        }
        true
    }

    fn redraw_vis_surfaces(&mut self) {
        let media_menu_open = self.state.ui.clock_open && self.state.ui.clock_tab == 2;
        let vis_visible = self.vis.topbar_visible(self.state.locked, media_menu_open);
        if !self.state.ui.bar_shown || !vis_visible {
            return;
        }
        for i in 0..self.surfaces.len() {
            let can_fast = {
                let surface = &self.surfaces[i];
                surface.configured
                    && !surface.pending
                    && surface.layout.vis_rect.is_some()
                    && surface.scratch.is_some()
            };
            if can_fast {
                self.redraw_surface_visualizer(i);
            } else {
                self.redraw_surface(i);
            }
        }
    }

    fn redraw_surface_visualizer(&mut self, index: usize) {
        let (height, scale, px_w, px_h, rect) = {
            let surface = &self.surfaces[index];
            let width = surface.width.max(1) as f32;
            let height = surface.height.max(1) as f32;
            let scale = surface.scale.render_scale();
            let px_w = (width * scale).round().max(1.0) as u32;
            let px_h = (height * scale).round().max(1.0) as u32;
            let Some(rect) = surface.layout.vis_rect else {
                return;
            };
            (height, scale, px_w, px_h, rect)
        };
        let x0 = ((rect.0 * scale).floor().max(0.0) as u32).min(px_w);
        let x1 = (((rect.0 + rect.2) * scale).ceil().max(0.0) as u32).min(px_w);
        if x1 <= x0 {
            return;
        }
        let region_w = x1 - x0;
        let Some(scratch) = self.surfaces[index].scratch.take() else {
            self.redraw_surface(index);
            return;
        };
        if scratch.width() != px_w || scratch.height() != px_h {
            self.surfaces[index].scratch = Some(scratch);
            self.redraw_surface(index);
            return;
        }
        let data = BarData {
            state: &self.state,
            audio: &self.audio,
            battery: &self.battery,
            vis: &self.vis.settings,
            vis_visible: true,
            vis_levels: &self.vis.levels,
            vis_wave: &self.vis.wave_history,
            tray: &self.tray_views,
            clock_text: &self.clock_text,
        };
        let scratch = draw_visualizer_region(
            &data,
            &self.fonts,
            &mut self.icons,
            scratch,
            rect.0,
            rect.2,
            height,
            scale,
            x0,
            region_w,
            &mut self.vis_points,
        );
        let surface = &mut self.surfaces[index];
        surface.scratch = Some(scratch);
        let Some(index_buf) = surface.buffers.acquire(&mut surface.pool, px_w, px_h) else {
            surface.pending = true;
            return;
        };
        let need_full = !surface.synced[index_buf];
        let wrote = {
            let Some(scratch) = surface.scratch.as_ref() else {
                return;
            };
            let BarSurface { buffers, pool, .. } = surface;
            match buffers.canvas(index_buf, pool) {
                Some(canvas) => {
                    if need_full {
                        swizzle_rgba_to_bgra(canvas, scratch.data());
                    } else {
                        let stride = px_w as usize * 4;
                        let start_x = x0 as usize * 4;
                        let row_bytes = region_w as usize * 4;
                        let src = scratch.data();
                        for row in 0..px_h as usize {
                            let off = row * stride + start_x;
                            swizzle_rgba_to_bgra(
                                &mut canvas[off..off + row_bytes],
                                &src[off..off + row_bytes],
                            );
                        }
                    }
                    true
                }
                None => false,
            }
        };
        if !wrote {
            surface.pending = true;
            return;
        }
        surface.synced[index_buf] = true;
        surface.synced[1 - index_buf] = false;
        let wl = surface.layer.wl_surface();
        if need_full {
            wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        } else {
            wl.damage_buffer(x0 as i32, 0, region_w as i32, px_h as i32);
        }
        if !surface.buffers.attach(index_buf, &wl) {
            surface.pending = true;
            return;
        }
        surface.layer.commit();
        surface.pending = false;
    }
    fn update_surface_blur(&mut self, index: usize, visible: bool) {
        let supported = self
            .background_effect
            .capabilities()
            .map(|caps| caps.contains(BackgroundEffectCapability::Blur))
            .unwrap_or(false);
        let want = visible && self.state.theme.transparent && supported;
        let Some(surface) = self.surfaces.get(index) else {
            return;
        };
        if surface.blur_applied == want {
            return;
        }
        let Some(background) = surface.background.clone() else {
            return;
        };
        let width = surface.width.max(1) as i32;
        let height = surface.height.max(1) as i32;
        if want {
            if let Ok(region) = Region::new(&self.compositor_state) {
                region.add(0, 0, width, height);
                background.set_blur_region(Some(region.wl_region()));
            }
        } else {
            background.set_blur_region(None);
        }
        if let Some(surface) = self.surfaces.get_mut(index) {
            surface.blur_applied = want;
        }
    }

    fn redraw_surface(&mut self, index: usize) {
        if index >= self.surfaces.len() || !self.surfaces[index].configured {
            return;
        }
        let media_menu_open = self.state.ui.clock_open && self.state.ui.clock_tab == 2;
        let vis_visible = self
            .vis
            .topbar_visible(self.state.locked, media_menu_open);
        let visible = self.state.ui.bar_shown;
        self.update_surface_blur(index, visible);
        let (width, height, scale, px_w, px_h) = {
            let surface = &self.surfaces[index];
            let width = surface.width.max(1) as f32;
            let height = surface.height.max(1) as f32;
            let scale = surface.scale.render_scale();
            let px_w = (width * scale).round().max(1.0) as u32;
            let px_h = (height * scale).round().max(1.0) as u32;
            (width, height, scale, px_w, px_h)
        };
        let index_buf = {
            let surface = &mut self.surfaces[index];
            let chosen = surface.buffers.acquire(&mut surface.pool, px_w, px_h);
            match chosen {
                Some(chosen) => chosen,
                None => {
                    surface.pending = true;
                    return;
                }
            }
        };
        let surface = &mut self.surfaces[index];
        if surface.name.is_none() {
            if let Some(info) = self.output_state.info(&surface.output) {
                surface.name = info.name.clone();
            }
        }
        let hover = surface.hover.clone();
        let data = BarData {
            state: &self.state,
            audio: &self.audio,
            battery: &self.battery,
            vis: &self.vis.settings,
            vis_visible,
            vis_levels: &self.vis.levels,
            vis_wave: &self.vis.wave_history,
            tray: &self.tray_views,
            clock_text: &self.clock_text,
        };
        let scratch = surface.scratch.take();
        let (pixmap, layout) = if visible {
            draw_bar(
                &data,
                &self.fonts,
                &mut self.icons,
                width,
                height,
                scale,
                hover.as_ref(),
                &mut self.vis_points,
                None,
                scratch,
            )
        } else {
            let mut pixmap = match scratch {
                Some(pixmap) if pixmap.width() == px_w && pixmap.height() == px_h => pixmap,
                _ => Pixmap::new(px_w, px_h).unwrap_or_else(|| Pixmap::new(1, 1).unwrap()),
            };
            pixmap.fill(tiny_skia::Color::TRANSPARENT);
            (pixmap, Layout::default())
        };
        let wrote = {
            let src = pixmap.data();
            let BarSurface { buffers, pool, .. } = surface;
            match buffers.canvas(index_buf, pool) {
                Some(canvas) => {
                    swizzle_rgba_to_bgra(canvas, src);
                    true
                }
                None => false,
            }
        };
        surface.scratch = Some(pixmap);
        if !wrote {
            surface.pending = true;
            return;
        }
        surface.synced[index_buf] = true;
        surface.synced[1 - index_buf] = false;
        let wl = surface.layer.wl_surface();
        let scale_key = (
            surface.width.max(1),
            surface.height.max(1),
            surface.scale.scale_factor.max(1),
            surface.scale.viewport.is_some(),
        );
        if surface.applied_scale != Some(scale_key) {
            if let Some(viewport) = &surface.scale.viewport {
                viewport.set_destination(scale_key.0 as i32, scale_key.1 as i32);
                wl.set_buffer_scale(1);
            } else {
                wl.set_buffer_scale(scale_key.2);
            }
            surface.applied_scale = Some(scale_key);
        }
        let zone = if visible && !self.state.ui.overview {
            31
        } else {
            0
        };
        if surface.applied_zone != Some(zone) {
            surface.layer.set_exclusive_zone(zone);
            surface.applied_zone = Some(zone);
        }
        let input_key = (visible, surface.width.max(1), surface.height.max(1));
        if surface.applied_input != Some(input_key) {
            if let Ok(region) = Region::new(&self.compositor_state) {
                if visible {
                    region.add(0, 0, width as i32, height as i32);
                }
                wl.set_input_region(Some(region.wl_region()));
            }
            surface.applied_input = Some(input_key);
        }
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !surface.buffers.attach(index_buf, &wl) {
            surface.pending = true;
            return;
        }
        surface.layer.commit();
        surface.pending = false;
        surface.layout = layout;
        if !visible {
            surface.hover = None;
        }
    }

    fn redraw_surface_hover(&mut self, index: usize, old: Option<&HitKind>) {
        let fallback = match self.surfaces.get(index) {
            Some(surface) => {
                !surface.configured
                    || !self.state.ui.bar_shown
                    || surface.pending
                    || surface.scratch.is_none()
            }
            None => true,
        };
        if fallback {
            self.redraw_surface(index);
            return;
        }
        let (width, height, scale, px_w, px_h, patch) = {
            let surface = &self.surfaces[index];
            let width = surface.width.max(1) as f32;
            let height = surface.height.max(1) as f32;
            let scale = surface.scale.render_scale();
            let px_w = (width * scale).round().max(1.0) as u32;
            let px_h = (height * scale).round().max(1.0) as u32;
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            for kind in old.into_iter().chain(surface.hover.as_ref()) {
                for hit in surface.layout.hits.iter().filter(|hit| &hit.kind == kind) {
                    min_x = min_x.min(hit.x);
                    max_x = max_x.max(hit.x + hit.w);
                }
            }
            let patch = if min_x.is_finite() && max_x > min_x {
                let pad = 2.0;
                let x0 = ((min_x - pad) * scale).floor().max(0.0) as u32;
                let x1 = (((max_x + pad) * scale).ceil().max(0.0) as u32).min(px_w);
                Some((x0, x1))
            } else {
                None
            };
            (width, height, scale, px_w, px_h, patch)
        };
        let Some((px0, px1)) = patch else {
            self.redraw_surface(index);
            return;
        };
        if px1 <= px0 {
            return;
        }
        let hover = self.surfaces[index].hover.clone();
        let Some(scratch) = self.surfaces[index].scratch.take() else {
            return;
        };
        let data = BarData {
            state: &self.state,
            audio: &self.audio,
            battery: &self.battery,
            vis: &self.vis.settings,
            vis_visible: self.vis.topbar_visible(
                self.state.locked,
                self.state.ui.clock_open && self.state.ui.clock_tab == 2,
            ),
            vis_levels: &self.vis.levels,
            vis_wave: &self.vis.wave_history,
            tray: &self.tray_views,
            clock_text: &self.clock_text,
        };
        let (pixmap, _) = draw_bar(
            &data,
            &self.fonts,
            &mut self.icons,
            width,
            height,
            scale,
            hover.as_ref(),
            &mut self.vis_points,
            Some((px0, px1)),
            Some(scratch),
        );
        let surface = &mut self.surfaces[index];
        surface.scratch = Some(pixmap);
        let Some(index_buf) = surface.buffers.acquire(&mut surface.pool, px_w, px_h) else {
            surface.pending = true;
            return;
        };
        let need_full = !surface.synced[index_buf];
        let wrote = {
            let Some(scratch) = surface.scratch.as_ref() else {
                return;
            };
            let BarSurface { buffers, pool, .. } = surface;
            match buffers.canvas(index_buf, pool) {
                Some(canvas) => {
                    let stride = px_w as usize * 4;
                    if need_full {
                        swizzle_rgba_to_bgra(canvas, scratch.data());
                    } else {
                        let start = px0 as usize * 4;
                        let bytes = (px1 - px0) as usize * 4;
                        let src = scratch.data();
                        for row in 0..px_h as usize {
                            let off = row * stride + start;
                            swizzle_rgba_to_bgra(
                                &mut canvas[off..off + bytes],
                                &src[off..off + bytes],
                            );
                        }
                    }
                    true
                }
                None => false,
            }
        };
        if !wrote {
            surface.pending = true;
            return;
        }
        surface.synced[index_buf] = true;
        surface.synced[1 - index_buf] = false;
        let wl = surface.layer.wl_surface();
        if need_full {
            wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        } else {
            wl.damage_buffer(px0 as i32, 0, (px1 - px0) as i32, px_h as i32);
        }
        if !surface.buffers.attach(index_buf, &wl) {
            surface.pending = true;
            return;
        }
        surface.layer.commit();
        surface.pending = false;
    }

    fn invoke_menu(&self, section: &str, index: usize, tab: i64) {
        let screen = self
            .surfaces
            .get(index)
            .and_then(|s| s.name.clone())
            .unwrap_or_default();
        let tab_text = tab.to_string();
        let mut command = Command::new("sharkshell");
        command
            .arg("ipc")
            .arg("call")
            .arg("bar")
            .arg("menu")
            .arg(section)
            .arg(&screen)
            .arg(&tab_text);
        if !spawn_reap(command) {
            let mut command = Command::new("sharkshellctl");
            command
                .arg("bar")
                .arg("menu")
                .arg(section)
                .arg(&screen)
                .arg(&tab_text);
            spawn_reap(command);
        }
    }

    fn adjust_volume(&mut self, qh: &QueueHandle<App>, up: bool) {
        let base = if self.audio.vol < 0 { 50 } else { self.audio.vol };
        let next = (base + if up { 5 } else { -5 }).clamp(0, 100);
        let prev = self.audio.clone();
        self.audio.vol = next;
        let now = Instant::now();
        let outcome = self.volume_osd.on_audio(
            now,
            &prev,
            &self.audio,
            self.state.locked,
            self.state.ui.control_open,
            self.state.control_slider_drags,
        );
        self.apply_volume_outcome(qh, outcome);
        self.redraw_all();
        crate::audio_watch::set_sink_volume(next);
    }

    fn handle_click(
        &mut self,
        qh: &QueueHandle<App>,
        index: usize,
        kind: HitKind,
        button: u32,
        x: f32,
        y: f32,
    ) {
        match kind {
            HitKind::Workspace(idx) => {
                if self.state.niri_available && (button == 272 || button == 273) {
                    let mut command = Command::new("niri");
                    command
                        .args(["msg", "action", "focus-workspace", &idx.to_string()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    spawn_reap(command);
                }
            }
            HitKind::Clock => {
                if button == 272 {
                    self.invoke_menu("clock", index, 0);
                }
            }
            HitKind::Visualizer => {
                if button == 272 {
                    self.invoke_menu("settings", index, 3);
                }
            }
            HitKind::Language => {
                if button == 272 {
                    let mut command = Command::new("niri");
                    command
                        .args(["msg", "action", "switch-layout", "next"])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    spawn_reap(command);
                }
            }
            HitKind::Quick => {
                if button == 272 {
                    self.invoke_menu("control", index, 0);
                }
            }
            HitKind::Tray(key) => {
                let Some(item) = self.tray_items.iter().find(|i| i.key == key).cloned() else {
                    return;
                };
                let px = x.round() as i32;
                let py = y.round() as i32;
                let anchor_x = self
                    .surfaces
                    .get(index)
                    .and_then(|s| {
                        s.layout
                            .hits
                            .iter()
                            .rev()
                            .find(|h| h.kind == HitKind::Tray(key.clone()))
                            .map(|h| h.x + h.w / 2.0)
                    })
                    .unwrap_or(x);
                if button == 273 {
                    if item.has_menu {
                        self.toggle_tray_menu(qh, index, &item, anchor_x);
                    }
                } else if button == 274 {
                    if self
                        .menu
                        .as_ref()
                        .map(|m| m.owner_key == item.key)
                        .unwrap_or(false)
                    {
                        self.close_tray_menu();
                    }
                    tray::secondary_activate(item.bus, item.path, px, py);
                } else if button == 272 {
                    if item.item_is_menu {
                        if item.has_menu {
                            self.toggle_tray_menu(qh, index, &item, anchor_x);
                        }
                    } else {
                        if self
                            .menu
                            .as_ref()
                            .map(|m| m.owner_key == item.key)
                            .unwrap_or(false)
                        {
                            self.close_tray_menu();
                        }
                        tray::activate(item.bus, item.path, px, py);
                    }
                }
            }
        }
    }

    fn handle_backdrop_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                self.set_cursor_icon(conn, CursorIcon::Default, force);
            }
            PointerEventKind::Press { button, .. } => {
                if button == 272 {
                    self.close_tray_menu();
                }
            }
            _ => {}
        }
    }

    fn handle_settings_backdrop_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                self.set_cursor_icon(conn, CursorIcon::Default, force);
            }
            PointerEventKind::Press { button, .. } => {
                if button == 272 {
                    self.close_settings_menu(true);
                }
            }
            _ => {}
        }
    }

    fn handle_clock_backdrop_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                self.set_cursor_icon(conn, CursorIcon::Default, force);
            }
            PointerEventKind::Press { button, .. } => {
                if button == 272 {
                    self.close_clock_menu(true);
                }
            }
            _ => {}
        }
    }

    fn handle_power_backdrop_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                self.set_cursor_icon(conn, CursorIcon::Default, force);
            }
            PointerEventKind::Press { button, .. } => {
                if button == 272 {
                    send_daemon(serde_json::json!({"op": "ui.power.requestClose"}));
                }
            }
            _ => {}
        }
    }

    fn handle_launcher_backdrop_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                self.set_cursor_icon(conn, CursorIcon::Default, force);
            }
            PointerEventKind::Press { button, .. } => {
                if button == 272 {
                    send_daemon(serde_json::json!({"op": "ui.launcher.close"}));
                }
            }
            _ => {}
        }
    }

    fn handle_osd_pointer(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<App>,
        event: &PointerEvent,
        kind: OsdKind,
    ) {
        let Some(index) = self
            .osd_surfaces(kind)
            .iter()
            .position(|s| s.layer.wl_surface() == &event.surface)
        else {
            return;
        };
        let (width, height) = {
            let surface = &self.osd_surfaces(kind)[index];
            (surface.width.max(1) as f32, surface.height.max(1) as f32)
        };
        let now = Instant::now();
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        let (card_x, card_y, card_w, card_h) = match kind {
            OsdKind::Volume => self.volume_osd.card_rect(width, height, now),
            OsdKind::Brightness => self.brightness_osd.card_rect(width, height, now),
            OsdKind::KeyboardBrightness => self.keyboard_osd.card_rect(width, height, now),
        };
        let lx = x - card_x;
        let ly = y - card_y;
        let inside = lx >= 0.0 && lx < card_w && ly >= 0.0 && ly < card_h;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                let hover = if inside {
                    match kind {
                        OsdKind::Volume => self.volume_osd.hit_at(lx, ly),
                        OsdKind::Brightness => self.brightness_osd.hit_at(lx, ly),
                        OsdKind::KeyboardBrightness => self.keyboard_osd.hit_at(lx, ly),
                    }
                } else {
                    None
                };
                let surface = match kind {
                    OsdKind::Volume => self.volume_surfaces.get_mut(index),
                    OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
                    OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
                };
                if let Some(surface) = surface {
                    surface.pointer = (x, y);
                    surface.hover = hover;
                }
                let dragging = match kind {
                    OsdKind::Volume => self.volume_osd.is_dragging(),
                    OsdKind::Brightness => self.brightness_osd.is_dragging(),
                    OsdKind::KeyboardBrightness => self.keyboard_osd.is_dragging(),
                };
                if dragging {
                    let outcome = match kind {
                        OsdKind::Volume => self.volume_osd.pointer_motion(lx, &self.audio, now),
                        OsdKind::Brightness => {
                            self.brightness_osd
                                .pointer_motion(lx, self.state.brightness, now)
                        }
                        OsdKind::KeyboardBrightness => self
                            .keyboard_osd
                            .pointer_motion(lx, self.state.keyboard_brightness, now),
                    };
                    self.apply_osd_outcome(qh, kind, outcome);
                }
                let hovered = self
                    .osd_surfaces(kind)
                    .get(index)
                    .and_then(|s| s.hover)
                    .is_some();
                let cursor = if hovered || dragging {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, force);
            }
            PointerEventKind::Leave { .. } => {
                let outcome = match kind {
                    OsdKind::Volume => self.volume_osd.pointer_cancel(),
                    OsdKind::Brightness => self.brightness_osd.pointer_cancel(),
                    OsdKind::KeyboardBrightness => self.keyboard_osd.pointer_cancel(),
                };
                self.apply_osd_outcome(qh, kind, outcome);
                let surface = match kind {
                    OsdKind::Volume => self.volume_surfaces.get_mut(index),
                    OsdKind::Brightness => self.brightness_surfaces.get_mut(index),
                    OsdKind::KeyboardBrightness => self.keyboard_surfaces.get_mut(index),
                };
                if let Some(surface) = surface {
                    surface.hover = None;
                    surface.pointer = (-1.0, -1.0);
                }
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Press { button, .. } => {
                if button == 272 && inside {
                    let outcome = match kind {
                        OsdKind::Volume => {
                            self.volume_osd.pointer_press(lx, ly, &self.audio, now)
                        }
                        OsdKind::Brightness => {
                            self.brightness_osd
                                .pointer_press(lx, ly, self.state.brightness, now)
                        }
                        OsdKind::KeyboardBrightness => self
                            .keyboard_osd
                            .pointer_press(lx, ly, self.state.keyboard_brightness, now),
                    };
                    self.apply_osd_outcome(qh, kind, outcome);
                }
            }
            PointerEventKind::Release { button, .. } => {
                if button == 272 {
                    let outcome = match kind {
                        OsdKind::Volume => {
                            self.volume_osd.pointer_release(lx, ly, &self.audio, now)
                        }
                        OsdKind::Brightness => {
                            self.brightness_osd
                                .pointer_release(lx, ly, self.state.brightness, now)
                        }
                        OsdKind::KeyboardBrightness => self
                            .keyboard_osd
                            .pointer_release(lx, ly, self.state.keyboard_brightness, now),
                    };
                    self.apply_osd_outcome(qh, kind, outcome);
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                if vertical.is_none() {
                    return;
                }
                let v = if vertical.value120 != 0 {
                    vertical.value120
                } else if vertical.discrete != 0 {
                    vertical.discrete
                } else if vertical.absolute > 0.0 {
                    1
                } else if vertical.absolute < 0.0 {
                    -1
                } else {
                    0
                };
                if v == 0 {
                    return;
                }
                let up = v < 0;
                let hit = match kind {
                    OsdKind::Volume => self.volume_osd.hit_at(lx, ly),
                    OsdKind::Brightness => self.brightness_osd.hit_at(lx, ly),
                    OsdKind::KeyboardBrightness => self.keyboard_osd.hit_at(lx, ly),
                };
                if inside && hit == Some(OsdHit::Slider) {
                    let outcome = match kind {
                        OsdKind::Volume => self.volume_osd.wheel(up, &self.audio, now),
                        OsdKind::Brightness => {
                            self.brightness_osd.wheel(up, self.state.brightness, now)
                        }
                        OsdKind::KeyboardBrightness => {
                            self.keyboard_osd.wheel(up, self.state.keyboard_brightness, now)
                        }
                    };
                    self.apply_osd_outcome(qh, kind, outcome);
                }
            }
        }
    }

    fn handle_clock_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        let (card_y, layout, closing) = match self.clock_surface.as_ref() {
            Some(surface) => (
                surface.card_y,
                surface.layout.clone(),
                surface.closing,
            ),
            None => return,
        };
        let inside = x >= 0.0 && x < CARD_WIDTH && y >= card_y && y < card_y + CARD_HEIGHT;
        let cx = x;
        let cy = y - card_y;
        let now = Instant::now();
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                if closing {
                    return;
                }
                let outcome = self.clock.handle_pointer_move(
                    &self.state,
                    cx,
                    cy,
                    inside,
                    &layout,
                    now,
                );
                if let Some(surface) = self.clock_surface.as_mut() {
                    surface.pointer = (x, y);
                    surface.hover = self.clock.state.hover.clone();
                }
                self.apply_clock_outcome(outcome);
                let active =
                    self.clock.state.hover.is_some() || self.clock.state.scrubbing;
                let cursor = if active {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, force);
            }
            PointerEventKind::Leave { .. } => {
                if closing {
                    return;
                }
                let outcome = self.clock.handle_pointer_leave(now);
                if let Some(surface) = self.clock_surface.as_mut() {
                    surface.hover = None;
                    surface.pointer = (-1.0, -1.0);
                }
                self.apply_clock_outcome(outcome);
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Press { button, .. } => {
                if closing {
                    return;
                }
                if let Some(surface) = self.clock_surface.as_mut() {
                    surface.pointer = (x, y);
                }
                let outcome = self.clock.handle_pointer_press(
                    &self.state,
                    cx,
                    cy,
                    inside,
                    button,
                    &layout,
                    now,
                );
                self.apply_clock_outcome(outcome);
                if self.clock.state.scrubbing {
                    self.set_cursor_icon(conn, CursorIcon::Pointer, false);
                }
            }
            PointerEventKind::Release { .. } => {
                if closing {
                    return;
                }
                let outcome = self.clock.handle_pointer_release(
                    &mut self.state,
                    cx,
                    cy,
                    inside,
                    &layout,
                    now,
                );
                self.apply_clock_outcome(outcome);
                let cursor = if self.clock.state.hover.is_some()
                    || self.clock.state.scrubbing
                {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, false);
            }
            PointerEventKind::Axis { vertical, .. } => {
                if vertical.is_none() || !inside || closing {
                    return;
                }
                let notches = if vertical.value120 != 0 {
                    vertical.value120 as f32 / 120.0
                } else if vertical.discrete != 0 {
                    vertical.discrete as f32
                } else if vertical.absolute != 0.0 {
                    vertical.absolute as f32 / 10.0
                } else {
                    0.0
                };
                if notches == 0.0 {
                    return;
                }
                let outcome = self
                    .clock
                    .handle_wheel(cx, cy, notches, &layout, now);
                self.apply_clock_outcome(outcome);
            }
        }
    }

    fn handle_clock_key(&mut self, event: &KeyEvent) {
        let closing = self
            .clock_surface
            .as_ref()
            .map_or(false, |s| s.closing);
        if closing {
            return;
        }
        let now = Instant::now();
        let outcome = self.clock.handle_key(
            event.keysym,
            event.utf8.as_deref(),
            self.modifiers,
            now,
        );
        self.apply_clock_outcome(outcome);
    }

    fn settings_hit_key(hit: &SettingsHit) -> Option<String> {
        match hit {
            SettingsHit::Tab(index) => Some(format!("tab:{}", index)),
            SettingsHit::Close => Some("close".into()),
            SettingsHit::Reset(id) => Some(format!("reset:{:?}", id)),
            SettingsHit::Row(action) => Some(format!("row:{:?}", action)),
            SettingsHit::Option(action) => Some(format!("option:{:?}", action)),
            SettingsHit::Slider(_) | SettingsHit::Search => None,
        }
    }

    fn handle_settings_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        let (card_y, layout) = match self.settings_surface.as_ref() {
            Some(surface) => (surface.card_y, surface.layout.clone()),
            None => return,
        };
        let inside = x >= 0.0
            && x < CARD_WIDTH
            && y >= card_y
            && y < card_y + CARD_HEIGHT;
        let cx = x;
        let cy = y - card_y;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                if self.settings.state.closing {
                    return;
                }
                let hit = if inside { layout.hit_at(cx, cy) } else { None };
                let mode_changed = self.settings.state.keyboard_hover;
                self.settings.state.keyboard_hover = false;
                let changed = mode_changed || self.settings.state.hover != hit;
                self.settings.state.hover = hit.clone();
                if let Some(surface) = self.settings_surface.as_mut() {
                    surface.pointer = (x, y);
                    surface.hover = hit.clone();
                }
                if self.settings.state.dragging.is_some() {
                    let outcome = self.settings.drag_to(cx, &layout);
                    self.apply_settings_outcome(outcome);
                } else if changed {
                    self.redraw_settings();
                }
                let cursor = if self.settings.state.dragging.is_some() || hit.is_some() {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                };
                self.set_cursor_icon(conn, cursor, force);
            }
            PointerEventKind::Leave { .. } => {
                let had_hover = self.settings.state.hover.is_some()
                    || self.settings.state.pressed.is_some()
                    || self.settings.state.keyboard_hover;
                let was_drag = self.settings.end_drag();
                if let Some(surface) = self.settings_surface.as_mut() {
                    surface.hover = None;
                    surface.pointer = (-1.0, -1.0);
                }
                self.settings.state.hover = None;
                self.settings.state.keyboard_hover = false;
                self.settings.state.pressed = None;
                self.settings.state.press_pos = None;
                if was_drag || had_hover {
                    self.redraw_settings();
                }
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Press { button, .. } => {
                if button != 272 || self.settings.state.closing {
                    return;
                }
                self.settings.state.keyboard_hover = false;
                if !inside {
                    self.close_settings_menu(true);
                    return;
                }
                let Some(hit) = layout.hit_at(cx, cy) else {
                    self.settings.state.search_focus = false;
                    self.redraw_settings();
                    return;
                };
                if matches!(hit, SettingsHit::Slider(_)) {
                    let outcome = self.settings.handle_hit(hit);
                    self.apply_settings_outcome(outcome);
                    if self.settings.state.dragging.is_some() {
                        let outcome = self.settings.drag_to(cx, &layout);
                        self.apply_settings_outcome(outcome);
                    }
                } else if matches!(hit, SettingsHit::Search) {
                    let outcome = self.settings.handle_hit(hit);
                    self.apply_settings_outcome(outcome);
                } else {
                    let now = Instant::now();
                    self.settings.state.pressed = Some(hit.clone());
                    self.settings.state.press_pos = Some((cx, cy));
                    if let Some(key) = Self::settings_hit_key(&hit) {
                        if let Some((_, rx, ry)) = layout.hit_rect_at(cx, cy) {
                            self.settings.state.start_ripple(&key, cx - rx, cy - ry, now);
                        }
                    }
                    self.redraw_settings();
                }
            }
            PointerEventKind::Release { .. } => {
                self.settings.state.keyboard_hover = false;
                let was_drag = self.settings.end_drag();
                let pressed = self.settings.state.pressed.take();
                self.settings.state.press_pos = None;
                if self.settings.state.closing {
                    return;
                }
                if let Some(hit) = pressed {
                    if inside && layout.hit_at(cx, cy) == Some(hit.clone()) {
                        let outcome = self.settings.handle_hit(hit);
                        self.apply_settings_outcome(outcome);
                    } else {
                        self.redraw_settings();
                    }
                } else if was_drag {
                    self.redraw_settings();
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                if vertical.is_none()
                    || !inside
                    || self.settings.state.closing
                    || self.settings.state.dragging.is_some()
                {
                    return;
                }
                let notches = if vertical.value120 != 0 {
                    vertical.value120 as f32 / 120.0
                } else if vertical.discrete != 0 {
                    vertical.discrete as f32
                } else if vertical.absolute != 0.0 {
                    vertical.absolute as f32 / 10.0
                } else {
                    0.0
                };
                let delta = notches * 42.0;
                if delta == 0.0 {
                    return;
                }
                let max_scroll = layout.max_scroll;
                if max_scroll <= 0.0 {
                    return;
                }
                let next = (self.settings.state.scroll + delta).clamp(0.0, max_scroll);
                if (next - self.settings.state.scroll).abs() > 0.001 {
                    self.settings.state.scroll = next;
                    self.settings.state.activate_scrollbar(Instant::now());
                    self.redraw_settings();
                }
            }
        }
    }

    fn handle_settings_key(&mut self, event: &KeyEvent) {
        if self.settings.state.closing {
            return;
        }
        let layout = self
            .settings_surface
            .as_ref()
            .map(|s| s.layout.clone())
            .unwrap_or_default();
        let outcome = self.settings.handle_key(
            event.keysym,
            event.utf8.as_deref(),
            self.modifiers,
            &layout,
        );
        self.apply_settings_outcome(outcome);
    }

    fn release_settings_key(&mut self, event: &KeyEvent) {
        if event.keysym == Keysym::Tab || event.keysym == Keysym::ISO_Left_Tab {
            self.settings.release_key();
        }
    }

    fn handle_menu_pointer(&mut self, conn: &Connection, event: &PointerEvent) {
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                let force = matches!(event.kind, PointerEventKind::Enter { .. });
                let (hover, cursor) = {
                    let Some(surface) = self.menu_surface.as_mut() else {
                        return;
                    };
                    surface.pointer = (x, y);
                    let row_idx = surface.layout.row_at(x, y);
                    let hover = row_idx.and_then(|idx| {
                        let row = &surface.layout.rows[idx];
                        if row.enabled && !row.separator {
                            Some(idx)
                        } else {
                            None
                        }
                    });
                    let cursor = if hover.is_some() {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    };
                    (hover, cursor)
                };
                let changed = self
                    .menu_surface
                    .as_ref()
                    .map(|s| s.hover != hover)
                    .unwrap_or(false);
                if changed {
                    if let Some(surface) = self.menu_surface.as_mut() {
                        surface.hover = hover;
                    }
                    self.redraw_menu();
                }
                self.set_cursor_icon(conn, cursor, force);
            }
            PointerEventKind::Leave { .. } => {
                let changed = self
                    .menu_surface
                    .as_ref()
                    .map(|s| s.hover.is_some())
                    .unwrap_or(false);
                if changed {
                    if let Some(surface) = self.menu_surface.as_mut() {
                        surface.hover = None;
                    }
                    self.redraw_menu();
                }
                self.set_cursor_icon(conn, CursorIcon::Default, true);
            }
            PointerEventKind::Press { button, .. } => {
                if button != 272 {
                    return;
                }
                let action = {
                    let Some(surface) = self.menu_surface.as_ref() else {
                        return;
                    };
                    let layout = &surface.layout;
                    let in_card = x >= layout.card_x
                        && x < layout.card_x + layout.card_w
                        && y >= layout.card_y
                        && y < layout.card_y + layout.card_h;
                    if !in_card {
                        0
                    } else {
                        match layout.row_at(x, y) {
                            None => 1,
                            Some(idx) => {
                                let row = &layout.rows[idx];
                                if row.separator || !row.enabled {
                                    1
                                } else if row.has_children && !row.is_child {
                                    2
                                } else {
                                    3
                                }
                            }
                        }
                    }
                };
                if action == 0 {
                    self.close_tray_menu();
                } else if action == 2 {
                    let row_id = self.menu_surface.as_ref().and_then(|s| {
                        s.layout
                            .row_at(x, y)
                            .and_then(|idx| s.layout.rows.get(idx))
                            .map(|r| r.id)
                    });
                    if let Some(row_id) = row_id {
                        if let Some(menu) = self.menu.as_mut() {
                            if !menu.expanded.remove(&row_id) {
                                menu.expanded.insert(row_id);
                            }
                        }
                        self.redraw_menu_and_refresh();
                    }
                } else if action == 3 {
                    let payload = self.menu_surface.as_ref().and_then(|s| {
                        let idx = s.layout.row_at(x, y)?;
                        let row = s.layout.rows.get(idx)?;
                        let menu = self.menu.as_ref()?;
                        Some((menu.bus.clone(), menu.menu_path.clone(), row.id))
                    });
                    if let Some((bus, menu_path, id)) = payload {
                        tray::send_menu_event(bus, menu_path, id);
                        self.close_tray_menu();
                    }
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                if vertical.is_none() {
                    return;
                }
                let notches = if vertical.value120 != 0 {
                    vertical.value120 as f32 / 120.0
                } else if vertical.discrete != 0 {
                    vertical.discrete as f32
                } else if vertical.absolute != 0.0 {
                    vertical.absolute as f32 / 10.0
                } else {
                    0.0
                };
                let delta = notches * 40.0;
                if delta == 0.0 {
                    return;
                }
                let can_scroll = self
                    .menu_surface
                    .as_ref()
                    .map(|s| {
                        let layout = &s.layout;
                        x >= layout.card_x
                            && x < layout.card_x + layout.card_w
                            && y >= layout.card_y
                            && y < layout.card_y + layout.card_h
                            && layout.max_scroll > 0.0
                    })
                    .unwrap_or(false);
                if !can_scroll {
                    return;
                }
                let max_scroll = self
                    .menu_surface
                    .as_ref()
                    .map(|s| s.layout.max_scroll)
                    .unwrap_or(0.0);
                let mut changed = false;
                if let Some(menu) = self.menu.as_mut() {
                    let next = (menu.scroll + delta).clamp(0.0, max_scroll);
                    if (next - menu.scroll).abs() > 0.001 {
                        menu.scroll = next;
                        changed = true;
                    }
                }
                if changed {
                    self.redraw_menu_and_refresh();
                }
            }
            PointerEventKind::Release { .. } => {}
        }
    }

    fn handle_wheel(&mut self, qh: &QueueHandle<App>, kind: HitKind, up: bool) {
        match kind {
            HitKind::Quick => self.adjust_volume(qh, up),
            HitKind::Visualizer => {
                self.vis.settings.cycle_mode();
                self.restart_vis();
                self.redraw_all();
            }
            HitKind::Tray(key) => {
                if let Some(item) = self.tray_items.iter().find(|i| i.key == key).cloned() {
                    let delta = if up { 1 } else { -1 };
                    tray::scroll(item.bus, item.path, delta);
                }
            }
            _ => {}
        }
    }
}

fn menu_card_origin(anchor_x: f32, card_w: f32, screen_w: f32) -> (i32, i32) {
    let max_x = (screen_w - card_w - 8.0).max(8.0);
    let x = (anchor_x - card_w / 2.0).clamp(8.0, max_x);
    (x.round() as i32, 34)
}

fn spawn_reap(mut command: Command) -> bool {
    match command.spawn() {
        Ok(mut child) => {
            thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

fn spawn_volume_sound() {
    let mut command = Command::new("sh");
    command
        .args(["-c", VOLUME_SOUND_SCRIPT])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    spawn_reap(command);
}

fn frame_silent(arr: &[f64], mode: VisMode) -> bool {
    for (i, &v) in arr.iter().enumerate() {
        match mode {
            VisMode::Bars => {
                if v > 0.0 {
                    return false;
                }
            }
            VisMode::Oscilloscope => {
                if i % 2 == 1 && (v - 50.0).abs() > 0.5 {
                    return false;
                }
            }
            VisMode::Wave => {
                if v > 0.5 && (v - 50.0).abs() > 0.5 {
                    return false;
                }
            }
        }
    }
    true
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        self.lock_frame(surface);
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.ensure_surface(qh, &output);
        self.lock_output_added(qh, &output);
        self.lock_refresh_prewarm();
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.ensure_surface(qh, &output);
        if let Some(info) = self.output_state.info(&output) {
            let mut changed = self.lock_output_updated(&output);
            for s in &mut self.surfaces {
                if s.output == output {
                    if s.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                    if s.name != info.name {
                        s.name = info.name.clone();
                        changed = true;
                    }
                }
            }
            for s in &mut self.volume_surfaces {
                if s.output == output && s.scale.set_output_scale(info.scale_factor) {
                    changed = true;
                }
            }
            for s in &mut self.brightness_surfaces {
                if s.output == output && s.scale.set_output_scale(info.scale_factor) {
                    changed = true;
                }
            }
            for s in &mut self.keyboard_surfaces {
                if s.output == output && s.scale.set_output_scale(info.scale_factor) {
                    changed = true;
                }
            }
            if self
                .launcher_surface
                .as_ref()
                .map_or(false, |s| s.output == output)
            {
                if let Some(surface) = self.launcher_surface.as_mut() {
                    if surface.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                }
            }
            if self
                .launcher_backdrop
                .as_ref()
                .map_or(false, |b| b.output == output)
            {
                if let Some(backdrop) = self.launcher_backdrop.as_mut() {
                    if backdrop.configured {
                        let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                        let logical_h = info.logical_size.map(|(_, h)| h as u32).unwrap_or(720);
                        if backdrop.width != logical_w.max(1)
                            || backdrop.height != logical_h.max(1)
                        {
                            backdrop.width = logical_w.max(1);
                            backdrop.height = logical_h.max(1);
                            changed = true;
                        }
                    }
                }
            }
            for s in &mut self.toast_surfaces {
                if s.output == output {
                    if s.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                    if s.configured {
                        let logical_w = toast::CARD_WIDTH.round().max(1.0) as u32;
                        let logical_h = info
                            .logical_size
                            .map(|(_, h)| h as u32)
                            .unwrap_or(720)
                            .max(1);
                        if s.width != logical_w || s.height != logical_h {
                            s.width = logical_w;
                            s.height = logical_h;
                            changed = true;
                        }
                    }
                }
            }
            if self.menu_surface.as_ref().map_or(false, |s| s.output == output) {
                if let Some(menu_surface) = self.menu_surface.as_mut() {
                    if menu_surface.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                }
            }
            if self.settings_surface.as_ref().map_or(false, |s| s.output == output) {
                let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                let margin = ((logical_w as f32 - CARD_WIDTH) / 2.0)
                    .round()
                    .max(0.0) as i32;
                if let Some(surface) = self.settings_surface.as_mut() {
                    if surface.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                    if surface.margin_x != margin {
                        surface.margin_x = margin;
                        surface.layer.set_margin(BAR_HEIGHT as i32, 0, 0, margin);
                        surface.layer.commit();
                    }
                }
            }
            if self.settings_backdrop.as_ref().map_or(false, |b| b.output == output) {
                if let Some(backdrop) = self.settings_backdrop.as_mut() {
                    if backdrop.configured {
                        let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                        let logical_h = info.logical_size.map(|(_, h)| h as u32).unwrap_or(720);
                        if backdrop.width != logical_w.max(1)
                            || backdrop.height != logical_h.max(1)
                        {
                            backdrop.width = logical_w.max(1);
                            backdrop.height = logical_h.max(1);
                            changed = true;
                        }
                    }
                }
            }
            if self.clock_surface.as_ref().map_or(false, |s| s.output == output) {
                let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                let margin = ((logical_w as f32 - CARD_WIDTH) / 2.0)
                    .round()
                    .max(0.0) as i32;
                if let Some(surface) = self.clock_surface.as_mut() {
                    if surface.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                    if surface.margin_x != margin {
                        surface.margin_x = margin;
                        surface.layer.set_margin(BAR_HEIGHT as i32, 0, 0, margin);
                        surface.layer.commit();
                    }
                }
            }
            if self.clock_backdrop.as_ref().map_or(false, |b| b.output == output) {
                if let Some(backdrop) = self.clock_backdrop.as_mut() {
                    if backdrop.configured {
                        let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                        let logical_h = info.logical_size.map(|(_, h)| h as u32).unwrap_or(720);
                        if backdrop.width != logical_w.max(1)
                            || backdrop.height != logical_h.max(1)
                        {
                            backdrop.width = logical_w.max(1);
                            backdrop.height = logical_h.max(1);
                            changed = true;
                        }
                    }
                }
            }
            if self.control_surface.as_ref().map_or(false, |s| s.output == output) {
                let screen_h = info
                    .logical_size
                    .map(|(_, h)| h.max(1) as f32)
                    .unwrap_or(900.0);
                if let Some(surface) = self.control_surface.as_mut() {
                    if surface.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                    let dpr = surface.scale.render_scale();
                    let (req_w, req_h) = control_surface_size(dpr, screen_h);
                    if surface.requested_width != req_w || surface.requested_height != req_h {
                        surface.requested_width = req_w;
                        surface.requested_height = req_h;
                        surface.layer.set_size(req_w, req_h);
                        surface.layer.commit();
                        changed = true;
                    }
                }
            }
            if self.control_backdrop.as_ref().map_or(false, |b| b.output == output) {
                if let Some(backdrop) = self.control_backdrop.as_mut() {
                    if backdrop.configured {
                        let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                        let logical_h = info.logical_size.map(|(_, h)| h as u32).unwrap_or(720);
                        if backdrop.width != logical_w.max(1)
                            || backdrop.height != logical_h.max(1)
                        {
                            backdrop.width = logical_w.max(1);
                            backdrop.height = logical_h.max(1);
                            changed = true;
                        }
                    }
                }
            }
            if self.menu_backdrop.as_ref().map_or(false, |b| b.output == output) {
                if let Some(backdrop) = self.menu_backdrop.as_mut() {
                    if backdrop.configured {
                        let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                        let logical_h = info.logical_size.map(|(_, h)| h as u32).unwrap_or(720);
                        if backdrop.width != logical_w.max(1)
                            || backdrop.height != logical_h.max(1)
                        {
                            backdrop.width = logical_w.max(1);
                            backdrop.height = logical_h.max(1);
                            changed = true;
                        }
                    }
                }
            }
            if self.power_surface.as_ref().map_or(false, |s| s.output == output) {
                let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                if let Some(surface) = self.power_surface.as_mut() {
                    if surface.scale.set_output_scale(info.scale_factor) {
                        changed = true;
                    }
                    let margin = ((logical_w as f32 - surface.card_width) / 2.0)
                        .round()
                        .max(0.0) as i32;
                    if surface.margin_x != margin {
                        surface.margin_x = margin;
                        surface.layer.set_margin(BAR_HEIGHT as i32, 0, 0, margin);
                        surface.layer.commit();
                    }
                }
            }
            if self.power_backdrop.as_ref().map_or(false, |b| b.output == output) {
                if let Some(backdrop) = self.power_backdrop.as_mut() {
                    if backdrop.configured {
                        let logical_w = info.logical_size.map(|(w, _)| w as u32).unwrap_or(1280);
                        let logical_h = info.logical_size.map(|(_, h)| h as u32).unwrap_or(720);
                        if backdrop.width != logical_w.max(1)
                            || backdrop.height != logical_h.max(1)
                        {
                            backdrop.width = logical_w.max(1);
                            backdrop.height = logical_h.max(1);
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                self.redraw_backdrop();
                self.redraw_settings_backdrop();
                self.redraw_clock_backdrop();
                self.redraw_control_backdrop();
                self.redraw_power_backdrop();
                self.redraw_launcher_backdrop();
                self.redraw_all();
                if self.menu.is_some() {
                    self.redraw_menu_and_refresh();
                }
                if self.settings_surface.is_some() {
                    self.redraw_settings();
                }
                if self.clock_surface.is_some() {
                    self.redraw_clock();
                }
                if self.control_surface.is_some() {
                    self.redraw_control();
                }
                if self.power_surface.is_some() {
                    self.redraw_power();
                }
                if self.launcher_surface.is_some() {
                    self.redraw_launcher();
                }
                if !self.volume_surfaces.is_empty() {
                    self.redraw_osd_surfaces(OsdKind::Volume);
                }
                if !self.brightness_surfaces.is_empty() {
                    self.redraw_osd_surfaces(OsdKind::Brightness);
                }
                if !self.keyboard_surfaces.is_empty() {
                    self.redraw_osd_surfaces(OsdKind::KeyboardBrightness);
                }
                if !self.toast_surfaces.is_empty() {
                    self.redraw_toast_surfaces();
                }
            }
        }
        self.lock_refresh_prewarm();
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.lock_output_removed(&output);
        if self
            .clock_surface
            .as_ref()
            .map_or(false, |s| s.output == output)
            || self
                .clock_backdrop
                .as_ref()
                .map_or(false, |b| b.output == output)
        {
            self.finish_close_clock_menu();
        }
        if self
            .settings_surface
            .as_ref()
            .map_or(false, |s| s.output == output)
            || self
                .settings_backdrop
                .as_ref()
                .map_or(false, |b| b.output == output)
        {
            self.finish_close_settings_menu();
        }
        if self
            .control_surface
            .as_ref()
            .map_or(false, |s| s.output == output)
            || self
                .control_backdrop
                .as_ref()
                .map_or(false, |b| b.output == output)
        {
            self.finish_close_control_center();
        }
        if self
            .power_surface
            .as_ref()
            .map_or(false, |s| s.output == output)
            || self
                .power_backdrop
                .as_ref()
                .map_or(false, |b| b.output == output)
        {
            self.finish_close_power_menu();
        }
        if self
            .menu_surface
            .as_ref()
            .map_or(false, |s| s.output == output)
            || self
                .menu_backdrop
                .as_ref()
                .map_or(false, |b| b.output == output)
        {
            self.close_tray_menu();
        }
        self.surfaces.retain(|s| s.output != output);
        self.toast_surfaces.retain(|s| s.output != output);
        let volume_before = self.volume_surfaces.len();
        self.volume_surfaces.retain(|s| s.output != output);
        let volume_removed = self.volume_surfaces.len() != volume_before;
        if volume_removed && self.volume_osd.is_dragging() {
            let outcome = self.volume_osd.pointer_cancel();
            self.apply_volume_outcome(qh, outcome);
        }
        let brightness_before = self.brightness_surfaces.len();
        self.brightness_surfaces.retain(|s| s.output != output);
        let brightness_removed = self.brightness_surfaces.len() != brightness_before;
        if brightness_removed && self.brightness_osd.is_dragging() {
            let outcome = self.brightness_osd.pointer_cancel();
            self.apply_brightness_outcome(qh, outcome);
        }
        let keyboard_before = self.keyboard_surfaces.len();
        self.keyboard_surfaces.retain(|s| s.output != output);
        let keyboard_removed = self.keyboard_surfaces.len() != keyboard_before;
        if keyboard_removed && self.keyboard_osd.is_dragging() {
            let outcome = self.keyboard_osd.pointer_cancel();
            self.apply_keyboard_outcome(qh, outcome);
        }
        if (volume_removed && self.volume_surfaces.is_empty())
            || (brightness_removed && self.brightness_surfaces.is_empty())
            || (keyboard_removed && self.keyboard_surfaces.is_empty())
        {
            self.cursor_icon = CursorIcon::Default;
        }
        if self
            .launcher_surface
            .as_ref()
            .map_or(false, |s| s.output == output)
            || self
                .launcher_backdrop
                .as_ref()
                .map_or(false, |b| b.output == output)
        {
            self.finish_close_launcher();
            if !self.state.locked
                && (self.state.ui.launcher_open || self.state.ui.launcher_close_pending)
            {
                self.sync_launcher(qh);
            }
        }
        self.lock_refresh_prewarm();
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, layer: &LayerSurface) {
        if self
            .launcher_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
            || self
                .launcher_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            self.finish_close_launcher();
            if self.state.ui.launcher_open || self.state.ui.launcher_close_pending {
                send_daemon(serde_json::json!({"op": "ui.launcher.forceClose"}));
            }
            return;
        }
        if self
            .power_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
            || self
                .power_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            self.finish_close_power_menu();
            return;
        }
        if self
            .clock_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
            || self
                .clock_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            self.finish_close_clock_menu();
            return;
        }
        if self
            .settings_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
            || self
                .settings_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            self.finish_close_settings_menu();
            return;
        }
        if self
            .control_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
            || self
                .control_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            self.finish_close_control_center();
            return;
        }
        if self
            .menu_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
            || self
                .menu_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            self.close_tray_menu();
            return;
        }
        if let Some(index) = self
            .volume_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            self.volume_surfaces.remove(index);
            if self.volume_osd.is_dragging() {
                let outcome = self.volume_osd.pointer_cancel();
                self.apply_volume_outcome(qh, outcome);
            }
            if self.volume_surfaces.is_empty() {
                self.cursor_icon = CursorIcon::Default;
            }
            return;
        }
        if let Some(index) = self
            .brightness_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            self.brightness_surfaces.remove(index);
            if self.brightness_osd.is_dragging() {
                let outcome = self.brightness_osd.pointer_cancel();
                self.apply_brightness_outcome(qh, outcome);
            }
            if self.brightness_surfaces.is_empty() {
                self.cursor_icon = CursorIcon::Default;
            }
            return;
        }
        if let Some(index) = self
            .keyboard_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            self.keyboard_surfaces.remove(index);
            if self.keyboard_osd.is_dragging() {
                let outcome = self.keyboard_osd.pointer_cancel();
                self.apply_keyboard_outcome(qh, outcome);
            }
            if self.keyboard_surfaces.is_empty() {
                self.cursor_icon = CursorIcon::Default;
            }
            return;
        }
        if let Some(index) = self
            .toast_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            self.toast_surfaces.remove(index);
            return;
        }
        self.surfaces
            .retain(|s| s.layer.wl_surface() != layer.wl_surface());
        if self.surfaces.is_empty() {
            self.exit = true;
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if self
            .launcher_backdrop
            .as_ref()
            .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .launcher_backdrop
                .as_ref()
                .and_then(|b| self.output_state.info(&b.output));
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_w = logical.map(|(w, _)| w as u32).unwrap_or(1280);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(backdrop) = self.launcher_backdrop.as_mut() {
                backdrop.width = new_w.max(1);
                backdrop.height = new_h.max(1);
                backdrop.configured = true;
            }
            self.redraw_launcher_backdrop();
            return;
        }
        if self
            .launcher_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .launcher_surface
                .as_ref()
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_w = logical.map(|(w, _)| w as u32).unwrap_or(1280).max(1);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720).max(1);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(surface) = self.launcher_surface.as_mut() {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            let now = Instant::now();
            if self.launcher.open_pending {
                self.launcher.surface_ready(now);
            }
            self.redraw_launcher();
            return;
        }
        if let Some(index) = self
            .toast_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .toast_surfaces
                .get(index)
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                toast::CARD_WIDTH.round() as u32
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(surface) = self.toast_surfaces.get_mut(index) {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            self.redraw_toast_surface(index);
            return;
        }
        if self
            .power_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .power_surface
                .as_ref()
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let default_w = self
                .power_surface
                .as_ref()
                .map(|s| s.card_width.round().max(1.0) as u32)
                .unwrap_or(744);
            let default_h = (power::card_height() + POWER_CARD_SURFACE_PAD)
                .round()
                .max(1.0) as u32;
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(surface) = self.power_surface.as_mut() {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            self.redraw_power();
            return;
        }
        if self
            .power_backdrop
            .as_ref()
            .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .power_backdrop
                .as_ref()
                .and_then(|b| self.output_state.info(&b.output));
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_w = logical.map(|(w, _)| w as u32).unwrap_or(1280);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(backdrop) = self.power_backdrop.as_mut() {
                backdrop.width = new_w.max(1);
                backdrop.height = new_h.max(1);
                backdrop.configured = true;
            }
            self.redraw_power_backdrop();
            return;
        }
        if self
            .clock_backdrop
            .as_ref()
            .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .clock_backdrop
                .as_ref()
                .and_then(|b| self.output_state.info(&b.output));
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_w = logical.map(|(w, _)| w as u32).unwrap_or(1280);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(backdrop) = self.clock_backdrop.as_mut() {
                backdrop.width = new_w.max(1);
                backdrop.height = new_h.max(1);
                backdrop.configured = true;
            }
            self.redraw_clock_backdrop();
            return;
        }
        if self
            .clock_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .clock_surface
                .as_ref()
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let default_w = CARD_WIDTH.round().max(1.0) as u32;
            let default_h = CARD_SURFACE_HEIGHT.round().max(1.0) as u32;
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(surface) = self.clock_surface.as_mut() {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            self.update_vis_wanted();
            self.redraw_clock();
            return;
        }
        if self
            .control_backdrop
            .as_ref()
            .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .control_backdrop
                .as_ref()
                .and_then(|b| self.output_state.info(&b.output));
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_w = logical.map(|(w, _)| w as u32).unwrap_or(1280);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(backdrop) = self.control_backdrop.as_mut() {
                backdrop.width = new_w.max(1);
                backdrop.height = new_h.max(1);
                backdrop.configured = true;
            }
            self.redraw_control_backdrop();
            return;
        }
        if self
            .control_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
        {
            let (fallback_w, fallback_h) = self
                .control_surface
                .as_ref()
                .map(|s| (s.requested_width, s.requested_height))
                .unwrap_or((366, 652));
            let info = self
                .control_surface
                .as_ref()
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                fallback_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                fallback_h
            };
            if let Some(surface) = self.control_surface.as_mut() {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            self.redraw_control();
            return;
        }
        if self
            .settings_backdrop
            .as_ref()
            .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .settings_backdrop
                .as_ref()
                .and_then(|b| self.output_state.info(&b.output));
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_w = logical.map(|(w, _)| w as u32).unwrap_or(1280);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(backdrop) = self.settings_backdrop.as_mut() {
                backdrop.width = new_w.max(1);
                backdrop.height = new_h.max(1);
                backdrop.configured = true;
            }
            self.redraw_settings_backdrop();
            return;
        }
        if self
            .settings_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .settings_surface
                .as_ref()
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let default_w = CARD_WIDTH.round().max(1.0) as u32;
            let default_h = CARD_SURFACE_HEIGHT.round().max(1.0) as u32;
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(surface) = self.settings_surface.as_mut() {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            self.redraw_settings();
            return;
        }
        if self
            .menu_backdrop
            .as_ref()
            .map_or(false, |b| b.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .menu_backdrop
                .as_ref()
                .and_then(|b| self.output_state.info(&b.output));
            let logical = info.as_ref().and_then(|i| i.logical_size);
            let default_w = logical.map(|(w, _)| w as u32).unwrap_or(1280);
            let default_h = logical.map(|(_, h)| h as u32).unwrap_or(720);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                default_w
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                default_h
            };
            if let Some(backdrop) = self.menu_backdrop.as_mut() {
                backdrop.width = new_w.max(1);
                backdrop.height = new_h.max(1);
                backdrop.configured = true;
            }
            self.redraw_backdrop();
            if self.menu.is_some() {
                self.redraw_menu_and_refresh();
            }
            return;
        }
        if let Some(index) = self
            .volume_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .volume_surfaces
                .get(index)
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                osd::SURFACE_WIDTH as u32
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                osd::SURFACE_HEIGHT as u32
            };
            if let Some(surface) = self.volume_surfaces.get_mut(index) {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            if self.volume_osd.enter_pending() {
                self.volume_osd.begin_enter(Instant::now());
            }
            self.redraw_osd_surface(OsdKind::Volume, index);
            return;
        }
        if let Some(index) = self
            .brightness_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .brightness_surfaces
                .get(index)
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                osd::SURFACE_WIDTH as u32
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                osd::SURFACE_HEIGHT as u32
            };
            if let Some(surface) = self.brightness_surfaces.get_mut(index) {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            if self.brightness_osd.enter_pending() {
                self.brightness_osd.begin_enter(Instant::now());
            }
            self.redraw_osd_surface(OsdKind::Brightness, index);
            return;
        }
        if let Some(index) = self
            .keyboard_surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .keyboard_surfaces
                .get(index)
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            let new_w = if configure.new_size.0 > 0 {
                configure.new_size.0
            } else {
                osd::SURFACE_WIDTH as u32
            };
            let new_h = if configure.new_size.1 > 0 {
                configure.new_size.1
            } else {
                osd::SURFACE_HEIGHT as u32
            };
            if let Some(surface) = self.keyboard_surfaces.get_mut(index) {
                surface.scale.set_output_scale(output_scale);
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            if self.keyboard_osd.enter_pending() {
                self.keyboard_osd.begin_enter(Instant::now());
            }
            self.redraw_osd_surface(OsdKind::KeyboardBrightness, index);
            return;
        }
        if self
            .menu_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == layer.wl_surface())
        {
            let info = self
                .menu_surface
                .as_ref()
                .and_then(|s| self.output_state.info(&s.output));
            let output_scale = info
                .as_ref()
                .map(|i| i.scale_factor)
                .unwrap_or(1)
                .max(1);
            if let Some(surface) = self.menu_surface.as_mut() {
                surface.scale.set_output_scale(output_scale);
                let new_w = if configure.new_size.0 > 0 {
                    configure.new_size.0
                } else {
                    surface.requested_width.max(1)
                };
                let new_h = if configure.new_size.1 > 0 {
                    configure.new_size.1
                } else {
                    surface.requested_height.max(1)
                };
                surface.width = new_w.max(1);
                surface.height = new_h.max(1);
                surface.configured = true;
            }
            self.redraw_menu_and_refresh();
            return;
        }
        let Some(index) = self
            .surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        else {
            return;
        };
        let surface = &mut self.surfaces[index];
        let info = self.output_state.info(&surface.output);
        let logical_w = info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(w, _)| w as u32)
            .unwrap_or(1280);
        if let Some(info) = info {
            surface.scale.set_output_scale(info.scale_factor);
            if surface.name.is_none() {
                surface.name = info.name;
            }
        }
        let new_w = if configure.new_size.0 > 0 {
            configure.new_size.0
        } else {
            logical_w
        };
        let new_h = if configure.new_size.1 > 0 {
            configure.new_size.1
        } else {
            BAR_HEIGHT as u32
        };
        surface.width = new_w.max(1);
        surface.height = new_h.max(1);
        surface.synced = [false, false];
        surface.configured = true;
        self.redraw_surface(index);
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.themed_pointer.is_none() {
            let surface = self.compositor_state.create_surface(qh);
            if let Ok(pointer) = self.seat_state.get_pointer_with_theme::<_, ()>(
                qh,
                &seat,
                self.shm.wl_shm(),
                surface,
                ThemeSpec::default(),
            ) {
                self.themed_pointer = Some(pointer);
            }
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            if let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None) {
                self.keyboard = Some(keyboard);
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            self.themed_pointer = None;
            self.cursor_icon = CursorIcon::Default;
        }
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let is_launcher_backdrop = self
                .launcher_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == &event.surface);
            if is_launcher_backdrop {
                self.handle_launcher_backdrop_pointer(conn, event);
                continue;
            }
            let is_launcher_surface = self
                .launcher_surface
                .as_ref()
                .map_or(false, |s| s.layer.wl_surface() == &event.surface);
            if is_launcher_surface {
                self.handle_launcher_pointer(conn, event);
                continue;
            }
            if self.lock_pointer_event(conn, event) {
                continue;
            }
            let is_power_backdrop = self
                .power_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == &event.surface);
            if is_power_backdrop {
                self.handle_power_backdrop_pointer(conn, event);
                continue;
            }
            let is_power_surface = self
                .power_surface
                .as_ref()
                .map_or(false, |s| s.layer.wl_surface() == &event.surface);
            if is_power_surface {
                self.handle_power_pointer(conn, event);
                continue;
            }
            let is_clock_backdrop = self
                .clock_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == &event.surface);
            if is_clock_backdrop {
                self.handle_clock_backdrop_pointer(conn, event);
                continue;
            }
            let is_clock_surface = self
                .clock_surface
                .as_ref()
                .map_or(false, |s| s.layer.wl_surface() == &event.surface);
            if is_clock_surface {
                self.handle_clock_pointer(conn, event);
                continue;
            }
            let is_control_backdrop = self
                .control_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == &event.surface);
            if is_control_backdrop {
                self.handle_control_backdrop_pointer(conn, event);
                continue;
            }
            let is_control_surface = self
                .control_surface
                .as_ref()
                .map_or(false, |s| s.layer.wl_surface() == &event.surface);
            if is_control_surface {
                self.handle_control_pointer(conn, event);
                continue;
            }
            let is_settings_backdrop = self
                .settings_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == &event.surface);
            if is_settings_backdrop {
                self.handle_settings_backdrop_pointer(conn, event);
                continue;
            }
            let is_settings_surface = self
                .settings_surface
                .as_ref()
                .map_or(false, |s| s.layer.wl_surface() == &event.surface);
            if is_settings_surface {
                self.handle_settings_pointer(conn, event);
                continue;
            }
            let is_backdrop = self
                .menu_backdrop
                .as_ref()
                .map_or(false, |b| b.layer.wl_surface() == &event.surface);
            if is_backdrop {
                self.handle_backdrop_pointer(conn, event);
                continue;
            }
            let is_menu_surface = self
                .menu_surface
                .as_ref()
                .map_or(false, |s| s.layer.wl_surface() == &event.surface);
            if is_menu_surface {
                self.handle_menu_pointer(conn, event);
                continue;
            }
            if self
                .volume_surfaces
                .iter()
                .any(|s| s.layer.wl_surface() == &event.surface)
            {
                self.handle_osd_pointer(conn, qh, event, OsdKind::Volume);
                continue;
            }
            if self
                .brightness_surfaces
                .iter()
                .any(|s| s.layer.wl_surface() == &event.surface)
            {
                self.handle_osd_pointer(conn, qh, event, OsdKind::Brightness);
                continue;
            }
            if self
                .keyboard_surfaces
                .iter()
                .any(|s| s.layer.wl_surface() == &event.surface)
            {
                self.handle_osd_pointer(conn, qh, event, OsdKind::KeyboardBrightness);
                continue;
            }
            if self
                .toast_surfaces
                .iter()
                .any(|s| s.layer.wl_surface() == &event.surface)
            {
                self.handle_toast_pointer(conn, qh, event);
                continue;
            }
            let Some(index) = self
                .surfaces
                .iter()
                .position(|s| s.layer.wl_surface() == &event.surface)
            else {
                continue;
            };
            let x = event.position.0 as f32;
            let y = event.position.1 as f32;
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    let force = matches!(event.kind, PointerEventKind::Enter { .. });
                    let hit = {
                        let s = &mut self.surfaces[index];
                        if !self.state.ui.bar_shown {
                            None
                        } else {
                            s.pointer = (x, y);
                            s.layout.hit_at(x, y)
                        }
                    };
                    let old = self.surfaces[index].hover.clone();
                    let changed = old != hit;
                    if changed {
                        self.surfaces[index].hover = hit;
                        self.redraw_surface_hover(index, old.as_ref());
                    }
                    let cursor = if self.surfaces[index].hover.is_some() {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    };
                    self.set_cursor_icon(conn, cursor, force);
                }
                PointerEventKind::Leave { .. } => {
                    if let Some(old) = self.surfaces[index].hover.take() {
                        self.redraw_surface_hover(index, Some(&old));
                    }
                    self.set_cursor_icon(conn, CursorIcon::Default, true);
                }
                PointerEventKind::Press { button, .. } => {
                    if !self.state.ui.bar_shown {
                        continue;
                    }
                    let hit = self.surfaces[index].layout.hit_at(x, y);
                    if let Some(kind) = hit {
                        self.handle_click(qh, index, kind, button, x, y);
                    }
                }
                PointerEventKind::Release { .. } => {}
                PointerEventKind::Axis { vertical, .. } => {
                    if vertical.is_none() {
                        continue;
                    }
                    let v = if vertical.value120 != 0 {
                        vertical.value120
                    } else if vertical.discrete != 0 {
                        vertical.discrete
                    } else if vertical.absolute > 0.0 {
                        1
                    } else if vertical.absolute < 0.0 {
                        -1
                    } else {
                        0
                    };
                    if v == 0 {
                        continue;
                    }
                    let up = v < 0;
                    let hit = self.surfaces[index].layout.hit_at(x, y);
                    if let Some(kind) = hit {
                        self.handle_wheel(qh, kind, up);
                    }
                }
            }
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _serial: u32,
        _raw: &[u32],
        _keysyms: &[Keysym],
    ) {
        let is_launcher = self
            .launcher_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == surface);
        if let Some(surface) = self.launcher_surface.as_mut() {
            surface.keyboard_focused = is_launcher;
        }
        self.lock_keyboard_enter(surface);
    }

    fn leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
        let is_launcher = self
            .launcher_surface
            .as_ref()
            .map_or(false, |s| s.layer.wl_surface() == surface);
        if is_launcher {
            if let Some(surface) = self.launcher_surface.as_mut() {
                surface.keyboard_focused = false;
            }
            let had_hold = self.launcher.state.hold.is_some();
            self.launcher.state.cancel_hold();
            if had_hold {
                self.redraw_launcher();
            }
        }
    }

    fn press_key(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        if self.lock_input_active() {
            self.lock_key_press(conn, qh, &event);
            return;
        }
        if self.launcher_keyboard_active() {
            self.handle_launcher_key(&event, false);
            return;
        }
        if self.power_surface.is_some() {
            self.handle_power_key(&event);
            return;
        }
        if self.clock_surface.is_some() {
            self.handle_clock_key(&event);
            return;
        }
        if self.control_surface.is_some() {
            self.handle_control_key(&event);
            return;
        }
        if self.settings_surface.is_some() {
            self.handle_settings_key(&event);
            return;
        }
        if event.keysym == Keysym::Escape && self.menu.is_some() {
            self.close_tray_menu();
        }
    }

    fn repeat_key(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        if self.lock_input_active() {
            self.lock_key_repeat(conn, &event);
            return;
        }
        if self.launcher_keyboard_active() {
            self.handle_launcher_key(&event, true);
        }
    }

    fn release_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        if self.lock_input_active() {
            self.lock_key_release(&event);
            return;
        }
        if self.launcher_keyboard_active() {
            self.handle_launcher_key_release(&event);
            return;
        }
        if self.clock_surface.is_some()
            && (event.keysym == Keysym::Tab || event.keysym == Keysym::ISO_Left_Tab)
        {
            self.clock.release_key(Instant::now());
        }
        if self.settings_surface.is_some() {
            self.release_settings_key(&event);
        }
    }

    fn update_modifiers(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        _layout: u32,
    ) {
        self.modifiers = modifiers;
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl BackgroundEffectHandler for App {
    fn background_effect_state(&mut self) -> &mut BackgroundEffectState {
        &mut self.background_effect
    }

    fn update_capabilities(&mut self) {
        self.redraw_all();
        if self.clock_surface.is_some() {
            self.redraw_clock();
        }
        if self.control_surface.is_some() {
            self.redraw_control();
        }
        if self.power_surface.is_some() {
            self.redraw_power();
        }
        if self.launcher_surface.is_some() {
            self.redraw_launcher();
        }
        if !self.volume_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::Volume);
        }
        if !self.brightness_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::Brightness);
        }
        if !self.keyboard_surfaces.is_empty() {
            self.redraw_osd_surfaces(OsdKind::KeyboardBrightness);
        }
        if !self.toast_surfaces.is_empty() {
            self.redraw_toast_surfaces();
        }
    }
}

wayland_client::delegate_noop!(App: ignore WpViewporter);
wayland_client::delegate_noop!(App: ignore WpViewport);
wayland_client::delegate_noop!(App: ignore WpFractionalScaleManagerV1);
wayland_client::delegate_noop!(App: ignore ExtSessionLockManagerV1);

delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_dispatch2!(App);

fn daemon_thread(tx: channel::Sender<AppEvent>) {
    let path = socket_path();
    loop {
        match UnixStream::connect(&path) {
            Ok(stream) => {
                let reader = BufReader::new(stream);
                for line in reader.lines() {
                    match line {
                        Ok(line) => {
                            if let Ok(value) = serde_json::from_str::<Value>(&line) {
                                if tx.send(AppEvent::Daemon(value)).is_err() {
                                    return;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
            Err(_) => {}
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn audio_thread(tx: channel::Sender<AppEvent>) {
    let signal_rx = crate::audio_watch::spawn_volume_watch();
    let mut last = AudioState::default();
    loop {
        let snapshot = crate::audio_watch::snapshot();
        let state = AudioState {
            vol: snapshot.vol,
            muted: snapshot.muted,
            has_streams: snapshot.active_playback,
            ..Default::default()
        };
        if state != last {
            last = state.clone();
            if tx.send(AppEvent::Audio(state)).is_err() {
                return;
            }
        }
        match signal_rx.recv_timeout(Duration::from_secs(1)) {
            Ok(()) => {
                while signal_rx.try_recv().is_ok() {}
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

const LOW_BATTERY_WARNING_PERCENT: i32 = 20;

fn battery_needs_charge_warning(state: &BatteryState) -> bool {
    state.present
        && state.percent <= LOW_BATTERY_WARNING_PERCENT
        && !state.status.eq_ignore_ascii_case("Charging")
        && !state.status.eq_ignore_ascii_case("Full")
}

fn battery_thread(tx: channel::Sender<AppEvent>) {
    let mut last = BatteryState::default();
    let mut warned = false;
    loop {
        let state = read_battery();
        if battery_needs_charge_warning(&state) {
            if !warned {
                let body = format!("Plug in your charger. Battery is at {}%.", state.percent);
                warned = crate::notifications::send(
                    "SharkShell",
                    "battery-caution",
                    "Battery low",
                    &body,
                    2,
                    0,
                );
            }
        } else {
            warned = false;
        }
        if state != last {
            last = state.clone();
            if tx.send(AppEvent::Battery(state)).is_err() {
                return;
            }
        }
        thread::sleep(Duration::from_secs(5));
    }
}

fn read_battery() -> BatteryState {
    let mut out = BatteryState::default();
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return out;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let kind = fs::read_to_string(dir.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        let capacity = fs::read_to_string(dir.join("capacity"))
            .ok()
            .and_then(|t| t.trim().parse::<i32>().ok());
        let percent = capacity.or_else(|| {
            let now: f64 = fs::read_to_string(dir.join("energy_now"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            let full: f64 = fs::read_to_string(dir.join("energy_full"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            if full > 0.0 {
                Some((now / full * 100.0).round() as i32)
            } else {
                None
            }
        });
        let Some(percent) = percent else {
            continue;
        };
        out.present = true;
        out.percent = percent;
        out.status = fs::read_to_string(dir.join("status"))
            .unwrap_or_default()
            .trim()
            .to_string();
        break;
    }
    out
}

pub fn run() {
    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        Err(err) => {
            eprintln!("sharkshelld: bar cannot connect to wayland: {}", err);
            return;
        }
    };
    let (globals, mut event_queue) = match registry_queue_init::<App>(&conn) {
        Ok(parts) => parts,
        Err(err) => {
            eprintln!("sharkshelld: bar registry init failed: {}", err);
            return;
        }
    };
    let qh = event_queue.handle();
    let compositor_state = match CompositorState::bind(&globals, &qh) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("sharkshelld: bar wl_compositor unavailable: {}", err);
            return;
        }
    };
    let layer_shell = match LayerShell::bind(&globals, &qh) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("sharkshelld: bar wlr-layer-shell unavailable: {}", err);
            return;
        }
    };
    let shm = match Shm::bind(&globals, &qh) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("sharkshelld: bar wl_shm unavailable: {}", err);
            return;
        }
    };
    let viewporter: Option<WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
    let fractional_scale_manager: Option<WpFractionalScaleManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let session_lock_manager: Option<ExtSessionLockManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let registry_state = RegistryState::new(&globals);
    let output_state = OutputState::new(&globals, &qh);
    let seat_state = SeatState::new(&globals, &qh);
    let background_effect = BackgroundEffectState::new(&globals, &qh);
    crate::dmabuf::install(&globals, &qh);

    let mut event_loop: EventLoop<App> = match EventLoop::try_new() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            eprintln!("sharkshelld: bar event loop failed: {}", err);
            return;
        }
    };
    let handle = event_loop.handle();
    let (tx, rx) = channel::channel::<AppEvent>();
    let (tray_tx, tray_rx) = channel::channel::<Vec<tray::TrayItem>>();

    let mut app = App::new(
        registry_state,
        output_state,
        seat_state,
        compositor_state,
        background_effect,
        layer_shell,
        shm,
        viewporter,
        fractional_scale_manager,
        session_lock_manager,
        tx.clone(),
    );

    let qh_rx = qh.clone();
    handle
        .insert_source(rx, move |event, _, app: &mut App| {
            if let channel::Event::Msg(event) = event {
                app.handle_event(&qh_rx, event);
            }
        })
        .expect("channel source");
    let qh_tray = qh.clone();
    handle
        .insert_source(tray_rx, move |event, _, app: &mut App| {
            if let channel::Event::Msg(items) = event {
                app.handle_event(&qh_tray, AppEvent::Tray(items));
            }
        })
        .expect("tray channel source");

    {
        let tx = tx.clone();
        thread::spawn(move || daemon_thread(tx));
    }
    {
        let tx = tx.clone();
        thread::spawn(move || audio_thread(tx));
    }
    {
        let tx = tx.clone();
        thread::spawn(move || battery_thread(tx));
    }
    tray::start(tray_tx);

    let _ = event_queue.roundtrip(&mut app);
    app.sync_outputs(&qh);
    app.redraw_all();
    WaylandSource::new(conn, event_queue)
        .insert(handle)
        .expect("wayland source");

    let mut timeout = Duration::from_millis(100);
    loop {
        if let Err(err) = event_loop.dispatch(timeout, &mut app) {
            eprintln!("sharkshelld: bar event loop error: {}", err);
            break;
        }
        if app.exit {
            break;
        }
        timeout = app.tick(&qh);
    }
    app.stop_vis_process();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_reopen_seeds_results_from_unchanged_snapshot() {
        let now = Instant::now();
        let message = serde_json::json!({
            "type": "launcher",
            "pinnedIds": [],
            "query": "",
            "results": [{
                "id": "kitty",
                "name": "Kitty",
                "icon": "",
                "execString": "",
                "positions": [],
            }],
        });
        let mut daemon = DaemonState::default();
        assert!(daemon.apply_message(&message));
        assert!(!daemon.apply_message(&message));
        let mut launcher = launcher::LauncherRuntime::new();
        launcher.open_fresh(now);
        assert!(launcher.state.results.is_empty());
        assert!(sync_launcher_results(
            &mut launcher,
            &daemon.launcher_results,
            &daemon.launcher_pinned_ids,
            now,
        ));
        assert_eq!(launcher.state.results.len(), 1);
        assert_eq!(launcher.state.results[0].name, "Kitty");
    }

    #[test]
    fn rounded_blur_spans_follow_corners() {
        let shape = BlurShape { x: 10, y: 20, w: 100, h: 60, radius: 20 };
        let spans = rounded_rect_spans(shape);
        assert!(spans.len() > 1);
        let first = spans.first().copied().unwrap();
        let last = spans.last().copied().unwrap();
        assert_eq!(first.1, 20);
        assert_eq!(last.1 + last.3, 80);
        assert_eq!(first.0 - 10, 110 - (first.0 + first.2));
        assert_eq!(last.0 - 10, 110 - (last.0 + last.2));
        assert!(first.0 > 10);
        assert!(first.0 + first.2 < 110);
    }

    #[test]
    fn zero_radius_blur_span_is_one_rect() {
        let shape = BlurShape { x: 0, y: 0, w: 40, h: 30, radius: 0 };
        assert_eq!(rounded_rect_spans(shape), vec![(0, 0, 40, 30)]);
    }

    #[test]
    fn battery_charge_warning_triggers_only_when_low_and_unplugged() {
        let low = BatteryState {
            present: true,
            percent: 15,
            status: "Discharging".to_string(),
        };
        assert!(battery_needs_charge_warning(&low));
        let charging = BatteryState {
            status: "Charging".to_string(),
            ..low.clone()
        };
        assert!(!battery_needs_charge_warning(&charging));
        let full = BatteryState {
            status: "Full".to_string(),
            ..low.clone()
        };
        assert!(!battery_needs_charge_warning(&full));
        let healthy = BatteryState {
            percent: 80,
            ..low
        };
        assert!(!battery_needs_charge_warning(&healthy));
    }
}
