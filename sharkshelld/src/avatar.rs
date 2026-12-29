use std::thread;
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

pub fn run(ctx: Ctx) {
    let mut last = String::new();
    loop {
        let state = current_state();
        let text = serde_json::to_string(&state).unwrap_or_default();
        if text != last {
            last = text;
            ctx.publish(state);
        }
        thread::sleep(Duration::from_millis(1000));
    }
}
