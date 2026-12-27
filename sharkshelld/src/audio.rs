use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::mpsc;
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
    vol_seq: i64,
    muted_seq: i64,
    mic_vol_seq: i64,
    mic_muted_seq: i64,
    stream_seqs: HashMap<String, i64>,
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
                vol_seq: 0,
                muted_seq: 0,
                mic_vol_seq: 0,
                mic_muted_seq: 0,
                stream_seqs: HashMap::new(),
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
        let level = if level > 0.0 {
            level.cbrt().min(1.0)
        } else {
            0.0
        };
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

fn publish_snapshot(ctx: &Ctx, runtime: &mut AudioRuntime, force: bool) {
    let message = {
        let state = &runtime.state;
        json!({
            "type": "audio",
            "vol": state.vol,
            "muted": state.muted,
            "mic_vol": state.mic_vol,
            "mic_muted": state.mic_muted,
            "streams": state.streams,
            "vol_seq": state.vol_seq,
            "muted_seq": state.muted_seq,
            "mic_vol_seq": state.mic_vol_seq,
            "mic_muted_seq": state.mic_muted_seq,
            "stream_seqs": state.stream_seqs,
        })
    };
    let key = message.to_string();
    if force || key != runtime.state.published {
        runtime.state.published = key;
        ctx.publish(message);
    }
}

fn refresh(ctx: &Ctx, runtime: &mut AudioRuntime, force: bool) {
    let now = Instant::now();
    {
        let state = &mut runtime.state;
        if force || now.duration_since(state.last_volumes) >= Duration::from_millis(700) {
            state.last_volumes = now;
            if let Some((vol, muted)) = read_volume("@DEFAULT_AUDIO_SINK@") {
                state.vol = vol;
                state.muted = muted;
            }
            if let Some((vol, muted)) = read_volume("@DEFAULT_AUDIO_SOURCE@") {
                state.mic_vol = vol;
                state.mic_muted = muted;
            }
        }
        if force || now.duration_since(state.last_streams) >= Duration::from_millis(1300) {
            state.last_streams = now;
            state.streams = read_streams();
        }
    }
    publish_snapshot(ctx, runtime, force);
}

