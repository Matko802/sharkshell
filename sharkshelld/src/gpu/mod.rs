mod gl;
mod prepare;
mod scene;
mod vk;

use std::cell::RefCell;
use std::env;
use std::sync::atomic::{AtomicBool, Ordering};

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

struct ThreadState {
    initialized: bool,
    active: Option<ActiveRenderer>,
    selected: Backend,
}

thread_local! {
    static STATE: RefCell<ThreadState> = RefCell::new(ThreadState {
        initialized: false,
        active: None,
        selected: Backend::Software,
    });
}

static LOGGED: AtomicBool = AtomicBool::new(false);

fn env_backend() -> Option<Backend> {
    let value = env::var("SHARKSHELL_RENDERER").ok()?;
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => None,
        "vulkan" | "vk" => Some(Backend::Vulkan),
        "opengl" | "gl" | "egl" | "gles" => Some(Backend::OpenGL),
        "software" | "cpu" | "skia" => Some(Backend::Software),
        _ => None,
    }
}

fn log_line(message: &str) {
    if !LOGGED.swap(true, Ordering::Relaxed) {
        eprintln!("sharkshelld: renderer: {}", message);
    }
}

fn init_state(state: &mut ThreadState) {
    state.initialized = true;
    let forced = env_backend();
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
                    let message = format!("vulkan ({})", renderer.device_name());
                    log_line(&message);
                    state.selected = Backend::Vulkan;
                    state.active = Some(ActiveRenderer::Vulkan(renderer));
                    return;
                }
                Err(err) => errors.push(format!("vulkan: {}", err)),
            },
            Backend::OpenGL => match gl::Renderer::new(allow_software) {
                Ok(renderer) => {
                    let message = format!("opengl ({})", renderer.device_name());
                    log_line(&message);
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
    if errors.is_empty() {
        log_line("software");
    } else {
        log_line(&format!("software ({})", errors.join("; ")));
    }
}

pub fn active() -> bool {
    STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        if !state.initialized {
            init_state(&mut state);
        }
        state.active.is_some()
    })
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
    STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        if !state.initialized {
            init_state(&mut state);
        }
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
    })
}

pub fn draw_scene(scene: &Scene, pixmap: &mut Pixmap) {
    if !render_scene(scene, pixmap) {
        scene.render_cpu(pixmap);
    }
}

pub fn probe_backend() -> Backend {
    STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        if !state.initialized {
            init_state(&mut state);
        }
        state.selected
    })
}
