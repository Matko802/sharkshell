use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use calloop::channel;
use calloop::timer::{TimeoutAction, Timer};
use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, RgbaImage};
use serde_json::Value;
use smithay_client_toolkit::compositor::{
    CompositorHandler, CompositorState, Region,
};
use smithay_client_toolkit::delegate_dispatch2;
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use tiny_skia::{BlendMode, Color as SkColor, FilterQuality, IntSize, Pixmap, PixmapMut, PixmapPaint, Transform};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_output, wl_shm, wl_surface};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{self, WpFractionalScaleV1};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use crate::bar::SurfaceBuffers;
use crate::gpu::{self, Command as GpuCommand, Filter as GpuFilter};
use wayland_client::{Connection, QueueHandle};

const MAX_WIDTH: u32 = 1920;
const MAX_HEIGHT: u32 = 1080;
const SETTINGS_INTERVAL: Duration = Duration::from_secs(5);
const MAX_VIDEO_FPS: u32 = 30;
const FADE_DURATION: Duration = Duration::from_millis(360);
const CACHE_MAGIC: &[u8; 8] = b"SHKWALL1";
const CACHE_VERSION: &str = "v1";
static CACHE_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

fn socket_path() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("sharkshell.sock");
        }
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/sharkshell-{}.sock", uid))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BgColor {
    r: u8,
    g: u8,
    b: u8,
}

impl Default for BgColor {
    fn default() -> Self {
        BgColor {
            r: 0x14,
            g: 0x13,
            b: 0x13,
        }
    }
}

impl BgColor {
    fn from_hex(text: &str) -> Self {
        let s = text.trim().trim_start_matches('#');
        let parse = |slice: &str| u8::from_str_radix(slice, 16).unwrap_or(0);
        let (r, g, b) = if s.len() >= 6 {
            (parse(&s[0..2]), parse(&s[2..4]), parse(&s[4..6]))
        } else if s.len() == 3 {
            let r = parse(&s[0..1]);
            let g = parse(&s[1..2]);
            let b = parse(&s[2..3]);
            (r * 17, g * 17, b * 17)
        } else {
            (255, 255, 255)
        };
        BgColor { r, g, b }
    }

    fn skia(self) -> SkColor {
        SkColor::from_rgba8(self.r, self.g, self.b, 255)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct WallpaperSettings {
    path: String,
    pos_x: f32,
    pos_y: f32,
    pause_mode: String,
    follow_music: bool,
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        WallpaperSettings {
            path: String::new(),
            pos_x: 0.5,
            pos_y: 0.5,
            pause_mode: "off".to_string(),
            follow_music: false,
        }
    }
}

impl WallpaperSettings {
    fn load() -> Self {
        let doc = crate::settings::load();
        let path = crate::settings::get_str(&doc, "appearance", "wallpaper")
            .unwrap_or("")
            .to_string();
        let position = crate::settings::value(&doc, "appearance", "wallpaperPosition");
        let coord = |key: &str| {
            position
                .and_then(|value| value.get(key))
                .and_then(Value::as_f64)
                .map(|value| value.clamp(0.0, 1.0) as f32)
                .unwrap_or(0.5)
        };
        let pos_x = coord("x");
        let pos_y = coord("y");
        let pause_mode = match crate::settings::get_str(&doc, "appearance", "pauseWallpaper") {
            Some("fullscreen") => "fullscreen",
            Some("window") => "window",
            _ => "off",
        }
        .to_string();
        let follow_music =
            crate::settings::get_bool(&doc, "visualizer", "followMusic").unwrap_or(false);
        WallpaperSettings {
            path,
            pos_x,
            pos_y,
            pause_mode,
            follow_music,
        }
    }
}

#[derive(Default)]
struct UiState {
    locked: bool,
    overview: bool,
    gaming: bool,
    fullscreen: bool,
    focused_id: Option<i64>,
}

enum LoadedMedia {
    Static {
        pixmap: Pixmap,
        overview_dark: Pixmap,
        overview_light: Pixmap,
        cache_path: Option<PathBuf>,
        source_path: String,
    },
    Animated {
        frames: Vec<Pixmap>,
        delays: Vec<Duration>,
    },
    Video {
        width: u32,
        height: u32,
    },
}

struct StaticSource {
    source: Option<Rc<Pixmap>>,
    cache_path: Option<PathBuf>,
    source_path: String,
}

struct StaticOverview {
    dark: Rc<Pixmap>,
    light: Rc<Pixmap>,
}

enum MediaKind {
    Static(StaticSource),
    Animated {
        frames: Vec<Rc<Pixmap>>,
        delays: Vec<Duration>,
        index: usize,
        next_at: Instant,
    },
    Video {
        frame: Option<Rc<Pixmap>>,
    },
}

struct Media {
    kind: MediaKind,
    overview: Option<StaticOverview>,
}

impl Media {
    fn still(pixmap: Rc<Pixmap>) -> Self {
        Media {
            kind: MediaKind::Static(StaticSource {
                source: Some(pixmap),
                cache_path: None,
                source_path: String::new(),
            }),
            overview: None,
        }
    }
}

struct Fade {
    outgoing: Media,
    old_pos_x: f32,
    old_pos_y: f32,
    start: Option<Instant>,
    duration: Duration,
}

struct VideoControl {
    generation: u64,
    child: Child,
    paused: Arc<AtomicBool>,
    kill: Arc<AtomicBool>,
}

struct OverviewBlur {
    source: Rc<Pixmap>,
    dark: Option<Rc<Pixmap>>,
    light: Option<Rc<Pixmap>>,
}

struct WallpaperSurface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    pool: SlotPool,
    buffers: SurfaceBuffers,
    overview_pool: SlotPool,
    overview_buffers: SurfaceBuffers,
    pending: bool,
    width: u32,
    height: u32,
    scale: i32,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
    preferred: Option<Arc<AtomicU32>>,
    configured: bool,
}

impl WallpaperSurface {
    fn render_scale(&self) -> f32 {
        if self.viewport.is_some() {
            if let Some(preferred) = &self.preferred {
                let value = preferred.load(Ordering::Relaxed);
                if value > 0 {
                    return value as f32 / 120.0;
                }
            }
        }
        self.scale.max(1) as f32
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
            let old = self.preferred.swap(scale, Ordering::Relaxed);
            if old != scale {
                state.redraw_all();
            }
        }
    }
}

