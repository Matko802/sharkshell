pub(crate) mod auth;
pub(crate) mod background;
pub(crate) mod input;
mod render;
mod session;

use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use tiny_skia::Pixmap;
use wayland_client::protocol::wl_output;
use wayland_client::Connection;
use wayland_client::{Proxy, QueueHandle};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1::ExtSessionLockSurfaceV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::{self, ExtSessionLockV1};

use smithay_client_toolkit::compositor::FrameCallbackData;
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::seat::pointer::{AxisScroll, CursorIcon, PointerEvent, PointerEventKind};
use smithay_client_toolkit::shm::slot::SlotPool;

use super::control_center::{
    apply_slider_drag_delta, drag_passed_threshold, hit_has_ripple, hit_key, map_action,
    scan_message, slider_target, wheel_slider_target, ActionOutcome, CardAction, ControlCenter,
    ControlHit, ControlLayout, ControlSlider, PasswordKey, SliderQueue,
};
use super::model::DaemonState;
use super::settings_menu::{decode_pixmap_file_cover, send_daemon, sharkshell_logo};
use super::osd::{
    outcome_messages, BrightnessOsd, KeyboardBrightnessOsd, OsdHit, OsdOutcome, VolumeOsd,
};
use super::power;
use super::{App, ScaleState, SurfaceBuffers};
use crate::wallpaper_media::LoadedMedia;
use auth::{AuthResult, AuthState};
use input::{LockHit, WakeAction, WakeGuard};
use session::{LockAction, LockPhase, SessionState, UiSession};

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(5);
const FRAME_INTERVAL: Duration = Duration::from_millis(16);
const ACTIVITY_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Default)]
pub(super) struct LockDaemonSignals {
    pub language_changed: bool,
    pub audio_changed: bool,
    pub playing_changed: bool,
    pub brightness_changed: bool,
    pub keyboard_brightness_changed: bool,
    pub liquid_settings_changed: bool,
}

pub(super) fn lock_daemon_redraw_needed(
    kind: &str,
    menu_visible: bool,
    signals: &LockDaemonSignals,
) -> bool {
    match kind {
        "snapshot" | "niri" => signals.language_changed,
        "niri_status" | "bar_ui" | "bar_notif" => false,
        "theme" | "transparency" | "corner" | "net" | "bar_lock" | "ui_state"
        | "wallpaper_state" | "avatar" | "blur" | "idle" | "ipc" => true,
        "media" => signals.playing_changed,
        "audio" => signals.audio_changed,
        "stats" => signals.brightness_changed || signals.keyboard_brightness_changed,
        "brightness" => signals.brightness_changed,
        "keyboard_brightness" => signals.keyboard_brightness_changed,
        "visualizer" => signals.liquid_settings_changed,
        "notifications" | "bluetooth" | "perf" | "rgb" | "settings_state" => menu_visible,
        _ => false,
    }
}

pub(crate) struct LockSurface {
    output: wl_output::WlOutput,
    lock_surface: ExtSessionLockSurfaceV1,
    surface: WlSurface,
    scale: ScaleState,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    frame_state: render::FrameState,
    redraw_mode: render::RedrawMode,
    slot_frames: [u64; 2],
    buffer_generation: u64,
    width: u32,
    height: u32,
    configured: bool,
    pending: bool,
    frame_callback: bool,
    redraw_pending: bool,
    applied_scale: Option<(u32, u32, i32, bool)>,
    background_cache: background::BackgroundCache,
    blur_cache: Option<background::BlurCache>,
    control_cache: Option<Rc<Pixmap>>,
    control_cache_valid: bool,
    control_layout: Option<ControlLayout>,
    volume_cache: Option<Rc<Pixmap>>,
    brightness_cache: Option<Rc<Pixmap>>,
    keyboard_cache: Option<Rc<Pixmap>>,
    textures: render::LockTextures,
}

fn write_lock_canvas_rects(
    surface: &mut LockSurface,
    buffer_index: usize,
    pixmap: &Pixmap,
    rects: &[render::RectPx],
) -> bool {
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let stride = width.max(0) as usize * 4;
    let Some(canvas) = surface.buffers.canvas(buffer_index, &mut surface.pool) else {
        return false;
    };
    if canvas.len() < stride.saturating_mul(height.max(0) as usize) {
        return false;
    }
    let src = pixmap.data();
    for rect in rects {
        let Some(rect) = rect.clamped(width.max(0) as u32, height.max(0) as u32) else {
            continue;
        };
        let x0 = rect.x as usize;
        let x1 = rect.right() as usize;
        for row in rect.y..rect.bottom() {
            let start = row as usize * stride + x0 * 4;
            let end = row as usize * stride + x1 * 4;
            let src_row = &src[start..end];
            let dst_row = &mut canvas[start..end];
            for (dst, px) in dst_row.chunks_exact_mut(4).zip(src_row.chunks_exact(4)) {
                let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
                let swapped = (v & 0xFF00_FF00)
                    | ((v & 0x00FF_0000) >> 16)
                    | ((v & 0x0000_00FF) << 16);
                dst.copy_from_slice(&swapped.to_le_bytes());
            }
        }
    }
    true
}

fn write_lock_canvas(
    surface: &mut LockSurface,
    buffer_index: usize,
    pixmap: &Pixmap,
) -> bool {
    let full = render::full_rect(pixmap.width(), pixmap.height());
    write_lock_canvas_rects(surface, buffer_index, pixmap, &[full])
}

pub(crate) struct LockRuntime {
    manager: Option<ExtSessionLockManagerV1>,
    state: SessionState,
    lock: Option<(u64, ExtSessionLockV1)>,
    surfaces: Vec<LockSurface>,
    retry_deadline: Option<Instant>,
    backoff: Duration,
    pub(crate) ui: UiSession,
    auth: AuthState,
    username: String,
    avatar: Option<Rc<Pixmap>>,
    avatar_key: Option<(String, u32)>,
    avatar_pending_key: Option<(String, u32)>,
    avatar_generation: u64,
    logo: Option<Rc<Pixmap>>,
    wake_guard: WakeGuard,
    daemon_wake_guard: bool,
    last_activity_sent: Option<Instant>,
    focused_output: Option<u32>,
    last_clock: String,
    cursor_hidden: bool,
    background: background::LockBackground,
    pub(crate) control: ControlCenter,
    control_sliders: SliderQueue,
    control_scan_active: bool,
    control_scan_last: Instant,
    control_was_animating: bool,
    hover: Option<LockHit>,
    top_pressed: Option<LockHit>,
    power: power::PowerMenu,
    power_pressed: Option<usize>,
    pub(crate) volume_osd: VolumeOsd,
    volume_pressed: bool,
    pub(crate) brightness_osd: BrightnessOsd,
    brightness_pressed: bool,
    pub(crate) keyboard_osd: KeyboardBrightnessOsd,
    keyboard_pressed: bool,
    next_texture_base: u64,
}

impl LockRuntime {
    pub(crate) fn new(manager: Option<ExtSessionLockManagerV1>) -> Self {
        Self {
            manager,
            state: SessionState::default(),
            lock: None,
            surfaces: Vec::new(),
            retry_deadline: None,
            backoff: RETRY_MIN,
            ui: UiSession::default(),
            auth: AuthState::default(),
            username: auth::username(),
            avatar: None,
            avatar_key: None,
            avatar_pending_key: None,
            avatar_generation: 0,
            logo: sharkshell_logo(),
            wake_guard: WakeGuard::default(),
            daemon_wake_guard: false,
            last_activity_sent: None,
            focused_output: None,
            last_clock: String::new(),
            cursor_hidden: false,
            background: background::LockBackground::default(),
            control: ControlCenter::default(),
            control_sliders: SliderQueue::new(super::control_sequence_seed()),
            control_scan_active: false,
            control_scan_last: Instant::now(),
            control_was_animating: false,
            hover: None,
            top_pressed: None,
            power: power::PowerMenu::default(),
            power_pressed: None,
            volume_osd: VolumeOsd::new(Instant::now()),
            volume_pressed: false,
            brightness_osd: BrightnessOsd::new(Instant::now()),
            brightness_pressed: false,
            keyboard_osd: KeyboardBrightnessOsd::new(Instant::now()),
            keyboard_pressed: false,
            next_texture_base: 16,
        }
    }
}

