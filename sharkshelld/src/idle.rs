use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::{cache_dir, read_backlight, Ctx};

const DIM_TIMEOUT: i64 = 30;
const DIM_RATIO: f64 = 0.3;

fn state_path(name: &str) -> PathBuf {
    cache_dir().join("sharkshell").join(name)
}

fn read_int_file(name: &str) -> Option<i64> {
    fs::read_to_string(state_path(name))
        .ok()?
        .trim()
        .parse::<i64>()
        .ok()
}

fn write_int_file(name: &str, value: i64) {
    let path = state_path(name);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, value.to_string());
}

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
    let (available, device, _value, _max) = read_backlight();
    if !available {
        return;
    }
    let pct = (ratio.clamp(0.0, 1.0) * 100.0).round() as i64;
    let ok = Command::new("brightnessctl")
        .args(["--quiet", "set", &format!("{}%", pct)])
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if ok {
        return;
    }
    if !device.is_empty() {
        let max = fs::read_to_string(format!("/sys/class/backlight/{}/max_brightness", device))
            .ok()
            .and_then(|text| text.trim().parse::<i64>().ok())
            .unwrap_or(0);
        if max > 0 {
            let value = ((max * pct) / 100).max(1).to_string();
            let _ = Command::new("busctl")
                .args([
                    "call",
                    "org.freedesktop.login1",
                    "/org/freedesktop/login1",
                    "org.freedesktop.login1.Manager",
                    "SetBrightness",
                    "ssu",
                    "backlight",
                    &device,
                    &value,
                ])
                .status();
        }
    }
}

fn set_monitors(off: bool) {
    let action = if off {
        "power-off-monitors"
    } else {
        "power-on-monitors"
    };
    let _ = Command::new("niri")
        .args(["msg", "action", action])
        .status();
}

fn game_active() -> bool {
    Command::new("gamemoded")
        .arg("-s")
        .output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .to_lowercase()
                .contains("is active")
        })
        .unwrap_or(false)
}

fn audio_active() -> bool {
    let output = match Command::new("pw-dump").output() {
        Ok(output) => output,
        Err(_) => return false,
    };
    let value: Value = match serde_json::from_slice(&output.stdout) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let items = match value.as_array() {
        Some(items) => items,
        None => return false,
    };
    for item in items {
        let props = match item.get("info").and_then(|info| info.get("props")) {
            Some(props) => props,
            None => continue,
        };
        if props.get("media.class").and_then(Value::as_str) != Some("Stream/Output/Audio") {
            continue;
        }
        if props.get("state").and_then(Value::as_str) != Some("running") {
            continue;
        }
        if props
            .get("pulse.corked")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let node = props.get("node.name").and_then(Value::as_str).unwrap_or("");
        if node.starts_with("alsa_playback.") || node.starts_with("alsa_capture.") {
            continue;
        }
        if node.contains("opencode") {
            continue;
        }
        return true;
    }
    false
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
    lock_timeout: i64,
    screen_off_delay: i64,
    locked_screen_off_delay: i64,
    suspend_timeout: i64,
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
    next_poll: Instant,
    next_tick: Instant,
}