enum AppEvent {
    Daemon(Value),
    Loaded(u64, Result<LoadedMedia, String>),
    VideoFrame(u64, u32, u32, Vec<u8>),
    VideoExit(u64),
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    compositor_state: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    viewporter: Option<WpViewporter>,
    fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    surfaces: Vec<WallpaperSurface>,
    settings: WallpaperSettings,
    ui: UiState,
    bg: BgColor,
    dark_mode: bool,
    cover_path: String,
    media: Option<Media>,
    fade: Option<Fade>,
    overview_blur: Option<OverviewBlur>,
    video: Option<VideoControl>,
    load_generation: u64,
    media_generation: u64,
    last_settings_check: Instant,
    exit: bool,
    event_tx: channel::Sender<AppEvent>,
}

impl App {
    fn new(
        registry_state: RegistryState,
        output_state: OutputState,
        compositor_state: CompositorState,
        layer_shell: LayerShell,
        shm: Shm,
        viewporter: Option<WpViewporter>,
        fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
        settings: WallpaperSettings,
        event_tx: channel::Sender<AppEvent>,
    ) -> Self {
        App {
            registry_state,
            output_state,
            compositor_state,
            layer_shell,
            shm,
            viewporter,
            fractional_scale_manager,
            surfaces: Vec::new(),
            settings,
            ui: UiState::default(),
            bg: BgColor::default(),
            dark_mode: true,
            cover_path: String::new(),
            media: None,
            fade: None,
            overview_blur: None,
            video: None,
            load_generation: 0,
            media_generation: 0,
            last_settings_check: Instant::now(),
            exit: false,
            event_tx,
        }
    }

    fn paused(&self) -> bool {
        if self.ui.gaming || self.ui.locked || self.ui.overview {
            return true;
        }
        match self.settings.pause_mode.as_str() {
            "fullscreen" => self.ui.fullscreen,
            "window" => self.ui.focused_id.is_some(),
            _ => false,
        }
    }

    fn liquid_active(&self) -> bool {
        self.settings.follow_music && !self.cover_path.is_empty()
    }

    fn effective_paused(&self) -> bool {
        self.paused() || self.liquid_active()
    }

    fn update_video_pause(&self) {
        if let Some(video) = self.video.as_ref() {
            video
                .paused
                .store(self.effective_paused(), Ordering::Relaxed);
        }
    }

    fn stop_video(&mut self) {
        if let Some(mut video) = self.video.take() {
            video.kill.store(true, Ordering::Relaxed);
            let _ = video.child.kill();
            let _ = video.child.wait();
        }
    }

    fn start_video(&mut self, generation: u64, path: &str, width: u32, height: u32) {
        let paused = Arc::new(AtomicBool::new(self.effective_paused()));
        let kill = Arc::new(AtomicBool::new(false));
        let tx = self.event_tx.clone();
        match spawn_video(
            path,
            width,
            height,
            generation,
            tx,
            paused.clone(),
            kill.clone(),
        ) {
            Ok(child) => {
                self.video = Some(VideoControl {
                    generation,
                    child,
                    paused,
                    kill,
                });
            }
            Err(err) => {
                eprintln!("sharkshelld: wallpaper video failed: {}", err);
            }
        }
    }

    fn clear_media(&mut self) {
        self.media_generation += 1;
        self.stop_video();
        self.media = None;
        self.fade = None;
        self.overview_blur = None;
        self.redraw_all();
    }

