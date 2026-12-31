use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::{settings, Ctx};

static STATE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn state_lock() -> MutexGuard<'static, ()> {
    STATE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub fn desktop_path() -> PathBuf {
    settings::settings_dir().join("desktop.json")
}

fn clean_positions(value: Option<&Value>) -> Value {
    let mut positions = Map::new();
    if let Some(map) = value.and_then(Value::as_object) {
        for (path, position) in map {
            let Some(col) = position.get("col").and_then(Value::as_f64) else {
                continue;
            };
            let Some(row) = position.get("row").and_then(Value::as_f64) else {
                continue;
            };
            if !col.is_finite() || !row.is_finite() {
                continue;
            }
            positions.insert(
                path.clone(),
                json!({
                    "col": col.max(0.0).floor() as i64,
                    "row": row.max(0.0).floor() as i64,
                }),
            );
        }
    }
    Value::Object(positions)
}

fn clean(value: &Value) -> Value {
    json!({
        "iconsHidden": value.get("iconsHidden").and_then(Value::as_bool).unwrap_or(false),
        "iconPositions": clean_positions(value.get("iconPositions")),
    })
}

fn read_file() -> Value {
    let text = fs::read_to_string(desktop_path()).unwrap_or_default();
    let parsed = settings::parse_jsonc(&text).unwrap_or(Value::Null);
    clean(&parsed)
}

fn write_file(data: &Value) -> bool {
    let Ok(mut text) = serde_json::to_string_pretty(data) else {
        return false;
    };
    text.push('\n');
    let path = desktop_path();
    if fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
        return false;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, text).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

fn state_message(data: &Value) -> Value {
    json!({
        "type": "desktop_state",
        "iconsHidden": data.get("iconsHidden").and_then(Value::as_bool).unwrap_or(false),
        "iconPositions": data.get("iconPositions").cloned().unwrap_or_else(|| json!({})),
    })
}

fn publish(ctx: &Ctx, data: &Value) {
    let message = state_message(data);
    let unchanged = ctx
        .state
        .lock()
        .unwrap()
        .snapshots
        .get("desktop_state")
        == Some(&message);
    if !unchanged {
        ctx.publish(message);
    }
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "desktop.reload" => {
            let _guard = state_lock();
            let data = read_file();
            publish(ctx, &data);
        }
        "desktop.setIconsHidden" => {
            let hidden = message
                .get("iconsHidden")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let _guard = state_lock();
            let mut data = read_file();
            if data.get("iconsHidden").and_then(Value::as_bool) != Some(hidden) {
                if let Some(map) = data.as_object_mut() {
                    map.insert("iconsHidden".to_string(), Value::Bool(hidden));
                }
                write_file(&data);
            }
            publish(ctx, &data);
        }
        "desktop.setIconPositions" => {
            let positions = clean_positions(message.get("iconPositions"));
            let _guard = state_lock();
            let mut data = read_file();
            if data.get("iconPositions") != Some(&positions) {
                if let Some(map) = data.as_object_mut() {
                    map.insert("iconPositions".to_string(), positions);
                }
                write_file(&data);
            }
            publish(ctx, &data);
        }
        _ => return false,
    }
    true
}

pub fn migrate_legacy(
    raw: Option<&Value>,
    legacy_hidden: Option<bool>,
    legacy_positions: Option<Value>,
) -> bool {
    let _guard = state_lock();
    let path = desktop_path();
    if path.exists() {
        return false;
    }
    let section = raw.and_then(|doc| doc.get("desktop"));
    let settings_hidden = section
        .and_then(|value| value.get("iconsHidden"))
        .and_then(Value::as_bool);
    let settings_positions = section
        .and_then(|value| value.get("iconPositions"))
        .filter(|value| value.is_object())
        .cloned();
    let hidden = settings_hidden.or(legacy_hidden);
    let positions =
        settings_positions.or_else(|| legacy_positions.filter(|value| value.is_object()));
    if hidden.is_none() && positions.is_none() {
        return false;
    }
    let data = clean(&json!({
        "iconsHidden": hidden.unwrap_or(false),
        "iconPositions": positions.unwrap_or_else(|| json!({})),
    }));
    write_file(&data)
}

pub fn run(ctx: Ctx) {
    let events = crate::file_watch::watch_file(&desktop_path());
    {
        let _guard = state_lock();
        publish(&ctx, &read_file());
    }
    loop {
        match events.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => {
                while events.try_recv().is_ok() {}
                let _guard = state_lock();
                publish(&ctx, &read_file());
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let _guard = state_lock();
                publish(&ctx, &read_file());
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}
