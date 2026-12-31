use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};


use crate::{settings, Ctx};

const POWER_SUPPLY_ROOT: &str = "/sys/class/power_supply";

struct PerfState {
    mode: String,
    has_performance: bool,
    degraded: bool,
    published: Option<Value>,
}

static PERF: OnceLock<Mutex<PerfState>> = OnceLock::new();

fn state() -> &'static Mutex<PerfState> {
    PERF.get_or_init(|| {
        Mutex::new(PerfState {
            mode: "balanced".to_string(),
            has_performance: false,
            degraded: false,
            published: None,
        })
    })
}

fn lock_state() -> MutexGuard<'static, PerfState> {
    state().lock().unwrap_or_else(|error| error.into_inner())
}

pub(crate) fn current_mode() -> String {
    lock_state().mode.clone()
}

pub(crate) fn collect_profile() -> (String, bool, bool) {
    let fallback_mode = || {
        let doc = settings::load();
        settings::get_str(&doc, "power", "profile")
            .unwrap_or("balanced")
            .to_string()
    };
    let Some(connection) = crate::bus::system() else {
        return (fallback_mode(), false, false);
    };
    let result = zbus::block_on(async {
        let proxy = zbus::proxy::Builder::<zbus::Proxy>::new(&connection)
            .destination("org.freedesktop.UPower.PowerProfiles")
            .path("/org/freedesktop/UPower/PowerProfiles")
            .interface("org.freedesktop.UPower.PowerProfiles")
            .build()
            .await
            .ok()?;
        let mode: String = proxy.get_property("ActiveProfile").await.ok()?;
        let degraded: String = proxy
            .get_property("PerformanceDegraded")
            .await
            .unwrap_or_default();
        let profiles: zbus::OwnedVariant =
            proxy.get_property("Profiles").await.ok()?;
        let profiles: Vec<HashMap<String, zbus::OwnedVariant>> = profiles.try_into().ok()?;
        let has_performance = profiles.iter().any(|profile| {
            profile
                .get("Profile")
                .and_then(|value| <&str>::try_from(value).ok())
                .map(|name| name == "performance")
                .unwrap_or(false)
        });
        Some((mode, has_performance, !degraded.is_empty()))
    });
    result.unwrap_or_else(|| (fallback_mode(), false, false))
}

pub(crate) fn apply_mode(mode: &str, has_performance: bool) -> String {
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
    let target = next.clone();
    if let Some(connection) = crate::bus::system() {
        let _ = zbus::block_on(async move {
            let proxy = zbus::proxy::Builder::<zbus::Proxy>::new(&connection)
                .destination("org.freedesktop.UPower.PowerProfiles")
                .path("/org/freedesktop/UPower/PowerProfiles")
                .interface("org.freedesktop.UPower.PowerProfiles")
                .build()
                .await
                .ok()?;
            proxy.set_property("ActiveProfile", target).await.ok()
        });
    }
    settings::set_str("power", "profile", &next);
    next
}

fn ac_online_in(root: &Path) -> Option<bool> {
    let mut found = false;
    for entry in fs::read_dir(root).ok()?.flatten() {
        let dir = entry.path();
        let kind = fs::read_to_string(dir.join("type")).unwrap_or_default();
        if kind.trim() == "Battery" {
            continue;
        }
        let Ok(online) = fs::read_to_string(dir.join("online")) else {
            continue;
        };
        found = true;
        if online.trim() == "1" {
            return Some(true);
        }
    }
    found.then_some(false)
}

fn auto_target(ac_online: bool, has_performance: bool) -> &'static str {
    if ac_online && has_performance {
        "performance"
    } else {
        "balanced"
    }
}

