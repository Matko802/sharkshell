use std::time::Duration;

use serde_json::{json, Value};

use crate::{settings, Ctx};

fn current_state() -> Value {
    let doc = settings::load();
    let path = settings::get_str(&doc, "account", "avatar")
        .unwrap_or("")
        .to_string();
    json!({"type": "avatar", "path": path})
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "avatar.set" => {
            let path = message.get("path").and_then(Value::as_str).unwrap_or("");
            settings::set_str("account", "avatar", path);
        }
        "avatar.clear" => {
            settings::set_str("account", "avatar", "");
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
        .get("avatar")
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
