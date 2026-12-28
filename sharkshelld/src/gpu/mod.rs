mod gl;
mod prepare;
mod scene;
mod vk;

use std::env;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use tiny_skia::{Color as SkColor, Pixmap};

pub(crate) use scene::rrect_path;
pub use scene::{Command, Filter, Scene};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Vulkan,
    OpenGL,
    Software,
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Vulkan => "vulkan",
            Backend::OpenGL => "opengl",
            Backend::Software => "software",
        }
    }
}

enum ActiveRenderer {
    Vulkan(vk::Renderer),
    OpenGl(gl::Renderer),
}

#[derive(Clone, Debug)]
pub struct RendererStatus {
    pub backend: Backend,
    pub device: String,
    pub detail: String,
}

struct ThreadState {
    initialized: bool,
    active: Option<ActiveRenderer>,
    selected: Backend,
    epoch: u64,
}

static STATE: Mutex<ThreadState> = Mutex::new(ThreadState {
    initialized: false,
    active: None,
    selected: Backend::Software,
    epoch: 0,
});

static LOGGED: AtomicBool = AtomicBool::new(false);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static STATUS: OnceLock<Mutex<RendererStatus>> = OnceLock::new();

fn parse_backend(value: &str) -> Option<Backend> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => None,
        "vulkan" | "vk" => Some(Backend::Vulkan),
        "opengl" | "gl" | "egl" | "gles" => Some(Backend::OpenGL),
        "software" | "cpu" | "skia" => Some(Backend::Software),
        _ => None,
    }
}

fn env_backend() -> Option<Backend> {
    let value = env::var("SHARKSHELL_RENDERER").ok()?;
    parse_backend(&value)
}

fn setting_backend() -> Option<Backend> {
    let doc = crate::settings::load();
    let value = crate::settings::get_str(&doc, "system", "renderer")?;
    parse_backend(value)
}

fn configured_backend() -> Option<Backend> {
    setting_backend().or_else(env_backend)
}

fn status_cell() -> &'static Mutex<RendererStatus> {
    STATUS.get_or_init(|| {
        Mutex::new(RendererStatus {
            backend: Backend::Software,
            device: String::new(),
            detail: "not initialized".into(),
        })
    })
}

fn publish_status(status: RendererStatus) {
    let mut guard = status_cell()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    *guard = status;
}

pub fn status() -> RendererStatus {
    let guard = status_cell()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    guard.clone()
}

pub fn reload() {
    EPOCH.fetch_add(1, Ordering::Relaxed);
}

fn log_line(message: &str) {
    if !LOGGED.swap(true, Ordering::Relaxed) {
        eprintln!("sharkshelld: renderer: {}", message);
    }
}

fn init_state(state: &mut ThreadState) {
    state.initialized = true;
    state.epoch = EPOCH.load(Ordering::Relaxed);
    let forced = configured_backend();
    let order: Vec<Backend> = match forced {
        Some(Backend::Vulkan) => vec![Backend::Vulkan, Backend::OpenGL, Backend::Software],
        Some(Backend::OpenGL) => vec![Backend::OpenGL, Backend::Software],
        Some(Backend::Software) => vec![Backend::Software],
        None => vec![Backend::Vulkan, Backend::OpenGL, Backend::Software],
    };
    let allow_software = matches!(forced, Some(Backend::Vulkan) | Some(Backend::OpenGL));
    let mut errors = Vec::new();
    for backend in order {
        match backend {
            Backend::Vulkan => match vk::Renderer::new(allow_software) {
                Ok(renderer) => {
                    let device = renderer.device_name().to_string();
                    let detail = format!("vulkan ({})", device);
                    publish_status(RendererStatus {
                        backend: Backend::Vulkan,
                        device,
                        detail: detail.clone(),
                    });
                    log_line(&detail);
                    state.selected = Backend::Vulkan;
                    state.active = Some(ActiveRenderer::Vulkan(renderer));
                    return;
                }
                Err(err) => errors.push(format!("vulkan: {}", err)),
            },
            Backend::OpenGL => match gl::Renderer::new(allow_software) {
                Ok(renderer) => {
                    let device = renderer.device_name().to_string();
                    let detail = format!("opengl ({})", device);
                    publish_status(RendererStatus {
                        backend: Backend::OpenGL,
                        device,
                        detail: detail.clone(),
                    });
                    log_line(&detail);
                    state.selected = Backend::OpenGL;
                    state.active = Some(ActiveRenderer::OpenGl(renderer));
                    return;
                }
                Err(err) => errors.push(format!("opengl: {}", err)),
            },
            Backend::Software => break,
        }
    }
    state.selected = Backend::Software;
    state.active = None;
    let detail = if errors.is_empty() {
        "software".to_string()
    } else {
        format!("software ({})", errors.join("; "))
    };
    publish_status(RendererStatus {
        backend: Backend::Software,
        device: "CPU".into(),
        detail: detail.clone(),
    });
    log_line(&detail);
}

fn ensure_init(state: &mut ThreadState) {
    let epoch = EPOCH.load(Ordering::Relaxed);
    if !state.initialized || state.epoch != epoch {
        state.active = None;
        init_state(state);
    }
}

pub fn active() -> bool {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    ensure_init(&mut state);
    state.active.is_some()
}

pub fn new_scene() -> Option<Scene> {
    if active() {
        Some(Scene::new())
    } else {
        None
    }
}

pub fn render_scene(scene: &Scene, pixmap: &mut Pixmap) -> bool {
    if scene.commands.is_empty() {
        pixmap.fill(SkColor::TRANSPARENT);
        return true;
    }
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    ensure_init(&mut state);
    let result = match state.active.as_mut() {
        Some(ActiveRenderer::Vulkan(renderer)) => renderer.render(scene, pixmap),
        Some(ActiveRenderer::OpenGl(renderer)) => renderer.render(scene, pixmap),
        None => return false,
    };
    match result {
        Ok(()) => true,
        Err(err) => {
            if !LOGGED.swap(true, Ordering::Relaxed) {
                eprintln!("sharkshelld: renderer: draw failed: {}", err);
            }
            false
        }
    }
}

pub fn draw_scene(scene: &Scene, pixmap: &mut Pixmap) {
    if !render_scene(scene, pixmap) {
        scene.render_cpu(pixmap);
    }
}

pub fn trim() {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if !state.initialized {
        return;
    }
    match state.active.as_mut() {
        Some(ActiveRenderer::Vulkan(renderer)) => renderer.trim(),
        Some(ActiveRenderer::OpenGl(renderer)) => renderer.trim(),
        None => {}
    }
}

pub fn probe_backend() -> Backend {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    ensure_init(&mut state);
    state.selected
}
