pub(crate) mod auth;
pub(crate) mod background;
mod input;
mod render;
mod session;

use std::path::Path;
use std::rc::Rc;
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

use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::seat::pointer::{CursorIcon, PointerEvent, PointerEventKind};
use smithay_client_toolkit::shm::slot::SlotPool;

use super::model::DaemonState;
use super::settings_menu::{decode_pixmap_file_cover, send_daemon};
use super::{App, ScaleState, SurfaceBuffers};
use crate::wallpaper_media::LoadedMedia;
use auth::{AuthResult, AuthState};
use input::{LockHit, WakeAction, WakeGuard};
use session::{LockAction, LockPhase, SessionState, UiSession};

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(5);
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

pub(crate) struct LockSurface {
    output: wl_output::WlOutput,
    lock_surface: ExtSessionLockSurfaceV1,
    surface: WlSurface,
    scale: ScaleState,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    scratch: Option<Pixmap>,
    width: u32,
    height: u32,
    configured: bool,
    pending: bool,
    applied_scale: Option<(u32, u32, i32, bool)>,
    blur_cache: Option<background::BlurCache>,
}

pub(crate) struct LockRuntime {
    manager: Option<ExtSessionLockManagerV1>,
    state: SessionState,
    lock: Option<(u64, ExtSessionLockV1)>,
    surfaces: Vec<LockSurface>,
    retry_deadline: Option<Instant>,
    backoff: Duration,
    ui: UiSession,
    auth: AuthState,
    username: String,
    avatar: Option<Rc<Pixmap>>,
    avatar_key: Option<(String, u32)>,
    wake_guard: WakeGuard,
    daemon_wake_guard: bool,
    focused_output: Option<u32>,
    menu_open: bool,
    last_clock: String,
    cursor_hidden: bool,
    background: background::LockBackground,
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
            wake_guard: WakeGuard::default(),
            daemon_wake_guard: false,
            focused_output: None,
            menu_open: false,
            last_clock: String::new(),
            cursor_hidden: false,
            background: background::LockBackground::default(),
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
        self.lock.menu_open = false;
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
        self.lock.menu_open = false;
        self.lock.focused_output = None;
        self.lock.daemon_wake_guard = false;
        self.lock.cursor_hidden = false;
        self.lock.background.reset();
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
        self.lock
            .background
            .sync(&self.state, content_shown, locked, output_visible, now, &tx)
    }

    pub(super) fn lock_handle_media_loaded(
        &mut self,
        generation: u64,
        result: Result<LoadedMedia, String>,
    ) {
        let now = Instant::now();
        let locked = self.lock_locked();
        let tx = self.event_tx.clone();
        let changed = self.lock.background.on_media_loaded(
            generation,
            result,
            locked,
            &self.state,
            &tx,
        );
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
        let paused = self
            .lock
            .background
            .liquid_wallpaper_paused(&self.state);
        if self
            .lock
            .background
            .on_video_frame(generation, width, height, data, paused)
        {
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
        if self.lock.avatar_key.as_ref() == Some(&key) {
            return false;
        }
        self.lock.avatar = if path.is_empty() {
            None
        } else {
            decode_pixmap_file_cover(Path::new(&path), target_px).map(Rc::new)
        };
        self.lock.avatar_key = Some(key);
        true
    }

    pub(super) fn lock_sync_daemon_ui(&mut self, now: Instant, animate: bool) -> bool {
        let guard = self.state.idle_wake_guard;
        if guard != self.lock.daemon_wake_guard {
            self.lock.wake_guard.reset();
            self.lock.daemon_wake_guard = guard;
        }
        let mut redraw = false;
        if self.lock_locked() && self.lock_sync_background(now) {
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
        self.lock.surfaces.push(LockSurface {
            output: output.clone(),
            lock_surface,
            surface,
            scale,
            pool,
            buffers: SurfaceBuffers::new(),
            scratch: None,
            width: 0,
            height: 0,
            configured: false,
            pending: false,
            applied_scale: None,
            blur_cache: None,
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
        if self.lock.state.phase() == LockPhase::Locked {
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
    }

    pub(super) fn lock_redraw_all(&mut self) {
        for index in 0..self.lock.surfaces.len() {
            self.lock_redraw_surface(index);
        }
    }

    pub(super) fn lock_redraw_surface(&mut self, index: usize) -> bool {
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
        let now = Instant::now();
        let _ = self.lock_sync_background(now);
        let buffer_index = {
            let Some(surface) = self.lock.surfaces.get_mut(index) else {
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
        let (scratch, mut blur_cache) = self
            .lock
            .surfaces
            .get_mut(index)
            .map(|surface| (surface.scratch.take(), surface.blur_cache.take()))
            .unwrap_or((None, None));
        let scene = render::LockScene {
            width: logical_w as f32,
            height: logical_h as f32,
            scale,
            now,
            state: &self.state,
            ui: &self.lock.ui,
            clock_text: &self.clock_text,
            username: &self.lock.username,
            avatar: self.lock.avatar.as_deref(),
            fonts: &self.fonts,
            icons: &mut self.icons,
            background: &self.lock.background,
            blur_cache: &mut blur_cache,
        };
        let pixmap = render::draw_lock_scene(scene, scratch, px_w, px_h);
        let wrote = {
            let Some(surface) = self.lock.surfaces.get_mut(index) else {
                return false;
            };
            match surface.buffers.canvas(buffer_index, &mut surface.pool) {
                Some(canvas) => {
                    for (dst, px) in canvas.chunks_exact_mut(4).zip(pixmap.data().chunks_exact(4)) {
                        dst[0] = px[2];
                        dst[1] = px[1];
                        dst[2] = px[0];
                        dst[3] = px[3];
                    }
                    true
                }
                None => false,
            }
        };
        if let Some(surface) = self.lock.surfaces.get_mut(index) {
            surface.scratch = Some(pixmap);
            surface.blur_cache = blur_cache;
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
        surface.surface.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if !surface.buffers.attach(buffer_index, &surface.surface) {
            surface.pending = true;
            return false;
        }
        surface.surface.commit();
        surface.pending = false;
        true
    }

    fn lock_on_configure(
        &mut self,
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
        if self.lock_refresh_avatar() {
            self.lock_redraw_all();
        } else {
            self.lock_redraw_surface(index);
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
            let mut redraw = false;
            let content_shown = self.lock.ui.content_shown();
            if self.lock_sync_background(now) {
                redraw = true;
            }
            if self
                .lock
                .background
                .tick(&self.state, content_shown, now)
            {
                redraw = true;
            }
            if self.lock.background.blur_animating(now) {
                redraw = true;
            }
            let minute: String = self.clock_text.chars().take(5).collect();
            if minute != self.lock.last_clock {
                self.lock.last_clock = minute;
                redraw = true;
            }
            if self.lock.ui.tick(now) {
                redraw = true;
                self.lock.menu_open = false;
            }
            self.lock_flush_force_close_power();
            if self.lock.ui.animating(now) {
                redraw = true;
            }
            if !self.lock.ui.content_shown() && !self.lock.cursor_hidden {
                if let Some(pointer) = self.themed_pointer.as_ref() {
                    let _ = pointer.hide_cursor();
                }
                self.lock.cursor_hidden = true;
            }
            if redraw {
                self.lock_redraw_all();
            }
        }
        for index in 0..self.lock.surfaces.len() {
            if self.lock.surfaces[index].pending {
                self.lock_redraw_surface(index);
            }
        }
        let pending = self.lock.surfaces.iter().any(|surface| surface.pending);
        let mut delay: Option<Duration> = None;
        if let Some(deadline) = self.lock.retry_deadline {
            let wait = deadline
                .saturating_duration_since(now)
                .max(Duration::from_millis(1));
            delay = Some(delay.map_or(wait, |existing: Duration| existing.min(wait)));
        }
        if pending {
            delay = Some(delay.map_or(FRAME_INTERVAL, |existing| existing.min(FRAME_INTERVAL)));
        }
        if self.lock.state.phase() == LockPhase::Locked && !self.lock.surfaces.is_empty() {
            if self.lock.ui.animating(now) || self.lock.background.blur_animating(now) {
                delay = Some(
                    delay.map_or(FRAME_INTERVAL, |existing| existing.min(FRAME_INTERVAL)),
                );
            } else if let Some(deadline) = self.lock.ui.next_deadline(now) {
                let wait = deadline
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(1));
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
        let avatar_present = !self.state.avatar_path.is_empty();
        Some(render::build_layout(
            &self.fonts,
            scale,
            surface.width as f32,
            surface.height as f32,
            &self.lock.ui,
            avatar_present,
            &self.lock.username,
            now,
        ))
    }

    fn lock_send_wake(&mut self, now: Instant) {
        send_daemon(json!({"op": "idle.wake"}));
        let changed = self.lock.ui.wake(now);
        if changed {
            self.lock_redraw_all();
        }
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
        match event.kind {
            PointerEventKind::Enter { .. } => {
                self.lock.focused_output = Some(output_id);
                self.lock_update_cursor(conn, true);
            }
            PointerEventKind::Motion { .. } => {
                self.lock.focused_output = Some(output_id);
                let changed = self.lock.ui.wake(now);
                if changed {
                    self.lock_redraw_all();
                }
                self.lock_update_cursor(conn, false);
            }
            PointerEventKind::Press { .. } => {
                self.lock.focused_output = Some(output_id);
                let action = self
                    .lock
                    .wake_guard
                    .pointer_press(self.lock.daemon_wake_guard);
                match action {
                    WakeAction::Wake => {
                        self.lock_send_wake(now);
                        self.lock_update_cursor(conn, false);
                    }
                    WakeAction::Consume | WakeAction::Release => {}
                    WakeAction::Pass => {
                        let changed = self.lock.ui.wake(now);
                        if changed {
                            self.lock_redraw_all();
                        }
                        if let Some(layout) = self.lock_layout_for_surface(index, now) {
                            if layout.hit_at(x, y) == Some(LockHit::Password) {
                                let _ = self.lock.ui.wake(now);
                            }
                        }
                        self.lock_update_cursor(conn, false);
                    }
                }
            }
            PointerEventKind::Leave { .. } => {
                self.lock_update_cursor(conn, false);
            }
            PointerEventKind::Release { .. } => {
                let action = self
                    .lock
                    .wake_guard
                    .pointer_release(self.lock.daemon_wake_guard);
                if action == WakeAction::Release {
                    self.lock_send_wake_release();
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                self.lock.focused_output = Some(output_id);
                let action = self.lock.wake_guard.wheel(self.lock.daemon_wake_guard);
                if action == WakeAction::Wake {
                    self.lock_send_wake(now);
                    self.lock_update_cursor(conn, false);
                } else if action == WakeAction::Pass {
                    let _ = vertical;
                    let changed = self.lock.ui.wake(now);
                    if changed {
                        self.lock_redraw_all();
                    }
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
        let action = self.lock.wake_guard.key_press(self.lock.daemon_wake_guard);
        match action {
            WakeAction::Wake => {
                self.lock_send_wake(now);
                self.lock_update_cursor(conn, false);
                return;
            }
            WakeAction::Consume | WakeAction::Release => return,
            WakeAction::Pass => {}
        }
        if event.keysym == Keysym::Escape {
            let resolution = input::resolve_escape(self.lock.menu_open, self.state.ui.power_open);
            if resolution.consumed {
                if resolution.close_power {
                    send_daemon(json!({"op": "ui.power.requestClose"}));
                }
                if resolution.close_menu {
                    self.lock.menu_open = false;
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
        if self.lock.daemon_wake_guard && !self.lock.wake_guard.used() {
            return;
        }
        let now = Instant::now();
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
        let action = self.lock.wake_guard.key_release(self.lock.daemon_wake_guard);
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
        _qh: &QueueHandle<App>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            state.lock_on_configure(proxy, serial, width, height);
        }
    }
}
