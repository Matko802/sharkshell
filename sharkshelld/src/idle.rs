use std::collections::HashMap;
use std::fs;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::{json, Value};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};

use crate::{read_backlight, settings, Ctx};

const DIM_TIMEOUT: i64 = 15;
const DIM_RATIO: f64 = 0.3;
const LOCK_DEF: i64 = 300;
const SCREEN_OFF_DEF: i64 = 300;
const LOCKED_SCREEN_OFF_DEF: i64 = 60;
const SUSPEND_DEF: i64 = 900;
const WAKE_HOLD: Duration = Duration::from_secs(2);
const NATIVE_IDLE_TIMEOUT_MS: u32 = 1000;

fn clamp(v: i64, min: i64, max: i64) -> i64 {
    v.max(min).min(max)
}

fn brightness_ratio() -> f64 {
    let (available, _device, value, max) = read_backlight();
    if !available || max <= 0 || value < 0 {
        return -1.0;
    }
    (value as f64 / max as f64).clamp(0.0, 1.0)
}

fn set_brightness(ratio: f64) {
    crate::brightness::set(ratio);
}

fn set_monitors(off: bool) {
    let action = if off {
        "power-off-monitors"
    } else {
        "power-on-monitors"
    };
    thread::spawn(move || {
        let _ = Command::new("niri")
            .args(["msg", "action", action])
            .status();
    });
}

async fn game_active_conn(connection: &zbus::Connection) -> bool {
    let Ok(proxy) = zbus::proxy::Builder::<zbus::Proxy>::new(connection)
        .destination("com.feralinteractive.GameMode")
        .path("/com/feralinteractive/GameMode")
        .interface("com.feralinteractive.GameMode")
        .build()
        .await
    else {
        return false;
    };
    if let Ok(count) = proxy.get_property::<i32>("ClientCount").await {
        return count > 0;
    }
    let Ok(reply) = proxy.call_method("QueryStatus", &()).await else {
        return false;
    };
    reply
        .body()
        .deserialize::<i32>()
        .map(|status| status > 0)
        .unwrap_or(false)
}

fn game_active() -> bool {
    let Some(connection) = crate::bus::session() else {
        return false;
    };
    zbus::block_on(game_active_conn(&connection))
}

fn audio_active() -> bool {
    crate::audio_watch::snapshot().active_playback
}