fn run_wpctl(args: &[&str]) -> bool {
    Command::new("wpctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn coalesce_key(message: &Value) -> Option<String> {
    match message.get("op").and_then(Value::as_str).unwrap_or("") {
        "audio.setVol" => Some("vol".into()),
        "audio.setMicVol" => Some("mic".into()),
        "audio.setStreamVol" => {
            let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
            Some(format!("stream:{id}"))
        }
        _ => None,
    }
}

fn apply_commands(ctx: &Ctx, runtime: &mut AudioRuntime, commands: Vec<Value>) -> bool {
    let mut last: HashMap<String, usize> = HashMap::new();
    for (index, message) in commands.iter().enumerate() {
        if let Some(key) = coalesce_key(message) {
            last.insert(key, index);
        }
    }
    let mut changed = false;
    let mut touched_volumes = false;
    let mut touched_streams = false;
    let mut need_refresh = false;
    let mut self_changed = false;
    for (index, message) in commands.iter().enumerate() {
        if let Some(key) = coalesce_key(message) {
            if last.get(&key) != Some(&index) {
                continue;
            }
        }
        let op = message.get("op").and_then(Value::as_str).unwrap_or("");
        let state = &mut runtime.state;
        match op {
            "audio.setVol" => {
                let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
                let pct = value.round().clamp(0.0, 100.0) as i32;
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                state.vol_seq = state.vol_seq.max(seq);
                touched_volumes = true;
                if state.vol != pct {
                    if run_wpctl(&[
                        "set-volume",
                        "@DEFAULT_AUDIO_SINK@",
                        &format!("{}%", pct),
                    ]) {
                        state.vol = pct;
                        changed = true;
                        self_changed = true;
                    } else {
                        need_refresh = true;
                    }
                }
            }
            "audio.toggleMute" => {
                let next = !state.muted;
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                state.muted_seq = state.muted_seq.max(seq);
                touched_volumes = true;
                if run_wpctl(&[
                    "set-mute",
                    "@DEFAULT_AUDIO_SINK@",
                    if next { "1" } else { "0" },
                ]) {
                    state.muted = next;
                    changed = true;
                    self_changed = true;
                } else {
                    need_refresh = true;
                }
            }
            "audio.setMicVol" => {
                let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
                let pct = value.round().clamp(0.0, 100.0) as i32;
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                state.mic_vol_seq = state.mic_vol_seq.max(seq);
                touched_volumes = true;
                if state.mic_vol != pct {
                    if run_wpctl(&[
                        "set-volume",
                        "@DEFAULT_AUDIO_SOURCE@",
                        &format!("{}%", pct),
                    ]) {
                        state.mic_vol = pct;
                        changed = true;
                        self_changed = true;
                    } else {
                        need_refresh = true;
                    }
                }
            }
            "audio.toggleMicMute" => {
                let next = !state.mic_muted;
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                state.mic_muted_seq = state.mic_muted_seq.max(seq);
                touched_volumes = true;
                if run_wpctl(&[
                    "set-mute",
                    "@DEFAULT_AUDIO_SOURCE@",
                    if next { "1" } else { "0" },
                ]) {
                    state.mic_muted = next;
                    changed = true;
                    self_changed = true;
                } else {
                    need_refresh = true;
                }
            }
            "audio.setStreamVol" => {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                let pct = value.round().clamp(0.0, 100.0) as i32;
                if id > 0 {
                    let key = id.to_string();
                    let level = pct as f64 / 100.0;
                    if seq > 0 {
                        let entry = state.stream_seqs.entry(key).or_insert(0);
                        *entry = (*entry).max(seq);
                    }
                    let mut found = false;
                    let mut changed_stream = false;
                    for stream in &mut state.streams {
                        if stream.get("id").and_then(Value::as_i64) == Some(id) {
                            found = true;
                            if let Some(obj) = stream.as_object_mut() {
                                let old = obj
                                    .get("level")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(-1.0);
                                if (old - level).abs() > 0.0005 {
                                    changed_stream = true;
                                }
                            }
                            break;
                        }
                    }
                    touched_streams = true;
                    if !found {
                        let _ = run_wpctl(&["set-volume", &id.to_string(), &format!("{}%", pct)]);
                        need_refresh = true;
                    } else if changed_stream {
                        if run_wpctl(&["set-volume", &id.to_string(), &format!("{}%", pct)]) {
                            for stream in &mut state.streams {
                                if stream.get("id").and_then(Value::as_i64) == Some(id) {
                                    if let Some(obj) = stream.as_object_mut() {
                                        obj.insert("level".to_string(), json!(level));
                                    }
                                    break;
                                }
                            }
                            changed = true;
                            self_changed = true;
                        } else {
                            need_refresh = true;
                        }
                    }
                }
            }
            "audio.toggleStreamMute" => {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                if id > 0 {
                    let mut found = false;
                    let mut next = true;
                    for stream in &state.streams {
                        if stream.get("id").and_then(Value::as_i64) == Some(id) {
                            found = true;
                            next = !stream
                                .get("muted")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            break;
                        }
                    }
                    if !found {
                        need_refresh = true;
                    }
                    if run_wpctl(&[
                        "set-mute",
                        &id.to_string(),
                        if next { "1" } else { "0" },
                    ]) {
                        if found {
                            for stream in &mut state.streams {
                                if stream.get("id").and_then(Value::as_i64) == Some(id) {
                                    if let Some(obj) = stream.as_object_mut() {
                                        obj.insert("muted".to_string(), json!(next));
                                    }
                                    break;
                                }
                            }
                            touched_streams = true;
                            changed = true;
                            self_changed = true;
                        }
                    } else {
                        need_refresh = true;
                    }
                }
            }
            "audio.setDefaultSink" | "audio.setDefaultSource" => {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                if id > 0 {
                    let _ = run_wpctl(&["set-default", &id.to_string()]);
                    need_refresh = true;
                }
            }
            "audio.refresh" => {
                need_refresh = true;
            }
            _ => {}
        }
    }
    if need_refresh {
        refresh(ctx, runtime, true);
        return false;
    }
    let now = Instant::now();
    if touched_volumes {
        runtime.state.last_volumes = now;
    }
    if touched_streams {
        runtime.state.last_streams = now;
    }
    if changed || touched_volumes || touched_streams {
        publish_snapshot(ctx, runtime, true);
    }
    self_changed
}

pub fn route(tx: &mpsc::Sender<Value>, message: &Value) -> bool {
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
    let _ = tx.send(message.clone());
    true
}

pub fn run(ctx: Ctx, commands: mpsc::Receiver<Value>) {
    let _ = settings::load();
    let (signal_rx, _watcher_alive) = crate::audio_watch::spawn_volume_watch();
    {
        let mut runtime = lock_state();
        refresh(&ctx, &mut runtime, false);
    }
    let mut suppress_until = Instant::now() - Duration::from_millis(1);
    loop {
        let mut batch = Vec::new();
        match commands.recv_timeout(Duration::from_millis(30)) {
            Ok(message) => {
                batch.push(message);
                while let Ok(message) = commands.try_recv() {
                    batch.push(message);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let mut signaled = false;
        while signal_rx.try_recv().is_ok() {
            signaled = true;
        }
        if !batch.is_empty() {
            let mut runtime = lock_state();
            let self_changed = apply_commands(&ctx, &mut runtime, batch);
            if self_changed {
                suppress_until = Instant::now() + Duration::from_millis(160);
                while signal_rx.try_recv().is_ok() {}
                continue;
            }
        }
        let allowed_signal = signaled && Instant::now() >= suppress_until;
        if allowed_signal {
            thread::sleep(Duration::from_millis(25));
        }
        while signal_rx.try_recv().is_ok() {}
        let mut runtime = lock_state();
        if allowed_signal {
            runtime.state.last_volumes = Instant::now() - Duration::from_millis(700);
        }
        refresh(&ctx, &mut runtime, false);
    }
}
