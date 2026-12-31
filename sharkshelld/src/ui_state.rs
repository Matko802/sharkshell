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
    launcher_open: bool,
    launcher_close_pending: bool,
    launcher_seq: u64,
    overview_open: bool,
    last_ui: Option<Value>,
    last_bar: Option<Value>,
    last_settings: Option<Value>,
    last_lock: Option<Value>,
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
            launcher_open: false,
            launcher_close_pending: false,
            launcher_seq: 0,
            overview_open: false,
            last_ui: None,
            last_bar: None,
            last_settings: None,
            last_lock: None,
        }
    }
}

impl UiState {
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    pub fn notif_panels_open(&self) -> bool {
        self.control_open
            || self.clock_open
            || self.settings_open
            || self.launcher_open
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
            "launcher_open": self.launcher_open,
            "launcher_close_pending": self.launcher_close_pending,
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
            "launcher_open": self.launcher_open,
            "launcher_close_pending": self.launcher_close_pending,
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
        if self.last_ui.as_ref() != Some(&ui) {
            self.last_ui = Some(ui.clone());
            ctx.publish(ui);
        }
        let bar = self.bar_message();
        if self.last_bar.as_ref() != Some(&bar) {
            self.last_bar = Some(bar.clone());
            ctx.publish(bar);
        }
        let settings = self.settings_message();
        if self.last_settings.as_ref() != Some(&settings) {
            self.last_settings = Some(settings.clone());
            ctx.publish(settings);
        }
        let lock = self.lock_message();
        if self.last_lock.as_ref() != Some(&lock) {
            self.last_lock = Some(lock.clone());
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

fn close_launcher(state: &mut UiState, timer: &mut Option<u64>) {
    if !state.launcher_open {
        return;
    }
    state.launcher_seq = state.launcher_seq.wrapping_add(1);
    state.launcher_open = false;
    state.launcher_close_pending = true;
    *timer = Some(state.launcher_seq);
}

fn close_power(state: &mut UiState) {
    if !state.power_open && !state.power_close_pending {
        return;
    }
    state.power_seq = state.power_seq.wrapping_add(1);
    state.power_open = false;
    state.power_close_pending = false;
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
            | "ui.launcher.open"
            | "ui.launcher.toggle"
            | "ui.launcher.close"
            | "ui.launcher.forceClose"
            | "settings.set"
            | "settings.open"
            | "settings.close"
    ) {
        return false;
    }

    let mut state = ctx.ui.lock().unwrap();
    let mut close_timer: Option<u64> = None;
    let mut launcher_close_timer: Option<u64> = None;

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
                close_launcher(&mut state, &mut launcher_close_timer);
                close_power(&mut state);
            }
        }
        "ui.clock.open" => {
            state.clock_open = true;
            close_launcher(&mut state, &mut launcher_close_timer);
            close_power(&mut state);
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
                close_launcher(&mut state, &mut launcher_close_timer);
                close_power(&mut state);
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
                close_launcher(&mut state, &mut launcher_close_timer);
                close_power(&mut state);
            }
        }
        "ui.settings.openTab" => {
            state.settings_screen = screen_key(message);
            state.settings_start_tab = message.get("tab").and_then(Value::as_i64).unwrap_or(0);
            state.settings_enter_from_right = false;
            state.settings_open = true;
            state.control_open = false;
            state.clock_open = false;
            close_launcher(&mut state, &mut launcher_close_timer);
            close_power(&mut state);
        }
        "ui.settings.openFromClock" => {
            state.settings_screen = screen_key(message);
            state.settings_start_tab = 0;
            state.settings_enter_from_right = true;
            state.settings_open = true;
            state.control_open = false;
            state.clock_open = false;
            close_launcher(&mut state, &mut launcher_close_timer);
            close_power(&mut state);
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
                state.clock_open = false;
                state.control_open = false;
                state.settings_open = false;
                close_launcher(&mut state, &mut launcher_close_timer);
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
        "ui.launcher.open" => {
            state.launcher_seq = state.launcher_seq.wrapping_add(1);
            state.launcher_open = true;
            state.launcher_close_pending = false;
            close_power(&mut state);
        }
        "ui.launcher.toggle" => {
            if state.launcher_open {
                state.launcher_seq = state.launcher_seq.wrapping_add(1);
                state.launcher_open = false;
                state.launcher_close_pending = true;
                launcher_close_timer = Some(state.launcher_seq);
            } else {
                state.launcher_seq = state.launcher_seq.wrapping_add(1);
                state.launcher_open = true;
                state.launcher_close_pending = false;
                close_power(&mut state);
            }
        }
        "ui.launcher.close" => {
            if state.launcher_open || !state.launcher_close_pending {
                state.launcher_seq = state.launcher_seq.wrapping_add(1);
                state.launcher_open = false;
                state.launcher_close_pending = true;
                launcher_close_timer = Some(state.launcher_seq);
            }
        }
        "ui.launcher.forceClose" => {
            state.launcher_seq = state.launcher_seq.wrapping_add(1);
            state.launcher_open = false;
            state.launcher_close_pending = false;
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
            if open {
                close_launcher(&mut state, &mut launcher_close_timer);
                close_power(&mut state);
            }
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
    if let Some(seq) = launcher_close_timer {
        let ctx = ctx.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(560));
            let mut state = ctx.ui.lock().unwrap();
            if state.launcher_close_pending && state.launcher_seq == seq {
                state.launcher_close_pending = false;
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

    fn snapshot(ctx: &Ctx, kind: &str) -> Value {
        ctx.state
            .lock()
            .unwrap()
            .snapshots
            .get(kind)
            .cloned()
            .unwrap()
    }

    #[test]
    fn launcher_open_publishes_ui_and_bar_state() {
        let ctx = test_ctx();
        publish_initial(&ctx);
        assert!(handle(&ctx, &json!({"op": "ui.launcher.open"})));
        for kind in ["ui_state", "bar_ui"] {
            let message = snapshot(&ctx, kind);
            assert_eq!(message.get("launcher_open").and_then(Value::as_bool), Some(true));
            assert_eq!(
                message.get("launcher_close_pending").and_then(Value::as_bool),
                Some(false)
            );
        }
        assert!(ctx.ui.lock().unwrap().notif_panels_open());
    }

    #[test]
    fn opening_menus_closes_launcher_and_power_closes_other_menus() {
        let ctx = test_ctx();
        publish_initial(&ctx);
        handle(&ctx, &json!({"op": "ui.launcher.open"}));
        handle(&ctx, &json!({"op": "ui.clock.toggle", "screen": ""}));
        let state = ctx.ui.lock().unwrap();
        assert!(state.clock_open);
        assert!(!state.launcher_open);
        assert!(state.launcher_close_pending);
        drop(state);
        handle(&ctx, &json!({"op": "ui.launcher.open"}));
        handle(&ctx, &json!({"op": "ui.settings.openTab", "tab": 2, "screen": ""}));
        let state = ctx.ui.lock().unwrap();
        assert!(state.settings_open);
        assert!(!state.launcher_open);
        assert!(state.launcher_close_pending);
        drop(state);
        handle(&ctx, &json!({"op": "ui.launcher.open"}));
        handle(&ctx, &json!({"op": "ui.power.toggle"}));
        let state = ctx.ui.lock().unwrap();
        assert!(state.power_open);
        assert!(!state.clock_open);
        assert!(!state.control_open);
        assert!(!state.settings_open);
        assert!(!state.launcher_open);
        assert!(state.launcher_close_pending);
    }

    #[test]
    fn opening_other_menus_closes_power() {
        for message in [
            json!({"op": "ui.clock.toggle", "screen": ""}),
            json!({"op": "ui.control.toggle", "screen": ""}),
            json!({"op": "ui.settings.toggle", "screen": ""}),
            json!({"op": "ui.launcher.open"}),
        ] {
            let ctx = test_ctx();
            publish_initial(&ctx);
            handle(&ctx, &json!({"op": "ui.power.toggle"}));
            assert!(ctx.ui.lock().unwrap().power_open);
            handle(&ctx, &message);
            let state = ctx.ui.lock().unwrap();
            assert!(!state.power_open);
            assert!(!state.power_close_pending);
        }
    }

    #[test]
    fn launcher_close_sets_pending_and_force_close_clears_it() {
        let ctx = test_ctx();
        publish_initial(&ctx);
        handle(&ctx, &json!({"op": "ui.launcher.open"}));
        assert!(handle(&ctx, &json!({"op": "ui.launcher.close"})));
        for kind in ["ui_state", "bar_ui"] {
            let message = snapshot(&ctx, kind);
            assert_eq!(message.get("launcher_open").and_then(Value::as_bool), Some(false));
            assert_eq!(
                message.get("launcher_close_pending").and_then(Value::as_bool),
                Some(true)
            );
        }
        handle(&ctx, &json!({"op": "ui.launcher.close"}));
        assert!(ctx.ui.lock().unwrap().launcher_close_pending);
        handle(&ctx, &json!({"op": "ui.launcher.forceClose"}));
        let message = snapshot(&ctx, "ui_state");
        assert_eq!(message.get("launcher_open").and_then(Value::as_bool), Some(false));
        assert_eq!(
            message.get("launcher_close_pending").and_then(Value::as_bool),
            Some(false)
        );
        handle(&ctx, &json!({"op": "ui.launcher.forceClose"}));
        assert!(!ctx.ui.lock().unwrap().notif_panels_open());
        assert!(!ctx.ui.lock().unwrap().launcher_close_pending);
    }

    #[test]
    fn launcher_toggle_covers_open_pending_and_closed_states() {
        let ctx = test_ctx();
        publish_initial(&ctx);
        assert!(handle(&ctx, &json!({"op": "ui.launcher.toggle"})));
        let state = ctx.ui.lock().unwrap();
        assert!(state.launcher_open);
        assert!(!state.launcher_close_pending);
        drop(state);
        assert!(handle(&ctx, &json!({"op": "ui.launcher.toggle"})));
        let state = ctx.ui.lock().unwrap();
        assert!(!state.launcher_open);
        assert!(state.launcher_close_pending);
        drop(state);
        assert!(handle(&ctx, &json!({"op": "ui.launcher.toggle"})));
        let state = ctx.ui.lock().unwrap();
        assert!(state.launcher_open);
        assert!(!state.launcher_close_pending);
        drop(state);
        assert!(handle(&ctx, &json!({"op": "ui.launcher.forceClose"})));
        assert!(handle(&ctx, &json!({"op": "ui.launcher.toggle"})));
        let state = ctx.ui.lock().unwrap();
        assert!(state.launcher_open);
        assert!(!state.launcher_close_pending);
    }

    #[test]
    fn launcher_close_timer_clears_pending_only_for_current_sequence() {
        let ctx = test_ctx();
        publish_initial(&ctx);
        handle(&ctx, &json!({"op": "ui.launcher.open"}));
        handle(&ctx, &json!({"op": "ui.launcher.close"}));
        thread::sleep(Duration::from_millis(650));
        assert!(!ctx.ui.lock().unwrap().launcher_close_pending);

        handle(&ctx, &json!({"op": "ui.launcher.open"}));
        handle(&ctx, &json!({"op": "ui.launcher.close"}));
        handle(&ctx, &json!({"op": "ui.launcher.open"}));
        thread::sleep(Duration::from_millis(650));
        let state = ctx.ui.lock().unwrap();
        assert!(state.launcher_open);
        assert!(!state.launcher_close_pending);
    }
}
