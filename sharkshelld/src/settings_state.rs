use std::fs;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::{settings, Ctx};

struct StoreState {
    data: Value,
    ready: bool,
    invalid: bool,
    revision: u64,
    last_raw: Option<String>,
    last_published: Option<Value>,
    file_stamp: Option<settings::FileStamp>,
}

static STORE: OnceLock<Mutex<StoreState>> = OnceLock::new();

fn store() -> &'static Mutex<StoreState> {
    STORE.get_or_init(|| {
        Mutex::new(StoreState {
            data: settings::defaults(),
            ready: false,
            invalid: false,
            revision: 0,
            last_raw: None,
            last_published: None,
            file_stamp: None,
        })
    })
}

fn lock_store() -> MutexGuard<'static, StoreState> {
    store().lock().unwrap_or_else(|error| error.into_inner())
}

fn apply_doc(state: &mut StoreState, next: Value) -> bool {
    let changed = state.data != next;
    if changed {
        state.data = next;
        state.revision += 1;
    }
    if !state.ready {
        state.ready = true;
        true
    } else {
        changed
    }
}

fn apply_raw(state: &mut StoreState, raw: &str) -> bool {
    if state.ready && state.last_raw.as_deref() == Some(raw) {
        return false;
    }
    state.last_raw = Some(raw.to_string());
    let parsed = settings::parse_jsonc(raw).filter(Value::is_object);
    match parsed {
        Some(doc) => {
            state.invalid = false;
            apply_doc(state, settings::with_defaults(doc))
        }
        None => {
            state.invalid = !raw.trim().is_empty();
            if !state.ready {
                apply_doc(state, settings::defaults())
            } else {
                false
            }
        }
    }
}

fn state_message(state: &StoreState) -> Value {
    json!({
        "type": "settings_state",
        "ready": state.ready,
        "invalid": state.invalid,
        "revision": state.revision,
        "data": state.data,
    })
}

fn publish_if_changed(ctx: &Ctx, state: &mut StoreState) {
    let message = state_message(state);
    if state.last_published.as_ref() != Some(&message) {
        state.last_published = Some(message.clone());
        ctx.publish(message);
    }
}

fn read_file() -> Option<String> {
    fs::read_to_string(settings::settings_path()).ok()
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(
        op,
        "settings.store.set" | "settings.store.setValues" | "settings.store.reload"
    ) {
        return false;
    }
    let mut state = lock_store();
    match op {
        "settings.store.set" => {
            if !state.ready || state.invalid {
                return true;
            }
            let section = message
                .get("section")
                .and_then(Value::as_str)
                .unwrap_or("");
            let key = message.get("key").and_then(Value::as_str).unwrap_or("");
            let value = message.get("value").cloned().unwrap_or(Value::Null);
            let mut patch = Map::new();
            patch.insert(key.to_string(), value);
            if settings::set_values(section, &patch) {
                state.invalid = false;
                state.last_raw = read_file();
                state.file_stamp = settings::file_stamp();
                apply_doc(&mut state, settings::load().as_ref().clone());
                ctx.broadcast(&json!({
                    "type": "settings_changed",
                    "section": section,
                    "key": key,
                }));
                publish_if_changed(ctx, &mut state);
            }
        }
        "settings.store.setValues" => {
            if !state.ready || state.invalid {
                return true;
            }
            let section = message
                .get("section")
                .and_then(Value::as_str)
                .unwrap_or("");
            let patch = message
                .get("patch")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if patch.is_empty() {
                return true;
            }
            let first_key = patch.keys().next().cloned().unwrap_or_default();
            if settings::set_values(section, &patch) {
                state.invalid = false;
                state.last_raw = read_file();
                state.file_stamp = settings::file_stamp();
                apply_doc(&mut state, settings::load().as_ref().clone());
                ctx.broadcast(&json!({
                    "type": "settings_changed",
                    "section": section,
                    "key": first_key,
                }));
                publish_if_changed(ctx, &mut state);
            }
        }
        "settings.store.reload" => {
            state.file_stamp = settings::file_stamp();
            match read_file() {
                Some(raw) => {
                    apply_raw(&mut state, &raw);
                }
                None => {
                    if !state.ready {
                        apply_doc(&mut state, settings::defaults());
                    }
                }
            }
            publish_if_changed(ctx, &mut state);
        }
        _ => {}
    }
    true
}

fn reload(ctx: &Ctx) {
    let stamp = settings::file_stamp();
    let mut state = lock_store();
    if stamp != state.file_stamp || !state.ready {
        state.file_stamp = stamp;
        match read_file() {
            Some(raw) => {
                apply_raw(&mut state, &raw);
            }
            None => {
                if !state.ready {
                    apply_doc(&mut state, settings::defaults());
                }
            }
        }
        publish_if_changed(ctx, &mut state);
    }
}

pub fn run(ctx: Ctx) {
    let events = crate::file_watch::watch_file(&settings::settings_path());
    reload(&ctx);
    loop {
        match events.recv_timeout(Duration::from_secs(30)) {
            Ok(()) => {
                while events.try_recv().is_ok() {}
                reload(&ctx);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => reload(&ctx),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}