impl IdleState {
    fn load() -> Self {
        let lock_timeout = read_int_file("lock-timeout")
            .map(|v| clamp(v, 0, 1800))
            .unwrap_or(300);
        let screen_off_delay = read_int_file("screenoff-delay")
            .map(|v| clamp(v, 0, 1800))
            .unwrap_or(300);
        let locked_screen_off_delay = read_int_file("locked-screenoff-delay")
            .map(|v| clamp(v, -1, 3600))
            .unwrap_or(60);
        let suspend_timeout = read_int_file("suspend-timeout")
            .map(|v| clamp(v, 0, 3600))
            .unwrap_or(900);
        Self {
            enabled: true,
            stay_awake: false,
            fullscreen: false,
            locked: false,
            native_idle: false,
            lock_timeout,
            screen_off_delay,
            locked_screen_off_delay,
            suspend_timeout,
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
            next_poll: Instant::now(),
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
        set_monitors(off);
    }

    fn mark_active(&mut self) {
        self.restart_timers();
        self.undim();
        self.set_screen(false);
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
            "lock_timeout": self.lock_timeout,
            "screen_off_delay": self.screen_off_delay,
            "locked_screen_off_delay": self.locked_screen_off_delay,
            "suspend_timeout": self.suspend_timeout,
            "dim_timeout": DIM_TIMEOUT,
            "dim_ratio": DIM_RATIO,
            "dimmed": self.dimmed,
            "screen_is_off": self.screen_is_off,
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

    fn poll(&mut self, ctx: &Ctx) {
        self.game_mode = game_active();
        self.audio_active = audio_active();
        self.task_running = task_running();
        self.check_inhibitors(ctx);
        self.next_poll = Instant::now() + Duration::from_secs(if self.game_mode { 10 } else { 12 });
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

pub fn run(ctx: Ctx, rx: mpsc::Receiver<Value>) {
    let mut state = IdleState::load();
    state.poll(&ctx);
    state.publish(&ctx);

    loop {
        let timeout = Duration::from_millis(200);
        match rx.recv_timeout(timeout) {
            Ok(message) => {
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
                                state.idle_seconds = 0;
                                state.suspend_seconds = 0;
                                state.off_seconds = 0;
                            }
                            state.publish(&ctx);
                        }
                        "idle.activity" => {
                            if state.enabled {
                                state.mark_active();
                                state.publish(&ctx);
                            }
                        }
                        "idle.locked" => {
                            let locked = message
                                .get("locked")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            if locked != state.locked {
                                state.locked = locked;
                                state.off_seconds = 0;
                                state.screen_off_stage_armed = true;
                                if locked {
                                    state.undim();
                                } else {
                                    state.idle_seconds = 0;
                                    state.suspend_seconds = 0;
                                    state.lock_stage_armed = true;
                                    state.undim();
                                    state.set_screen(false);
                                }
                            }
                            state.publish(&ctx);
                        }
                        "idle.sync" | "idle.set" => {
                            if let Some(value) = message.get("enabled").and_then(Value::as_bool) {
                                if value != state.enabled {
                                    state.enabled = value;
                                    if !value {
                                        state.restart_timers();
                                        state.undim();
                                        state.set_screen(false);
                                    }
                                }
                            }
                            if let Some(value) = message
                                .get("stay_awake")
                                .or_else(|| message.get("stayAwake"))
                                .and_then(Value::as_bool)
                            {
                                state.stay_awake = value;
                            }
                            if let Some(value) = message
                                .get("fullscreen_active")
                                .or_else(|| message.get("fullscreenActive"))
                                .and_then(Value::as_bool)
                            {
                                state.fullscreen = value;
                            }
                            if let Some(value) = message.get("locked").and_then(Value::as_bool) {
                                if value != state.locked {
                                    state.locked = value;
                                    state.off_seconds = 0;
                                    state.screen_off_stage_armed = true;
                                    if value {
                                        state.undim();
                                    } else {
                                        state.idle_seconds = 0;
                                        state.suspend_seconds = 0;
                                        state.lock_stage_armed = true;
                                        state.undim();
                                        state.set_screen(false);
                                    }
                                }
                            }
                            if let Some(value) = message
                                .get("idle")
                                .or_else(|| message.get("is_idle"))
                                .and_then(Value::as_bool)
                            {
                                state.native_idle = value;
                                if !value {
                                    state.idle_seconds = 0;
                                    state.suspend_seconds = 0;
                                    state.off_seconds = 0;
                                }
                            }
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
                                write_int_file("lock-timeout", value);
                            }
                            state.publish(&ctx);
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
                                write_int_file("screenoff-delay", value);
                            }
                            state.publish(&ctx);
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
                                write_int_file("locked-screenoff-delay", value);
                            }
                            state.publish(&ctx);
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
                                write_int_file("suspend-timeout", value);
                            }
                            state.publish(&ctx);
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
                        _ => {}
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        let now = Instant::now();
        if now >= state.next_poll {
            state.poll(&ctx);
        }
        if now >= state.next_tick {
            state.next_tick = now + Duration::from_secs(1);
            state.tick(&ctx);
            state.check_inhibitors(&ctx);
        }
    }
}
