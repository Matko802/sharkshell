use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::{settings, Ctx};

struct AudioSnapshot {
    vol: i32,
    muted: bool,
    mic_vol: i32,
    mic_muted: bool,
    streams: Vec<Value>,
    published: String,
    last_streams: Instant,
    last_volumes: Instant,
}

struct AudioRuntime {
    state: AudioSnapshot,
}

static AUDIO: OnceLock<Mutex<AudioRuntime>> = OnceLock::new();

fn runtime() -> &'static Mutex<AudioRuntime> {
    AUDIO.get_or_init(|| {
        Mutex::new(AudioRuntime {
            state: AudioSnapshot {
                vol: -1,
                muted: false,
                mic_vol: -1,
                mic_muted: false,
                streams: Vec::new(),
                published: String::new(),
                last_streams: Instant::now() - Duration::from_secs(10),
                last_volumes: Instant::now() - Duration::from_secs(10),
            },
        })
    })
}

fn lock_state() -> MutexGuard<'static, AudioRuntime> {
    runtime().lock().unwrap_or_else(|error| error.into_inner())
}

fn read_volume(target: &str) -> Option<(i32, bool)> {
    let output = Command::new("wpctl")
        .args(["get-volume", target])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let muted = text.contains("[MUTED]");
    let pos = text.find("Volume:")?;
    let rest = text[pos + 7..].trim_start();
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let v = token.parse::<f64>().ok()?;
    Some(((v * 100.0).round() as i32, muted))
}

