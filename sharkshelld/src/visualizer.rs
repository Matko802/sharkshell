use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

use crate::{settings, Ctx};

struct VisState {
    mode: String,
    bars: i64,
    width: i64,
    thickness: i64,
    fps: i64,
    wave_smoothing: f64,
    topbar: bool,
    follow_music: bool,
    published: Option<Value>,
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
            published: None,
        })
    })
}

fn lock_state() -> MutexGuard<'static, VisState> {
    state().lock().unwrap_or_else(|error| error.into_inner())
}

fn render_fps(fps: i64) -> i64 {
    fps.clamp(1, 60).min(30)
}

fn load_settings(state: &mut VisState) -> bool {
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
        "sharkvis_available": true,
        "cava_available": false,
    })
}

fn publish(ctx: &Ctx, state: &mut VisState) {
    let message = snapshot(state);
    if state.published.as_ref() != Some(&message) {
        state.published = Some(message.clone());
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
    load_settings(&mut state);
    publish(ctx, &mut state);
    true
}

pub fn run(ctx: Ctx) {
    let events = crate::file_watch::watch_file(&settings::settings_path());
    {
        let mut state = lock_state();
        load_settings(&mut state);
        publish(&ctx, &mut state);
    }
    loop {
        match events.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => {
                while events.try_recv().is_ok() {}
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let mut state = lock_state();
        if load_settings(&mut state) {
            publish(&ctx, &mut state);
        }
    }
}