    fn request_load(&mut self) {
        self.load_generation += 1;
        let generation = self.load_generation;
        let path = self.settings.path.clone();
        if path.is_empty() {
            self.clear_media();
            return;
        }
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            let result = load_media(&path);
            let _ = tx.send(AppEvent::Loaded(generation, result));
        });
    }

    fn refresh_settings(&mut self) -> bool {
        let next = WallpaperSettings::load();
        if next == self.settings {
            return false;
        }
        let old = std::mem::replace(&mut self.settings, next);
        let mut dirty = false;
        if self.settings.path != old.path {
            self.request_load();
        }
        if self.settings.pos_x != old.pos_x
            || self.settings.pos_y != old.pos_y
            || self.settings.path != old.path
        {
            dirty = true;
        }
        if self.settings.follow_music != old.follow_music
            || self.settings.pause_mode != old.pause_mode
        {
            self.update_video_pause();
        }
        dirty
    }

    fn apply_theme(&mut self, msg: &Value) {
        let mut dirty = false;
        if let Some(roles) = msg.get("roles") {
            let value = roles
                .get("surface")
                .or_else(|| roles.get("background"))
                .and_then(Value::as_str);
            if let Some(value) = value {
                let next = BgColor::from_hex(value);
                if next != self.bg {
                    self.bg = next;
                    dirty = true;
                }
            }
        }
        if let Some(dark) = msg.get("darkMode").and_then(Value::as_bool) {
            if dark != self.dark_mode {
                self.dark_mode = dark;
                dirty = true;
            }
        }
        if let Some(path) = msg.get("coverPath").and_then(Value::as_str) {
            let next = path.to_string();
            if next != self.cover_path {
                self.cover_path = next;
                self.update_video_pause();
            }
        }
        if dirty {
            self.redraw_all();
        }
    }

    fn overview_media(&mut self) -> Option<Media> {
        if let Some(overview) = self.media.as_ref().and_then(|media| media.overview.as_ref()) {
            let pixmap = if self.dark_mode {
                overview.dark.clone()
            } else {
                overview.light.clone()
            };
            return Some(Media::still(pixmap));
        }
        let source = self.media.as_ref().and_then(current_source).cloned()?;
        let dark = self.dark_mode;
        if let Some(cache) = self.overview_blur.as_ref() {
            if Rc::ptr_eq(&cache.source, &source) {
                let cached = if dark { cache.dark.clone() } else { cache.light.clone() };
                if let Some(pixmap) = cached {
                    return Some(Media::still(pixmap));
                }
            }
        }
        let pixmap = Rc::new(blur_overview(&source, dark));
        self.overview_blur = Some(OverviewBlur {
            source,
            dark: if dark { Some(pixmap.clone()) } else { None },
            light: if dark { None } else { Some(pixmap.clone()) },
        });
        Some(Media::still(pixmap))
    }

    fn ensure_static_source(&mut self) {
        let Some(media) = self.media.as_mut() else {
            return;
        };
        let MediaKind::Static(state) = &mut media.kind else {
            return;
        };
        if state.source.is_some() {
            return;
        }
        let loaded = state
            .cache_path
            .as_deref()
            .and_then(read_cached_pixmap)
            .or_else(|| reload_static_pixmap(&state.source_path));
        if let Some(pixmap) = loaded {
            state.source = Some(Rc::new(pixmap));
        }
    }

    fn release_static_source(&mut self) {
        if self.ui.overview || self.fade.is_some() {
            return;
        }
        let Some(media) = self.media.as_mut() else {
            return;
        };
        let MediaKind::Static(state) = &mut media.kind else {
            return;
        };
        state.source = None;
        gpu::trim();
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn apply_daemon(&mut self, msg: &Value) {
        let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "wallpaper" => {
                if let Some(path) = msg.get("path").and_then(Value::as_str) {
                    if path != self.settings.path {
                        self.settings.path = path.to_string();
                        self.request_load();
                    }
                }
                if let Some(x) = msg.get("pos_x").and_then(Value::as_f64) {
                    self.settings.pos_x = x.clamp(0.0, 1.0) as f32;
                }
                if let Some(y) = msg.get("pos_y").and_then(Value::as_f64) {
                    self.settings.pos_y = y.clamp(0.0, 1.0) as f32;
                }
                self.redraw_all();
            }
            "theme" => self.apply_theme(msg),
            "settings_changed" | "settings_state" => {
                if self.refresh_settings() {
                    self.redraw_all();
                }
            }
            "bar_lock" => {
                if let Some(locked) = msg.get("locked").and_then(Value::as_bool) {
                    self.ui.locked = locked;
                    self.update_video_pause();
                }
            }
            "bar_ui" => {
                let before = self.ui.overview;
                if let Some(overview) = msg.get("overview").and_then(Value::as_bool) {
                    self.ui.overview = overview;
                    self.update_video_pause();
                }
                if self.ui.overview != before {
                    self.redraw_all();
                }
            }
            "idle" => {
                let fullscreen = msg
                    .get("fullscreen_active")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.ui.fullscreen);
                let game_mode = msg
                    .get("game_mode")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let gaming = msg
                    .get("gaming")
                    .and_then(Value::as_bool)
                    .unwrap_or(game_mode || fullscreen);
                self.ui.fullscreen = fullscreen;
                self.ui.gaming = gaming;
                self.update_video_pause();
            }
            "snapshot" => {
                let before = self.ui.overview;
                if let Some(overview) = msg.get("overview") {
                    self.ui.overview = overview
                        .get("is_open")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                }
                self.ui.focused_id = focused_from_windows(msg.get("windows"));
                self.update_video_pause();
                if self.ui.overview != before {
                    self.redraw_all();
                }
            }
            "niri_status" => {
                let connected = msg
                    .get("connected")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !connected {
                    let before = self.ui.overview;
                    self.ui.focused_id = None;
                    self.ui.overview = false;
                    self.update_video_pause();
                    if self.ui.overview != before {
                        self.redraw_all();
                    }
                }
            }
            "niri" => {
                if let Some(event) = msg.get("event") {
                    let before = self.ui.overview;
                    let changed = apply_niri_event(&mut self.ui, event);
                    if changed {
                        self.update_video_pause();
                        if self.ui.overview != before {
                            self.redraw_all();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn ensure_surface(&mut self, qh: &QueueHandle<App>, output: &wl_output::WlOutput) {
        if self.surfaces.iter().any(|s| &s.output == output) {
            if let Some(info) = self.output_state.info(output) {
                let scale = info.scale_factor.max(1);
                let mut changed = false;
                for s in &mut self.surfaces {
                    if &s.output == output && s.scale != scale {
                        s.scale = scale;
                        changed = true;
                    }
                }
                if changed {
                    self.redraw_all();
                }
            }
            return;
        }
        let info = self.output_state.info(output);
        let scale = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let surface = self.compositor_state.create_surface(qh);
        let viewport = self
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&surface, qh, ()));
        let mut preferred = None;
        let fractional = if viewport.is_some() {
            self.fractional_scale_manager.as_ref().map(|manager| {
                let value = Arc::new(AtomicU32::new((scale.max(1) as u32) * 120));
                let proxy = manager.get_fractional_scale(
                    &surface,
                    qh,
                    PreferredScale {
                        preferred: value.clone(),
                    },
                );
                preferred = Some(value);
                proxy
            })
        } else {
            None
        };
        surface.set_buffer_scale(if viewport.is_some() { 1 } else { scale });
        if let Ok(region) = Region::new(&self.compositor_state) {
            surface.set_input_region(Some(region.wl_region()));
        }
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Background,
            Some("sharkshell-wallpaper"),
            Some(output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(-1);
        layer.set_size(0, 0);
        layer.commit();
        let Ok(pool) = SlotPool::new(256, &self.shm) else {
            return;
        };
        let Ok(overview_pool) = SlotPool::new(256, &self.shm) else {
            return;
        };
        self.surfaces.push(WallpaperSurface {
            output: output.clone(),
            layer,
            pool,
            buffers: SurfaceBuffers::new(),
            overview_pool,
            overview_buffers: SurfaceBuffers::new(),
            pending: false,
            width: 0,
            height: 0,
            scale,
            viewport,
            fractional,
            preferred,
            configured: false,
        });
    }

    fn sync_outputs(&mut self, qh: &QueueHandle<App>) {
        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        for output in &outputs {
            self.ensure_surface(qh, output);
        }
        self.surfaces.retain(|s| outputs.contains(&s.output));
    }

    fn redraw_all(&mut self) {
        let full = !self.ui.overview;
        if full {
            self.ensure_static_source();
        }
        let mut complete = true;
        for index in 0..self.surfaces.len() {
            if !self.redraw_surface_inner(index) {
                complete = false;
            }
        }
        if full && complete {
            self.release_static_source();
        }
    }

    fn redraw_surface(&mut self, index: usize) {
        let full = !self.ui.overview;
        if full {
            self.ensure_static_source();
        }
        let complete = self.redraw_surface_inner(index);
        if full && complete {
            self.release_static_source();
        }
    }

    fn redraw_surface_inner(&mut self, index: usize) -> bool {
        if index >= self.surfaces.len() {
            return true;
        }
        let overview = self.ui.overview;
        let overview_media = if overview {
            self.overview_media()
        } else {
            None
        };
        let format = if self.shm.formats().contains(&wl_shm::Format::Abgr8888) {
            wl_shm::Format::Abgr8888
        } else {
            wl_shm::Format::Argb8888
        };
        let swap = format != wl_shm::Format::Abgr8888;
        let Some(surface) = self.surfaces.get_mut(index) else {
            return true;
        };
        if !surface.configured || surface.width == 0 || surface.height == 0 {
            return true;
        }
        let scale = surface.render_scale();
        let full_w = ((surface.width.max(1) as f32) * scale).round().max(1.0) as u32;
        let full_h = ((surface.height.max(1) as f32) * scale).round().max(1.0) as u32;
        let small_overview = overview && surface.viewport.is_some();
        let (px_w, px_h, index_buf) = if small_overview {
            let max_dim = full_w.max(full_h);
            let (overview_w, overview_h) = if max_dim > 360 {
                let ratio = 360.0 / max_dim as f32;
                (
                    ((full_w as f32 * ratio).round() as u32).max(1),
                    ((full_h as f32 * ratio).round() as u32).max(1),
                )
            } else {
                (full_w, full_h)
            };
            let Some(index_buf) = surface.overview_buffers.acquire_with(
                &mut surface.overview_pool,
                overview_w,
                overview_h,
                format,
            ) else {
                surface.pending = true;
                return false;
            };
            (overview_w, overview_h, index_buf)
        } else {
            let Some(index_buf) = surface
                .buffers
                .acquire_with(&mut surface.pool, full_w, full_h, format)
            else {
                surface.pending = true;
                return false;
            };
            (full_w, full_h, index_buf)
        };
        let (media, fade) = if overview {
            (overview_media.as_ref(), None)
        } else {
            (self.media.as_ref(), self.fade.as_ref())
        };
        let wrote = if small_overview {
            let bg = self.bg;
            let pos_x = self.settings.pos_x;
            let pos_y = self.settings.pos_y;
            let WallpaperSurface {
                overview_buffers,
                overview_pool,
                ..
            } = surface;
            match overview_buffers.canvas(index_buf, overview_pool) {
                Some(canvas) => {
                    let Some(mut target) = PixmapMut::from_bytes(canvas, px_w, px_h) else {
                        return false;
                    };
                    render_into(&mut target, media, None, bg, pos_x, pos_y);
                    if swap {
                        for px in target.data_mut().chunks_exact_mut(4) {
                            px.swap(0, 2);
                        }
                    }
                    release_canvas(target.data_mut());
                    true
                }
                None => false,
            }
        } else if gpu::active() {
            let pixmap = render_pixmap(
                media,
                fade,
                self.bg,
                self.settings.pos_x,
                self.settings.pos_y,
                surface,
            );
            let src = pixmap.data();
            let WallpaperSurface { buffers, pool, .. } = surface;
            match buffers.canvas(index_buf, pool) {
                Some(canvas) => {
                    if swap {
                        for (dst, px) in canvas.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                            dst[0] = px[2];
                            dst[1] = px[1];
                            dst[2] = px[0];
                            dst[3] = px[3];
                        }
                    } else {
                        let len = src.len().min(canvas.len());
                        canvas[..len].copy_from_slice(&src[..len]);
                    }
                    release_canvas(canvas);
                    true
                }
                None => false,
            }
        } else {
            let bg = self.bg;
            let pos_x = self.settings.pos_x;
            let pos_y = self.settings.pos_y;
            let WallpaperSurface { buffers, pool, .. } = surface;
            match buffers.canvas(index_buf, pool) {
                Some(canvas) => {
                    let Some(mut target) = PixmapMut::from_bytes(canvas, px_w, px_h) else {
                        return false;
                    };
                    render_into(&mut target, media, fade, bg, pos_x, pos_y);
                    if swap {
                        for px in target.data_mut().chunks_exact_mut(4) {
                            px.swap(0, 2);
                        }
                    }
                    release_canvas(target.data_mut());
                    true
                }
                None => false,
            }
        };
        if !wrote {
            surface.pending = true;
            return false;
        }
        let wl = surface.layer.wl_surface();
        if let Some(viewport) = &surface.viewport {
            viewport.set_destination(surface.width.max(1) as i32, surface.height.max(1) as i32);
            wl.set_buffer_scale(1);
        } else {
            wl.set_buffer_scale(surface.scale.max(1));
        }
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        let attached = if small_overview {
            surface.overview_buffers.attach(index_buf, &wl)
        } else {
            surface.buffers.attach(index_buf, &wl)
        };
        if !attached {
            surface.pending = true;
            return false;
        }
        surface.layer.commit();
        surface.pending = false;
        true
    }

    fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Daemon(value) => self.apply_daemon(&value),
            AppEvent::Loaded(generation, result) => {
                if generation != self.load_generation {
                    return;
                }
                let loaded = match result {
                    Ok(loaded) => loaded,
                    Err(err) => {
                        eprintln!("sharkshelld: wallpaper load failed: {}", err);
                        return;
                    }
                };
                self.media_generation += 1;
                let media_generation = self.media_generation;
                self.stop_video();
                let outgoing = self.media.take();
                let old_pos_x = self.settings.pos_x;
                let old_pos_y = self.settings.pos_y;
                let mut fade_start = Some(Instant::now());
                self.overview_blur = None;
                match loaded {
                    LoadedMedia::Static {
                        pixmap,
                        overview_dark,
                        overview_light,
                        cache_path,
                        source_path,
                    } => {
                        self.media = Some(Media {
                            kind: MediaKind::Static(StaticSource {
                                source: Some(Rc::new(pixmap)),
                                cache_path,
                                source_path,
                            }),
                            overview: Some(StaticOverview {
                                dark: Rc::new(overview_dark),
                                light: Rc::new(overview_light),
                            }),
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
                        let path = self.settings.path.clone();
                        self.media = Some(Media {
                            kind: MediaKind::Video { frame: None },
                            overview: None,
                        });
                        self.start_video(media_generation, &path, decode_w, decode_h);
                        fade_start = None;
                    }
                }
                self.fade = outgoing.map(|outgoing| Fade {
                    outgoing,
                    old_pos_x,
                    old_pos_y,
                    start: fade_start,
                    duration: FADE_DURATION,
                });
                self.update_video_pause();
                self.redraw_all();
            }
            AppEvent::VideoFrame(generation, width, height, data) => {
                if generation != self.media_generation || self.effective_paused() {
                    return;
                }
                let Some(size) = IntSize::from_wh(width, height) else {
                    return;
                };
                let Some(pixmap) = Pixmap::from_vec(data, size) else {
                    return;
                };
                let mut accepted = false;
                if let Some(media) = self.media.as_mut() {
                    if let MediaKind::Video { frame, .. } = &mut media.kind {
                        *frame = Some(Rc::new(pixmap));
                        accepted = true;
                    }
                }
                if accepted {
                    if let Some(fade) = self.fade.as_mut() {
                        if fade.start.is_none() {
                            fade.start = Some(Instant::now());
                        }
                    }
                    self.overview_blur = None;
                    self.redraw_all();
                }
            }
            AppEvent::VideoExit(generation) => {
                if generation != self.media_generation {
                    return;
                }
                if let Some(video) = self.video.as_ref() {
                    if video.generation == generation && !video.kill.load(Ordering::Relaxed) {
                        self.update_video_pause();
                    }
                }
            }
        }
    }

    fn tick(&mut self) -> Duration {
        let now = Instant::now();
        let mut dirty = false;
        if now.duration_since(self.last_settings_check) >= SETTINGS_INTERVAL {
            self.last_settings_check = now;
            if self.refresh_settings() {
                dirty = true;
            }
        }
        if let Some(fade) = self.fade.as_ref() {
            if let Some(start) = fade.start {
                if now.saturating_duration_since(start) >= fade.duration {
                    self.fade = None;
                }
                dirty = true;
            }
        }
        if !self.effective_paused() {
            let mut advanced = false;
            if let Some(media) = self.media.as_mut() {
                if let MediaKind::Animated {
                    frames,
                    delays,
                    index,
                    next_at,
                } = &mut media.kind
                {
                    if !frames.is_empty() && now >= *next_at {
                        *index = (*index + 1) % frames.len();
                        let delay = delays
                            .get(*index)
                            .copied()
                            .unwrap_or(Duration::from_millis(100))
                            .max(Duration::from_millis(10));
                        *next_at = now + delay;
                        advanced = true;
                    }
                }
            }
            if advanced {
                self.overview_blur = None;
                dirty = true;
            }
        }
        if dirty {
            self.redraw_all();
        }
        let mut pending_redraw = false;
        for index in 0..self.surfaces.len() {
            if self.surfaces[index].pending {
                self.redraw_surface(index);
            }
            if self.surfaces[index].pending {
                pending_redraw = true;
            }
        }
        let mut delay = if pending_redraw {
            Duration::from_millis(5)
        } else {
            Duration::from_millis(1000)
        };
        if !self.effective_paused() {
            if let Some(media) = self.media.as_ref() {
                if let MediaKind::Animated { next_at, .. } = &media.kind {
                    let until = next_at.saturating_duration_since(now);
                    delay = delay.min(until.max(Duration::from_millis(5)));
                }
            }
        }
        if let Some(fade) = self.fade.as_ref() {
            if let Some(start) = fade.start {
                let until = fade
                    .duration
                    .saturating_sub(now.saturating_duration_since(start));
                delay = delay.min(until.max(Duration::from_millis(5)));
            }
        }
        delay.max(Duration::from_millis(5))
    }
}

fn apply_niri_event(ui: &mut UiState, event: &Value) -> bool {
    if let Some(changed) = event.get("WindowsChanged") {
        let before = ui.focused_id;
        ui.focused_id = focused_from_windows(changed.get("windows"));
        return ui.focused_id != before;
    }
    if let Some(changed) = event.get("WindowOpenedOrChanged") {
        if let Some(window) = changed.get("window") {
            if window.get("is_focused").and_then(Value::as_bool) == Some(true) {
                let id = window.get("id").and_then(Value::as_i64);
                let before = ui.focused_id;
                ui.focused_id = id;
                return ui.focused_id != before;
            }
        }
        return false;
    }
    if let Some(changed) = event.get("WindowClosed") {
        let id = changed.get("id").and_then(Value::as_i64);
        if id.is_some() && ui.focused_id == id {
            ui.focused_id = None;
            return true;
        }
        return false;
    }
    if let Some(changed) = event.get("WindowFocusChanged") {
        let id = changed.get("id").and_then(Value::as_i64);
        let before = ui.focused_id;
        ui.focused_id = id;
        return ui.focused_id != before;
    }
    if let Some(changed) = event.get("OverviewOpenedOrClosed") {
        let open = changed
            .get("is_open")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let before = ui.overview;
        ui.overview = open;
        return ui.overview != before;
    }
    false
}

fn focused_from_windows(value: Option<&Value>) -> Option<i64> {
    value
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter().find_map(|window| {
                if window.get("is_focused").and_then(Value::as_bool) == Some(true) {
                    window.get("id").and_then(Value::as_i64)
                } else {
                    None
                }
            })
        })
}