fn task_running() -> bool {
    let entries = match fs::read_dir("/proc") {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.chars().all(|ch| ch.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = fs::read_to_string(entry.path().join("comm")) {
            let comm = comm.trim();
            if matches!(comm, "nh" | "nix" | "nixos-rebuild" | "opencode") {
                return true;
            }
        }
    }
    false
}

struct IdleState {
    enabled: bool,
    stay_awake: bool,
    fullscreen: bool,
    locked: bool,
    native_idle: bool,
    wake_held: bool,
    wake_until: Option<Instant>,
    lock_timeout: i64,
    screen_off_delay: i64,
    locked_screen_off_delay: i64,
    suspend_timeout: i64,
    lock_seq: i64,
    screen_off_seq: i64,
    locked_screen_off_seq: i64,
    suspend_seq: i64,
    dimmed: bool,
    dim_base: f64,
    dim_target: f64,
    screen_is_off: bool,
    game_mode: bool,
    audio_active: bool,
    task_running: bool,
    idle_seconds: i64,
    suspend_seconds: i64,
    off_seconds: i64,
    lock_stage_armed: bool,
    screen_off_stage_armed: bool,
    suspend_stage_armed: bool,
    lock_request: u64,
    last_inhibited: bool,
    last_session_inhibited: bool,
    last_task: bool,
    last_publish: String,
    next_tick: Instant,
}

impl IdleState {
    fn load() -> Self {
        Self::from_document(&settings::load())
    }

    fn from_document(doc: &Value) -> Self {
        let lock_timeout = settings::get_i64(doc, "power", "lockTimeout")
            .map(|v| clamp(v, 0, 1800))
            .unwrap_or(LOCK_DEF);
        let screen_off_delay = settings::get_i64(doc, "power", "screenOffDelay")
            .map(|v| clamp(v, 0, 1800))
            .unwrap_or(SCREEN_OFF_DEF);
        let locked_screen_off_delay = settings::get_i64(doc, "power", "lockedScreenOffDelay")
            .map(|v| clamp(v, -1, 3600))
            .unwrap_or(LOCKED_SCREEN_OFF_DEF);
        let suspend_timeout = settings::get_i64(doc, "power", "suspendTimeout")
            .map(|v| clamp(v, 0, 3600))
            .unwrap_or(SUSPEND_DEF);
        Self {
            enabled: true,
            stay_awake: false,
            fullscreen: false,
            locked: false,
            native_idle: false,
            wake_held: false,
            wake_until: None,
            lock_timeout,
            screen_off_delay,
            locked_screen_off_delay,
            suspend_timeout,
            lock_seq: 0,
            screen_off_seq: 0,
            locked_screen_off_seq: 0,
            suspend_seq: 0,
            dimmed: false,
            dim_base: -1.0,
            dim_target: -1.0,
            screen_is_off: false,
            game_mode: false,
            audio_active: false,
            task_running: false,
            idle_seconds: 0,
            suspend_seconds: 0,
            off_seconds: 0,
            lock_stage_armed: true,
            screen_off_stage_armed: true,
            suspend_stage_armed: true,
            lock_request: 0,
            last_inhibited: false,
            last_session_inhibited: false,
            last_task: false,
            last_publish: String::new(),
            next_tick: Instant::now() + Duration::from_secs(1),
        }
    }

    fn screen_off_sec(&self) -> i64 {
        if self.screen_off_delay > 0 {
            self.screen_off_delay.max(30)
        } else {
            0
        }
    }

    fn locked_screen_off_sec(&self) -> i64 {
        if self.locked_screen_off_delay < 0 {
            self.screen_off_sec()
        } else if self.locked_screen_off_delay > 0 {
            self.locked_screen_off_delay.max(10)
        } else {
            0
        }
    }

    fn inhibited(&self) -> bool {
        self.stay_awake || self.game_mode || self.fullscreen || self.audio_active
    }

    fn session_inhibited(&self) -> bool {
        self.inhibited() || self.task_running
    }

    fn restart_timers(&mut self) {
        self.idle_seconds = 0;
        self.suspend_seconds = 0;
        self.off_seconds = 0;
        self.lock_stage_armed = true;
        self.screen_off_stage_armed = true;
        self.suspend_stage_armed = true;
    }

    fn set_screen(&mut self, off: bool) {
        if off == self.screen_is_off {
            return;
        }
        self.screen_is_off = off;
        crate::keyboard_backlight::set_screen_off(off);
        set_monitors(off);
    }

    fn wake_guard(&self) -> bool {
        self.screen_is_off || self.wake_held
    }

    fn wake(&mut self) {
        self.wake_held = true;
        self.wake_until = Some(Instant::now() + WAKE_HOLD);
        if self.enabled {
            self.mark_active();
        }
    }

    fn wake_release(&mut self) {
        self.wake_held = false;
        self.wake_until = None;
    }

    fn expire_wake(&mut self, now: Instant) -> bool {
        if self.wake_held && self.wake_until.map(|at| now >= at).unwrap_or(false) {
            self.wake_held = false;
            self.wake_until = None;
            return true;
        }
        false
    }

    fn mark_active(&mut self) {
        self.restart_timers();
        self.set_screen(false);
        self.undim();
    }

    fn lid_closed(&mut self, ctx: &Ctx) {
        if !self.locked {
            self.locked = true;
            self.lock_request += 1;
            crate::ui_state::set_locked(ctx, true);
        }
        self.restart_timers();
        self.undim();
        self.set_screen(true);
    }

    fn lid_opened(&mut self) {
        self.mark_active();
    }

    fn dim(&mut self) {
        if self.dimmed || self.screen_is_off {
            return;
        }
        self.dimmed = true;
        let base = brightness_ratio();
        if base < 0.0 {
            return;
        }
        self.dim_base = base;
        self.dim_target = base * DIM_RATIO;
        set_brightness(self.dim_target);
    }

    fn undim(&mut self) {
        if !self.dimmed {
            return;
        }
        self.dimmed = false;
        let base = self.dim_base;
        let target = self.dim_target;
        self.dim_base = -1.0;
        self.dim_target = -1.0;
        if base < 0.0 {
            return;
        }
        let current = brightness_ratio();
        if current >= 0.0
            && (current - target).abs() > 0.08
            && (current - base).abs() > 0.08
        {
            return;
        }
        set_brightness(base);
    }

    fn snapshot(&self) -> Value {
        json!({
            "type": "idle",
            "enabled": self.enabled,
            "native_idle": self.native_idle,
            "lock_timeout": self.lock_timeout,
            "screen_off_delay": self.screen_off_delay,
            "locked_screen_off_delay": self.locked_screen_off_delay,
            "suspend_timeout": self.suspend_timeout,
            "lock_timeout_seq": self.lock_seq,
            "screen_off_delay_seq": self.screen_off_seq,
            "locked_screen_off_delay_seq": self.locked_screen_off_seq,
            "suspend_timeout_seq": self.suspend_seq,
            "lock_def": LOCK_DEF,
            "screen_off_def": SCREEN_OFF_DEF,
            "locked_screen_off_def": LOCKED_SCREEN_OFF_DEF,
            "suspend_def": SUSPEND_DEF,
            "dim_timeout": DIM_TIMEOUT,
            "dim_ratio": DIM_RATIO,
            "dimmed": self.dimmed,
            "screen_is_off": self.screen_is_off,
            "wake_held": self.wake_held,
            "wake_guard": self.wake_guard(),
            "audio_active": self.audio_active,
            "game_mode": self.game_mode,
            "fullscreen_active": self.fullscreen,
            "gaming": self.game_mode || self.fullscreen,
            "stay_awake": self.stay_awake,
            "task_running": self.task_running,
            "inhibited": self.inhibited(),
            "session_inhibited": self.session_inhibited(),
            "lock_request": self.lock_request,
        })
    }

    fn publish(&mut self, ctx: &Ctx) {
        let message = self.snapshot();
        let key = message.to_string();
        if key != self.last_publish {
            self.last_publish = key;
            ctx.publish(message);
        }
    }

    fn publish_force(&mut self, ctx: &Ctx) {
        self.last_publish.clear();
        self.publish(ctx);
    }

    fn apply_probe(&mut self, ctx: &Ctx, message: &Value) {
        let mut changed = false;
        if let Some(value) = message.get("game_mode").and_then(Value::as_bool) {
            if value != self.game_mode {
                self.game_mode = value;
                changed = true;
            }
        }
        if let Some(value) = message.get("audio_active").and_then(Value::as_bool) {
            if value != self.audio_active {
                self.audio_active = value;
                changed = true;
            }
        }
        if let Some(value) = message.get("task_running").and_then(Value::as_bool) {
            if value != self.task_running {
                self.task_running = value;
                changed = true;
            }
        }
        if changed {
            self.check_inhibitors(ctx);
        }
    }

    fn check_inhibitors(&mut self, ctx: &Ctx) {
        let inhibited = self.inhibited();
        let session = self.session_inhibited();
        let task = self.task_running;
        if inhibited != self.last_inhibited {
            self.restart_timers();
            self.undim();
            self.last_inhibited = inhibited;
        }
        if task != self.last_task {
            self.restart_timers();
            self.last_task = task;
        }
        if session != self.last_session_inhibited {
            self.last_session_inhibited = session;
        }
        self.publish(ctx);
    }

    fn apply_locked(&mut self, locked: bool) -> bool {
        if locked == self.locked {
            return false;
        }
        self.locked = locked;
        self.off_seconds = 0;
        self.screen_off_stage_armed = true;
        if locked {
            self.undim();
        } else {
            self.idle_seconds = 0;
            self.suspend_seconds = 0;
            self.lock_stage_armed = true;
            self.set_screen(false);
            self.undim();
        }
        true
    }

    fn apply_sync_fields(&mut self, message: &Value) {
        if let Some(value) = message.get("enabled").and_then(Value::as_bool) {
            if value != self.enabled {
                self.enabled = value;
                if !value {
                    self.restart_timers();
                    self.set_screen(false);
                    self.undim();
                }
            }
        }
        if let Some(value) = message
            .get("fullscreen_active")
            .or_else(|| message.get("fullscreenActive"))
            .and_then(Value::as_bool)
        {
            self.fullscreen = value;
        }
        if let Some(value) = message.get("locked").and_then(Value::as_bool) {
            self.apply_locked(value);
        }
        if let Some(value) = message
            .get("idle")
            .or_else(|| message.get("is_idle"))
            .and_then(Value::as_bool)
        {
            self.native_idle = value;
            if !value {
                self.idle_seconds = 0;
                self.suspend_seconds = 0;
                self.off_seconds = 0;
            }
        }
    }

    fn tick(&mut self, ctx: &Ctx) {
        if !self.enabled {
            self.idle_seconds = 0;
            self.suspend_seconds = 0;
            self.off_seconds = 0;
            return;
        }
        if !self.native_idle {
            self.idle_seconds = 0;
            self.suspend_seconds = 0;
            self.off_seconds = 0;
            self.check_inhibitors(ctx);
            return;
        }
        if self.locked {
            if self.session_inhibited() {
                self.idle_seconds = 0;
                self.suspend_seconds = 0;
            } else {
                self.idle_seconds += 1;
                self.suspend_seconds += 1;
            }
            self.off_seconds += 1;
            let locked_off = self.locked_screen_off_sec();
            if locked_off > 0 && self.off_seconds >= (locked_off - DIM_TIMEOUT).max(0) {
                self.dim();
            }
            if self.screen_off_stage_armed && locked_off > 0 && self.off_seconds >= locked_off {
                self.set_screen(true);
                self.screen_off_stage_armed = false;
            }
            if self.suspend_stage_armed
                && self.suspend_timeout > 0
                && self.suspend_seconds >= self.suspend_timeout
            {
                let _ = Command::new("systemctl").arg("suspend").spawn();
                self.suspend_stage_armed = false;
            }
            self.publish(ctx);
            return;
        }
        if self.inhibited() {
            self.idle_seconds = 0;
            self.suspend_seconds = 0;
            self.off_seconds = 0;
            self.lock_stage_armed = true;
            self.screen_off_stage_armed = true;
            self.suspend_stage_armed = true;
            self.publish(ctx);
            return;
        }
        self.idle_seconds += 1;
        self.off_seconds += 1;
        if self.session_inhibited() {
            self.suspend_seconds = 0;
        } else {
            self.suspend_seconds += 1;
        }
        if self.lock_stage_armed && self.lock_timeout > 0 && self.idle_seconds >= self.lock_timeout {
            self.lock_request += 1;
            self.locked = true;
            self.off_seconds = 0;
            self.screen_off_stage_armed = true;
            self.suspend_stage_armed = true;
            self.lock_stage_armed = false;
            self.undim();
            crate::ui_state::set_locked(ctx, true);
        }
        if self.screen_off_stage_armed
            && self.screen_off_sec() > 0
            && self.off_seconds >= self.screen_off_sec()
        {
            self.set_screen(true);
            self.screen_off_stage_armed = false;
        }
        if self.suspend_stage_armed
            && self.suspend_timeout > 0
            && self.suspend_seconds >= self.suspend_timeout
        {
            let _ = Command::new("systemctl").arg("suspend").spawn();
            self.suspend_stage_armed = false;
        }
        self.publish(ctx);
    }
}

fn coalesce_key(message: &Value) -> Option<&'static str> {
    match message.get("op").and_then(Value::as_str).unwrap_or("") {
        "idle.setLockTimeout" | "idle.setLock" => Some("lock"),
        "idle.setScreenOffDelay" | "idle.setScreenOff" => Some("screen_off"),
        "idle.setLockedScreenOffDelay" | "idle.setLockedScreenOff" => Some("locked_screen_off"),
        "idle.setSuspendTimeout" | "idle.setSuspend" => Some("suspend"),
        _ => None,
    }
}

