use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::{audio_watch, settings, Ctx};

const PENDING_TIMEOUT: Duration = Duration::from_secs(2);
const IDLE_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
struct Pending<T> {
    target: T,
    until: Instant,
}

#[derive(Clone, Copy, Debug, Default)]
struct StreamPending {
    level: Option<Pending<f64>>,
    muted: Option<Pending<bool>>,
}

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
    pending_vol: Option<Pending<i32>>,
    pending_muted: Option<Pending<bool>>,
    pending_mic_vol: Option<Pending<i32>>,
    pending_mic_muted: Option<Pending<bool>>,
    pending_streams: HashMap<i64, StreamPending>,
    published: Option<Value>,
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
                pending_vol: None,
                pending_muted: None,
                pending_mic_vol: None,
                pending_mic_muted: None,
                pending_streams: HashMap::new(),
                published: None,
            },
        })
    })
}

fn lock_state() -> MutexGuard<'static, AudioRuntime> {
    runtime().lock().unwrap_or_else(|error| error.into_inner())
}

fn publish_snapshot(ctx: &Ctx, runtime: &mut AudioRuntime) {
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
    if runtime.state.published.as_ref() != Some(&message) {
        runtime.state.published = Some(message.clone());
        ctx.publish(message);
    }
}

fn resolve_pending<T: PartialEq + Copy>(
    pending: &mut Option<Pending<T>>,
    actual: T,
    now: Instant,
) -> T {
    if let Some(value) = pending.as_ref() {
        if value.target == actual || now >= value.until {
            *pending = None;
            actual
        } else {
            value.target
        }
    } else {
        actual
    }
}

fn sync_shared(runtime: &mut AudioRuntime, now: Instant, clear_pending: bool) {
    let shared = audio_watch::snapshot();
    let state = &mut runtime.state;
    if clear_pending {
        state.pending_vol = None;
        state.pending_muted = None;
        state.pending_mic_vol = None;
        state.pending_mic_muted = None;
        state.pending_streams.clear();
        state.vol = shared.vol;
        state.muted = shared.muted;
        state.mic_vol = shared.mic_vol;
        state.mic_muted = shared.mic_muted;
    } else {
        state.vol = resolve_pending(&mut state.pending_vol, shared.vol, now);
        state.muted = resolve_pending(&mut state.pending_muted, shared.muted, now);
        state.mic_vol = resolve_pending(&mut state.pending_mic_vol, shared.mic_vol, now);
        state.mic_muted = resolve_pending(&mut state.pending_mic_muted, shared.mic_muted, now);
    }
    let mut streams = Vec::with_capacity(shared.streams.len());
    for info in &shared.streams {
        let mut level = info.level;
        let mut muted = info.muted;
        if !clear_pending {
            if let Some(pending) = state.pending_streams.get_mut(&info.id) {
                if let Some(value) = pending.level.as_ref() {
                    if (value.target - level).abs() <= 0.0005 || now >= value.until {
                        pending.level = None;
                    } else {
                        level = value.target;
                    }
                }
                if let Some(value) = pending.muted.as_ref() {
                    if value.target == muted || now >= value.until {
                        pending.muted = None;
                    } else {
                        muted = value.target;
                    }
                }
            }
        }
        streams.push(json!({
            "id": info.id,
            "name": info.name,
            "level": level,
            "muted": muted,
        }));
    }
    if !clear_pending {
        state.pending_streams.retain(|_, pending| {
            if let Some(value) = pending.level.as_ref() {
                if now >= value.until {
                    pending.level = None;
                }
            }
            if let Some(value) = pending.muted.as_ref() {
                if now >= value.until {
                    pending.muted = None;
                }
            }
            pending.level.is_some() || pending.muted.is_some()
        });
    }
    state.streams = streams;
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

fn apply_commands(runtime: &mut AudioRuntime, commands: &[Value]) -> bool {
    let now = Instant::now();
    let mut last: HashMap<String, usize> = HashMap::new();
    for (index, message) in commands.iter().enumerate() {
        if let Some(key) = coalesce_key(message) {
            last.insert(key, index);
        }
    }
    let mut refresh = false;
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
                state.vol = pct;
                state.pending_vol = Some(Pending {
                    target: pct,
                    until: now + PENDING_TIMEOUT,
                });
                audio_watch::set_sink_volume(pct);
            }
            "audio.toggleMute" => {
                let next = !state.muted;
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                state.muted_seq = state.muted_seq.max(seq);
                state.muted = next;
                state.pending_muted = Some(Pending {
                    target: next,
                    until: now + PENDING_TIMEOUT,
                });
                audio_watch::set_sink_mute(next);
            }
            "audio.setMicVol" => {
                let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
                let pct = value.round().clamp(0.0, 100.0) as i32;
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                state.mic_vol_seq = state.mic_vol_seq.max(seq);
                state.mic_vol = pct;
                state.pending_mic_vol = Some(Pending {
                    target: pct,
                    until: now + PENDING_TIMEOUT,
                });
                audio_watch::set_source_volume(pct);
            }
            "audio.toggleMicMute" => {
                let next = !state.mic_muted;
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                state.mic_muted_seq = state.mic_muted_seq.max(seq);
                state.mic_muted = next;
                state.pending_mic_muted = Some(Pending {
                    target: next,
                    until: now + PENDING_TIMEOUT,
                });
                audio_watch::set_source_mute(next);
            }
            "audio.setStreamVol" => {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                let value = message.get("value").and_then(Value::as_f64).unwrap_or(0.0);
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                let pct = value.round().clamp(0.0, 100.0) as i32;
                if id > 0 {
                    let level = pct as f64 / 100.0;
                    if seq > 0 {
                        let entry = state.stream_seqs.entry(id.to_string()).or_insert(0);
                        *entry = (*entry).max(seq);
                    }
                    for stream in &mut state.streams {
                        if stream.get("id").and_then(Value::as_i64) == Some(id) {
                            if let Some(object) = stream.as_object_mut() {
                                object.insert("level".to_string(), json!(level));
                            }
                            break;
                        }
                    }
                    let pending = state.pending_streams.entry(id).or_default();
                    pending.level = Some(Pending {
                        target: level,
                        until: now + PENDING_TIMEOUT,
                    });
                    audio_watch::set_stream_volume(id, pct);
                }
            }
            "audio.toggleStreamMute" => {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                if id > 0 {
                    let mut next = true;
                    for stream in &mut state.streams {
                        if stream.get("id").and_then(Value::as_i64) == Some(id) {
                            next = !stream
                                .get("muted")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            if let Some(object) = stream.as_object_mut() {
                                object.insert("muted".to_string(), json!(next));
                            }
                            break;
                        }
                    }
                    let pending = state.pending_streams.entry(id).or_default();
                    pending.muted = Some(Pending {
                        target: next,
                        until: now + PENDING_TIMEOUT,
                    });
                    audio_watch::set_stream_mute(id, next);
                }
            }
            "audio.setDefaultSink" => {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                if id > 0 {
                    audio_watch::set_default_sink(id);
                }
            }
            "audio.setDefaultSource" => {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                if id > 0 {
                    audio_watch::set_default_source(id);
                }
            }
            "audio.refresh" => {
                refresh = true;
            }
            _ => {}
        }
    }
    refresh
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