fn current_source(media: &Media) -> Option<&Rc<Pixmap>> {
    match &media.kind {
        MediaKind::Static(state) => state.source.as_ref(),
        MediaKind::Animated { frames, index, .. } => frames.get(*index),
        MediaKind::Video { frame, .. } => frame.as_ref(),
    }
}

fn fade_alpha(fade: &Fade) -> Option<f32> {
    let start = fade.start?;
    let elapsed = Instant::now().saturating_duration_since(start);
    if elapsed >= fade.duration || fade.duration.is_zero() {
        return Some(1.0);
    }
    let t = (elapsed.as_secs_f32() / fade.duration.as_secs_f32()).clamp(0.0, 1.0);
    Some(t * t * (3.0 - 2.0 * t))
}

fn draw_media(
    pixmap: &mut PixmapMut,
    media: &Media,
    pos_x: f32,
    pos_y: f32,
    opacity: f32,
) {
    let Some(source) = current_source(media) else {
        return;
    };
    let source: &Pixmap = source;
    if source.width() == 0 || source.height() == 0 || opacity <= 0.0 {
        return;
    }
    let pw = pixmap.width() as f32;
    let ph = pixmap.height() as f32;
    let src_w = source.width() as f32;
    let src_h = source.height() as f32;
    let cover = (pw / src_w).max(ph / src_h);
    let draw_w = src_w * cover;
    let draw_h = src_h * cover;
    let dx = (pw - draw_w) * pos_x.clamp(0.0, 1.0);
    let dy = (ph - draw_h) * pos_y.clamp(0.0, 1.0);
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        opacity: opacity.clamp(0.0, 1.0),
        blend_mode: BlendMode::SourceOver,
    };
    let transform = Transform::from_row(cover, 0.0, 0.0, cover, dx, dy);
    pixmap.draw_pixmap(0, 0, source.as_ref(), &paint, transform, None);
}

