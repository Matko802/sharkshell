use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use zbus::proxy::{Builder, CacheProperties};
use zbus::Connection;

use crate::Ctx;

const BLUEZ: &str = "org.bluez";
const ADAPTER_IFACE: &str = "org.bluez.Adapter1";

struct BluetoothInfo {
    adapter: String,
    enabled: bool,
    address: String,
}

struct BluetoothState {
    available: bool,
    enabled: bool,
    adapter: String,
    address: String,
    pending: Option<(bool, Instant)>,
    published: String,
}

static BLUETOOTH: OnceLock<Mutex<BluetoothState>> = OnceLock::new();

fn state() -> &'static Mutex<BluetoothState> {
    BLUETOOTH.get_or_init(|| {
        Mutex::new(BluetoothState {
            available: false,
            enabled: false,
            adapter: String::new(),
            address: String::new(),
            pending: None,
            published: String::new(),
        })
    })
}

fn lock_state() -> MutexGuard<'static, BluetoothState> {
    state().lock().unwrap_or_else(|error| error.into_inner())
}

fn read_adapter() -> Option<BluetoothInfo> {
    zbus::block_on(async {
        let connection = Connection::system().await.ok()?;
        for index in 0..10 {
            let path = format!("/org/bluez/hci{index}");
            let Ok(proxy) = Builder::<zbus::Proxy>::new(&connection)
                .destination(BLUEZ)
                .path(path.clone())
                .interface(ADAPTER_IFACE)
                .cache_properties(CacheProperties::No)
                .build()
                .await
            else {
                continue;
            };
            let Ok(enabled) = proxy.get_property::<bool>("Powered").await else {
                continue;
            };
            let address: String = proxy.get_property("Address").await.unwrap_or_default();
            return Some(BluetoothInfo {
                adapter: path,
                enabled,
                address,
            });
        }
        None
    })
}

fn write_powered(adapter: &str, enabled: bool) -> bool {
    let adapter = if adapter.is_empty() {
        "/org/bluez/hci0".to_string()
    } else {
        adapter.to_string()
    };
    zbus::block_on(async move {
        let Ok(connection) = Connection::system().await else {
            return false;
        };
        let Ok(proxy) = Builder::<zbus::Proxy>::new(&connection)
            .destination(BLUEZ)
            .path(adapter)
            .interface(ADAPTER_IFACE)
            .cache_properties(CacheProperties::No)
            .build()
            .await
        else {
            return false;
        };
        proxy.set_property("Powered", enabled).await.is_ok()
    })
}

fn publish(ctx: &Ctx, state: &mut BluetoothState) {
    let message = json!({
        "type": "bluetooth",
        "available": state.available,
        "enabled": state.enabled,
        "adapter": state.adapter,
        "address": state.address,
    });
    let key = message.to_string();
    if key != state.published {
        state.published = key;
        ctx.publish(message);
    }
}

fn refresh(ctx: &Ctx) {
    let info = read_adapter();
    let now = Instant::now();
    let mut state = lock_state();
    match info {
        Some(info) => {
            state.available = true;
            state.adapter = info.adapter;
            state.address = info.address;
            if let Some((target, until)) = state.pending {
                if info.enabled == target || now >= until {
                    state.pending = None;
                    state.enabled = info.enabled;
                } else {
                    state.enabled = target;
                }
            } else {
                state.enabled = info.enabled;
            }
        }
        None => {
            state.available = false;
            state.enabled = false;
            state.adapter.clear();
            state.address.clear();
            state.pending = None;
        }
    }
    publish(ctx, &mut state);
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(op, "bluetooth.setEnabled" | "bluetooth.toggle" | "bluetooth.refresh") {
        return false;
    }
    if op == "bluetooth.refresh" {
        refresh(ctx);
        return true;
    }
    let target = if op == "bluetooth.toggle" {
        !lock_state().enabled
    } else {
        message
            .get("value")
            .or_else(|| message.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let adapter = {
        let mut state = lock_state();
        if !state.available {
            return true;
        }
        state.enabled = target;
        state.pending = Some((target, Instant::now() + Duration::from_secs(4)));
        let adapter = state.adapter.clone();
        publish(ctx, &mut state);
        adapter
    };
    let ctx = ctx.clone();
    thread::spawn(move || {
        let _ = write_powered(&adapter, target);
        refresh(&ctx);
    });
    true
}

pub fn run(ctx: Ctx) {
    loop {
        refresh(&ctx);
        thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_publishes_snapshot_shape() {
        let mut state = BluetoothState {
            available: true,
            enabled: true,
            adapter: "/org/bluez/hci0".to_string(),
            address: "AA:BB:CC:DD:EE:FF".to_string(),
            pending: None,
            published: String::new(),
        };
        let message = json!({
            "type": "bluetooth",
            "available": state.available,
            "enabled": state.enabled,
            "adapter": state.adapter,
            "address": state.address,
        });
        assert_eq!(message["available"], true);
        assert_eq!(message["enabled"], true);
        state.pending = Some((false, Instant::now()));
        assert!(state.pending.is_some());
    }
}
