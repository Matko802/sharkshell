use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::{settings, Ctx};

const LOCAL_SHARKVIS: &str = "/mnt/ssd/My-Files/Projects/linux stuff/sharkvis/target/release/sharkvis";

struct VisState {
    mode: String,
    bars: i64,
    width: i64,
    thickness: i64,
    fps: i64,
    wave_smoothing: f64,
    topbar: bool,
    follow_music: bool,
    sharkvis: bool,
    cava: bool,
    published: String,
    cava_sig: String,
}

static VIS: OnceLock<Mutex<VisState>> = OnceLock::new();

fn state() -> &'static Mutex<VisState> {
    VIS.get_or_init(|| {
        Mutex::new(VisState {
            mode: "bars".to_string(),
            bars: 48,
            width: 140,
            thickness: 1,
            fps: 15,
            wave_smoothing: 0.5,
            topbar: false,
            follow_music: false,
            sharkvis: false,
            cava: false,
            published: String::new(),
            cava_sig: String::new(),
        })
    })
}

fn lock_state() -> MutexGuard<'static, VisState> {
    state().lock().unwrap_or_else(|error| error.into_inner())
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && (meta.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

fn has_in_path(name: &str) -> bool {
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|dir| is_executable(&dir.join(name))))
        .unwrap_or(false)
}

fn backend_available() -> (bool, bool) {
    let sharkvis = is_executable(Path::new(LOCAL_SHARKVIS)) || has_in_path("sharkvis");
    let cava = has_in_path("cava");
    (sharkvis, cava)
}

fn render_fps(fps: i64) -> i64 {
    fps.clamp(1, 60).min(30)
}

fn cava_conf(bars: i64, fps: i64) -> String {
    format!(
        "[general]\nbars = {}\nframerate = {}\n[input]\nmethod = pulse\nsource = auto\n[output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\nascii_max_range = 100\nbar_delimiter = 59\nframe_delimiter = 10\n",
        bars,
        render_fps(fps)
    )
}

fn cava_conf_path() -> PathBuf {
    crate::cache_dir().join("sharkshell/cava.conf")
}

fn write_cava(bars: i64, fps: i64) {
    let path = cava_conf_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = cava_conf(bars, fps);
    if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let _ = fs::write(&path, text);
    }
}

fn load_settings(state: &mut VisState, force_cava: bool) -> bool {
    let doc = settings::load();
    let mut changed = false;
    if let Some(mode) = settings::get_str(&doc, "visualizer", "mode") {
        if matches!(mode, "bars" | "wave" | "oscilloscope") && state.mode != mode {
            state.mode = mode.to_string();
            changed = true;
        }
    }
    if let Some(bars) = settings::get_i64(&doc, "visualizer", "bars") {
        if [24, 32, 48, 64].contains(&bars) && state.bars != bars {
            state.bars = bars;
            changed = true;
        }
    }
    if let Some(width) = settings::get_i64(&doc, "visualizer", "width") {
        if [80, 100, 120, 140, 160, 180, 200, 240].contains(&width) && state.width != width {
            state.width = width;
            changed = true;
        }
    }
    if let Some(thickness) = settings::get_i64(&doc, "visualizer", "thickness") {
        if [1, 2, 3, 4].contains(&thickness) && state.thickness != thickness {
            state.thickness = thickness;
            changed = true;
        }
    }
    if let Some(fps) = settings::get_i64(&doc, "visualizer", "fps") {
        let clamped = fps.clamp(1, 60);
        if state.fps != clamped {
            state.fps = clamped;
            changed = true;
        }
    }
    if let Some(smoothing) = settings::get_f64(&doc, "visualizer", "waveSmoothing") {
        if (0.0..=0.95).contains(&smoothing) && (state.wave_smoothing - smoothing).abs() > 1e-6 {
            state.wave_smoothing = smoothing;
            changed = true;
        }
    }
    if let Some(topbar) = settings::get_bool(&doc, "visualizer", "topbar") {
        if state.topbar != topbar {
            state.topbar = topbar;
            changed = true;
        }
    }
    if let Some(follow) = settings::get_bool(&doc, "visualizer", "followMusic") {
        if state.follow_music != follow {
            state.follow_music = follow;
            changed = true;
        }
    }
    let cava_sig = format!("{}:{}", state.bars, state.fps);
    if force_cava || state.cava_sig != cava_sig {
        write_cava(state.bars, state.fps);
        state.cava_sig = cava_sig;
        changed = true;
    }
    changed
}

fn snapshot(state: &VisState) -> Value {
    let effective_fps = state.fps.clamp(1, 60);
    json!({
        "type": "visualizer",
        "mode": state.mode,
        "bars": state.bars,
        "width": state.width,
        "thickness": state.thickness,
        "fps": state.fps,
        "effective_fps": effective_fps,
        "render_fps": render_fps(state.fps),
        "wave_smoothing": state.wave_smoothing,
        "topbar": state.topbar,
        "follow_music": state.follow_music,
        "sharkvis_available": state.sharkvis,
        "cava_available": state.cava,
    })
}

fn publish(ctx: &Ctx, state: &mut VisState) {
    let message = snapshot(state);
    let key = message.to_string();
    if key != state.published {
        state.published = key;
        ctx.publish(message);
    }
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(
        op,
        "visualizer.toggleTopbar"
            | "visualizer.setTopbar"
            | "visualizer.toggleFollowMusic"
            | "visualizer.setFollowMusic"
            | "visualizer.refresh"
    ) {
        return false;
    }
    let mut state = lock_state();
    match op {
        "visualizer.toggleTopbar" => {
            let value = !state.topbar;
            state.topbar = value;
            settings::set_bool("visualizer", "topbar", value);
        }
        "visualizer.setTopbar" => {
            let value = message
                .get("value")
                .and_then(Value::as_bool)
                .unwrap_or(state.topbar);
            if state.topbar != value {
                state.topbar = value;
                settings::set_bool("visualizer", "topbar", value);
            }
        }
        "visualizer.toggleFollowMusic" => {
            let value = !state.follow_music;
            state.follow_music = value;
            settings::set_bool("visualizer", "followMusic", value);
        }
        "visualizer.setFollowMusic" => {
            let value = message
                .get("value")
                .and_then(Value::as_bool)
                .unwrap_or(state.follow_music);
            if state.follow_music != value {
                state.follow_music = value;
                settings::set_bool("visualizer", "followMusic", value);
            }
        }
        _ => {}
    }
    load_settings(&mut state, false);
    publish(ctx, &mut state);
    true
}

pub fn run(ctx: Ctx) {
    loop {
        {
            let mut state = lock_state();
            let (sharkvis, cava) = backend_available();
            let backends_changed =
                state.sharkvis != sharkvis || state.cava != cava;
            state.sharkvis = sharkvis;
            state.cava = cava;
            let changed = load_settings(&mut state, false);
            if changed || backends_changed {
                publish(&ctx, &mut state);
            }
        }
        thread::sleep(Duration::from_millis(2000));
    }
}
