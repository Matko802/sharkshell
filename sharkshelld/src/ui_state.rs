use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::Ctx;

pub struct UiState {
    locked: bool,
    bar_enabled: bool,
    bar_shown: bool,
    clock_open: bool,
    clock_screen: String,
    clock_tab: i64,
    control_open: bool,
    control_screen: String,
    control_slider_drags: i64,
    settings_open: bool,
    settings_screen: String,
    settings_start_tab: i64,
    settings_enter_from_right: bool,
    power_open: bool,
    power_close_pending: bool,
    power_seq: u64,
    overview_open: bool,
    last_ui: String,
    last_bar: String,
    last_settings: String,
    last_lock: String,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            locked: false,
            bar_enabled: true,
            bar_shown: true,
            clock_open: false,
            clock_screen: String::new(),
            clock_tab: 0,
            control_open: false,
            control_screen: String::new(),
            control_slider_drags: 0,
            settings_open: false,
            settings_screen: String::new(),
            settings_start_tab: 0,
            settings_enter_from_right: false,
            power_open: false,
            power_close_pending: false,
            power_seq: 0,
            overview_open: false,
            last_ui: String::new(),
            last_bar: String::new(),
            last_settings: String::new(),
            last_lock: String::new(),
        }
    }
}

impl UiState {
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    pub fn notif_panels_open(&self) -> bool {
        self.control_open || self.clock_open || self.settings_open
    }

    fn ui_message(&self) -> Value {
        json!({
            "type": "ui_state",
            "locked": self.locked,
            "clock_open": self.clock_open,
            "clock_screen": self.clock_screen,
            "clock_tab": self.clock_tab,
            "control_open": self.control_open,
            "control_screen": self.control_screen,
            "control_slider_drags": self.control_slider_drags,
            "settings_open": self.settings_open,
            "settings_screen": self.settings_screen,
            "settings_start_tab": self.settings_start_tab,
            "settings_enter_from_right": self.settings_enter_from_right,
            "power_open": self.power_open,
            "power_close_pending": self.power_close_pending,
            "overview_open": self.overview_open,
        })
    }

    fn bar_message(&self) -> Value {
        json!({
            "type": "bar_ui",
            "bar_enabled": self.bar_enabled,
            "bar_shown": self.bar_shown,
            "overview": self.overview_open,
            "clock_open": self.clock_open,
            "clock_tab": self.clock_tab,
            "clock_screen": self.clock_screen,
            "control_open": self.control_open,
            "control_screen": self.control_screen,
            "settings_open": self.settings_open,
            "settings_screen": self.settings_screen,
            "menu_open": self.clock_open || self.settings_open,
        })
    }

    fn settings_message(&self) -> Value {
        json!({
            "type": "settings",
            "open": self.settings_open,
            "tab": self.settings_start_tab,
            "screen": self.settings_screen,
        })
    }

    fn lock_message(&self) -> Value {
        json!({"type": "bar_lock", "locked": self.locked})
    }

    fn publish_changed(&mut self, ctx: &Ctx) {
        let ui = self.ui_message();
        let text = ui.to_string();
        if text != self.last_ui {
            self.last_ui = text;
            ctx.publish(ui);
        }
        let bar = self.bar_message();
        let text = bar.to_string();
        if text != self.last_bar {
            self.last_bar = text;
            ctx.publish(bar);
        }
        let settings = self.settings_message();
        let text = settings.to_string();
        if text != self.last_settings {
            self.last_settings = text;
            ctx.publish(settings);
        }
        let lock = self.lock_message();
        let text = lock.to_string();
        if text != self.last_lock {
            self.last_lock = text;
            ctx.publish(lock);
        }
    }
}

pub fn publish_initial(ctx: &Ctx) {
    let mut state = ctx.ui.lock().unwrap();
    state.publish_changed(ctx);
}

