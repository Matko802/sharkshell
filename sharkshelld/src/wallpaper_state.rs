use std::time::Duration;

use serde_json::{json, Value};

use crate::{settings, Ctx};

fn clamp01(value: Option<&Value>) -> f64 {
    let parsed = match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.5),
        Some(Value::String(text)) => text.trim().parse::<f64>().unwrap_or(0.5),
        _ => 0.5,
    };
    if parsed.is_nan() {
        0.5
    } else {
        parsed.clamp(0.0, 1.0)
    }
}

fn coord(doc: &Value, key: &str, axis: &str) -> f64 {
    clamp01(
        settings::value(doc, "appearance", key)
            .and_then(|value| value.get(axis)),
    )
}

fn current_state() -> Value {
    let doc = settings::load();
    let path = settings::get_str(&doc, "appearance", "wallpaper")
        .unwrap_or("")
        .to_string();
    let lock_path = settings::get_str(&doc, "appearance", "lockWallpaper")
        .unwrap_or("")
        .to_string();
    let pause_mode = match settings::get_str(&doc, "appearance", "pauseWallpaper") {
        Some("fullscreen") => "fullscreen",
        Some("window") => "window",
        _ => "off",
    };
    json!({
        "type": "wallpaper_state",
        "path": path,
        "lock_path": lock_path,
        "pos_x": coord(&doc, "wallpaperPosition", "x"),
        "pos_y": coord(&doc, "wallpaperPosition", "y"),
        "lock_pos_x": coord(&doc, "lockWallpaperPosition", "x"),
        "lock_pos_y": coord(&doc, "lockWallpaperPosition", "y"),
        "pause_mode": pause_mode,
    })
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "wallpaper.set" => {
            let path = message
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("");
            settings::set_str("appearance", "wallpaper", path);
        }
        "wallpaper.setLock" => {
            let path = message
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("");
            settings::set_str("appearance", "lockWallpaper", path);
        }
        "wallpaper.setPosition" | "wallpaper.setLockPosition" => {
            let key = if op == "wallpaper.setPosition" {
                "wallpaperPosition"
            } else {
                "lockWallpaperPosition"
            };
            let x = clamp01(message.get("x"));
            let y = clamp01(message.get("y"));
            settings::set_value("appearance", key, json!({"x": x, "y": y}));
        }
        "wallpaper.resetPosition" | "wallpaper.resetLockPosition" => {
            let key = if op == "wallpaper.resetPosition" {
                "wallpaperPosition"
            } else {
                "lockWallpaperPosition"
            };
            settings::set_value("appearance", key, json!({"x": 0.5, "y": 0.5}));
        }
        "wallpaper.setPauseMode" => {
            let mode = match message.get("mode").and_then(Value::as_str) {
                Some("fullscreen") => "fullscreen",
                Some("window") => "window",
                _ => "off",
            };
            settings::set_str("appearance", "pauseWallpaper", mode);
        }
        _ => return false,
    }
    ctx.publish(current_state());
    true
}

fn publish_current(ctx: &Ctx) {
    let state = current_state();
    let unchanged = ctx
        .state
        .lock()
        .unwrap()
        .snapshots
        .get("wallpaper_state")
        == Some(&state);
    if !unchanged {
        ctx.publish(state);
    }
}

pub fn run(ctx: Ctx) {
    let events = crate::file_watch::watch_file(&settings::settings_path());
    publish_current(&ctx);
    loop {
        match events.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => {
                while events.try_recv().is_ok() {}
                publish_current(&ctx);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => publish_current(&ctx),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}