fn render_into(
    pixmap: &mut PixmapMut,
    media: Option<&Media>,
    fade: Option<&Fade>,
    bg: BgColor,
    pos_x: f32,
    pos_y: f32,
) {
    pixmap.fill(bg.skia());
    if let Some(fade) = fade {
        draw_media(pixmap, &fade.outgoing, fade.old_pos_x, fade.old_pos_y, 1.0);
        if let Some(alpha) = fade_alpha(fade) {
            if let Some(media) = media {
                if current_source(media).is_some() {
                    draw_media(pixmap, media, pos_x, pos_y, alpha);
                }
            }
        }
        return;
    }
    if let Some(media) = media {
        draw_media(pixmap, media, pos_x, pos_y, 1.0);
    }
}

fn blur_overview(source: &Pixmap, dark: bool) -> Pixmap {
    let width = source.width();
    let height = source.height();
    if width == 0 || height == 0 {
        return Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    }
    let max_dim = width.max(height);
    let (target_w, target_h) = if max_dim > 360 {
        let scale = 360.0 / max_dim as f32;
        (
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
        )
    } else {
        (width, height)
    };
    let tw = target_w as usize;
    let th = target_h as usize;
    let sw = width as usize;
    let sh = height as usize;
    let src = source.data();
    let mut raw = vec![0u8; tw * th * 4];
    for y in 0..th {
        let sy0 = y * sh / th;
        let sy1 = (((y + 1) * sh) / th).max(sy0 + 1).min(sh);
        let sy_span = sy1 - sy0;
        let dst_row = &mut raw[y * tw * 4..(y + 1) * tw * 4];
        for x in 0..tw {
            let sx0 = x * sw / tw;
            let sx1 = (((x + 1) * sw) / tw).max(sx0 + 1).min(sw);
            let sx_span = sx1 - sx0;
            let mut acc = [0u32; 4];
            for j in 0..4usize {
                let sy = (sy0 + ((2 * j + 1) * sy_span) / 8).min(sy1 - 1);
                let row = &src[sy * sw * 4..(sy + 1) * sw * 4];
                for i in 0..4usize {
                    let sx = (sx0 + ((2 * i + 1) * sx_span) / 8).min(sx1 - 1);
                    let p = &row[sx * 4..sx * 4 + 4];
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                    acc[3] += p[3] as u32;
                }
            }
            let di = x * 4;
            dst_row[di] = (acc[0] / 16) as u8;
            dst_row[di + 1] = (acc[1] / 16) as u8;
            dst_row[di + 2] = (acc[2] / 16) as u8;
            dst_row[di + 3] = (acc[3] / 16) as u8;
        }
    }
    let Some(image) = RgbaImage::from_raw(target_w, target_h, raw) else {
        return Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    };
    let sigma = (target_w.max(target_h) as f32 / 90.0).max(2.0);
    let blurred = image::imageops::fast_blur(&image, sigma);
    let mut raw = blurred.into_raw();
    for px in raw.chunks_exact_mut(4) {
        if dark {
            px[0] = (px[0] as f32 * 0.80) as u8;
            px[1] = (px[1] as f32 * 0.80) as u8;
            px[2] = (px[2] as f32 * 0.80) as u8;
        } else {
            let wash = |value: u8| (value as f32 + (255.0 - value as f32) * 0.16) as u8;
            px[0] = wash(px[0]);
            px[1] = wash(px[1]);
            px[2] = wash(px[2]);
        }
    }
    let Some(size) = IntSize::from_wh(target_w, target_h) else {
        return Pixmap::new(1, 1).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    };
    Pixmap::from_vec(raw, size).unwrap_or_else(|| Pixmap::new(1, 1).unwrap())
}