fn publish(ctx: &Ctx, state: &mut PerfState) {
    let message = json!({
        "type": "perf",
        "mode": state.mode,
        "has_performance": state.has_performance,
        "degraded": state.degraded,
    });
    if state.published.as_ref() != Some(&message) {
        state.published = Some(message.clone());
        ctx.publish(message);
    }
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(op, "perf.set" | "perf.cycle" | "perf.get" | "perf.refresh") {
        return false;
    }
    let mut state = lock_state();
    let (mode, has_performance, degraded) = collect_profile();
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

fn spawn_watchers(wake: mpsc::Sender<()>) {
    let mut dirs = vec![Path::new(POWER_SUPPLY_ROOT).to_path_buf()];
    if let Ok(entries) = fs::read_dir(POWER_SUPPLY_ROOT) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            }
        }
    }
    for dir in dirs {
        let events = crate::file_watch::watch_dir(&dir);
        let tx = wake.clone();
        thread::spawn(move || {
            while events.recv().is_ok() {
                if tx.send(()).is_err() {
                    break;
                }
            }
        });
    }
    thread::spawn(move || loop {
        if let Some(connection) = crate::bus::system() {
            let result = zbus::block_on(async {
                let mut streams = Vec::new();
                for rule in [
                    "type='signal',sender='org.freedesktop.UPower',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/freedesktop/UPower/PowerProfiles'",
                    "type='signal',sender='org.freedesktop.UPower',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/freedesktop/UPower/devices/DisplayDevice'",
                ] {
                    let rule = zbus::MatchRule::try_from(rule)?;
                    streams.push(
                        zbus::MessageStream::for_match_rule(rule, &connection, None)
                            .await?,
                    );
                }
                let mut combined = futures_util::stream::select_all(streams);
                while combined.next().await.is_some() {
                    if wake.send(()).is_err() {
                        break;
                    }
                }
                Ok::<(), zbus::Error>(())
            });
            if result.is_err() {
                crate::bus::clear_system();
            }
        }
        thread::sleep(Duration::from_secs(5));
    });
}

pub fn run(ctx: Ctx) {
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    spawn_watchers(wake_tx);
    let mut last_ac: Option<bool> = None;
    loop {
        let ac = ac_online_in(Path::new(POWER_SUPPLY_ROOT));
        {
            let mut state = lock_state();
            let (mut mode, has_performance, degraded) = collect_profile();
            state.has_performance = has_performance;
            state.degraded = degraded;
            if let Some(ac) = ac {
                if last_ac != Some(ac) {
                    last_ac = Some(ac);
                    let target = auto_target(ac, has_performance);
                    if mode != target {
                        mode = apply_mode(target, has_performance);
                    }
                }
            } else {
                last_ac = None;
            }
            state.mode = mode;
            publish(&ctx, &mut state);
        }
        match wake_rx.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => {
                while wake_rx.try_recv().is_ok() {}
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "sharkshell-perf-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn supply(root: &Path, name: &str, kind: &str, online: Option<&str>) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("type"), format!("{}\n", kind)).unwrap();
        if let Some(value) = online {
            fs::write(dir.join("online"), format!("{}\n", value)).unwrap();
        }
    }

    #[test]
    fn detects_ac_online() {
        let root = temp_root("online");
        supply(&root, "BAT0", "Battery", None);
        supply(&root, "AC", "Mains", Some("1"));
        assert_eq!(ac_online_in(&root), Some(true));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn detects_ac_offline() {
        let root = temp_root("offline");
        supply(&root, "BAT0", "Battery", None);
        supply(&root, "AC", "Mains", Some("0"));
        assert_eq!(ac_online_in(&root), Some(false));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn returns_none_without_power_supplies() {
        let root = temp_root("missing");
        supply(&root, "BAT0", "Battery", None);
        assert_eq!(ac_online_in(&root), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn maps_ac_state_to_auto_profile() {
        assert_eq!(auto_target(true, true), "performance");
        assert_eq!(auto_target(true, false), "balanced");
        assert_eq!(auto_target(false, true), "balanced");
        assert_eq!(auto_target(false, false), "balanced");
    }
}