fn next_wait(runtime: &AudioRuntime) -> Duration {
    let now = Instant::now();
    let mut earliest: Option<Instant> = None;
    let mut consider = |until: Instant| {
        if earliest.map_or(true, |current| until < current) {
            earliest = Some(until);
        }
    };
    let state = &runtime.state;
    if let Some(pending) = state.pending_vol {
        consider(pending.until);
    }
    if let Some(pending) = state.pending_muted {
        consider(pending.until);
    }
    if let Some(pending) = state.pending_mic_vol {
        consider(pending.until);
    }
    if let Some(pending) = state.pending_mic_muted {
        consider(pending.until);
    }
    for pending in state.pending_streams.values() {
        if let Some(value) = pending.level {
            consider(value.until);
        }
        if let Some(value) = pending.muted {
            consider(value.until);
        }
    }
    match earliest {
        Some(until) => {
            until
                .saturating_duration_since(now)
                .max(Duration::from_millis(1))
        }
        None => IDLE_WAIT,
    }
}

pub fn run(ctx: Ctx, commands: mpsc::Receiver<Value>) {
    let _ = settings::load();
    {
        let mut runtime = lock_state();
        sync_shared(&mut runtime, Instant::now(), false);
        publish_snapshot(&ctx, &mut runtime);
    }
    loop {
        let wait = {
            let runtime = lock_state();
            next_wait(&runtime)
        };
        let mut batch = Vec::new();
        match commands.recv_timeout(wait) {
            Ok(message) => {
                batch.push(message);
                while let Ok(message) = commands.try_recv() {
                    batch.push(message);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let now = Instant::now();
        let mut runtime = lock_state();
        let refresh = if batch.is_empty() {
            false
        } else {
            apply_commands(&mut runtime, &batch)
        };
        sync_shared(&mut runtime, now, refresh);
        publish_snapshot(&ctx, &mut runtime);
    }
}