fn dim_target(state: &DaemonState) -> f32 {
    if state.idle_dimmed {
        (1.0 - state.idle_dim_ratio as f32).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl App {
    pub(super) fn lock_sync_state(&mut self, qh: &QueueHandle<App>) {
        if self.state.locked {
            if let Some(generation) = self.lock.state.request_lock() {
                self.lock.retry_deadline = None;
                self.lock_begin_request(qh, generation);
            }
        } else if let Some((generation, action)) = self.lock.state.request_unlock() {
            self.lock_apply_unlock(qh, generation, action);
        }
    }

    fn lock_begin_request(&mut self, qh: &QueueHandle<App>, generation: u64) {
        let Some(manager) = self.lock.manager.clone() else {
            eprintln!("sharkshelld: ext_session_lock_manager_v1 unavailable; cannot lock session");
            self.lock.state.abort_request();
            self.state.locked = false;
            send_daemon(json!({
                "op": "ui.lock",
                "locked": false
            }));
            return;
        };
        let lock = manager.lock(qh, ());
        self.lock.lock = Some((generation, lock));
        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        for output in outputs {
            self.lock_create_surface(qh, &output);
        }
    }

    fn lock_apply_unlock(&mut self, _qh: &QueueHandle<App>, generation: u64, action: LockAction) {
        if let Some((stored, lock)) = self.lock.lock.take() {
            if stored == generation {
                match action {
                    LockAction::UnlockAndDestroy => lock.unlock_and_destroy(),
                    LockAction::DestroyLock => lock.destroy(),
                }
            } else {
                self.lock.lock = Some((stored, lock));
            }
        }
        self.lock_destroy_surfaces();
        self.lock.state.complete_unlock();
        self.lock.retry_deadline = None;
        self.lock.backoff = RETRY_MIN;
        self.lock_reset_ui_for_unlock();
    }

    pub(super) fn lock_after_auth(&mut self, qh: &QueueHandle<App>) {
        if self.lock.state.phase() == LockPhase::Unlocked {
            return;
        }
        let Some((generation, action)) = self.lock.state.request_unlock() else {
            return;
        };
        self.lock_apply_unlock(qh, generation, action);
        send_daemon(json!({
            "op": "ui.lock",
            "locked": false
        }));
    }

    fn lock_reset_ui_for_lock(&mut self, now: Instant) {
        self.lock.ui.reset_for_lock(now);
        self.lock.auth.cancel();
        self.lock.wake_guard.reset();
        self.lock_reset_control();
        self.lock.focused_output = None;
        self.lock.daemon_wake_guard = self.state.idle_wake_guard;
        self.lock
            .ui
            .set_dim_target(dim_target(&self.state), now, false);
        self.lock.cursor_hidden = false;
        self.lock.last_clock = self.clock_text.chars().take(5).collect();
        self.lock_flush_force_close_power();
        self.lock_refresh_avatar();
        let _ = self.lock_sync_background(now);
    }

    fn lock_reset_ui_for_unlock(&mut self) {
        self.lock.ui.reset_for_unlock();
        self.lock.auth.cancel();
        self.lock.wake_guard.reset();
        self.lock_reset_control();
        self.lock.focused_output = None;
        self.lock.daemon_wake_guard = false;
        self.lock.cursor_hidden = false;
        self.lock_flush_force_close_power();
    }

    pub(super) fn lock_locked(&self) -> bool {
        self.lock.state.phase() == LockPhase::Locked
    }

    pub(super) fn lock_sync_background(&mut self, now: Instant) -> bool {
        let locked = self.lock_locked();
        let content_shown = self.lock.ui.content_shown();
        let output_visible = !self.lock.surfaces.is_empty();
        let tx = self.event_tx.clone();
        let changed = self
            .lock
            .background
            .sync(&self.state, content_shown, locked, output_visible, now, &tx);
        self.lock_refresh_prewarm();
        changed
    }

    fn lock_prewarm_targets(&self) -> Vec<(u32, u32)> {
        let mut targets = Vec::new();
        for output in self.output_state.outputs() {
            let configured = self.lock.surfaces.iter().find_map(|surface| {
                if surface.output != output
                    || !surface.configured
                    || surface.width == 0
                    || surface.height == 0
                {
                    return None;
                }
                let scale = surface.scale.render_scale();
                let px_w = (surface.width as f32 * scale).round().max(1.0) as u32;
                let px_h = (surface.height as f32 * scale).round().max(1.0) as u32;
                Some((px_w, px_h))
            });
            let size = configured.or_else(|| {
                let info = self.output_state.info(&output)?;
                let (logical_w, logical_h) = info.logical_size?;
                if logical_w <= 0 || logical_h <= 0 {
                    return None;
                }
                let fallback = info.scale_factor.max(1) as f32;
                let scale = self
                    .surfaces
                    .iter()
                    .find(|surface| surface.output == output)
                    .map(|surface| surface.scale.render_scale())
                    .filter(|scale| scale.is_finite() && *scale > 0.0)
                    .unwrap_or(fallback);
                let px_w = (logical_w as f32 * scale).round().max(1.0) as u32;
                let px_h = (logical_h as f32 * scale).round().max(1.0) as u32;
                Some((px_w, px_h))
            });
            if let Some(size) = size {
                targets.push(size);
            }
        }
        targets.sort_unstable();
        targets.dedup();
        targets
    }

    pub(super) fn lock_refresh_prewarm(&mut self) {
        let targets = self.lock_prewarm_targets();
        let tx = self.event_tx.clone();
        self.lock
            .background
            .sync_prewarm(&self.state, &targets, &tx);
    }

    pub(super) fn lock_handle_blur_prewarmed(
        &mut self,
        generation: u64,
        key: background::PrewarmBlurKey,
        result: Option<Pixmap>,
    ) {
        self.lock
            .background
            .on_blur_prewarmed(generation, key, result);
    }

    pub(super) fn lock_handle_media_loaded(
        &mut self,
        generation: u64,
        result: Result<LoadedMedia, String>,
    ) {
        let now = Instant::now();
        let changed = self
            .lock
            .background
            .on_media_loaded(generation, result, &self.state);
        let _ = self.lock_sync_background(now);
        if changed {
            self.lock_redraw_all();
        }
    }

    pub(super) fn lock_handle_video_frame(
        &mut self,
        generation: u64,
        width: u32,
        height: u32,
        data: Vec<u8>,
    ) {
        if !self.lock_locked() {
            return;
        }
        let now = Instant::now();
        let paused = self
            .lock
            .background
            .liquid_wallpaper_paused(&self.state);
        let content_shown = self.lock.ui.content_shown();
        if self.lock.background.on_video_frame(
            generation,
            width,
            height,
            data,
            paused,
            &self.state,
            content_shown,
            now,
        ) {
            self.lock_redraw_all();
        }
    }

    pub(super) fn lock_handle_video_exit(&mut self, generation: u64) {
        if self.lock.background.on_video_exit(generation) {
            self.lock_redraw_all();
        }
    }

    pub(super) fn lock_handle_cover_loaded(
        &mut self,
        generation: u64,
        path: String,
        result: Result<Pixmap, String>,
    ) {
        let now = Instant::now();
        let changed = self
            .lock
            .background
            .on_cover_loaded(generation, path, result);
        let _ = self.lock_sync_background(now);
        if changed {
            self.lock_redraw_all();
        }
    }

    fn lock_flush_force_close_power(&mut self) {
        if self.lock.ui.take_force_close_power() {
            send_daemon(json!({"op": "ui.power.forceClose"}));
        }
    }

    fn lock_refresh_avatar(&mut self) -> bool {
        let mut max_scale = 1.0_f32;
        for surface in &self.lock.surfaces {
            max_scale = max_scale.max(surface.scale.render_scale());
        }
        if self.lock.surfaces.is_empty() {
            let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
            for output in outputs {
                if let Some(info) = self.output_state.info(&output) {
                    max_scale = max_scale.max(info.scale_factor.max(1) as f32);
                }
            }
        }
        let target_px = ((input::AVATAR_SIZE * max_scale.ceil()) as u32).clamp(96, 512);
        let path = self.state.avatar_path.clone();
        let key = (path.clone(), target_px);
        if self.lock.avatar_key.as_ref() == Some(&key)
            || self.lock.avatar_pending_key.as_ref() == Some(&key)
        {
            return false;
        }
        self.lock.avatar_generation = self.lock.avatar_generation.wrapping_add(1);
        let generation = self.lock.avatar_generation;
        if path.is_empty() {
            self.lock.avatar_pending_key = None;
            let changed = self.lock.avatar.take().is_some();
            self.lock.avatar_key = Some(key);
            return changed;
        }
        let mut changed = false;
        if self
            .lock
            .avatar_key
            .as_ref()
            .is_some_and(|(current, _)| current != &path)
        {
            self.lock.avatar_key = None;
            if self.lock.avatar.take().is_some() {
                changed = true;
            }
        }
        self.lock.avatar_pending_key = Some(key.clone());
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            let result = decode_pixmap_file_cover(Path::new(&path), target_px);
            let _ = tx.send(super::AppEvent::LockAvatarLoaded(generation, key, result));
        });
        changed
    }

    pub(super) fn lock_handle_avatar_loaded(
        &mut self,
        generation: u64,
        key: (String, u32),
        result: Option<Pixmap>,
    ) {
        if generation != self.lock.avatar_generation {
            return;
        }
        if self.lock.avatar_pending_key.as_ref() != Some(&key) {
            return;
        }
        self.lock.avatar_pending_key = None;
        self.lock.avatar = result.map(Rc::new);
        self.lock.avatar_key = Some(key);
        if self.lock_locked() && !self.lock.surfaces.is_empty() {
            self.lock_redraw_all();
        }
    }

    pub(super) fn lock_sync_daemon_ui(&mut self, now: Instant, animate: bool) -> bool {
        let guard = self.state.idle_wake_guard
            || self.state.idle_screen_is_off
            || self.state.idle_wake_held;
        let was_guard = self.lock.daemon_wake_guard;
        let mut redraw = false;
        if guard != was_guard {
            self.lock.wake_guard.reset();
            self.lock.daemon_wake_guard = guard;
            if was_guard
                && !guard
                && self.lock_locked()
                && !self.lock.ui.content_shown()
                && self.lock.ui.wake(now)
            {
                redraw = true;
            }
        }
        if self.lock_sync_background(now) {
            redraw = true;
        }
        if self
            .lock
            .ui
            .set_dim_target(dim_target(&self.state), now, animate)
        {
            redraw = true;
        }
        if !self.lock.surfaces.is_empty() && self.lock_refresh_avatar() {
            redraw = true;
        }
        redraw
    }

    fn lock_on_locked(&mut self, qh: &QueueHandle<App>, proxy: &ExtSessionLockV1) {
        let matched = self
            .lock
            .lock
            .as_ref()
            .and_then(|(generation, lock)| (lock == proxy).then_some(*generation));
        let Some(generation) = matched else {
            return;
        };
        if self.lock.state.on_locked(generation).is_none() {
            return;
        }
        self.lock.retry_deadline = None;
        self.lock.backoff = RETRY_MIN;
        self.lock_reset_ui_for_lock(Instant::now());
        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        for output in outputs {
            self.lock_create_surface(qh, &output);
        }
        self.lock_redraw_all();
    }

    fn lock_on_finished(&mut self, qh: &QueueHandle<App>, proxy: &ExtSessionLockV1) {
        let matched = self
            .lock
            .lock
            .as_ref()
            .and_then(|(generation, lock)| (lock == proxy).then_some(*generation));
        let Some(generation) = matched else {
            return;
        };
        let was_locked = self.lock.state.phase() == LockPhase::Locked;
        let retry = self.lock.state.on_finished(generation);
        if let Some((stored, lock)) = self.lock.lock.take() {
            if stored == generation {
                if was_locked {
                    lock.unlock_and_destroy();
                } else {
                    lock.destroy();
                }
            } else {
                self.lock.lock = Some((stored, lock));
            }
        }
        self.lock_destroy_surfaces();
        if retry {
            self.lock.background.reset();
            eprintln!("sharkshelld: session lock finished before unlock; retrying");
            let wait = self.lock.backoff;
            self.lock.retry_deadline = Some(Instant::now() + wait);
            self.lock.backoff = (wait * 2).min(RETRY_MAX);
        } else {
            self.lock.retry_deadline = None;
            if self.lock.state.phase() == LockPhase::Unlocking {
                self.lock.state.complete_unlock();
            }
            self.lock_reset_ui_for_unlock();
        }
        let _ = qh;
    }

    fn lock_retry_request(&mut self, qh: &QueueHandle<App>) {
        if !self.state.locked || !self.lock.state.desired_locked() {
            return;
        }
        if let Some(generation) = self.lock.state.take_retry() {
            self.lock_begin_request(qh, generation);
        }
    }

    fn lock_create_surface(&mut self, qh: &QueueHandle<App>, output: &wl_output::WlOutput) {
        if self
            .lock
            .surfaces
            .iter()
            .any(|surface| &surface.output == output)
        {
            return;
        }
        let Some(lock) = self.lock.lock.as_ref().map(|(_, lock)| lock.clone()) else {
            return;
        };
        let info = self.output_state.info(output);
        let output_scale = info
            .as_ref()
            .map(|info| info.scale_factor)
            .unwrap_or(1)
            .max(1);
        let surface = self.compositor_state.create_surface(qh);
        let scale = self.create_scale_state(&surface, qh, output_scale);
        let lock_surface = lock.get_lock_surface(&surface, output, qh, ());
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            lock_surface.destroy();
            surface.destroy();
            return;
        };
        self.lock.state.add_output(output.id().protocol_id());
        let texture_base = self.lock.next_texture_base;
        self.lock.next_texture_base = texture_base.wrapping_add(16).max(16);
        self.lock.surfaces.push(LockSurface {
            output: output.clone(),
            lock_surface,
            surface,
            scale,
            pool,
            buffers: SurfaceBuffers::new_dmabuf(),
            frame_state: render::FrameState::default(),
            redraw_mode: render::RedrawMode::Full,
            slot_frames: [0; 2],
            buffer_generation: u64::MAX,
            width: 0,
            height: 0,
            configured: false,
            pending: false,
            frame_callback: false,
            redraw_pending: false,
            applied_scale: None,
            background_cache: background::BackgroundCache::default(),
            blur_cache: None,
            control_cache: None,
            control_cache_valid: false,
            control_layout: None,
            volume_cache: None,
            brightness_cache: None,
            keyboard_cache: None,
            textures: render::LockTextures::new(texture_base),
        });
        let _ = self.lock_sync_background(Instant::now());
    }

    fn lock_destroy_surfaces(&mut self) {
        for surface in self.lock.surfaces.drain(..) {
            if let Some(fractional) = surface.scale.fractional.as_ref() {
                fractional.destroy();
            }
            if let Some(viewport) = surface.scale.viewport.as_ref() {
                viewport.destroy();
            }
            surface.lock_surface.destroy();
            surface.surface.destroy();
        }
        self.lock.focused_output = None;
        let _ = self.lock_sync_background(Instant::now());
    }

    pub(super) fn lock_output_added(&mut self, qh: &QueueHandle<App>, output: &wl_output::WlOutput) {
        let id = output.id().protocol_id();
        self.lock.state.add_output(id);
        if self.lock.state.accepts_surfaces() {
            self.lock_create_surface(qh, output);
        }
    }

    pub(super) fn lock_output_removed(&mut self, output: &wl_output::WlOutput) {
        let id = output.id().protocol_id();
        self.lock.state.remove_output(id);
        if self.lock.focused_output == Some(id) {
            self.lock.focused_output = None;
        }
        if let Some(index) = self
            .lock
            .surfaces
            .iter()
            .position(|surface| &surface.output == output)
        {
            let surface = self.lock.surfaces.remove(index);
            if let Some(fractional) = surface.scale.fractional.as_ref() {
                fractional.destroy();
            }
            if let Some(viewport) = surface.scale.viewport.as_ref() {
                viewport.destroy();
            }
            surface.lock_surface.destroy();
            surface.surface.destroy();
        }
        let _ = self.lock_sync_background(Instant::now());
    }

    pub(super) fn lock_output_updated(&mut self, output: &wl_output::WlOutput) -> bool {
        let Some(info) = self.output_state.info(output) else {
            return false;
        };
        let mut changed = false;
        for surface in &mut self.lock.surfaces {
            if &surface.output == output && surface.scale.set_output_scale(info.scale_factor) {
                changed = true;
            }
        }
        if changed {
            self.lock_refresh_avatar();
            self.lock_redraw_all();
        }
        changed
    }

    pub(super) fn lock_fractional_scale_changed(&mut self) {
        self.lock_refresh_avatar();
        self.lock_redraw_all();
        self.lock_refresh_prewarm();
    }

    fn lock_mark_redraw(&mut self, mode: render::RedrawMode) {
        for surface in &mut self.lock.surfaces {
            if !surface.redraw_pending || mode == render::RedrawMode::Full {
                surface.redraw_mode = mode;
            }
            surface.redraw_pending = true;
        }
    }

    pub(super) fn lock_redraw_all(&mut self) {
        for surface in &mut self.lock.surfaces {
            surface.control_cache_valid = false;
        }
        self.lock_mark_redraw(render::RedrawMode::Full);
    }

    fn lock_redraw_all_keep_control(&mut self) {
        self.lock_mark_redraw(render::RedrawMode::Full);
    }

    fn lock_redraw_partial(&mut self) {
        self.lock_mark_redraw(render::RedrawMode::Partial);
    }

    fn lock_redraw_control(&mut self) {
        for surface in &mut self.lock.surfaces {
            surface.control_cache_valid = false;
        }
        self.lock_mark_redraw(render::RedrawMode::Partial);
    }

    pub(super) fn lock_frame(&mut self, surface: &WlSurface) {
        if let Some(lock_surface) = self
            .lock
            .surfaces
            .iter_mut()
            .find(|candidate| &candidate.surface == surface)
        {
            lock_surface.frame_callback = false;
        }
    }

    pub(super) fn lock_flush_redraws(&mut self, qh: &QueueHandle<App>) {
        for index in 0..self.lock.surfaces.len() {
            let ready = self.lock.surfaces.get(index).is_some_and(|surface| {
                surface.configured
                    && surface.width > 0
                    && surface.height > 0
                    && surface.redraw_pending
                    && !surface.frame_callback
            });
            if ready {
                self.lock_redraw_surface(qh, index);
            }
        }
    }

    pub(super) fn lock_redraw_surface(&mut self, qh: &QueueHandle<App>, index: usize) -> bool {
        let Some((logical_w, logical_h, scale, px_w, px_h)) =
            self.lock.surfaces.get(index).and_then(|surface| {
                if !surface.configured || surface.width == 0 || surface.height == 0 {
                    None
                } else {
                    let scale = surface.scale.render_scale();
                    let logical_w = surface.width.max(1);
                    let logical_h = surface.height.max(1);
                    let px_w = (logical_w as f32 * scale).round().max(1.0) as u32;
                    let px_h = (logical_h as f32 * scale).round().max(1.0) as u32;
                    Some((logical_w, logical_h, scale, px_w, px_h))
                }
            })
        else {
            return false;
        };
        if self
            .lock
            .surfaces
            .get(index)
            .is_some_and(|surface| surface.frame_callback)
        {
            if let Some(surface) = self.lock.surfaces.get_mut(index) {
                surface.redraw_pending = true;
            }
            return false;
        }
        let now = Instant::now();
        let background_changed = self.lock_sync_background(now);
        let (buffer_index, want_gpu, mode, partial_ready) = {
            let Some(surface) = self.lock.surfaces.get_mut(index) else {
                return false;
            };
            match surface.buffers.acquire(&mut surface.pool, px_w, px_h) {
                Some(buffer_index) => {
                    let generation = surface.buffers.slot_generation();
                    if generation != surface.buffer_generation {
                        surface.buffer_generation = generation;
                        surface.slot_frames = [0; 2];
                        surface.redraw_mode = render::RedrawMode::Full;
                    }
                    let mode = if background_changed {
                        render::RedrawMode::Full
                    } else {
                        surface.redraw_mode
                    };
                    (
                        buffer_index,
                        surface.buffers.uses_dmabuf(),
                        mode,
                        surface.buffers.partial_ready(buffer_index),
                    )
                }
                None => {
                    surface.pending = true;
                    return false;
                }
            }
        };
        let (
            mut frame_state,
            slot_frame,
            mut background_cache,
            mut blur_cache,
            mut control_cache,
            mut control_cache_valid,
            mut control_layout,
            mut volume_cache,
            mut brightness_cache,
            mut keyboard_cache,
            mut textures,
        ) = self
            .lock
            .surfaces
            .get_mut(index)
            .map(|surface| {
                let textures = std::mem::replace(
                    &mut surface.textures,
                    render::LockTextures::new(0),
                );
                (
                    std::mem::take(&mut surface.frame_state),
                    surface.slot_frames[buffer_index],
                    std::mem::take(&mut surface.background_cache),
                    surface.blur_cache.take(),
                    surface.control_cache.take(),
                    surface.control_cache_valid,
                    surface.control_layout.take(),
                    surface.volume_cache.take(),
                    surface.brightness_cache.take(),
                    surface.keyboard_cache.take(),
                    textures,
                )
            })
            .unwrap_or((
                render::FrameState::default(),
                0,
                background::BackgroundCache::default(),
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                render::LockTextures::new(0),
            ));
        let scene = render::LockScene {
            width: logical_w as f32,
            height: logical_h as f32,
            scale,
            now,
            state: &self.state,
            battery: &self.battery,
            ui: &self.lock.ui,
            clock_text: &self.clock_text,
            username: &self.lock.username,
            avatar: self.lock.avatar.as_ref(),
            logo: self.lock.logo.as_ref(),
            hover: self.lock.hover,
            fonts: &self.fonts,
            icons: &mut self.icons,
            background: &self.lock.background,
            background_cache: &mut background_cache,
            blur_cache: &mut blur_cache,
            control: &mut self.lock.control,
            control_cache: &mut control_cache,
            control_cache_valid: &mut control_cache_valid,
            control_layout: &mut control_layout,
            power: &mut self.lock.power,
            volume_osd: &mut self.lock.volume_osd,
            volume_cache: &mut volume_cache,
            brightness_osd: &mut self.lock.brightness_osd,
            brightness_cache: &mut brightness_cache,
            keyboard_osd: &mut self.lock.keyboard_osd,
            keyboard_cache: &mut keyboard_cache,
            textures: &mut textures,
        };
        let rendered = render::render_lock_scene(
            scene,
            &mut frame_state,
            px_w,
            px_h,
            want_gpu,
            mode,
        );
        let render::LockRenderResult { render, full } = rendered;
        let frame_number = frame_state.frame_number();
        let slot_damage = frame_state.damage_since(slot_frame, px_w, px_h);
        let full_buffer = full || slot_damage.is_none() || !partial_ready;
        let update_rects = match slot_damage {
            Some(rects) if !full_buffer => rects,
            _ => vec![render::full_rect(px_w, px_h)],
        };
        let rect_tuples: Vec<(i32, i32, u32, u32)> = update_rects
            .iter()
            .map(|rect| {
                (
                    rect.x,
                    rect.y,
                    rect.w.max(0) as u32,
                    rect.h.max(0) as u32,
                )
            })
            .collect();
        let wrote = match render {
            render::LockRender::Gpu(gpu_scene) => {
                if let Some(surface) = self.lock.surfaces.get_mut(index) {
                    let rendered = if full_buffer {
                        surface.buffers.render_scene(buffer_index, &gpu_scene)
                    } else {
                        surface
                            .buffers
                            .render_scene_partial(buffer_index, &gpu_scene, &rect_tuples)
                    };
                    if rendered {
                        true
                    } else {
                        let mut pixmap = Pixmap::new(px_w, px_h)
                            .unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
                        pixmap.fill(tiny_skia::Color::TRANSPARENT);
                        crate::gpu::draw_scene(&gpu_scene, &mut pixmap);
                        write_lock_canvas(surface, buffer_index, &pixmap)
                    }
                } else {
                    false
                }
            }
            render::LockRender::Cpu => {
                if let (Some(pixmap), Some(surface)) =
                    (frame_state.frame(), self.lock.surfaces.get_mut(index))
                {
                    if full_buffer || surface.buffers.uses_dmabuf() {
                        write_lock_canvas(surface, buffer_index, pixmap)
                    } else {
                        write_lock_canvas_rects(surface, buffer_index, pixmap, &update_rects)
                    }
                } else {
                    false
                }
            }
        };
        if let Some(surface) = self.lock.surfaces.get_mut(index) {
            surface.frame_state = frame_state;
            surface.background_cache = background_cache;
            surface.blur_cache = blur_cache;
            surface.control_cache = control_cache;
            surface.control_cache_valid = control_cache_valid;
            surface.control_layout = control_layout;
            surface.volume_cache = volume_cache;
            surface.brightness_cache = brightness_cache;
            surface.keyboard_cache = keyboard_cache;
            surface.textures = textures;
        }
        if !wrote {
            if let Some(surface) = self.lock.surfaces.get_mut(index) {
                surface.pending = true;
            }
            return false;
        }
        let Some(surface) = self.lock.surfaces.get_mut(index) else {
            return false;
        };
        let scale_key = (
            logical_w,
            logical_h,
            surface.scale.scale_factor.max(1),
            surface.scale.viewport.is_some(),
        );
        if surface.applied_scale != Some(scale_key) {
            if let Some(viewport) = surface.scale.viewport.as_ref() {
                viewport.set_destination(logical_w as i32, logical_h as i32);
                surface.surface.set_buffer_scale(1);
            } else {
                surface.surface.set_buffer_scale(scale_key.2);
            }
            surface.applied_scale = Some(scale_key);
        }
        if full_buffer {
            surface.surface.damage_buffer(0, 0, px_w as i32, px_h as i32);
        } else {
            for rect in &update_rects {
                if rect.w > 0 && rect.h > 0 {
                    surface
                        .surface
                        .damage_buffer(rect.x, rect.y, rect.w, rect.h);
                }
            }
        }
        if !surface.buffers.attach(buffer_index, &surface.surface) {
            surface.pending = true;
            return false;
        }
        surface.slot_frames[buffer_index] = frame_number;
        surface.surface.frame(qh, FrameCallbackData(surface.surface.clone()));
        surface.frame_callback = true;
        surface.surface.commit();
        surface.pending = false;
        surface.redraw_pending = false;
        surface.redraw_mode = render::RedrawMode::Full;
        true
    }

    fn lock_on_configure(
        &mut self,
        qh: &QueueHandle<App>,
        proxy: &ExtSessionLockSurfaceV1,
        serial: u32,
        width: u32,
        height: u32,
    ) {
        let Some(index) = self
            .lock
            .surfaces
            .iter()
            .position(|surface| &surface.lock_surface == proxy)
        else {
            return;
        };
        let output = self.lock.surfaces[index].output.clone();
        let output_scale = self
            .output_state
            .info(&output)
            .map(|info| info.scale_factor)
            .unwrap_or(1)
            .max(1);
        let surface = &mut self.lock.surfaces[index];
        surface.lock_surface.ack_configure(serial);
        surface.scale.set_output_scale(output_scale);
        surface.width = width.max(1);
        surface.height = height.max(1);
        surface.configured = true;
        surface.pending = false;
        surface.redraw_pending = true;
        surface.redraw_mode = render::RedrawMode::Full;
        surface.slot_frames = [0; 2];
        surface.control_cache_valid = false;
        if self.lock_refresh_avatar() {
            self.lock_redraw_all();
        }
        self.lock_refresh_prewarm();
        self.lock_flush_redraws(qh);
    }

    fn lock_reset_control(&mut self) {
        self.lock.ui.close_menu_immediate();
        self.lock.control.set_active(false);
        self.lock.control.cancel_tile_drag();
        self.lock.control.password_cancel();
        self.lock.control.pressed = None;
        self.lock.control.press_pos = None;
        self.lock.control.hover = None;
        self.lock.control.clear_ripples();
        self.lock.control_sliders.flush_all();
        self.lock.control_scan_active = false;
        self.lock.hover = None;
        self.lock.top_pressed = None;
        self.lock.power.sync(false, false, Instant::now());
        self.lock.power_pressed = None;
        self.lock.volume_osd.reset_hidden(Instant::now());
        self.lock.volume_pressed = false;
        self.lock.brightness_osd.reset_hidden(Instant::now());
        self.lock.brightness_pressed = false;
        self.lock.keyboard_osd.reset_hidden(Instant::now());
        self.lock.keyboard_pressed = false;
    }

    fn apply_lock_osd_outcome(&mut self, outcome: OsdOutcome, _now: Instant) {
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
            super::spawn_volume_sound();
        }
        if outcome.redraw || outcome.destroy_surfaces {
            self.lock_redraw_all();
        }
    }

    pub(crate) fn apply_lock_volume_outcome(&mut self, outcome: OsdOutcome, now: Instant) {
        self.apply_lock_osd_outcome(outcome, now);
    }

    pub(crate) fn apply_lock_brightness_outcome(&mut self, outcome: OsdOutcome, now: Instant) {
        self.apply_lock_osd_outcome(outcome, now);
    }

    pub(crate) fn apply_lock_keyboard_outcome(&mut self, outcome: OsdOutcome, now: Instant) {
        self.apply_lock_osd_outcome(outcome, now);
    }

    fn lock_osd_local(
        &self,
        index: usize,
        x: f32,
        y: f32,
        visible: bool,
        card_rect: (f32, f32, f32, f32),
    ) -> Option<(f32, f32)> {
        let (width, height, _) = self.lock_surface_geometry(index)?;
        if !self.lock.ui.content_shown() || !visible {
            return None;
        }
        let osd_h = super::osd::CARD_HEIGHT + 64.0;
        let origin_x = (width - super::osd::CARD_WIDTH) / 2.0;
        let origin_y = height - osd_h;
        let (_, card_y, card_w, card_h) = card_rect;
        let lx = x - origin_x;
        let ly = y - origin_y - card_y;
        if lx < 0.0 || lx >= card_w || ly < 0.0 || ly >= card_h {
            return None;
        }
        Some((lx, ly))
    }

    fn lock_volume_local(
        &self,
        index: usize,
        x: f32,
        y: f32,
        now: Instant,
    ) -> Option<(f32, f32)> {
        let osd_h = super::osd::CARD_HEIGHT + 64.0;
        let card_rect =
            self.lock
                .volume_osd
                .card_rect(super::osd::CARD_WIDTH, osd_h, now);
        self.lock_osd_local(
            index,
            x,
            y,
            self.lock.volume_osd.visible(now),
            card_rect,
        )
    }

    fn lock_brightness_local(
        &self,
        index: usize,
        x: f32,
        y: f32,
        now: Instant,
    ) -> Option<(f32, f32)> {
        let osd_h = super::osd::CARD_HEIGHT + 64.0;
        let card_rect =
            self.lock
                .brightness_osd
                .card_rect(super::osd::CARD_WIDTH, osd_h, now);
        self.lock_osd_local(
            index,
            x,
            y,
            self.lock.brightness_osd.visible(now),
            card_rect,
        )
    }

    fn lock_keyboard_local(
        &self,
        index: usize,
        x: f32,
        y: f32,
        now: Instant,
    ) -> Option<(f32, f32)> {
        let osd_h = super::osd::CARD_HEIGHT + 64.0;
        let card_rect =
            self.lock
                .keyboard_osd
                .card_rect(super::osd::CARD_WIDTH, osd_h, now);
        self.lock_osd_local(
            index,
            x,
            y,
            self.lock.keyboard_osd.visible(now),
            card_rect,
        )
    }

    fn lock_power_activate(&mut self, kind: power::PowerKind, now: Instant) {
        send_daemon(json!({"op": "ui.power.forceClose"}));
        let command = power::command(kind);
        super::spawn_reap(command);
        let _ = self.lock.ui.wake(now);
        self.lock_redraw_all();
    }

    fn lock_power_key(&mut self, event: &KeyEvent, now: Instant) -> bool {
        if !self.state.ui.power_open || !self.lock.ui.content_shown() {
            return false;
        }
        let _ = self.lock.ui.wake(now);
        if event.keysym == Keysym::Escape {
            send_daemon(json!({"op": "ui.power.requestClose"}));
            self.lock_redraw_all();
            return true;
        }
        let step = if event.keysym == Keysym::Left
            || event.keysym == Keysym::Up
            || (event.keysym == Keysym::ISO_Left_Tab)
        {
            -1
        } else if event.keysym == Keysym::Right
            || event.keysym == Keysym::Down
            || event.keysym == Keysym::Tab
        {
            1
        } else if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if let Some(kind) = self.lock.power.activate_selected() {
                self.lock_power_activate(kind, now);
            }
            return true;
        } else {
            return true;
        };
        let step = if event.keysym == Keysym::Tab && self.modifiers.shift {
            -step
        } else {
            step
        };
        self.lock.power.move_selection(step);
        self.lock_redraw_all();
        true
    }

    fn lock_request_control_scan(&mut self, now: Instant) {
        self.lock.control_scan_last = now;
        if let Some(message) = scan_message(&self.state) {
            send_daemon(message);
            self.lock.control_scan_active = true;
        } else {
            self.lock.control_scan_active = false;
        }
    }

    fn lock_deactivate_control(&mut self, now: Instant) {
        if self.lock.control.slider_dragging.is_some() {
            self.finish_lock_slider_drag(now, true);
        }
        for message in self.lock.control_sliders.flush_all() {
            send_daemon(message);
        }
        self.lock.control.set_active(false);
        self.lock.control.cancel_tile_drag();
        self.lock.control.password_cancel();
        self.lock.control.pressed = None;
        self.lock.control.press_pos = None;
        self.lock.control.hover = None;
        self.lock.control.clear_ripples();
        self.lock.control_scan_active = false;
        self.lock.top_pressed = None;
    }

    fn lock_open_menu(&mut self, now: Instant) {
        if self.state.ui.power_open {
            send_daemon(json!({"op": "ui.power.requestClose"}));
        }
        let changed = self.lock.ui.wake(now);
        let _ = changed;
        self.lock.ui.set_menu_open(true, now);
        self.lock.control.sync_from_daemon(&self.state);
        if self.state.settings_ready {
            self.lock.control.load_tiles(&self.state.settings_data);
        }
        self.lock.control.set_active(true);
        self.lock.control.net_expanded = true;
        self.lock_request_control_scan(now);
        self.lock_redraw_all();
    }

    fn lock_close_menu(&mut self, now: Instant, animate: bool) {
        if !self.lock.ui.menu_open() {
            return;
        }
        if animate {
            self.lock.ui.set_menu_open(false, now);
        } else {
            self.lock.ui.close_menu_immediate();
        }
        self.lock_deactivate_control(now);
        self.lock_redraw_all();
    }

    fn finish_lock_slider_drag(&mut self, now: Instant, cancel: bool) -> bool {
        let Some(id) = self.lock.control.slider_dragging else {
            return false;
        };
        let value = self.lock.control.slider_drag_value.clamp(0.0, 1.0);
        self.lock.control_sliders.queue(id, value, now);
        if cancel {
            self.lock.control.cancel_slider_drag(now);
        } else {
            let target = slider_target(&self.state, id);
            self.lock.control.end_slider_drag(id, target, now);
        }
        self.lock_control_slider_delta(-1);
        true
    }

    fn lock_control_slider_delta(&mut self, delta: i64) {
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
            send_daemon(json!({"op": "ui.power.toggle"}));
        }
    }

    fn lock_apply_control_outcome(
        &mut self,
        outcome: ActionOutcome,
        was_net_expanded: bool,
        now: Instant,
    ) {
        for message in outcome.messages {
            send_daemon(message);
        }
        if outcome.spawn_power {
            send_daemon(json!({"op": "ui.power.toggle"}));
        }
        if !was_net_expanded && self.lock.control.net_expanded {
            self.lock_request_control_scan(now);
        }
        if outcome.spawn_power && self.lock.ui.menu_open() {
            self.lock.ui.set_menu_open(false, now);
            self.lock_deactivate_control(now);
        }
        let _ = self.lock.ui.wake(now);
        self.lock_redraw_all();
    }

    fn lock_surface_geometry(&self, index: usize) -> Option<(f32, f32, f32)> {
        let surface = self.lock.surfaces.get(index)?;
        if !surface.configured || surface.width == 0 || surface.height == 0 {
            return None;
        }
        let scale = surface.scale.render_scale();
        Some((surface.width as f32, surface.height as f32, scale))
    }

    fn lock_control_card_state(
        &self,
        index: usize,
        now: Instant,
    ) -> Option<(ControlLayout, input::Rect)> {
        let (width, height, scale) = self.lock_surface_geometry(index)?;
        let stored = self
            .lock
            .surfaces
            .get(index)
            .and_then(|surface| surface.control_layout.clone());
        let layout = stored.unwrap_or_else(|| {
            self.lock.control.layout_with_max_height(
                &self.state,
                height,
                scale,
                Some(input::LOCK_CARD_MAX_HEIGHT),
            )
        });
        let offset = self.lock.ui.menu_offset(now);
        let card = input::control_card_rect(
            width,
            scale,
            layout.card_width,
            layout.card_height,
            offset,
        );
        let _ = height;
        Some((layout, card))
    }

    fn lock_pointer_motion_ui(
        &mut self,
        conn: &Connection,
        index: usize,
        x: f32,
        y: f32,
        now: Instant,
        force: bool,
    ) {
        let mut redraw = false;
        let hit = if self.lock.ui.content_shown() {
            self.lock_layout_for_surface(index, now)
                .and_then(|layout| layout.hit_at(x, y))
        } else {
            None
        };
        if self.lock.hover != hit {
            self.lock.hover = hit;
            redraw = true;
        }
        let mut pointer = matches!(
            hit,
            Some(LockHit::Language) | Some(LockHit::Quick) | Some(LockHit::PasswordToggle)
        );
        if self.lock.volume_osd.is_dragging() {
            if let Some((lx, _)) = self.lock_volume_local(index, x, y, now) {
                let outcome = self.lock.volume_osd.pointer_motion(lx, &self.state.audio, now);
                if outcome.redraw {
                    redraw = true;
                }
                for message in outcome_messages(&outcome) {
                    send_daemon(message);
                }
                pointer = true;
            }
        } else if let Some((lx, ly)) = self.lock_volume_local(index, x, y, now) {
            if self.lock.volume_osd.hit_at(lx, ly).is_some() {
                pointer = true;
            }
        }
        if self.lock.brightness_osd.is_dragging() {
            if let Some((lx, _)) = self.lock_brightness_local(index, x, y, now) {
                let outcome = self
                    .lock
                    .brightness_osd
                    .pointer_motion(lx, self.state.brightness, now);
                if outcome.redraw {
                    redraw = true;
                }
                for message in outcome_messages(&outcome) {
                    send_daemon(message);
                }
                pointer = true;
            }
        } else if let Some((lx, ly)) = self.lock_brightness_local(index, x, y, now) {
            if self.lock.brightness_osd.hit_at(lx, ly).is_some() {
                pointer = true;
            }
        }
        if self.lock.keyboard_osd.is_dragging() {
            if let Some((lx, _)) = self.lock_keyboard_local(index, x, y, now) {
                let outcome = self
                    .lock
                    .keyboard_osd
                    .pointer_motion(lx, self.state.keyboard_brightness, now);
                if outcome.redraw {
                    redraw = true;
                }
                for message in outcome_messages(&outcome) {
                    send_daemon(message);
                }
                pointer = true;
            }
        } else if let Some((lx, ly)) = self.lock_keyboard_local(index, x, y, now) {
            if self.lock.keyboard_osd.hit_at(lx, ly).is_some() {
                pointer = true;
            }
        }
        if self.state.ui.power_open && self.lock.power.visible() {
            let (width, _, _) = self.lock_surface_geometry(index).unwrap_or((0.0, 0.0, 1.0));
            let count = self.lock.power.entries().len();
            let card = power::card_rect(width, count, self.lock.power.y(now));
            let tile = power::hit(card, count, x, y);
            if self.lock.power.hover != tile {
                self.lock.power.select_hover(tile);
                redraw = true;
            }
            if tile.is_some() {
                pointer = true;
            }
        }
        if self.lock.ui.menu_open() {
            if let Some((layout, card)) = self.lock_control_card_state(index, now) {
                let cx = x - card.x;
                let cy = y - card.y;
                let inside = input::control_card_local(card, x, y).is_some();
                if self.lock.control.slider_dragging.is_some() {
                    if let Some(id) = self.lock.control.slider_dragging {
                        if let Some(value) = layout.slider_fraction(id, cx) {
                            let before = self.lock.control.slider_drag_value;
                            self.lock.control.update_slider_drag(value);
                            if (self.lock.control.slider_drag_value - before).abs() > 0.0001 {
                                self.lock.control_sliders.queue(
                                    id,
                                    self.lock.control.slider_drag_value,
                                    now,
                                );
                                redraw = true;
                            }
                        }
                    }
                    pointer = true;
                } else if self.lock.control.drag_tile.is_some() {
                    let before = (
                        self.lock.control.drag_pointer,
                        self.lock.control.drag_target_slot,
                    );
                    self.lock.control.update_tile_drag(
                        cx,
                        cy,
                        layout.tile_slot_size,
                        layout.tile_step - layout.tile_slot_size,
                    );
                    if before
                        != (
                            self.lock.control.drag_pointer,
                            self.lock.control.drag_target_slot,
                        )
                    {
                        redraw = true;
                    }
                    pointer = true;
                } else {
                    let mut dragging = false;
                    if self.lock.control.editing {
                        let tile_drag = match self.lock.control.pressed.as_ref() {
                            Some(ControlHit::TileDrag(id)) => Some(*id),
                            _ => None,
                        };
                        if let (Some(id), Some((press_x, press_y))) =
                            (tile_drag, self.lock.control.press_pos)
                        {
                            if drag_passed_threshold(cx - press_x, cy - press_y) {
                                self.lock.control.begin_tile_drag(id, press_x, press_y);
                                self.lock.control.update_tile_drag(
                                    cx,
                                    cy,
                                    layout.tile_slot_size,
                                    layout.tile_step - layout.tile_slot_size,
                                );
                                self.lock.control.hover = None;
                                redraw = true;
                                pointer = true;
                                dragging = true;
                            }
                        }
                    }
                    if !dragging {
                        let control_hit = if inside {
                            layout.hit_at(cx, cy)
                        } else {
                            None
                        };
                        if self.lock.control.hover != control_hit {
                            self.lock.control.hover = control_hit.clone();
                            redraw = true;
                        }
                        if control_hit.is_some() {
                            pointer = true;
                        }
                    }
                }
            } else if self.lock.control.hover.is_some() {
                self.lock.control.hover = None;
                redraw = true;
            }
        }
        let _ = pointer;
        self.lock_update_cursor(conn, force);
        if redraw {
            self.lock_redraw_all();
        }
    }

    fn lock_pointer_press(
        &mut self,
        index: usize,
        x: f32,
        y: f32,
        now: Instant,
    ) {
        let menu_open = self.lock.ui.menu_open();
        let lock_hit = if self.lock.ui.content_shown() {
            self.lock_layout_for_surface(index, now)
                .and_then(|layout| layout.hit_at(x, y))
        } else {
            None
        };
        self.lock.top_pressed = None;
        if let Some((lx, ly)) = self.lock_brightness_local(index, x, y, now) {
            if self.lock.brightness_osd.hit_at(lx, ly).is_some() {
                let outcome = self
                    .lock
                    .brightness_osd
                    .pointer_press(lx, ly, self.state.brightness, now);
                self.lock.brightness_pressed = true;
                self.apply_lock_brightness_outcome(outcome, now);
                return;
            }
        }
        if let Some((lx, ly)) = self.lock_keyboard_local(index, x, y, now) {
            if self.lock.keyboard_osd.hit_at(lx, ly).is_some() {
                let outcome = self.lock.keyboard_osd.pointer_press(
                    lx,
                    ly,
                    self.state.keyboard_brightness,
                    now,
                );
                self.lock.keyboard_pressed = true;
                self.apply_lock_keyboard_outcome(outcome, now);
                return;
            }
        }
        if let Some((lx, ly)) = self.lock_volume_local(index, x, y, now) {
            if self.lock.volume_osd.hit_at(lx, ly).is_some() {
                let outcome = self.lock.volume_osd.pointer_press(lx, ly, &self.state.audio, now);
                self.lock.volume_pressed = true;
                self.apply_lock_volume_outcome(outcome, now);
                return;
            }
        }
        if self.state.ui.power_open && self.lock.power.visible() {
            let (width, _, _) = self.lock_surface_geometry(index).unwrap_or((0.0, 0.0, 1.0));
            let count = self.lock.power.entries().len();
            let card = power::card_rect(width, count, self.lock.power.y(now));
            if power::outside_click(card, x, y) {
                send_daemon(json!({"op": "ui.power.requestClose"}));
            } else if let Some(tile) = power::hit(card, count, x, y) {
                self.lock.power.select_hover(Some(tile));
                self.lock.power.selected = tile;
                self.lock.power_pressed = Some(tile);
                self.lock_redraw_all();
            }
            return;
        }
        if menu_open {
            let quick = self
                .lock_layout_for_surface(index, now)
                .map(|layout| layout.quick)
                .unwrap_or_default();
            if let Some((layout, card)) = self.lock_control_card_state(index, now) {
                if input::menu_backdrop_click(true, card, quick, x, y) {
                    self.lock_close_menu(now, true);
                } else if let Some((cx, cy)) = input::control_card_local(card, x, y) {
                    if let Some((hit, rect)) = layout.hit_rect_at(cx, cy) {
                        if let ControlHit::Slider(id) = hit {
                            if let Some(value) = layout.slider_fraction(id, cx) {
                                self.lock.control.hover = Some(ControlHit::Slider(id));
                                self.lock.control.pressed = Some(ControlHit::Slider(id));
                                self.lock.control.press_pos = Some((cx, cy));
                                self.lock.control.begin_slider_drag(id, value, now);
                                self.lock.control_sliders.queue(
                                    id,
                                    self.lock.control.slider_drag_value,
                                    now,
                                );
                                self.lock_control_slider_delta(1);
                                self.lock_redraw_all();
                            }
                            return;
                        }
                        self.lock.control.pressed = Some(hit.clone());
                        self.lock.control.press_pos = Some((cx, cy));
                        if hit_has_ripple(&hit) {
                            self.lock.control.start_ripple(
                                &hit_key(&hit),
                                cx - rect.x,
                                cy - rect.y,
                                now,
                            );
                        }
                        self.lock_redraw_all();
                    }
                    return;
                }
            }
        }
        if matches!(
            lock_hit,
            Some(LockHit::Language) | Some(LockHit::Quick) | Some(LockHit::PasswordToggle)
        ) {
            self.lock.top_pressed = lock_hit;
        }
    }

    fn lock_pointer_release(
        &mut self,
        index: usize,
        x: f32,
        y: f32,
        now: Instant,
        screen: Option<&str>,
    ) {
        if self.lock.brightness_pressed || self.lock.brightness_osd.is_dragging() {
            self.lock.brightness_pressed = false;
            let (lx, ly) = self
                .lock_brightness_local(index, x, y, now)
                .unwrap_or((-1.0, -1.0));
            let outcome = self
                .lock
                .brightness_osd
                .pointer_release(lx, ly, self.state.brightness, now);
            self.apply_lock_brightness_outcome(outcome, now);
            return;
        }
        if self.lock.keyboard_pressed || self.lock.keyboard_osd.is_dragging() {
            self.lock.keyboard_pressed = false;
            let (lx, ly) = self
                .lock_keyboard_local(index, x, y, now)
                .unwrap_or((-1.0, -1.0));
            let outcome = self.lock.keyboard_osd.pointer_release(
                lx,
                ly,
                self.state.keyboard_brightness,
                now,
            );
            self.apply_lock_keyboard_outcome(outcome, now);
            return;
        }
        if self.lock.volume_pressed || self.lock.volume_osd.is_dragging() {
            self.lock.volume_pressed = false;
            let (lx, ly) = self
                .lock_volume_local(index, x, y, now)
                .unwrap_or((-1.0, -1.0));
            let outcome = self.lock.volume_osd.pointer_release(lx, ly, &self.state.audio, now);
            self.apply_lock_volume_outcome(outcome, now);
            return;
        }
        if let Some(tile) = self.lock.power_pressed.take() {
            let (width, _, _) = self.lock_surface_geometry(index).unwrap_or((0.0, 0.0, 1.0));
            let count = self.lock.power.entries().len();
            let card = power::card_rect(width, count, self.lock.power.y(now));
            if power::hit(card, count, x, y) == Some(tile) {
                let entries = self.lock.power.entries();
                if let Some(entry) = entries.get(tile) {
                    let kind = entry.kind;
                    self.lock_power_activate(kind, now);
                }
            }
            return;
        }
        if self.state.ui.power_open && self.lock.power.visible() {
            return;
        }
        if self.lock.control.slider_dragging.is_some() {
            if let Some((layout, card)) = self.lock_control_card_state(index, now) {
                if let Some(id) = self.lock.control.slider_dragging {
                    if let Some((cx, _)) = input::control_card_local(card, x, y) {
                        if let Some(value) = layout.slider_fraction(id, cx) {
                            self.lock.control.update_slider_drag(value);
                        }
                    }
                }
            }
            self.finish_lock_slider_drag(now, false);
            self.lock.control.pressed = None;
            self.lock.control.press_pos = None;
            self.lock_redraw_all();
        } else if self.lock.ui.menu_open() {
            let pressed = self.lock.control.pressed.take();
            self.lock.control.press_pos = None;
            if self.lock.control.drag_tile.is_some() {
                let changed = self.lock.control.end_tile_drag();
                let message = self.lock.control.persist_tiles_message();
                if changed {
                    send_daemon(message);
                }
                self.lock_redraw_all();
            } else if let Some(hit) = pressed {
                let mut activated = false;
                if let Some((layout, card)) = self.lock_control_card_state(index, now) {
                    if let Some((cx, cy)) = input::control_card_local(card, x, y) {
                        if layout.hit_at(cx, cy) == Some(hit.clone()) {
                            let was_net = self.lock.control.net_expanded;
                            let outcome =
                                self.lock.control.activate_hit(&hit, &self.state, screen);
                            self.lock_apply_control_outcome(outcome, was_net, now);
                            activated = true;
                        }
                    }
                }
                if !activated {
                    self.lock_redraw_all();
                }
            }
        }
        let top = self.lock.top_pressed.take();
        if let Some(top) = top {
            let released_hit = if self.lock.ui.content_shown() {
                self.lock_layout_for_surface(index, now)
                    .and_then(|layout| layout.hit_at(x, y))
            } else {
                None
            };
            if released_hit == Some(top) {
                match top {
                    LockHit::Language => {
                        if self.state.niri_available {
                            let mut command = Command::new("niri");
                            command
                                .args(["msg", "action", "switch-layout", "next"])
                                .stdout(Stdio::null())
                                .stderr(Stdio::null());
                            super::spawn_reap(command);
                        }
                        let _ = self.lock.ui.wake(now);
                    }
                    LockHit::Quick => {
                        if self.lock.ui.menu_open() {
                            self.lock_close_menu(now, true);
                        } else {
                            self.lock_open_menu(now);
                        }
                    }
                    LockHit::PasswordToggle => {
                        if self.lock.ui.toggle_show_password(now) {
                            let _ = self.lock.ui.wake(now);
                            self.lock_redraw_all();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn lock_control_key(&mut self, event: &KeyEvent, now: Instant, repeat: bool) -> bool {
        if !self.lock.ui.menu_open() || self.lock.control.password_for.is_empty() {
            return false;
        }
        let mut redraw = false;
        let key = if repeat {
            if event.keysym == Keysym::BackSpace {
                Some(PasswordKey::Backspace)
            } else {
                None
            }
        } else if event.keysym == Keysym::Escape {
            Some(PasswordKey::Escape)
        } else if event.keysym == Keysym::BackSpace {
            Some(PasswordKey::Backspace)
        } else if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            Some(PasswordKey::Enter)
        } else {
            None
        };
        if let Some(key) = key {
            if let Some(message) = self.lock.control.password_key(&self.state, key) {
                send_daemon(message);
            }
            let _ = self.lock.ui.wake(now);
            self.lock_redraw_all();
            return true;
        }
        if event.keysym == Keysym::Escape {
            return true;
        }
        if !self.modifiers.ctrl && !self.modifiers.alt && !self.modifiers.logo {
            if let Some(text) = event.utf8.as_deref() {
                for ch in text.chars() {
                    if !ch.is_control() {
                        self.lock.control.password_push(ch);
                        redraw = true;
                    }
                }
            }
        }
        let _ = self.lock.ui.wake(now);
        if redraw {
            self.lock_redraw_all();
        }
        true
    }

    fn lock_pointer_axis(
        &mut self,
        index: usize,
        x: f32,
        y: f32,
        vertical: &AxisScroll,
        now: Instant,
    ) {
        let (notches, up) = if vertical.value120 != 0 {
            (vertical.value120 as f32 / 120.0, vertical.value120 < 0)
        } else if vertical.discrete != 0 {
            (vertical.discrete as f32, vertical.discrete < 0)
        } else if vertical.absolute != 0.0 {
            (vertical.absolute as f32 / 10.0, vertical.absolute < 0.0)
        } else {
            return;
        };
        if notches == 0.0 {
            return;
        }
        if let Some((lx, ly)) = self.lock_brightness_local(index, x, y, now) {
            if self.lock.brightness_osd.hit_at(lx, ly) == Some(OsdHit::Slider) {
                let outcome = self
                    .lock
                    .brightness_osd
                    .wheel(up, self.state.brightness, now);
                self.apply_lock_brightness_outcome(outcome, now);
                return;
            }
        }
        if let Some((lx, ly)) = self.lock_keyboard_local(index, x, y, now) {
            if self.lock.keyboard_osd.hit_at(lx, ly) == Some(OsdHit::Slider) {
                let outcome = self.lock.keyboard_osd.wheel(
                    up,
                    self.state.keyboard_brightness,
                    now,
                );
                self.apply_lock_keyboard_outcome(outcome, now);
                return;
            }
        }
        if let Some((lx, ly)) = self.lock_volume_local(index, x, y, now) {
            if self.lock.volume_osd.hit_at(lx, ly) == Some(OsdHit::Slider) {
                let outcome = self.lock.volume_osd.wheel(up, &self.state.audio, now);
                self.apply_lock_volume_outcome(outcome, now);
                return;
            }
        }
        let content_shown = self.lock.ui.content_shown();
        let quick_hit = content_shown
            && self
                .lock_layout_for_surface(index, now)
                .map_or(false, |layout| layout.quick.contains(x, y));
        if quick_hit {
            let message = input::quick_wheel_message(&self.state.audio, up);
            send_daemon(message);
            return;
        }
        if !self.lock.ui.menu_open() {
            return;
        }
        let Some((layout, card)) = self.lock_control_card_state(index, now) else {
            return;
        };
        let Some((cx, cy)) = input::control_card_local(card, x, y) else {
            return;
        };
        if let Some(ControlHit::Slider(id)) = layout.hit_at(cx, cy) {
            let wavy = matches!(id, ControlSlider::Volume | ControlSlider::Mic);
            let target = slider_target(&self.state, id);
            let (shown, _) = self.lock.control.slider_values(id, target, now, wavy);
            let next = wheel_slider_target(shown, -notches);
            self.lock.control.wheel_slider(id, next, now);
            self.lock.control_sliders.queue(id, next, now);
            self.lock.control.hover = Some(ControlHit::Slider(id));
            self.lock_redraw_all();
            return;
        }
        let mut scrolled = false;
        let in_net = layout
            .net_list_rect
            .map_or(false, |rect| rect.contains(cx, cy));
        if in_net && layout.net_max_scroll > 0.0 {
            let next = (self.lock.control.net_scroll + notches * 28.0)
                .clamp(0.0, layout.net_max_scroll);
            if (next - self.lock.control.net_scroll).abs() > 0.001 {
                self.lock.control.net_scroll = next;
                scrolled = true;
            }
        } else if layout.max_scroll > 0.0 {
            let next = (self.lock.control.scroll + notches * 42.0)
                .clamp(0.0, layout.max_scroll);
            if (next - self.lock.control.scroll).abs() > 0.001 {
                self.lock.control.scroll = next;
                scrolled = true;
            }
        }
        if scrolled {
            let hit = layout.hit_at(cx, cy);
            self.lock.control.hover = hit;
            self.lock_redraw_all();
        }
    }

    pub(super) fn lock_tick(&mut self, qh: &QueueHandle<App>, now: Instant) -> Option<Duration> {
        if let Some(deadline) = self.lock.retry_deadline {
            if now >= deadline {
                self.lock.retry_deadline = None;
                self.lock_retry_request(qh);
            }
        }
        if self.lock.state.phase() == LockPhase::Locked && !self.lock.surfaces.is_empty() {
            let mut full_redraw = false;
            let mut partial_redraw = false;
            let mut control_dirty = false;
            let content_shown = self.lock.ui.content_shown();
            if self.lock_sync_background(now) {
                full_redraw = true;
            }
            if self
                .lock
                .background
                .tick(&self.state, content_shown, now)
            {
                full_redraw = true;
            }
            if self.lock.background.blur_animating(now) {
                full_redraw = true;
            }
            let minute: String = self.clock_text.chars().take(5).collect();
            if minute != self.lock.last_clock {
                self.lock.last_clock = minute;
                full_redraw = true;
            }
            if self.lock.ui.tick(now) {
                full_redraw = true;
            }
            if !self.lock.ui.content_shown() && self.lock.volume_osd.visible(now) {
                let outcome = self.lock.volume_osd.dismiss(now);
                if outcome.redraw {
                    full_redraw = true;
                }
            }
            if !self.lock.ui.content_shown() && self.lock.brightness_osd.visible(now) {
                let outcome = self.lock.brightness_osd.dismiss(now);
                if outcome.redraw {
                    full_redraw = true;
                }
            }
            if !self.lock.ui.content_shown() && self.lock.keyboard_osd.visible(now) {
                let outcome = self.lock.keyboard_osd.dismiss(now);
                if outcome.redraw {
                    full_redraw = true;
                }
            }
            let was_power_visible = self.lock.power.visible();
            if self.state.ui.power_open && !was_power_visible {
                if self.lock.ui.menu_open() {
                    self.lock.ui.close_menu_immediate();
                    self.lock_deactivate_control(now);
                    control_dirty = true;
                }
                let changed = self.lock.ui.wake(now);
                if changed {
                    full_redraw = true;
                }
            }
            let power_pending =
                self.state.ui.power_close_pending && self.lock.ui.content_shown();
            self.lock
                .power
                .sync(self.state.ui.power_open && self.lock.ui.content_shown(), power_pending, now);
            if self.lock.power.animating(now) {
                full_redraw = true;
            }
            let volume_outcome = self.lock.volume_osd.tick(now);
            if volume_outcome.slider_delta != 0
                || volume_outcome.set_volume.is_some()
                || volume_outcome.toggle_mute
            {
                self.apply_lock_volume_outcome(volume_outcome, now);
            } else if volume_outcome.redraw {
                partial_redraw = true;
            }
            let brightness_outcome = self.lock.brightness_osd.tick(now);
            if brightness_outcome.slider_delta != 0
                || brightness_outcome.set_brightness.is_some()
                || brightness_outcome.toggle_mute
            {
                self.apply_lock_brightness_outcome(brightness_outcome, now);
            } else if brightness_outcome.redraw {
                partial_redraw = true;
            }
            let keyboard_outcome = self.lock.keyboard_osd.tick(now);
            if keyboard_outcome.slider_delta != 0
                || keyboard_outcome.set_keyboard_brightness.is_some()
                || keyboard_outcome.toggle_mute
            {
                self.apply_lock_keyboard_outcome(keyboard_outcome, now);
            } else if keyboard_outcome.redraw {
                partial_redraw = true;
            }
            self.lock_flush_force_close_power();
            if self.lock.ui.chrome_animating(now) {
                full_redraw = true;
            }
            if self.lock.ui.menu_visible(now) {
                let menu_animating = self.lock.ui.menu_animating(now);
                let control_animating = self.lock.control.animating(now);
                let connecting_due = self.lock.control.connecting_redraw_needed(&self.state, now);
                if menu_animating
                    || control_animating
                    || connecting_due
                    || (self.lock.control_was_animating && !control_animating)
                {
                    partial_redraw = true;
                }
                if control_animating
                    || connecting_due
                    || (self.lock.control_was_animating && !control_animating)
                {
                    control_dirty = true;
                }
                self.lock.control_was_animating = control_animating;
                if self.lock.control_scan_active {
                    let next_scan = self.lock.control_scan_last + Duration::from_secs(15);
                    if now >= next_scan {
                        self.lock_request_control_scan(now);
                    }
                }
                for message in self.lock.control_sliders.flush_due(now) {
                    send_daemon(message);
                    partial_redraw = true;
                    control_dirty = true;
                }
            } else {
                self.lock.control_was_animating = false;
            }
            if !self.lock.ui.content_shown() && !self.lock.cursor_hidden {
                if let Some(pointer) = self.themed_pointer.as_ref() {
                    let _ = pointer.hide_cursor();
                }
                self.lock.cursor_hidden = true;
            }
            if full_redraw {
                if control_dirty {
                    self.lock_redraw_all();
                } else {
                    self.lock_redraw_all_keep_control();
                }
            } else if control_dirty {
                self.lock_redraw_control();
            } else if partial_redraw {
                self.lock_redraw_partial();
            }
        }
        self.lock_flush_redraws(qh);
        let pending = self.lock.surfaces.iter().any(|surface| surface.pending);
        let frame_wait =
            || FRAME_INTERVAL.saturating_sub(now.elapsed()).max(Duration::from_millis(1));
        let mut delay: Option<Duration> = None;
        if let Some(deadline) = self.lock.retry_deadline {
            let wait = deadline
                .saturating_duration_since(now)
                .max(Duration::from_millis(1));
            delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
        }
        if pending {
            let wait = frame_wait();
            delay = Some(delay.map_or(wait, |existing| existing.min(wait)));
        }
        if self.lock.state.phase() == LockPhase::Locked && !self.lock.surfaces.is_empty() {
            let control_animating = self.lock.ui.menu_visible(now)
                && (self.lock.control.animating(now) || self.lock.ui.menu_animating(now));
            let animating = self.lock.ui.chrome_animating(now)
                || self.lock.background.blur_animating(now)
                || control_animating
                || self.lock.power.animating(now)
                || self.lock.volume_osd.animating(now)
                || self.lock.brightness_osd.animating(now)
                || self.lock.keyboard_osd.animating(now);
            if !animating {
                if let Some(deadline) = self.lock.ui.next_deadline(now) {
                    let wait = deadline
                        .saturating_duration_since(now)
                        .max(Duration::from_millis(1));
                    delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
                }
            }
            if self.lock.ui.menu_visible(now) {
                if let Some(wait) = self.lock.control.connecting_next_step_delay(now) {
                    let wait = wait.max(Duration::from_millis(1));
                    delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
                }
                if let Some(deadline) = self.lock.control_sliders.next_due() {
                    let wait = deadline
                        .saturating_duration_since(now)
                        .max(Duration::from_millis(1));
                    delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
                }
                if self.lock.control_scan_active {
                    let next_scan = self.lock.control_scan_last + Duration::from_secs(15);
                    let wait = next_scan
                        .saturating_duration_since(now)
                        .max(Duration::from_millis(1));
                    delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
                }
            }
            if let Some(deadline) = self.lock.power.next_deadline(now) {
                let wait = deadline
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(1));
                delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
            }
            if let Some(wait) = self.lock.volume_osd.next_deadline(now) {
                let wait = wait.max(Duration::from_millis(1));
                delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
            }
            if let Some(wait) = self.lock.brightness_osd.next_deadline(now) {
                let wait = wait.max(Duration::from_millis(1));
                delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
            }
            if let Some(wait) = self.lock.keyboard_osd.next_deadline(now) {
                let wait = wait.max(Duration::from_millis(1));
                delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
            }
            let content_shown = self.lock.ui.content_shown();
            if let Some(deadline) = self.lock.background.next_deadline(&self.state, content_shown, now) {
                let wait = deadline
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(1));
                delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
            }
        }
        delay
    }

    pub(super) fn lock_input_active(&self) -> bool {
        self.lock.state.phase() == LockPhase::Locked && !self.lock.surfaces.is_empty()
    }

    fn lock_surface_index(&self, surface: &WlSurface) -> Option<usize> {
        self.lock
            .surfaces
            .iter()
            .position(|lock_surface| &lock_surface.surface == surface)
    }

    pub(super) fn lock_keyboard_enter(&mut self, surface: &WlSurface) {
        if let Some(index) = self.lock_surface_index(surface) {
            let id = self.lock.surfaces[index].output.id().protocol_id();
            self.lock.focused_output = Some(id);
        }
    }

    fn lock_layout_for_surface(&self, index: usize, now: Instant) -> Option<input::LockLayout> {
        let surface = self.lock.surfaces.get(index)?;
        if !surface.configured || surface.width == 0 || surface.height == 0 {
            return None;
        }
        let scale = surface.scale.render_scale();
        let language = self.state.language_label();
        Some(render::build_layout(
            &self.fonts,
            scale,
            surface.width as f32,
            surface.height as f32,
            &self.lock.ui,
            &self.lock.username,
            &language,
            &self.battery,
            now,
        ))
    }

    fn lock_wake_guard_active(&self) -> bool {
        self.lock.daemon_wake_guard
            || self.state.idle_wake_guard
            || self.state.idle_screen_is_off
            || self.state.idle_wake_held
    }

    fn lock_send_wake(&mut self, now: Instant) {
        send_daemon(json!({"op": "idle.wake"}));
        self.lock.last_activity_sent = Some(now);
        let changed = self.lock.ui.wake(now);
        if changed {
            self.lock_redraw_all();
        }
    }

    fn lock_send_activity(&mut self, now: Instant) {
        if let Some(last) = self.lock.last_activity_sent {
            if now.saturating_duration_since(last) < ACTIVITY_INTERVAL {
                return;
            }
        }
        self.lock.last_activity_sent = Some(now);
        send_daemon(json!({"op": "idle.activity"}));
    }

    fn lock_send_wake_release(&mut self) {
        send_daemon(json!({"op": "idle.wakeRelease"}));
    }

    fn lock_update_cursor(&mut self, conn: &Connection, force: bool) {
        if self.lock.ui.content_shown() {
            let was_hidden = self.lock.cursor_hidden;
            self.lock.cursor_hidden = false;
            self.set_cursor_icon(conn, CursorIcon::Default, force || was_hidden);
        } else if !self.lock.cursor_hidden {
            if let Some(pointer) = self.themed_pointer.as_ref() {
                let _ = pointer.hide_cursor();
            }
            self.lock.cursor_hidden = true;
        }
    }

    pub(super) fn lock_pointer_event(
        &mut self,
        conn: &Connection,
        event: &PointerEvent,
    ) -> bool {
        let Some(index) = self.lock_surface_index(&event.surface) else {
            return false;
        };
        let output_id = self.lock.surfaces[index].output.id().protocol_id();
        let now = Instant::now();
        let x = event.position.0 as f32;
        let y = event.position.1 as f32;
        let screen = self
            .output_state
            .info(&self.lock.surfaces[index].output)
            .and_then(|info| info.name);
        match event.kind {
            PointerEventKind::Enter { .. } => {
                self.lock.focused_output = Some(output_id);
                let changed = self.lock.ui.wake(now);
                if changed {
                    self.lock_redraw_all();
                }
                self.lock_send_activity(now);
                self.lock_pointer_motion_ui(conn, index, x, y, now, true);
            }
            PointerEventKind::Motion { .. } => {
                self.lock.focused_output = Some(output_id);
                let changed = self.lock.ui.wake(now);
                if changed {
                    self.lock_redraw_all();
                }
                self.lock_send_activity(now);
                self.lock_pointer_motion_ui(conn, index, x, y, now, false);
            }
            PointerEventKind::Press { button, .. } => {
                self.lock.focused_output = Some(output_id);
                let wake_active = self.lock_wake_guard_active();
                let action = self.lock.wake_guard.pointer_press(wake_active);
                match action {
                    WakeAction::Wake => {
                        self.lock_send_wake(now);
                        self.lock_pointer_motion_ui(conn, index, x, y, now, false);
                    }
                    WakeAction::Consume | WakeAction::Release => {}
                    WakeAction::Pass => {
                        let changed = self.lock.ui.wake(now);
                        if changed {
                            self.lock_redraw_all();
                        }
                        self.lock_send_activity(now);
                        if button == 272 {
                            if let Some(layout) = self.lock_layout_for_surface(index, now) {
                                if layout.hit_at(x, y) == Some(LockHit::Password) {
                                    let _ = self.lock.ui.wake(now);
                                }
                            }
                            self.lock_pointer_press(index, x, y, now);
                        }
                        self.lock_update_cursor(conn, false);
                    }
                }
            }
            PointerEventKind::Leave { .. } => {
                let mut redraw = false;
                if self.lock.hover.take().is_some() {
                    redraw = true;
                }
                if self.lock.control.hover.take().is_some() {
                    redraw = true;
                }
                if self.lock.volume_osd.is_dragging() {
                    let outcome = self.lock.volume_osd.pointer_cancel();
                    self.apply_lock_volume_outcome(outcome, now);
                }
                if self.lock.brightness_osd.is_dragging() {
                    let outcome = self.lock.brightness_osd.pointer_cancel();
                    self.apply_lock_brightness_outcome(outcome, now);
                }
                if self.lock.keyboard_osd.is_dragging() {
                    let outcome = self.lock.keyboard_osd.pointer_cancel();
                    self.apply_lock_keyboard_outcome(outcome, now);
                }
                if self.lock.control.slider_dragging.is_some() {
                    self.finish_lock_slider_drag(now, true);
                    self.lock.control.pressed = None;
                    self.lock.control.press_pos = None;
                    redraw = true;
                }
                if redraw {
                    self.lock_redraw_all();
                }
                self.lock_update_cursor(conn, false);
            }
            PointerEventKind::Release { button, .. } => {
                let wake_active = self.lock_wake_guard_active();
                let action = self.lock.wake_guard.pointer_release(wake_active);
                if action == WakeAction::Release {
                    self.lock_send_wake_release();
                } else if action == WakeAction::Pass && button == 272 {
                    self.lock_pointer_release(index, x, y, now, screen.as_deref());
                    self.lock_update_cursor(conn, false);
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                self.lock.focused_output = Some(output_id);
                let wake_active = self.lock_wake_guard_active();
                let action = self.lock.wake_guard.wheel(wake_active);
                if action == WakeAction::Wake {
                    self.lock_send_wake(now);
                    self.lock_update_cursor(conn, false);
                } else if action == WakeAction::Pass {
                    let changed = self.lock.ui.wake(now);
                    if changed {
                        self.lock_redraw_all();
                    }
                    self.lock_send_activity(now);
                    self.lock_pointer_axis(index, x, y, &vertical, now);
                    self.lock_update_cursor(conn, false);
                }
            }
        }
        true
    }

    pub(super) fn lock_key_press(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<App>,
        event: &KeyEvent,
    ) {
        let now = Instant::now();
        let wake_active = self.lock_wake_guard_active();
        let action = self.lock.wake_guard.key_press(wake_active);
        match action {
            WakeAction::Wake => {
                self.lock_send_wake(now);
                self.lock_update_cursor(conn, false);
                return;
            }
            WakeAction::Consume | WakeAction::Release => return,
            WakeAction::Pass => {}
        }
        self.lock_send_activity(now);
        if self.lock_power_key(event, now) {
            self.lock_update_cursor(conn, false);
            return;
        }
        if self.lock_control_key(event, now, false) {
            self.lock_update_cursor(conn, false);
            return;
        }
        if event.keysym == Keysym::Escape {
            let resolution =
                input::resolve_escape(self.lock.ui.menu_open(), self.state.ui.power_open);
            if resolution.consumed {
                if resolution.close_power {
                    send_daemon(json!({"op": "ui.power.requestClose"}));
                }
                if resolution.close_menu {
                    self.lock_close_menu(now, true);
                }
            }
        }
        let changed = self.lock.ui.wake(now);
        if changed {
            self.lock_redraw_all();
        }
        self.lock_update_cursor(conn, false);
        if self.state.ui.power_open {
            return;
        }
        if event.keysym == Keysym::BackSpace {
            if self.lock.ui.backspace(now) {
                self.lock_redraw_all();
            }
            return;
        }
        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            self.lock_submit_auth(qh, now);
            return;
        }
        if self.modifiers.ctrl || self.modifiers.alt || self.modifiers.logo {
            return;
        }
        if let Some(text) = event.utf8.as_deref() {
            let mut changed = false;
            for ch in text.chars() {
                if !ch.is_control() && self.lock.ui.insert_char(ch, now) {
                    changed = true;
                }
            }
            if changed {
                self.lock_redraw_all();
            }
        }
    }

    pub(super) fn lock_key_repeat(&mut self, conn: &Connection, event: &KeyEvent) {
        if self.lock_wake_guard_active() && !self.lock.wake_guard.used() {
            return;
        }
        if self.state.ui.power_open {
            return;
        }
        let now = Instant::now();
        self.lock_send_activity(now);
        if self.lock_control_key(event, now, true) {
            self.lock_update_cursor(conn, false);
            return;
        }
        if event.keysym == Keysym::BackSpace {
            if self.lock.ui.backspace(now) {
                self.lock_update_cursor(conn, false);
                self.lock_redraw_all();
            }
            return;
        }
        if self.modifiers.ctrl || self.modifiers.alt || self.modifiers.logo {
            return;
        }
        if let Some(text) = event.utf8.as_deref() {
            let mut changed = false;
            for ch in text.chars() {
                if !ch.is_control() && self.lock.ui.insert_char(ch, now) {
                    changed = true;
                }
            }
            if changed {
                self.lock_update_cursor(conn, false);
                self.lock_redraw_all();
            }
        }
    }

    pub(super) fn lock_key_release(&mut self, _event: &KeyEvent) {
        let wake_active = self.lock_wake_guard_active();
        let action = self.lock.wake_guard.key_release(wake_active);
        if action == WakeAction::Release {
            self.lock_send_wake_release();
        }
    }

    fn lock_submit_auth(&mut self, _qh: &QueueHandle<App>, now: Instant) {
        let Some(secret) = self.lock.ui.begin_auth(now) else {
            let changed = self.lock.ui.wake(now);
            if changed {
                self.lock_redraw_all();
            }
            return;
        };
        let tx = self.event_tx.clone();
        let started = self.lock.auth.begin(secret, move |result| {
            let _ = tx.send(super::AppEvent::AuthResult(result));
        });
        if started.is_none() {
            self.lock.ui.cancel_auth();
        }
        self.lock_redraw_all();
    }

    pub(super) fn lock_on_auth_result(
        &mut self,
        qh: &QueueHandle<App>,
        result: AuthResult,
    ) {
        if self.lock.state.phase() != LockPhase::Locked {
            return;
        }
        let Some(success) = self.lock.auth.accept_result(&result) else {
            return;
        };
        if success {
            self.lock.ui.on_auth_success();
            self.lock_after_auth(qh);
        } else {
            let now = Instant::now();
            self.lock.ui.on_auth_failure(now);
            self.lock_redraw_all();
        }
    }

}

impl Dispatch2<ExtSessionLockV1, App> for () {
    fn event(
        &self,
        state: &mut App,
        proxy: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        _conn: &Connection,
        qh: &QueueHandle<App>,
    ) {
        match event {
            ext_session_lock_v1::Event::Locked => state.lock_on_locked(qh, proxy),
            ext_session_lock_v1::Event::Finished => state.lock_on_finished(qh, proxy),
            _ => {}
        }
    }
}

impl Dispatch2<ExtSessionLockSurfaceV1, App> for () {
    fn event(
        &self,
        state: &mut App,
        proxy: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        _conn: &Connection,
        qh: &QueueHandle<App>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            state.lock_on_configure(qh, proxy, serial, width, height);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_redraw_only_for_visible_brightness_changes() {
        let plain = LockDaemonSignals::default();
        assert!(!lock_daemon_redraw_needed("stats", false, &plain));
        assert!(!lock_daemon_redraw_needed("stats", true, &plain));
        let brightness = LockDaemonSignals {
            brightness_changed: true,
            ..Default::default()
        };
        assert!(lock_daemon_redraw_needed("stats", false, &brightness));
        assert!(lock_daemon_redraw_needed("brightness", false, &brightness));
        let keyboard = LockDaemonSignals {
            keyboard_brightness_changed: true,
            ..Default::default()
        };
        assert!(lock_daemon_redraw_needed("stats", false, &keyboard));
        assert!(lock_daemon_redraw_needed(
            "keyboard_brightness",
            false,
            &keyboard
        ));
    }

    #[test]
    fn irrelevant_daemon_messages_skip_lock_redraw() {
        let plain = LockDaemonSignals::default();
        for kind in ["bar_ui", "bar_notif", "niri_status"] {
            assert!(!lock_daemon_redraw_needed(kind, true, &plain));
        }
        for kind in [
            "notifications",
            "bluetooth",
            "perf",
            "rgb",
            "settings_state",
        ] {
            assert!(!lock_daemon_redraw_needed(kind, false, &plain));
            assert!(lock_daemon_redraw_needed(kind, true, &plain));
        }
        let language = LockDaemonSignals {
            language_changed: true,
            ..Default::default()
        };
        assert!(!lock_daemon_redraw_needed("snapshot", false, &plain));
        assert!(lock_daemon_redraw_needed("snapshot", false, &language));
        assert!(lock_daemon_redraw_needed("niri", false, &language));
    }

    #[test]
    fn media_audio_and_visualizer_redraw_only_on_lock_relevant_changes() {
        let plain = LockDaemonSignals::default();
        assert!(!lock_daemon_redraw_needed("media", false, &plain));
        assert!(!lock_daemon_redraw_needed("audio", false, &plain));
        assert!(!lock_daemon_redraw_needed("visualizer", true, &plain));
        let signals = LockDaemonSignals {
            playing_changed: true,
            audio_changed: true,
            liquid_settings_changed: true,
            ..Default::default()
        };
        assert!(lock_daemon_redraw_needed("media", false, &signals));
        assert!(lock_daemon_redraw_needed("audio", false, &signals));
        assert!(lock_daemon_redraw_needed("visualizer", false, &signals));
    }

    #[test]
    fn lock_content_messages_always_redraw() {
        let plain = LockDaemonSignals::default();
        for kind in [
            "theme",
            "transparency",
            "corner",
            "net",
            "bar_lock",
            "ui_state",
            "wallpaper_state",
            "avatar",
            "blur",
            "idle",
            "ipc",
        ] {
            assert!(lock_daemon_redraw_needed(kind, false, &plain));
        }
    }
}