fn release_canvas(canvas: &mut [u8]) {
    if canvas.is_empty() {
        return;
    }
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    if page == 0 {
        return;
    }
    let start = canvas.as_mut_ptr() as usize & !(page - 1);
    let end = (canvas.as_mut_ptr() as usize + canvas.len() + page - 1) & !(page - 1);
    if end > start {
        unsafe {
            libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_DONTNEED);
        }
    }
}

fn push_media_scene(
    scene: &mut gpu::Scene,
    target_w: f32,
    target_h: f32,
    media: &Media,
    pos_x: f32,
    pos_y: f32,
    opacity: f32,
) {
    let Some(source) = current_source(media) else {
        return;
    };
    let src_w = source.width();
    let src_h = source.height();
    if src_w == 0 || src_h == 0 || opacity <= 0.0 {
        return;
    }
    let src_wf = src_w as f32;
    let src_hf = src_h as f32;
    let cover = (target_w / src_wf).max(target_h / src_hf);
    let draw_w = src_wf * cover;
    let draw_h = src_hf * cover;
    let dx = (target_w - draw_w) * pos_x.clamp(0.0, 1.0);
    let dy = (target_h - draw_h) * pos_y.clamp(0.0, 1.0);
    scene.commands.push(GpuCommand::Pixmap {
        x: dx,
        y: dy,
        w: draw_w,
        h: draw_h,
        pixmap: Rc::clone(source),
        opacity: opacity.clamp(0.0, 1.0),
        filter: GpuFilter::Bilinear,
    });
}

fn render_pixmap(
    media: Option<&Media>,
    fade: Option<&Fade>,
    bg: BgColor,
    pos_x: f32,
    pos_y: f32,
    surface: &WallpaperSurface,
) -> Pixmap {
    let scale = surface.render_scale();
    let pw = ((surface.width.max(1) as f32) * scale).round().max(1.0) as u32;
    let ph = ((surface.height.max(1) as f32) * scale).round().max(1.0) as u32;
    let mut pixmap = Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
    if let Some(mut scene) = gpu::new_scene() {
        let tw = pw as f32;
        let th = ph as f32;
        scene.commands.push(GpuCommand::Rect {
            x: 0.0,
            y: 0.0,
            w: tw,
            h: th,
            color: [bg.r, bg.g, bg.b, 255],
        });
        if let Some(fade) = fade {
            push_media_scene(
                &mut scene,
                tw,
                th,
                &fade.outgoing,
                fade.old_pos_x,
                fade.old_pos_y,
                1.0,
            );
            if let Some(alpha) = fade_alpha(fade) {
                if let Some(media) = media {
                    if current_source(media).is_some() {
                        push_media_scene(&mut scene, tw, th, media, pos_x, pos_y, alpha);
                    }
                }
            }
        } else if let Some(media) = media {
            push_media_scene(&mut scene, tw, th, media, pos_x, pos_y, 1.0);
        }
        gpu::draw_scene(&scene, &mut pixmap);
        return pixmap;
    }
    render_into(&mut pixmap.as_mut(), media, fade, bg, pos_x, pos_y);
    pixmap
}

fn wallpaper_extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_lowercase()
}

fn is_video_extension(ext: &str) -> bool {
    matches!(
        ext,
        "mp4"
            | "m4v"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "ogv"
            | "mpg"
            | "mpeg"
            | "m2ts"
            | "mts"
            | "ts"
            | "3gp"
            | "3g2"
            | "flv"
            | "wmv"
            | "asf"
            | "vob"
            | "divx"
            | "f4v"
            | "rm"
            | "rmvb"
            | "mxf"
            | "m2v"
            | "m1v"
            | "apng"
    )
}