fn screen_key(message: &Value) -> String {
    message
        .get("screen")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

pub fn set_locked(ctx: &Ctx, locked: bool) -> bool {
    let mut state = ctx.ui.lock().unwrap();
    if state.locked == locked {
        return false;
    }
    state.locked = locked;
    state.publish_changed(ctx);
    true
}

pub fn set_overview(ctx: &Ctx, open: bool) {
    let mut state = ctx.ui.lock().unwrap();
    if state.overview_open != open {
        state.overview_open = open;
        state.publish_changed(ctx);
    }
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(
        op,
        "ui.lock"
            | "ui.bar"
            | "ui.clock.toggle"
            | "ui.clock.open"
            | "ui.clock.close"
            | "ui.clock.setTab"
            | "ui.control.toggle"
            | "ui.control.close"
            | "ui.control.sliderDrags"
            | "ui.settings.toggle"
            | "ui.settings.openTab"
            | "ui.settings.openFromClock"
            | "ui.settings.close"
            | "ui.power.toggle"
            | "ui.power.requestClose"
            | "ui.power.forceClose"
            | "settings.set"
            | "settings.open"
            | "settings.close"
    ) {
        return false;
    }

    let mut state = ctx.ui.lock().unwrap();
    let mut close_timer: Option<u64> = None;

    match op {
        "ui.lock" => {
            state.locked = message
                .get("locked")
                .and_then(Value::as_bool)
                .unwrap_or(state.locked);
        }
        "ui.bar" => {
            if let Some(value) = message.get("bar_enabled").and_then(Value::as_bool) {
                state.bar_enabled = value;
            }
            if let Some(value) = message.get("bar_shown").and_then(Value::as_bool) {
                state.bar_shown = value;
            }
        }
        "ui.clock.toggle" => {
            let screen = screen_key(message);
            if state.clock_open && state.clock_screen == screen {
                state.clock_open = false;
            } else {
                state.clock_screen = screen;
                state.clock_open = true;
                state.control_open = false;
                state.settings_open = false;
            }
        }
        "ui.clock.open" => {
            state.clock_open = true;
        }
        "ui.clock.close" => {
            state.clock_open = false;
        }
        "ui.clock.setTab" => {
            state.clock_tab = message.get("tab").and_then(Value::as_i64).unwrap_or(0);
        }
        "ui.control.toggle" => {
            let screen = screen_key(message);
            if state.control_open && state.control_screen == screen {
                state.control_open = false;
            } else {
                state.control_screen = screen;
                state.control_open = true;
                state.clock_open = false;
                state.settings_open = false;
            }
        }
        "ui.control.close" => {
            state.control_open = false;
        }
        "ui.control.sliderDrags" => {
            let delta = message.get("delta").and_then(Value::as_i64).unwrap_or(0);
            state.control_slider_drags = (state.control_slider_drags + delta).max(0);
        }
        "ui.settings.toggle" => {
            let screen = screen_key(message);
            if state.settings_open && state.settings_screen == screen {
                state.settings_open = false;
            } else {
                state.settings_screen = screen;
                state.settings_start_tab = 0;
                state.settings_enter_from_right = false;
                state.settings_open = true;
                state.control_open = false;
                state.clock_open = false;
            }
        }
        "ui.settings.openTab" => {
            state.settings_screen = screen_key(message);
            state.settings_start_tab = message.get("tab").and_then(Value::as_i64).unwrap_or(0);
            state.settings_enter_from_right = false;
            state.settings_open = true;
            state.control_open = false;
            state.clock_open = false;
        }
        "ui.settings.openFromClock" => {
            state.settings_screen = screen_key(message);
            state.settings_start_tab = 0;
            state.settings_enter_from_right = true;
            state.settings_open = true;
            state.control_open = false;
            state.clock_open = false;
        }
        "ui.settings.close" => {
            state.settings_open = false;
        }
        "ui.power.toggle" => {
            if state.power_open {
                state.power_open = false;
                state.power_close_pending = true;
                state.power_seq = state.power_seq.wrapping_add(1);
                close_timer = Some(state.power_seq);
            } else {
                state.power_seq = state.power_seq.wrapping_add(1);
                state.power_close_pending = false;
                state.power_open = true;
            }
        }
        "ui.power.requestClose" => {
            if state.power_open && !state.power_close_pending {
                state.power_open = false;
                state.power_close_pending = true;
                state.power_seq = state.power_seq.wrapping_add(1);
                close_timer = Some(state.power_seq);
            }
        }
        "ui.power.forceClose" => {
            state.power_seq = state.power_seq.wrapping_add(1);
            state.power_open = false;
            state.power_close_pending = false;
        }
        "settings.set" | "settings.open" | "settings.close" => {
            let open = match op {
                "settings.open" => true,
                "settings.close" => false,
                _ => message
                    .get("open")
                    .and_then(Value::as_bool)
                    .unwrap_or(state.settings_open),
            };
            state.settings_open = open;
            if let Some(tab) = message.get("tab").and_then(Value::as_i64) {
                state.settings_start_tab = tab;
            }
            if let Some(screen) = message.get("screen").and_then(Value::as_str) {
                state.settings_screen = screen.to_string();
            }
        }
        _ => {}
    }

    state.publish_changed(ctx);
    drop(state);

    if let Some(seq) = close_timer {
        let ctx = ctx.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            let mut state = ctx.ui.lock().unwrap();
            if state.power_close_pending && state.power_seq == seq {
                state.power_close_pending = false;
                state.publish_changed(&ctx);
            }
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use crate::{Clients, SharedState};

    fn test_ctx() -> Ctx {
        Ctx {
            clients: Arc::new(Mutex::new(Vec::new())) as Clients,
            state: Arc::new(Mutex::new(SharedState::default())),
            ui: Arc::new(Mutex::new(UiState::default())),
        }
    }

    #[test]
    fn set_locked_publishes_and_is_idempotent() {
        let ctx = test_ctx();
        publish_initial(&ctx);
        assert!(set_locked(&ctx, true));
        assert!(ctx.ui.lock().unwrap().is_locked());
        let snapshots = ctx.state.lock().unwrap().snapshots.clone();
        assert_eq!(snapshots.get("ui_state").unwrap()["locked"], json!(true));
        assert_eq!(snapshots.get("bar_lock").unwrap()["locked"], json!(true));

        assert!(!set_locked(&ctx, true));
        assert!(ctx.ui.lock().unwrap().is_locked());

        assert!(set_locked(&ctx, false));
        assert!(!ctx.ui.lock().unwrap().is_locked());
        let snapshots = ctx.state.lock().unwrap().snapshots.clone();
        assert_eq!(snapshots.get("ui_state").unwrap()["locked"], json!(false));
        assert_eq!(snapshots.get("bar_lock").unwrap()["locked"], json!(false));
        assert!(!set_locked(&ctx, false));
    }

    #[test]
    fn ui_lock_message_uses_shared_lock_state() {
        let ctx = test_ctx();
        publish_initial(&ctx);
        assert!(handle(&ctx, &json!({"op": "ui.lock", "locked": true})));
        assert!(ctx.ui.lock().unwrap().is_locked());
        assert!(handle(&ctx, &json!({"op": "ui.lock", "locked": false})));
        assert!(!ctx.ui.lock().unwrap().is_locked());
    }
}
