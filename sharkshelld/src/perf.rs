use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::{settings, Ctx};

struct PerfState {
    mode: String,
    has_performance: bool,
    degraded: bool,
    published: String,
}

static PERF: OnceLock<Mutex<PerfState>> = OnceLock::new();

fn state() -> &'static Mutex<PerfState> {
    PERF.get_or_init(|| {
        Mutex::new(PerfState {
            mode: "balanced".to_string(),
            has_performance: false,
            degraded: false,
            published: String::new(),
        })
    })
}

fn lock_state() -> MutexGuard<'static, PerfState> {
    state().lock().unwrap_or_else(|error| error.into_inner())
}

fn collect() -> (String, bool, bool) {
    let mode = Command::new("powerprofilesctl")
        .arg("get")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            let doc = settings::load();
            settings::get_str(&doc, "power", "profile")
                .unwrap_or("balanced")
                .to_string()
        });
    let list = Command::new("powerprofilesctl")
        .arg("list")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).to_string())
        .unwrap_or_default();
    let has_performance = list.contains("performance:");
    let degraded = list
        .lines()
        .find(|line| line.trim_start().starts_with("Degraded:"))
        .map(|line| line.to_lowercase().contains("yes"))
        .unwrap_or(false);
    (mode, has_performance, degraded)
}

fn apply_mode(mode: &str, has_performance: bool) -> String {
    let mut next = mode.trim().to_lowercase();
    if next == "powersaver" || next == "power_saver" {
        next = "power-saver".to_string();
    }
    if !matches!(next.as_str(), "performance" | "balanced" | "power-saver") {
        next = "balanced".to_string();
    }
    if next == "performance" && !has_performance {
        next = "balanced".to_string();
    }
    let _ = Command::new("powerprofilesctl")
        .arg("set")
        .arg(&next)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    settings::set_str("power", "profile", &next);
    next
}

fn publish(ctx: &Ctx, state: &mut PerfState) {
    let message = json!({
        "type": "perf",
        "mode": state.mode,
        "has_performance": state.has_performance,
        "degraded": state.degraded,
    });
    let key = message.to_string();
    if key != state.published {
        state.published = key;
        ctx.publish(message);
    }
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(op, "perf.set" | "perf.cycle" | "perf.get" | "perf.refresh") {
        return false;
    }
    let mut state = lock_state();
    let (mode, has_performance, degraded) = collect();
    state.mode = mode;
    state.has_performance = has_performance;
    state.degraded = degraded;
    match op {
        "perf.set" => {
            if let Some(requested) = message
                .get("mode")
                .or_else(|| message.get("m"))
                .or_else(|| message.get("value"))
                .and_then(Value::as_str)
            {
                state.mode = apply_mode(requested, state.has_performance);
            }
        }
        "perf.cycle" => {
            let order: Vec<&str> = if state.has_performance {
                vec!["performance", "balanced", "power-saver"]
            } else {
                vec!["balanced", "power-saver"]
            };
            let index = order
                .iter()
                .position(|item| *item == state.mode)
                .map(|value| value + 1)
                .unwrap_or(0)
                % order.len();
            state.mode = apply_mode(order[index], state.has_performance);
        }
        _ => {}
    }
    publish(ctx, &mut state);
    true
}

pub fn run(ctx: Ctx) {
    loop {
        {
            let mut state = lock_state();
            let (mode, has_performance, degraded) = collect();
            state.mode = mode;
            state.has_performance = has_performance;
            state.degraded = degraded;
            publish(&ctx, &mut state);
        }
        thread::sleep(Duration::from_millis(1000));
    }
}