fn read_streams() -> Vec<Value> {
    let output = match Command::new("pw-dump").stderr(Stdio::null()).output() {
        Ok(output) if output.status.success() => output,
        _ => return Vec::new(),
    };
    let value: Value = match serde_json::from_slice(&output.stdout) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };
    let items = match value.as_array() {
        Some(items) => items,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    for item in items {
        if item.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let info = match item.get("info") {
            Some(info) => info,
            None => continue,
        };
        let props = info.get("props");
        let prop = |key: &str| -> &str {
            props
                .and_then(|value| value.get(key))
                .and_then(Value::as_str)
                .unwrap_or("")
        };
        if prop("media.class") != "Stream/Output/Audio" {
            continue;
        }
        let state = info.get("state").and_then(Value::as_str).unwrap_or("");
        if state != "running" && state != "idle" {
            continue;
        }
        if props
            .and_then(|value| value.get("pulse.corked"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let id = item.get("id").and_then(Value::as_u64).unwrap_or(0);
        if id == 0 {
            continue;
        }
        let name = {
            let app = prop("application.name");
            let media = prop("media.name");
            let node = prop("node.name");
            if !app.is_empty() {
                app.to_string()
            } else if !media.is_empty() {
                media.to_string()
            } else if !node.is_empty() {
                node.to_string()
            } else {
                "Application".to_string()
            }
        };
        let mut level = 0.0;
        let mut muted = false;
        let props_params = info
            .get("params")
            .and_then(|value| value.get("Props"))
            .and_then(Value::as_array);
        if let Some(entries) = props_params {
            for entry in entries {
                if let Some(volumes) = entry.get("channelVolumes").and_then(Value::as_array) {
                    if let Some(first) = volumes.first().and_then(Value::as_f64) {
                        level = first;
                    }
                } else if let Some(volume) = entry.get("volume").and_then(Value::as_f64) {
                    level = volume;
                }
                if let Some(mute) = entry.get("mute").and_then(Value::as_bool) {
                    muted = mute;
                }
                if entry.get("channelVolumes").is_some() || entry.get("volume").is_some() {
                    break;
                }
            }
        }
        if level < 0.0 {
            level = 0.0;
        }
        if level > 1.0 {
            level = 1.0;
        }
        out.push(json!({
            "id": id,
            "name": name,
            "level": level,
            "muted": muted,
        }));
    }
    out.sort_by(|a, b| {
        let an = a.get("name").and_then(Value::as_str).unwrap_or("");
        let bn = b.get("name").and_then(Value::as_str).unwrap_or("");
        an.to_lowercase().cmp(&bn.to_lowercase())
    });
    out
}

fn refresh(ctx: &Ctx, runtime: &mut AudioRuntime, force: bool) {
    let now = Instant::now();
    let state = &mut runtime.state;
    let mut changed = false;
    if force || now.duration_since(state.last_volumes) >= Duration::from_millis(700) {
        state.last_volumes = now;
        if let Some((vol, muted)) = read_volume("@DEFAULT_AUDIO_SINK@") {
            if state.vol != vol || state.muted != muted {
                state.vol = vol;
                state.muted = muted;
                changed = true;
            }
        }
        if let Some((vol, muted)) = read_volume("@DEFAULT_AUDIO_SOURCE@") {
            if state.mic_vol != vol || state.mic_muted != muted {
                state.mic_vol = vol;
                state.mic_muted = muted;
                changed = true;
            }
        }
    }
    if force || now.duration_since(state.last_streams) >= Duration::from_millis(1300) {
        state.last_streams = now;
        let streams = read_streams();
        if streams != state.streams {
            state.streams = streams;
            changed = true;
        }
    }
    let message = json!({
        "type": "audio",
        "vol": state.vol,
        "muted": state.muted,
        "mic_vol": state.mic_vol,
        "mic_muted": state.mic_muted,
        "streams": state.streams,
    });
    let key = message.to_string();
    if changed || force || key != state.published {
        state.published = key;
        ctx.publish(message);
    }
}

fn run_wpctl(args: &[&str]) {
    let _ = Command::new("wpctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(
        op,
        "audio.setVol"
            | "audio.toggleMute"
            | "audio.setMicVol"
            | "audio.toggleMicMute"
            | "audio.setStreamVol"
            | "audio.toggleStreamMute"
            | "audio.setDefaultSink"
            | "audio.setDefaultSource"
            | "audio.refresh"
    ) {
        return false;
    }
    let mut runtime = lock_state();
    match op {
        "audio.setVol" => {
            let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
            let pct = value.round().clamp(0.0, 100.0) as i32;
            runtime.state.vol = pct;
            run_wpctl(&[
                "set-volume",
                "@DEFAULT_AUDIO_SINK@",
                &format!("{}%", pct),
            ]);
        }
        "audio.toggleMute" => {
            let next = !runtime.state.muted;
            runtime.state.muted = next;
            run_wpctl(&[
                "set-mute",
                "@DEFAULT_AUDIO_SINK@",
                if next { "1" } else { "0" },
            ]);
        }
        "audio.setMicVol" => {
            let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
            let pct = value.round().clamp(0.0, 100.0) as i32;
            runtime.state.mic_vol = pct;
            run_wpctl(&[
                "set-volume",
                "@DEFAULT_AUDIO_SOURCE@",
                &format!("{}%", pct),
            ]);
        }
        "audio.toggleMicMute" => {
            let next = !runtime.state.mic_muted;
            runtime.state.mic_muted = next;
            run_wpctl(&[
                "set-mute",
                "@DEFAULT_AUDIO_SOURCE@",
                if next { "1" } else { "0" },
            ]);
        }
        "audio.setStreamVol" => {
            let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
            let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
            let pct = value.round().clamp(0.0, 100.0) as i32;
            if id > 0 {
                run_wpctl(&["set-volume", &id.to_string(), &format!("{}%", pct)]);
            }
        }
        "audio.toggleStreamMute" => {
            let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
            if id > 0 {
                let mut next = true;
                for stream in &runtime.state.streams {
                    if stream.get("id").and_then(Value::as_i64) == Some(id) {
                        next = !stream
                            .get("muted")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        break;
                    }
                }
                run_wpctl(&[
                    "set-mute",
                    &id.to_string(),
                    if next { "1" } else { "0" },
                ]);
            }
        }
        "audio.setDefaultSink" | "audio.setDefaultSource" => {
            let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
            if id > 0 {
                run_wpctl(&["set-default", &id.to_string()]);
            }
        }
        _ => {}
    }
    refresh(ctx, &mut runtime, true);
    true
}

pub fn run(ctx: Ctx) {
    let _ = settings::load();
    let (signal_rx, _watcher_alive) = crate::audio_watch::spawn_volume_watch();
    loop {
        let mut signaled = false;
        match signal_rx.recv_timeout(Duration::from_millis(250)) {
            Ok(()) => {
                while signal_rx.try_recv().is_ok() {}
                signaled = true;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                thread::sleep(Duration::from_millis(80));
            }
        }
        if signaled {
            thread::sleep(Duration::from_millis(25));
            while signal_rx.try_recv().is_ok() {}
        }
        {
            let mut runtime = lock_state();
            if signaled {
                runtime.state.last_volumes = Instant::now() - Duration::from_millis(700);
            }
            refresh(&ctx, &mut runtime, false);
        }
    }
}