fn load_media(path: &str) -> Result<LoadedMedia, String> {
    let file_path = Path::new(path);
    if !file_path.is_file() {
        return Err(format!("not a file: {}", path));
    }
    let ext = wallpaper_extension(file_path);
    if is_video_extension(&ext) {
        let (width, height) = probe_video(file_path)?;
        return Ok(LoadedMedia::Video { width, height });
    }
    if ext == "gif" {
        return load_animation(file_path, &ext);
    }
    if ext == "webp" {
        let file = File::open(file_path).map_err(|err| err.to_string())?;
        let decoder = WebPDecoder::new(BufReader::new(file)).map_err(|err| err.to_string())?;
        if decoder.has_animation() {
            return load_animation(file_path, &ext);
        }
    }
    let cache_path = decoded_cache_path(file_path);
    if let Some(cache) = cache_path.as_ref() {
        if let Some(pixmap) = read_cached_pixmap(cache) {
            return Ok(loaded_static(
                pixmap,
                path.to_string(),
                Some(cache.clone()),
            ));
        }
    }
    let bytes = fs::read(file_path).map_err(|err| err.to_string())?;
    let image = crate::artwork::decode_rgba(&bytes, true).map_err(|err| err.to_string())?;
    let image = maybe_downscale(image);
    let pixmap = rgba_into_pixmap(image).ok_or_else(|| "invalid image".to_string())?;
    if let Some(cache) = cache_path.as_ref() {
        write_cached_pixmap(cache, pixmap.width(), pixmap.height(), pixmap.data());
    }
    Ok(loaded_static(pixmap, path.to_string(), cache_path))
}

fn loaded_static(
    pixmap: Pixmap,
    source_path: String,
    cache_path: Option<PathBuf>,
) -> LoadedMedia {
    let overview_dark = blur_overview(&pixmap, true);
    let overview_light = blur_overview(&pixmap, false);
    LoadedMedia::Static {
        pixmap,
        overview_dark,
        overview_light,
        cache_path,
        source_path,
    }
}

fn reload_static_pixmap(path: &str) -> Option<Pixmap> {
    match load_media(path).ok()? {
        LoadedMedia::Static { pixmap, .. } => Some(pixmap),
        _ => None,
    }
}

fn decoded_cache_path(file_path: &Path) -> Option<PathBuf> {
    let meta = fs::metadata(file_path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let mut hasher = Sha256::new();
    hasher.update(CACHE_VERSION.as_bytes());
    hasher.update(file_path.to_string_lossy().as_bytes());
    hasher.update(meta.len().to_le_bytes());
    hasher.update(modified.to_le_bytes());
    hasher.update(MAX_WIDTH.to_le_bytes());
    hasher.update(MAX_HEIGHT.to_le_bytes());
    let key = format!("{:x}", hasher.finalize());
    Some(
        crate::cache_dir()
            .join("sharkshell")
            .join("wallpaper-cache")
            .join(format!("{}.rgba", key)),
    )
}

fn read_cached_pixmap(path: &Path) -> Option<Pixmap> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != CACHE_MAGIC {
        return None;
    }
    let width = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(header[12..16].try_into().ok()?);
    if width == 0 || height == 0 {
        return None;
    }
    let pixels_len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    let expected = pixels_len.checked_add(16)?;
    if file.metadata().ok()?.len() as usize != expected {
        return None;
    }
    let mut raw = vec![0u8; pixels_len];
    file.read_exact(&mut raw).ok()?;
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(raw, size)
}

fn write_cached_pixmap(path: &Path, width: u32, height: u32, data: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let seq = CACHE_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), seq));
    let result = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(CACHE_MAGIC)?;
        file.write_all(&width.to_le_bytes())?;
        file.write_all(&height.to_le_bytes())?;
        file.write_all(data)?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn load_animation(path: &Path, ext: &str) -> Result<LoadedMedia, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let reader = BufReader::new(file);
    let frames = if ext == "gif" {
        let decoder = GifDecoder::new(reader).map_err(|err| err.to_string())?;
        decoder
            .into_frames()
            .collect_frames()
            .map_err(|err| err.to_string())?
    } else {
        let decoder = WebPDecoder::new(reader).map_err(|err| err.to_string())?;
        decoder
            .into_frames()
            .collect_frames()
            .map_err(|err| err.to_string())?
    };
    if frames.is_empty() {
        return Err("animation has no frames".to_string());
    }
    let (width, height) = frames[0].buffer().dimensions();
    let (target_w, target_h) = fit_size(width, height);
    let mut pixmaps = Vec::with_capacity(frames.len());
    let mut delays = Vec::with_capacity(frames.len());
    for frame in frames {
        let delay: Duration = frame.delay().into();
        let delay = if delay.is_zero() {
            Duration::from_millis(100)
        } else {
            delay.max(Duration::from_millis(10))
        };
        let mut buffer = frame.into_buffer();
        if target_w != width || target_h != height {
            buffer = image::imageops::resize(&buffer, target_w, target_h, FilterType::Triangle);
        }
        let pixmap = rgba_into_pixmap(buffer).ok_or_else(|| "invalid frame".to_string())?;
        pixmaps.push(pixmap);
        delays.push(delay);
    }
    if pixmaps.len() == 1 {
        let pixmap = pixmaps.pop().unwrap();
        return Ok(loaded_static(
            pixmap,
            path.to_string_lossy().into_owned(),
            None,
        ));
    }
    Ok(LoadedMedia::Animated {
        frames: pixmaps,
        delays,
    })
}

fn fit_size(width: u32, height: u32) -> (u32, u32) {
    if width <= MAX_WIDTH && height <= MAX_HEIGHT {
        return (width.max(1), height.max(1));
    }
    let scale = (MAX_WIDTH as f64 / width as f64).min(MAX_HEIGHT as f64 / height as f64);
    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

fn maybe_downscale(image: RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    let (target_w, target_h) = fit_size(width, height);
    if target_w == width && target_h == height {
        return image;
    }
    image::imageops::resize(&image, target_w, target_h, FilterType::Triangle)
}

fn rgba_into_pixmap(image: RgbaImage) -> Option<Pixmap> {
    let (width, height) = image.dimensions();
    let mut raw = image.into_raw();
    let has_alpha = raw.chunks_exact(4).any(|px| px[3] != 255);
    if has_alpha {
        for px in raw.chunks_exact_mut(4) {
            let alpha = px[3] as u32;
            if alpha == 255 {
                continue;
            }
            px[0] = ((px[0] as u32 * alpha + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * alpha + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * alpha + 127) / 255) as u8;
        }
    }
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(raw, size)
}

fn probe_video(path: &Path) -> Result<(u32, u32), String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
        ])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    if !output.status.success() {
        return Err("ffprobe failed".to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim();
        let mut parts = line.split('x');
        let width = parts.next().and_then(|v| v.parse::<u32>().ok());
        let height = parts.next().and_then(|v| v.parse::<u32>().ok());
        if let (Some(width), Some(height)) = (width, height) {
            if width > 0 && height > 0 {
                return Ok((width, height));
            }
        }
    }
    Err("could not determine video size".to_string())
}