fn send_probe(tx: &mpsc::Sender<Value>, field: &str, value: bool) {
    let mut message = serde_json::Map::new();
    message.insert("op".to_string(), Value::String("idle.probe".to_string()));
    message.insert(field.to_string(), Value::Bool(value));
    let _ = tx.send(Value::Object(message));
}

fn spawn_game_watcher(tx: mpsc::Sender<Value>) {
    thread::spawn(move || {
        let mut last = game_active();
        send_probe(&tx, "game_mode", last);
        loop {
            if let Some(connection) = crate::bus::session() {
                let watcher_tx = tx.clone();
                let result = zbus::block_on(async {
                    let rule = zbus::MatchRule::try_from(
                        "type='signal',sender='com.feralinteractive.GameMode'",
                    )?;
                    let mut stream =
                        zbus::MessageStream::for_match_rule(rule, &connection, None).await?;
                    while stream.next().await.is_some() {
                        let active = game_active_conn(&connection).await;
                        last = active;
                        send_probe(&watcher_tx, "game_mode", active);
                    }
                    Ok::<(), zbus::Error>(())
                });
                if result.is_err() {
                    crate::bus::clear_session();
                }
                let refreshed = game_active();
                if refreshed != last {
                    last = refreshed;
                    send_probe(&tx, "game_mode", last);
                }
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
}

fn spawn_audio_watcher(tx: mpsc::Sender<Value>) {
    thread::spawn(move || {
        let signal_rx = crate::audio_watch::spawn_volume_watch();
        let mut last = audio_active();
        send_probe(&tx, "audio_active", last);
        while signal_rx.recv().is_ok() {
            let active = audio_active();
            if active != last {
                last = active;
                send_probe(&tx, "audio_active", active);
            }
        }
    });
}

fn spawn_task_watcher(tx: mpsc::Sender<Value>) {
    thread::spawn(move || {
        let mut last = task_running();
        send_probe(&tx, "task_running", last);
        loop {
            thread::sleep(Duration::from_secs(10));
            let running = task_running();
            if running != last {
                last = running;
                send_probe(&tx, "task_running", running);
            }
        }
    });
}

pub fn run(ctx: Ctx, rx: mpsc::Receiver<Value>, tx: mpsc::Sender<Value>) {
    spawn_idle_monitor(tx.clone());
    spawn_game_watcher(tx.clone());
    spawn_audio_watcher(tx.clone());
    spawn_task_watcher(tx);
    let mut state = IdleState::load();
    state.publish(&ctx);

    loop {
        let now = Instant::now();
        let next_wake = state
            .wake_until
            .map(|at| at.saturating_duration_since(now))
            .unwrap_or(Duration::from_secs(1));
        let timeout = next_wake
            .min(state.next_tick.saturating_duration_since(now))
            .min(Duration::from_secs(1))
            .max(Duration::from_millis(50));
        match rx.recv_timeout(timeout) {
            Ok(first) => {
                let mut batch = vec![first];
                while let Ok(message) = rx.try_recv() {
                    batch.push(message);
                }
                let mut last: HashMap<&'static str, usize> = HashMap::new();
                for (index, message) in batch.iter().enumerate() {
                    if let Some(key) = coalesce_key(message) {
                        last.insert(key, index);
                    }
                }
                for (index, message) in batch.iter().enumerate() {
                    if let Some(key) = coalesce_key(message) {
                        if last.get(key) != Some(&index) {
                            continue;
                        }
                    }
                    if message.get("type").and_then(Value::as_str) == Some("activity") {
                        if state.enabled {
                            state.mark_active();
                            state.publish(&ctx);
                        }
                    } else {
                        let op = message.get("op").and_then(Value::as_str).unwrap_or("");
                        match op {
                            "idle.state" | "idle.isIdle" => {
                                let idle = message
                                    .get("idle")
                                    .or_else(|| message.get("is_idle"))
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                state.native_idle = idle;
                                if !idle {
                                    if state.enabled && (state.screen_is_off || state.dimmed) {
                                        state.mark_active();
                                    } else {
                                        state.idle_seconds = 0;
                                        state.suspend_seconds = 0;
                                        state.off_seconds = 0;
                                    }
                                }
                                state.publish(&ctx);
                            }
                            "idle.activity" => {
                                if state.enabled {
                                    state.mark_active();
                                    state.publish(&ctx);
                                }
                            }
                            "idle.wake" => {
                                state.wake();
                                state.publish(&ctx);
                            }
                            "idle.wakeRelease" => {
                                state.wake_release();
                                state.publish(&ctx);
                            }
                            "idle.lid" => {
                                let closed = message
                                    .get("closed")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                if closed {
                                    state.lid_closed(&ctx);
                                } else {
                                    state.lid_opened();
                                }
                                state.publish(&ctx);
                            }
                            "idle.setStayAwake" => {
                                let value = message
                                    .get("value")
                                    .or_else(|| message.get("stay_awake"))
                                    .or_else(|| message.get("stayAwake"))
                                    .and_then(Value::as_bool)
                                    .unwrap_or(state.stay_awake);
                                if value != state.stay_awake {
                                    state.stay_awake = value;
                                    state.check_inhibitors(&ctx);
                                }
                                state.publish(&ctx);
                            }
                            "idle.setFullscreen" => {
                                let value = message
                                    .get("value")
                                    .or_else(|| message.get("fullscreen_active"))
                                    .or_else(|| message.get("fullscreenActive"))
                                    .and_then(Value::as_bool)
                                    .unwrap_or(state.fullscreen);
                                if value != state.fullscreen {
                                    state.fullscreen = value;
                                    state.check_inhibitors(&ctx);
                                }
                                state.publish(&ctx);
                            }
                            "idle.setEnabled" => {
                                let value = message
                                    .get("value")
                                    .or_else(|| message.get("enabled"))
                                    .and_then(Value::as_bool)
                                    .unwrap_or(state.enabled);
                                if value != state.enabled {
                                    state.enabled = value;
                                    if !value {
                                        state.restart_timers();
                                        state.set_screen(false);
                                        state.undim();
                                    }
                                }
                                state.publish(&ctx);
                            }
                            "idle.locked" => {
                                let locked = message
                                    .get("locked")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                state.apply_locked(locked);
                                state.publish(&ctx);
                            }
                            "idle.sync" | "idle.set" => {
                                state.apply_sync_fields(&message);
                                state.check_inhibitors(&ctx);
                            }
                            "idle.setLockTimeout" | "idle.setLock" => {
                                let value = message
                                    .get("value")
                                    .or_else(|| message.get("v"))
                                    .and_then(Value::as_f64)
                                    .unwrap_or(state.lock_timeout as f64)
                                    .round() as i64;
                                let value = clamp(value, 0, 1800);
                                if value != state.lock_timeout {
                                    state.lock_timeout = value;
                                    state.lock_stage_armed = true;
                                    settings::set_i64("power", "lockTimeout", value);
                                }
                                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                                state.lock_seq = state.lock_seq.max(seq);
                                state.publish_force(&ctx);
                            }
                            "idle.setScreenOffDelay" | "idle.setScreenOff" => {
                                let value = message
                                    .get("value")
                                    .or_else(|| message.get("v"))
                                    .and_then(Value::as_f64)
                                    .unwrap_or(state.screen_off_delay as f64)
                                    .round() as i64;
                                let value = clamp(value, 0, 1800);
                                if value != state.screen_off_delay {
                                    state.screen_off_delay = value;
                                    state.screen_off_stage_armed = true;
                                    settings::set_i64("power", "screenOffDelay", value);
                                }
                                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                                state.screen_off_seq = state.screen_off_seq.max(seq);
                                state.publish_force(&ctx);
                            }
                            "idle.setLockedScreenOffDelay" | "idle.setLockedScreenOff" => {
                                let value = message
                                    .get("value")
                                    .or_else(|| message.get("v"))
                                    .and_then(Value::as_f64)
                                    .unwrap_or(state.locked_screen_off_delay as f64)
                                    .round() as i64;
                                let value = clamp(value, -1, 3600);
                                if value != state.locked_screen_off_delay {
                                    state.locked_screen_off_delay = value;
                                    state.screen_off_stage_armed = true;
                                    settings::set_i64("power", "lockedScreenOffDelay", value);
                                }
                                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                                state.locked_screen_off_seq = state.locked_screen_off_seq.max(seq);
                                state.publish_force(&ctx);
                            }
                            "idle.setSuspendTimeout" | "idle.setSuspend" => {
                                let value = message
                                    .get("value")
                                    .or_else(|| message.get("v"))
                                    .and_then(Value::as_f64)
                                    .unwrap_or(state.suspend_timeout as f64)
                                    .round() as i64;
                                let value = clamp(value, 0, 3600);
                                if value != state.suspend_timeout {
                                    state.suspend_timeout = value;
                                    state.suspend_stage_armed = true;
                                    settings::set_i64("power", "suspendTimeout", value);
                                }
                                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                                state.suspend_seq = state.suspend_seq.max(seq);
                                state.publish_force(&ctx);
                            }
                            "idle.dim" => {
                                state.dim();
                                state.publish(&ctx);
                            }
                            "idle.undim" => {
                                state.undim();
                                state.publish(&ctx);
                            }
                            "idle.restart" => {
                                state.restart_timers();
                                state.publish(&ctx);
                            }
                            "idle.probe" => {
                                state.apply_probe(&ctx, message);
                            }
                            _ => {}
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        let now = Instant::now();
        if state.expire_wake(now) {
            state.publish(&ctx);
        }
        if now >= state.next_tick {
            state.next_tick = now + Duration::from_secs(1);
            state.tick(&ctx);
            state.check_inhibitors(&ctx);
        }
    }
}

struct IdleMonitor {
    tx: mpsc::Sender<Value>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for IdleMonitor {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for IdleMonitor {
    fn event(
        _state: &mut Self,
        _proxy: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_idle_notifier_v1::ExtIdleNotifierV1, ()> for IdleMonitor {
    fn event(
        _state: &mut Self,
        _proxy: &ext_idle_notifier_v1::ExtIdleNotifierV1,
        _event: ext_idle_notifier_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_idle_notification_v1::ExtIdleNotificationV1, ()> for IdleMonitor {
    fn event(
        state: &mut Self,
        _proxy: &ext_idle_notification_v1::ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let idle = match event {
            ext_idle_notification_v1::Event::Idled => true,
            ext_idle_notification_v1::Event::Resumed => false,
            _ => return,
        };
        let _ = state.tx.send(json!({"op": "idle.state", "idle": idle}));
    }
}

fn spawn_idle_monitor(tx: mpsc::Sender<Value>) {
    thread::spawn(move || loop {
        if idle_monitor_once(&tx).is_err() {
            let _ = tx.send(json!({"op": "idle.state", "idle": false}));
            thread::sleep(Duration::from_secs(2));
        }
    });
}

fn idle_monitor_once(tx: &mpsc::Sender<Value>) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|err| err.to_string())?;
    let (globals, mut event_queue) =
        registry_queue_init::<IdleMonitor>(&conn).map_err(|err| err.to_string())?;
    let qh = event_queue.handle();
    let manager: ext_idle_notifier_v1::ExtIdleNotifierV1 = globals
        .bind(&qh, 1..=2, ())
        .map_err(|err| err.to_string())?;
    let seat: wl_seat::WlSeat = globals
        .bind(&qh, 1..=1, ())
        .map_err(|err| err.to_string())?;
    let _notification = manager.get_idle_notification(NATIVE_IDLE_TIMEOUT_MS, &seat, &qh, ());
    let mut state = IdleMonitor { tx: tx.clone() };
    event_queue
        .roundtrip(&mut state)
        .map_err(|err| err.to_string())?;
    loop {
        event_queue
            .blocking_dispatch(&mut state)
            .map_err(|err| err.to_string())?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stay_awake_starts_off_and_is_not_loaded_from_settings() {
        let empty = IdleState::from_document(&json!({}));
        assert!(!empty.stay_awake);

        let with_key = IdleState::from_document(&json!({
            "power": { "stayAwake": true }
        }));
        assert!(!with_key.stay_awake);
    }

    #[test]
    fn sync_messages_cannot_change_stay_awake() {
        let mut state = IdleState::from_document(&json!({}));
        state.apply_sync_fields(&json!({
            "stay_awake": true,
            "fullscreen_active": true,
            "enabled": false
        }));
        assert!(!state.stay_awake);
        assert!(state.fullscreen);
        assert!(!state.enabled);

        state.stay_awake = true;
        state.apply_sync_fields(&json!({
            "stay_awake": false,
            "stayAwake": false
        }));
        assert!(state.stay_awake);
    }

    fn test_ctx() -> Ctx {
        Ctx {
            clients: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            state: std::sync::Arc::new(std::sync::Mutex::new(crate::SharedState::default())),
            ui: std::sync::Arc::new(std::sync::Mutex::new(
                crate::ui_state::UiState::default(),
            )),
        }
    }

    #[test]
    fn idle_timeout_sets_daemon_locked_state() {
        let ctx = test_ctx();
        let mut state = IdleState::from_document(&json!({}));
        state.enabled = true;
        state.native_idle = true;
        state.lock_timeout = 1;
        state.tick(&ctx);
        assert_eq!(state.lock_request, 1);
        assert!(state.locked);
        assert!(ctx.ui.lock().unwrap().is_locked());
        let snapshots = ctx.state.lock().unwrap().snapshots.clone();
        assert_eq!(snapshots.get("bar_lock").unwrap()["locked"], json!(true));
        assert_eq!(snapshots.get("ui_state").unwrap()["locked"], json!(true));
        assert_eq!(snapshots.get("idle").unwrap()["lock_request"], json!(1));
    }

    #[test]
    fn unlock_clears_idle_timers_and_duplicate_is_idempotent() {
        let mut state = IdleState::from_document(&json!({}));
        assert!(state.apply_locked(true));
        state.idle_seconds = 42;
        state.suspend_seconds = 17;
        state.off_seconds = 9;
        state.lock_stage_armed = false;
        state.screen_off_stage_armed = false;
        assert!(state.apply_locked(false));
        assert!(!state.locked);
        assert_eq!(state.idle_seconds, 0);
        assert_eq!(state.suspend_seconds, 0);
        assert_eq!(state.off_seconds, 0);
        assert!(state.lock_stage_armed);
        assert!(state.screen_off_stage_armed);
        assert!(!state.screen_is_off);

        state.idle_seconds = 5;
        state.off_seconds = 3;
        assert!(!state.apply_locked(false));
        assert_eq!(state.idle_seconds, 5);
        assert_eq!(state.off_seconds, 3);
    }
}
