use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;

use serde_json::{json, Value};

use crate::vis_audio;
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

struct StreamState {
    consumers: HashSet<String>,
    generation: u64,
    stop: Option<Arc<AtomicBool>>,
    mode: String,
    bars: i64,
    fps: i64,
}

static STREAM: OnceLock<Mutex<StreamState>> = OnceLock::new();

fn stream_state() -> &'static Mutex<StreamState> {
    STREAM.get_or_init(|| {
        Mutex::new(StreamState {
            consumers: HashSet::new(),
            generation: 0,
            stop: None,
            mode: "bars".to_string(),
            bars: 48,
            fps: 15,
        })
    })
}

fn stop_worker(state: &mut StreamState) {
    if let Some(stop) = state.stop.take() {
        stop.store(true, Ordering::SeqCst);
    }
    state.generation = state.generation.wrapping_add(1);
}

fn start_worker(ctx: Ctx, stream: &mut StreamState, mode: String, bars: i64, fps: i64) {
    stop_worker(stream);
    let generation = stream.generation;
    let controls = Arc::new(AtomicBool::new(false));
    stream.stop = Some(controls.clone());
    stream.mode = mode.clone();
    stream.bars = bars;
    stream.fps = fps;
    let worker_stop = controls;
    thread::spawn(move || {
        let raw_mode = vis_audio::parse_mode(&mode);
        let bar_count = bars.clamp(1, 64) as usize;
        let frame_rate = fps.clamp(1, 60) as u32;
        vis_audio::run(raw_mode, bar_count, frame_rate, &worker_stop, |arr| {
            if worker_stop.load(Ordering::SeqCst) {
                return;
            }
            ctx.broadcast(&json!({
                "type": "visualizer_frame",
                "generation": generation,
                "mode": mode,
                "data": arr,
            }));
        });
        {
            let mut stream = stream_state()
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if stream.generation == generation {
                stream.stop = None;
            }
        }
        ctx.broadcast(&json!({
            "type": "visualizer_exit",
            "generation": generation,
        }));
    });
}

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

fn handle_stream(ctx: &Ctx, message: &Value, op: &str) {
    let consumer = message
        .get("consumer")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();
    if op == "visualizer.streamStart" {
        let (default_mode, default_bars, default_fps) = {
            let vis = lock_state();
            (vis.mode.clone(), vis.bars, render_fps(vis.fps))
        };
        let mode = message
            .get("mode")
            .and_then(Value::as_str)
            .filter(|value| matches!(*value, "bars" | "wave" | "oscilloscope"))
            .map(str::to_string)
            .unwrap_or(default_mode);
        let bars = message
            .get("bars")
            .and_then(Value::as_i64)
            .unwrap_or(default_bars)
            .clamp(1, 64);
        let fps = message
            .get("fps")
            .and_then(Value::as_i64)
            .unwrap_or(default_fps)
            .clamp(1, 60);
        let mut stream = stream_state()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        stream.consumers.insert(consumer);
        let changed = stream.mode != mode || stream.bars != bars || stream.fps != fps;
        let force = message
            .get("force")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if stream.stop.is_none() || changed || force {
            start_worker(ctx.clone(), &mut stream, mode, bars, fps);
        }
        return;
    }
    let mut stream = stream_state()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    stream.consumers.remove(&consumer);
    if stream.consumers.is_empty() {
        stop_worker(&mut stream);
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
            | "visualizer.streamStart"
            | "visualizer.streamStop"
    ) {
        return false;
    }
    if matches!(op, "visualizer.streamStart" | "visualizer.streamStop") {
        handle_stream(ctx, message, op);
        return true;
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
    {
        let mut state = lock_state();
        load_settings(&mut state);
        publish(&ctx, &mut state);
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let mut state = lock_state();
        if load_settings(&mut state) {
            publish(&ctx, &mut state);
        }
    }
}