fn video_decode_size(width: u32, height: u32) -> (u32, u32) {
    let (width, height) = fit_size(width, height);
    let even = |value: u32| (value.max(2) & !1).max(2);
    (even(width), even(height))
}

fn spawn_video(
    path: &str,
    width: u32,
    height: u32,
    generation: u64,
    tx: channel::Sender<AppEvent>,
    paused: Arc<AtomicBool>,
    kill: Arc<AtomicBool>,
) -> Result<Child, String> {
    let filter = format!(
        "scale={}:{}:flags=bilinear,fps={}",
        width, height, MAX_VIDEO_FPS
    );
    let mut child = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-re",
            "-stream_loop",
            "-1",
            "-noautorotate",
            "-i",
            path,
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &filter,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| err.to_string())?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("ffmpeg stdout unavailable".to_string());
    };
    thread::spawn(move || {
        let frame_len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if frame_len == 0 {
            let _ = tx.send(AppEvent::VideoExit(generation));
            return;
        }
        let mut reader = BufReader::with_capacity(frame_len.min(1 << 20).max(64 * 1024), stdout);
        loop {
            while paused.load(Ordering::Relaxed) {
                if kill.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            if kill.load(Ordering::Relaxed) {
                return;
            }
            let mut data = vec![0u8; frame_len];
            if reader.read_exact(&mut data).is_err() {
                break;
            }
            if kill.load(Ordering::Relaxed) {
                break;
            }
            if tx
                .send(AppEvent::VideoFrame(generation, width, height, data))
                .is_err()
            {
                return;
            }
        }
        let _ = tx.send(AppEvent::VideoExit(generation));
    });
    Ok(child)
}

fn daemon_thread(tx: channel::Sender<AppEvent>) {
    let path = socket_path();
    loop {
        match std::os::unix::net::UnixStream::connect(&path) {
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
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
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
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some(info) = self.output_state.info(&output) {
            let scale = info.scale_factor.max(1);
            let mut changed = false;
            for surface in &mut self.surfaces {
                if surface.output == output && surface.scale != scale {
                    surface.scale = scale;
                    if surface.fractional.is_none() {
                        if let Some(preferred) = &surface.preferred {
                            preferred.store((scale as u32) * 120, Ordering::Relaxed);
                        }
                    }
                    changed = true;
                }
            }
            if changed {
                self.redraw_all();
            }
        }
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.surfaces.retain(|s| s.output != output);
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        self.surfaces
            .retain(|s| s.layer.wl_surface() != layer.wl_surface());
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let Some(index) = self
            .surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == layer.wl_surface())
        else {
            return;
        };
        let info = self.output_state.info(&self.surfaces[index].output);
        let logical_w = info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(w, _)| w as u32)
            .unwrap_or(1920);
        let logical_h = info
            .as_ref()
            .and_then(|i| i.logical_size)
            .map(|(_, h)| h as u32)
            .unwrap_or(1080);
        let new_w = if configure.new_size.0 > 0 {
            configure.new_size.0
        } else {
            logical_w
        };
        let new_h = if configure.new_size.1 > 0 {
            configure.new_size.1
        } else {
            logical_h
        };
        let surface = &mut self.surfaces[index];
        surface.width = new_w.max(1);
        surface.height = new_h.max(1);
        if let Some(info) = info {
            surface.scale = info.scale_factor.max(1);
            if surface.fractional.is_none() {
                if let Some(preferred) = &surface.preferred {
                    preferred.store((surface.scale as u32) * 120, Ordering::Relaxed);
                }
            }
        }
        surface.configured = true;
        self.redraw_surface(index);
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);

wayland_client::delegate_noop!(App: ignore WpViewporter);
wayland_client::delegate_noop!(App: ignore WpViewport);
wayland_client::delegate_noop!(App: ignore WpFractionalScaleManagerV1);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

delegate_dispatch2!(App);

pub fn run() {
    let (tx, rx) = channel::channel::<AppEvent>();
    let settings = WallpaperSettings::load();
    let initial_path = settings.path.clone();
    let initial_generation = if initial_path.is_empty() {
        0
    } else {
        let tx = tx.clone();
        thread::spawn(move || {
            let result = load_media(&initial_path);
            let _ = tx.send(AppEvent::Loaded(1, result));
        });
        1
    };
    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        Err(err) => {
            eprintln!("sharkshelld: wallpaper cannot connect to wayland: {}", err);
            return;
        }
    };
    let (globals, event_queue) = match registry_queue_init::<App>(&conn) {
        Ok(parts) => parts,
        Err(err) => {
            eprintln!("sharkshelld: wallpaper registry init failed: {}", err);
            return;
        }
    };
    let qh = event_queue.handle();
    let compositor_state = match CompositorState::bind(&globals, &qh) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("sharkshelld: wallpaper wl_compositor unavailable: {}", err);
            return;
        }
    };
    let layer_shell = match LayerShell::bind(&globals, &qh) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("sharkshelld: wallpaper wlr-layer-shell unavailable: {}", err);
            return;
        }
    };
    let shm = match Shm::bind(&globals, &qh) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("sharkshelld: wallpaper wl_shm unavailable: {}", err);
            return;
        }
    };
    let viewporter: Option<WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
    let fractional_scale_manager: Option<WpFractionalScaleManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let registry_state = RegistryState::new(&globals);
    let output_state = OutputState::new(&globals, &qh);

    let mut event_loop: EventLoop<App> = match EventLoop::try_new() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            eprintln!("sharkshelld: wallpaper event loop failed: {}", err);
            return;
        }
    };
    let handle = event_loop.handle();

    let mut app = App::new(
        registry_state,
        output_state,
        compositor_state,
        layer_shell,
        shm,
        viewporter,
        fractional_scale_manager,
        settings,
        tx.clone(),
    );
    app.load_generation = initial_generation;

    handle
        .insert_source(rx, |event, _, app: &mut App| {
            if let channel::Event::Msg(event) = event {
                app.handle_event(event);
            }
        })
        .expect("wallpaper channel source");

    {
        let tx = tx.clone();
        thread::spawn(move || daemon_thread(tx));
    }

    let timer = Timer::from_duration(Duration::from_millis(16));
    handle
        .insert_source(timer, |_, _, app: &mut App| {
            let delay = app.tick();
            TimeoutAction::ToDuration(delay)
        })
        .expect("wallpaper timer source");

    app.sync_outputs(&qh);
    WaylandSource::new(conn, event_queue)
        .insert(handle)
        .expect("wallpaper wayland source");

    loop {
        if let Err(err) = event_loop.dispatch(None, &mut app) {
            eprintln!("sharkshelld: wallpaper event loop error: {}", err);
            break;
        }
        if app.exit {
            break;
        }
    }
    app.stop_video();
}
