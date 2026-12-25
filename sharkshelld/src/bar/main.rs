mod draw;
mod icons;
mod model;
#[path = "../settings.rs"]
mod settings;
mod tray;

use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use calloop::channel;
use calloop::timer::{TimeoutAction, Timer};
use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use serde_json::Value;
use smithay_client_toolkit::compositor::{
    CompositorHandler, CompositorState, Region,
};
use smithay_client_toolkit::delegate_dispatch2;
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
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
use wayland_client::protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};

use draw::{draw_bar, BarData, HitKind, Layout, TrayEntry};
use icons::{Fonts, IconCache};
use model::{
    clamp_pct, write_cava_conf, AudioState, BatteryState, DaemonState, VisMode, VisSettings,
};
use tray::TrayItem;

const BAR_HEIGHT: f32 = 30.0;

pub fn home() -> PathBuf {
    PathBuf::from(env::var("HOME").unwrap_or_else(|_| "/".to_string()))
}

pub fn cache_dir() -> PathBuf {
    env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache"))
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

enum AppEvent {
    Daemon(Value),
    Audio(AudioState),
    Battery(BatteryState),
    VisFrame(u64, Vec<f64>),
    VisExit(u64),
    Tray(Vec<TrayItem>),
}

struct BarSurface {
    output: wl_output::WlOutput,
    name: Option<String>,
    layer: LayerSurface,
    pool: SlotPool,
    buffer: Option<Buffer>,
    width: u32,
    height: u32,
    scale: i32,
    configured: bool,
    layout: Layout,
    hover: Option<HitKind>,
    pointer: (f32, f32),
}

struct VisRuntime {
    settings: VisSettings,
    levels: Vec<f64>,
    wave_levels: Vec<f64>,
    wave_history: Vec<f64>,
    has_audio: bool,
    last_active: Option<Instant>,
    last_sound: Option<Instant>,
    last_frame: Option<Instant>,
    last_restart: Option<Instant>,
    last_display: Option<Instant>,
    hide_deadline: Option<Instant>,
    restart_deadline: Option<Instant>,
    child: Option<Child>,
    generation: u64,
    wanted: bool,
    backend_available: bool,
    visualizer_available: bool,
}

impl VisRuntime {
    fn new() -> Self {
        let mut settings = VisSettings::default();
        settings.load_from_settings();
        let _ = write_cava_conf(&settings);
        let visualizer_available = backend_available();
        VisRuntime {
            settings,
            levels: Vec::new(),
            wave_levels: Vec::new(),
            wave_history: Vec::new(),
            has_audio: false,
            last_active: None,
            last_sound: None,
            last_frame: None,
            last_restart: None,
            last_display: None,
            hide_deadline: None,
            restart_deadline: None,
            child: None,
            generation: 0,
            wanted: false,
            backend_available: visualizer_available,
            visualizer_available,
        }
    }

    fn display_interval(&self) -> Duration {
        let fps = self.settings.render_fps().max(1);
        Duration::from_millis(((1000.0 / fps as f64).round() as u64).max(1))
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
    let local = Path::new("/mnt/ssd/My-Files/Projects/linux stuff/sharkvis/target/release/sharkvis");
    if local.is_file() {
        return true;
    }
    let path_dirs = env::var("PATH").unwrap_or_default();
    for dir in path_dirs.split(':') {
        if dir.is_empty() {
            continue;
        }
        if Path::new(dir).join("sharkvis").is_file() || Path::new(dir).join("cava").is_file() {
            return true;
        }
    }
    false
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    compositor_state: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pointer: Option<wl_pointer::WlPointer>,
    surfaces: Vec<BarSurface>,
    state: DaemonState,
    audio: AudioState,
    battery: BatteryState,
    vis: VisRuntime,
    fonts: Fonts,
    icons: IconCache,
    tray_items: Vec<TrayItem>,
    tray_views: Vec<TrayEntry>,
    clock_text: String,
    last_clock: Option<(u8, u8, u8)>,
    last_settings_check: Instant,
    last_idle_check: Instant,
    last_process_check: Instant,
    last_tray_resolve_scale: i32,
    exit: bool,
    event_tx: channel::Sender<AppEvent>,
}

impl App {
    fn new(
        registry_state: RegistryState,
        output_state: OutputState,
        seat_state: SeatState,
        compositor_state: CompositorState,
        layer_shell: LayerShell,
        shm: Shm,
        event_tx: channel::Sender<AppEvent>,
    ) -> Self {
        let icons = IconCache::new(DaemonState::default().theme.icon_theme);
        let mut app = App {
            registry_state,
            output_state,
            seat_state,
            compositor_state,
            layer_shell,
            shm,
            pointer: None,
            surfaces: Vec::new(),
            state: DaemonState::default(),
            audio: AudioState::default(),
            battery: BatteryState::default(),
            vis: VisRuntime::new(),
            fonts: Fonts::load(),
            icons,
            tray_items: Vec::new(),
            tray_views: Vec::new(),
            clock_text: String::new(),
            last_clock: None,
            last_settings_check: Instant::now(),
            last_idle_check: Instant::now(),
            last_process_check: Instant::now(),
            last_tray_resolve_scale: 0,
            exit: false,
            event_tx,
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

    fn max_scale(&self) -> i32 {
        self.surfaces
            .iter()
            .map(|s| s.scale)
            .max()
            .unwrap_or(1)
            .max(1)
    }

    fn resolve_tray_views(&mut self) {
        let px = (16 * self.max_scale().max(1)) as u32;
        let theme = self.state.theme.icon_theme.clone();
        self.icons.set_theme(theme);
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
        self.last_tray_resolve_scale = self.max_scale();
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
                        let scale = info.scale_factor.max(1);
                        if s.scale != scale {
                            s.scale = scale;
                        }
                        if s.name != info.name {
                            s.name = info.name.clone();
                        }
                    }
                }
            }
            return;
        }
        let info = self.output_state.info(output);
        let scale = info.as_ref().map(|i| i.scale_factor).unwrap_or(1).max(1);
        let name = info.as_ref().and_then(|i| i.name.clone());
        let surface = self.compositor_state.create_surface(qh);
        surface.set_buffer_scale(scale);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Top,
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
            pool,
            buffer: None,
            width: 0,
            height: BAR_HEIGHT as u32,
            scale,
            configured: false,
            layout: Layout::default(),
            hover: None,
            pointer: (-1.0, -1.0),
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
        let media_menu_open = self.state.ui.clock_open && self.state.ui.clock_tab == 2;
        let bar_visible = self.state.ui.bar_shown;
        let wanted = self.vis.settings.topbar
            && self.vis.visualizer_available
            && self.audio.has_streams
            && !self.state.locked
            && !media_menu_open
            && bar_visible;
        if wanted != self.vis.wanted {
            self.vis.wanted = wanted;
            if !wanted {
                self.vis.hide_deadline = None;
                self.vis.clear_visual();
                self.vis.has_audio = false;
                self.vis.last_sound = None;
                self.stop_vis_process();
            }
            return true;
        }
        false
    }

    fn stop_vis_process(&mut self) {
        self.vis.generation += 1;
        self.vis.restart_deadline = None;
        if let Some(mut child) = self.vis.child.take() {
            let _ = child.kill();
            let _ = child.wait();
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
    }

    fn spawn_vis_process(&mut self) {
        let script = self.vis.settings.command();
        let mut command = if env::var("SHARKSHELL_DAEMON").ok().as_deref() == Some("1") {
            let mut c = Command::new("sharkshelld");
            c.arg("spawn").arg("--").arg("sh").arg("-c").arg(&script);
            c
        } else {
            let mut c = Command::new("sh");
            c.arg("-c").arg(&script);
            c
        };
        command.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let child = command.spawn();
        let Ok(mut child) = child else {
            return;
        };
        let stdout = child.stdout.take();
        self.vis.generation += 1;
        let generation = self.vis.generation;
        self.vis.child = Some(child);
        self.vis.last_restart = Some(Instant::now());
        self.vis.last_frame = Some(Instant::now());
        self.vis.restart_deadline = None;
        let tx = self.event_tx.clone();
        thread::spawn(move || {
            if let Some(stdout) = stdout {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let mut arr = Vec::new();
                            for part in line.trim().split(';') {
                                if let Ok(v) = part.trim().parse::<i64>() {
                                    arr.push(clamp_pct(v) as f64);
                                }
                            }
                            if arr.is_empty() {
                                continue;
                            }
                            if tx.send(AppEvent::VisFrame(generation, arr)).is_err() {
                                return;
                            }
                        }
                    }
                }
            }
            let _ = tx.send(AppEvent::VisExit(generation));
        });
    }

    fn handle_vis_exit(&mut self, generation: u64) {
        if generation != self.vis.generation {
            return;
        }
        if let Some(child) = self.vis.child.as_mut() {
            let _ = child.try_wait();
        }
        self.vis.child = None;
        self.vis.hide_deadline = None;
        self.vis.clear_visual();
        self.redraw_all();
    }

    fn handle_vis_frame(&mut self, generation: u64, arr: Vec<f64>) {
        if generation != self.vis.generation || self.vis.child.is_none() {
            return;
        }
        let now = Instant::now();
        self.vis.last_frame = Some(now);
        let silent = frame_silent(&arr, self.vis.settings.mode);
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
        let interval = self.vis.display_interval();
        if let Some(last_display) = self.vis.last_display {
            if now.duration_since(last_display) < interval {
                self.redraw_all();
                return;
            }
        }
        self.vis.last_display = Some(now);
        if self.vis.settings.mode == VisMode::Wave {
            let stabilized = self
                .vis
                .settings
                .stabilize(&self.vis.wave_levels, &arr);
            self.vis.wave_levels = stabilized.clone();
            self.vis.wave_history.extend(stabilized);
            let len = self.vis.wave_history.len();
            if len > 48 {
                self.vis.wave_history.drain(0..len - 48);
            }
        } else {
            self.vis.levels = arr;
        }
        self.redraw_all();
    }

    fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Daemon(value) => {
                let old_theme = self.state.theme.icon_theme.clone();
                let old_lock = self.state.locked;
                if self.state.apply_message(&value) {
                    if self.state.theme.icon_theme != old_theme {
                        self.resolve_tray_views();
                    }
                    if self.state.locked != old_lock {
                        self.update_vis_wanted();
                    }
                    self.update_vis_wanted();
                    self.redraw_all();
                }
            }
            AppEvent::Audio(audio) => {
                if self.audio != audio {
                    self.audio = audio;
                    self.update_vis_wanted();
                    self.redraw_all();
                }
            }
            AppEvent::Battery(battery) => {
                if self.battery != battery {
                    self.battery = battery;
                    self.redraw_all();
                }
            }
            AppEvent::VisFrame(generation, arr) => self.handle_vis_frame(generation, arr),
            AppEvent::VisExit(generation) => self.handle_vis_exit(generation),
            AppEvent::Tray(items) => {
                self.tray_items = items;
                self.resolve_tray_views();
                self.redraw_all();
            }
        }
    }

    fn tick(&mut self) {
        let mut dirty = false;
        if self.update_clock() {
            dirty = true;
        }
        let now = Instant::now();
        if now.duration_since(self.last_settings_check) >= Duration::from_secs(1) {
            self.last_settings_check = now;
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
                if bars_changed || fps_changed {
                    let _ = write_cava_conf(&self.vis.settings);
                }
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
                if self.vis.wanted && self.vis.child.is_none() {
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
                    self.last_idle_check = now;
                    dirty = true;
                }
            }
        }
        if self.vis.wanted {
            if self.vis.child.is_none() {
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
                if let Some(child) = self.vis.child.as_mut() {
                    if let Ok(Some(_)) = child.try_wait() {
                        self.vis.child = None;
                        self.vis.hide_deadline = None;
                        self.vis.clear_visual();
                        dirty = true;
                    }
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
        let desired_scale = self.max_scale();
        if desired_scale != self.last_tray_resolve_scale && !self.tray_items.is_empty() {
            self.resolve_tray_views();
            dirty = true;
        }
        if dirty {
            self.redraw_all();
        }
    }

    fn redraw_all(&mut self) {
        for i in 0..self.surfaces.len() {
            self.redraw_surface(i);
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
        let surface = &mut self.surfaces[index];
        let width = surface.width.max(1) as f32;
        let height = surface.height.max(1) as f32;
        let scale = surface.scale.max(1) as f32;
        if surface.name.is_none() {
            if let Some(info) = self.output_state.info(&surface.output) {
                surface.name = info.name.clone();
            }
        }
        let hover = surface.hover.clone();
        let screen = surface.name.clone();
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
            screen: screen.as_deref(),
        };
        let (pixmap, layout) = if visible {
            draw_bar(
                &data,
                &self.fonts,
                &mut self.icons,
                width,
                height,
                scale,
                hover.as_ref(),
            )
        } else {
            let pw = (width * scale).round().max(1.0) as u32;
            let ph = (height * scale).round().max(1.0) as u32;
            let pixmap = Pixmap::new(pw, ph).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
            (pixmap, Layout::default())
        };
        let px_w = pixmap.width();
        let px_h = pixmap.height();
        let stride = (px_w * 4) as i32;
        let Ok((buffer, canvas)) = surface.pool.create_buffer(
            px_w as i32,
            px_h as i32,
            stride,
            wl_shm::Format::Argb8888,
        ) else {
            return;
        };
        let src = pixmap.data();
        for (dst, px) in canvas.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            dst[0] = px[2];
            dst[1] = px[1];
            dst[2] = px[0];
            dst[3] = px[3];
        }
        let wl = surface.layer.wl_surface();
        wl.set_buffer_scale(surface.scale.max(1));
        let zone = if visible && !self.state.ui.overview {
            31
        } else {
            0
        };
        surface.layer.set_exclusive_zone(zone);
        if let Ok(region) = Region::new(&self.compositor_state) {
            if visible {
                region.add(0, 0, width as i32, height as i32);
            }
            wl.set_input_region(Some(region.wl_region()));
        }
        wl.damage_buffer(0, 0, px_w as i32, px_h as i32);
        let _ = buffer.attach_to(&wl);
        surface.layer.commit();
        surface.buffer = Some(buffer);
        surface.layout = layout;
        if !visible {
            surface.hover = None;
        }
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

    fn adjust_volume(&mut self, up: bool) {
        let base = if self.audio.vol < 0 { 50 } else { self.audio.vol };
        let next = (base + if up { 5 } else { -5 }).clamp(0, 100);
        self.audio.vol = next;
        self.redraw_all();
        thread::spawn(move || {
            let _ = Command::new("wpctl")
                .args([
                    "set-volume",
                    "@DEFAULT_AUDIO_SINK@",
                    &format!("{}%", next),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }

    fn handle_click(&mut self, index: usize, kind: HitKind, button: u32, x: f32, y: f32) {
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
                if button == 273 {
                    if item.has_menu {
                        tray::context_menu(item.bus, item.path, px, py);
                    }
                } else if button == 274 {
                    tray::secondary_activate(item.bus, item.path, px, py);
                } else if button == 272 {
                    if item.item_is_menu {
                        if item.has_menu {
                            tray::context_menu(item.bus, item.path, px, py);
                        }
                    } else {
                        tray::activate(item.bus, item.path, px, py);
                    }
                }
            }
        }
    }

    fn handle_wheel(&mut self, kind: HitKind, up: bool) {
        match kind {
            HitKind::Quick => self.adjust_volume(up),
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
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.ensure_surface(qh, &output);
        if let Some(info) = self.output_state.info(&output) {
            let mut changed = false;
            for s in &mut self.surfaces {
                if s.output == output {
                    let scale = info.scale_factor.max(1);
                    if s.scale != scale {
                        s.scale = scale;
                        changed = true;
                    }
                    if s.name != info.name {
                        s.name = info.name.clone();
                        changed = true;
                    }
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
            surface.scale = info.scale_factor.max(1);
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
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) {
                self.pointer = Some(pointer);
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
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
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
                    let hit = {
                        let s = &mut self.surfaces[index];
                        if !self.state.ui.bar_shown {
                            None
                        } else {
                            s.pointer = (x, y);
                            s.layout.hit_at(x, y)
                        }
                    };
                    let changed = self.surfaces[index].hover != hit;
                    if changed {
                        self.surfaces[index].hover = hit;
                        self.redraw_surface(index);
                    }
                }
                PointerEventKind::Leave { .. } => {
                    if self.surfaces[index].hover.is_some() {
                        self.surfaces[index].hover = None;
                        self.redraw_surface(index);
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    if !self.state.ui.bar_shown {
                        continue;
                    }
                    let hit = self.surfaces[index].layout.hit_at(x, y);
                    if let Some(kind) = hit {
                        self.handle_click(index, kind, button, x, y);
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
                        self.handle_wheel(kind, up);
                    }
                }
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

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
    let mut last = AudioState::default();
    loop {
        let mut state = AudioState::default();
        if let Ok(output) = Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .stderr(Stdio::null())
            .output()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            state.muted = text.contains("[MUTED]");
            if let Some(pos) = text.find("Volume:") {
                let rest = text[pos + 7..].trim_start();
                let token: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if let Ok(v) = token.parse::<f64>() {
                    state.vol = (v * 100.0).round() as i32;
                }
            }
        }
        state.has_streams = has_active_output_stream();
        if state != last {
            last = state.clone();
            if tx.send(AppEvent::Audio(state)).is_err() {
                return;
            }
        }
        thread::sleep(Duration::from_millis(1500));
    }
}

fn has_active_output_stream() -> bool {
    if let Ok(output) = Command::new("pactl")
        .args(["list", "sink-inputs"])
        .stderr(Stdio::null())
        .output()
    {
        if output.status.success() {
            return String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.trim_start().starts_with("Corked: no"));
        }
    }
    if let Ok(output) = Command::new("pw-dump")
        .stderr(Stdio::null())
        .output()
    {
        if output.status.success() {
            if let Ok(value) = serde_json::from_slice::<Value>(&output.stdout) {
                return pw_has_active_output_stream(&value);
            }
        }
    }
    false
}

fn pw_has_active_output_stream(value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    let mut nodes = std::collections::HashSet::new();
    for item in items {
        if item.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(props) = item
            .get("info")
            .and_then(|info| info.get("props"))
        else {
            continue;
        };
        if props.get("media.class").and_then(Value::as_str) != Some("Stream/Output/Audio") {
            continue;
        }
        if props.get("pulse.corked").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if let Some(id) = item.get("id").and_then(Value::as_u64) {
            nodes.insert(id);
        }
    }
    if nodes.is_empty() {
        return false;
    }
    for item in items {
        if item.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Link") {
            continue;
        }
        let Some(info) = item.get("info") else {
            continue;
        };
        if info.get("state").and_then(Value::as_str) != Some("active") {
            continue;
        }
        let Some(props) = info.get("props") else {
            continue;
        };
        if let Some(id) = props.get("link.output.node").and_then(Value::as_u64) {
            if nodes.contains(&id) {
                return true;
            }
        }
    }
    false
}

fn battery_thread(tx: channel::Sender<AppEvent>) {
    let mut last = BatteryState::default();
    loop {
        let state = read_battery();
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

fn main() {
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
    }
    if unsafe { libc::getppid() } == 1 {
        std::process::exit(0);
    }
    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        Err(err) => {
            eprintln!("sharkshell-bar: cannot connect to wayland: {}", err);
            std::process::exit(1);
        }
    };
    let (globals, mut event_queue) = match registry_queue_init::<App>(&conn) {
        Ok(parts) => parts,
        Err(err) => {
            eprintln!("sharkshell-bar: registry init failed: {}", err);
            std::process::exit(1);
        }
    };
    let qh = event_queue.handle();
    let compositor_state = CompositorState::bind(&globals, &qh).expect("wl_compositor");
    let layer_shell = LayerShell::bind(&globals, &qh).expect("wlr-layer-shell");
    let shm = Shm::bind(&globals, &qh).expect("wl_shm");
    let registry_state = RegistryState::new(&globals);
    let output_state = OutputState::new(&globals, &qh);
    let seat_state = SeatState::new(&globals, &qh);

    let mut event_loop: EventLoop<App> = EventLoop::try_new().expect("event loop");
    let handle = event_loop.handle();
    let (tx, rx) = channel::channel::<AppEvent>();
    let (tray_tx, tray_rx) = channel::channel::<Vec<tray::TrayItem>>();

    let mut app = App::new(
        registry_state,
        output_state,
        seat_state,
        compositor_state,
        layer_shell,
        shm,
        tx.clone(),
    );

    handle
        .insert_source(rx, |event, _, app: &mut App| {
            if let channel::Event::Msg(event) = event {
                app.handle_event(event);
            }
        })
        .expect("channel source");
    handle
        .insert_source(tray_rx, |event, _, app: &mut App| {
            if let channel::Event::Msg(items) = event {
                app.handle_event(AppEvent::Tray(items));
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

    let timer = Timer::from_duration(Duration::from_millis(100));
    handle
        .insert_source(timer, |_, _, app: &mut App| {
            app.tick();
            TimeoutAction::ToDuration(Duration::from_millis(100))
        })
        .expect("timer source");

    let _ = event_queue.roundtrip(&mut app);
    app.sync_outputs(&qh);
    app.redraw_all();
    WaylandSource::new(conn, event_queue)
        .insert(handle)
        .expect("wayland source");

    loop {
        if let Err(err) = event_loop.dispatch(None, &mut app) {
            eprintln!("sharkshell-bar: event loop error: {}", err);
            break;
        }
        if app.exit {
            break;
        }
    }
    app.stop_vis_process();
}
