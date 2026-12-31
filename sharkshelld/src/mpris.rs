use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::Ctx;

struct MediaRuntime {
    players: Vec<Value>,
    selected_key: String,
    index: usize,
    prev_playing: HashMap<String, bool>,
    published: Option<Value>,
}

static MEDIA: OnceLock<Mutex<MediaRuntime>> = OnceLock::new();

fn runtime() -> &'static Mutex<MediaRuntime> {
    MEDIA.get_or_init(|| {
        Mutex::new(MediaRuntime {
            players: Vec::new(),
            selected_key: String::new(),
            index: 0,
            prev_playing: HashMap::new(),
            published: None,
        })
    })
}

fn lock_state() -> MutexGuard<'static, MediaRuntime> {
    runtime().lock().unwrap_or_else(|error| error.into_inner())
}

fn busctl_json(args: &[&str]) -> Option<Value> {
    let output = Command::new("busctl")
        .arg("--user")
        .arg("--json=short")
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn list_players() -> Vec<String> {
    let response = match busctl_json(&[
        "call",
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
    ]) {
        Some(value) => value,
        None => return Vec::new(),
    };
    let names = response
        .get("data")
        .and_then(Value::as_array)
        .and_then(|outer| outer.first())
        .and_then(Value::as_array);
    match names {
        Some(items) => {
            let mut out: Vec<String> = items
                .iter()
                .filter_map(Value::as_str)
                .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
                .map(String::from)
                .collect();
            out.sort();
            out.dedup();
            out
        }
        None => Vec::new(),
    }
}

fn get_property(name: &str, interface: &str, property: &str) -> Option<Value> {
    let response = busctl_json(&[
        "get-property",
        name,
        "/org/mpris/MediaPlayer2",
        interface,
        property,
    ])?;
    response.get("data").cloned()
}

fn variant_string(value: Option<&Value>) -> String {
    let entry = match value {
        Some(entry) => entry,
        None => return String::new(),
    };
    match entry.get("data") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<&str>>()
            .join(", "),
        Some(other) => other.as_str().unwrap_or("").to_string(),
        None => String::new(),
    }
}

fn variant_i64(value: Option<&Value>) -> Option<i64> {
    let entry = value?;
    let data = entry.get("data").unwrap_or(entry);
    data.as_i64()
        .or_else(|| data.as_u64().and_then(|v| i64::try_from(v).ok()))
        .or_else(|| data.as_f64().map(|v| v as i64))
        .or_else(|| data.as_str().and_then(|s| s.parse().ok()))
}

fn collect_player(name: &str) -> Value {
    let metadata = get_property(name, "org.mpris.MediaPlayer2.Player", "Metadata");
    let meta_obj = metadata.as_ref();
    let title = variant_string(meta_obj.and_then(|m| m.get("xesam:title")));
    let artist = variant_string(meta_obj.and_then(|m| m.get("xesam:artist")));
    let album = variant_string(meta_obj.and_then(|m| m.get("xesam:album")));
    let art = variant_string(meta_obj.and_then(|m| m.get("mpris:artUrl")));
    let track_id = variant_string(meta_obj.and_then(|m| m.get("mpris:trackid")));
    let length_us = variant_i64(meta_obj.and_then(|m| m.get("mpris:length")));
    let length_supported = length_us.is_some();
    let length = length_us.unwrap_or(0) as f64 / 1_000_000.0;
    let position_value = get_property(name, "org.mpris.MediaPlayer2.Player", "Position");
    let position_supported = position_value.is_some();
    let position = variant_i64(position_value.as_ref()).unwrap_or(0) as f64 / 1_000_000.0;
    let status = get_property(name, "org.mpris.MediaPlayer2.Player", "PlaybackStatus");
    let playing = matches!(status.as_ref().and_then(Value::as_str), Some("Playing"));
    let identity = get_property(name, "org.mpris.MediaPlayer2", "Identity")
        .and_then(|value| value.as_str().map(String::from))
        .unwrap_or_default();
    let identity = if identity.is_empty() {
        name.strip_prefix("org.mpris.MediaPlayer2.")
            .unwrap_or(name)
            .to_string()
    } else {
        identity
    };
    json!({
        "key": name,
        "identity": identity,
        "trackTitle": title,
        "trackArtist": artist,
        "trackAlbum": album,
        "trackArtUrl": art,
        "isPlaying": playing,
        "position": position,
        "length": length,
        "positionSupported": position_supported,
        "lengthSupported": length_supported,
        "trackId": track_id,
    })
}

fn collect_players() -> Vec<Value> {
    list_players()
        .into_iter()
        .map(|name| collect_player(&name))
        .collect()
}

fn player_key(player: &Value) -> String {
    player
        .get("key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn apply_selection(state: &mut MediaRuntime) {
    let valid_keys: Vec<String> = state.players.iter().map(player_key).collect();
    if state.players.is_empty() {
        state.index = 0;
        state.selected_key.clear();
        return;
    }
    if !state.selected_key.is_empty() {
        if let Some(position) = valid_keys.iter().position(|key| *key == state.selected_key) {
            state.index = position;
            return;
        }
    }
    if state.index >= state.players.len() {
        state.index = state.players.len() - 1;
    }
    state.selected_key = valid_keys
        .get(state.index)
        .cloned()
        .unwrap_or_default();
}

fn update_players(state: &mut MediaRuntime) {
    let players = collect_players();
    let mut next_prev = HashMap::new();
    let mut latest: Option<usize> = None;
    let mut any_playing: Option<usize> = None;
    for (index, player) in players.iter().enumerate() {
        let key = player_key(player);
        let playing = player
            .get("isPlaying")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        next_prev.insert(key.clone(), playing);
        if playing && state.prev_playing.get(&key).copied() != Some(true) {
            latest = Some(index);
        }
        if playing {
            any_playing = Some(index);
        }
    }
    state.prev_playing = next_prev;
    state.players = players;
    if let Some(index) = latest {
        state.index = index;
        state.selected_key = state.players.get(index).map(player_key).unwrap_or_default();
    } else if state.selected_key.is_empty() && !state.players.is_empty() {
        let index = any_playing.unwrap_or(state.index.min(state.players.len() - 1));
        state.index = index;
        state.selected_key = state.players.get(index).map(player_key).unwrap_or_default();
    }
    apply_selection(state);
}

fn current_player(state: &MediaRuntime) -> Option<&Value> {
    if state.players.is_empty() {
        return None;
    }
    let index = state.index.min(state.players.len() - 1);
    state.players.get(index)
}

fn publish(ctx: &Ctx, state: &mut MediaRuntime) {
    let current = current_player(state).cloned().unwrap_or(Value::Null);
    let message = json!({
        "type": "media",
        "players": state.players,
        "index": state.index,
        "selected_key": state.selected_key,
        "current": current,
    });
    if state.published.as_ref() != Some(&message) {
        state.published = Some(message.clone());
        ctx.publish(message);
    }
}

fn call_player_method(player: &str, method: &str, signature: Option<&str>, args: &[&str]) {
    let mut command = Command::new("busctl");
    command.arg("--user").arg("call").arg(player)
        .arg("/org/mpris/MediaPlayer2")
        .arg("org.mpris.MediaPlayer2.Player")
        .arg(method);
    if let Some(sig) = signature {
        command.arg(sig);
    }
    for arg in args {
        command.arg(arg);
    }
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn handle(ctx: &Ctx, message: &Value) -> bool {
    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
    if !matches!(
        op,
        "media.playPause"
            | "media.toggle"
            | "media.next"
            | "media.previous"
            | "media.select"
            | "media.seek"
            | "media.refresh"
    ) {
        return false;
    }
    let mut state = lock_state();
    match op {
        "media.refresh" => {
            update_players(&mut state);
        }
        "media.playPause" | "media.toggle" => {
            if state.players.is_empty() {
                update_players(&mut state);
            }
            if let Some(player) = current_player(&state).cloned() {
                let name = player_key(&player);
                if !name.is_empty() {
                    call_player_method(&name, "PlayPause", None, &[]);
                }
                update_players(&mut state);
            }
        }
        "media.next" => {
            if let Some(player) = current_player(&state).cloned() {
                let name = player_key(&player);
                if !name.is_empty() {
                    call_player_method(&name, "Next", None, &[]);
                }
            }
            update_players(&mut state);
        }
        "media.previous" => {
            if let Some(player) = current_player(&state).cloned() {
                let name = player_key(&player);
                if !name.is_empty() {
                    call_player_method(&name, "Previous", None, &[]);
                }
            }
            update_players(&mut state);
        }
        "media.select" => {
            let index = message.get("index").and_then(Value::as_i64).unwrap_or(-1);
            if index >= 0 && (index as usize) < state.players.len() {
                state.index = index as usize;
                state.selected_key = player_key(&state.players[state.index]);
            }
        }
        "media.seek" => {
            let position = message
                .get("position")
                .and_then(Value::as_f64)
                .unwrap_or(-1.0);
            if position >= 0.0 {
                if let Some(player) = current_player(&state).cloned() {
                    let name = player_key(&player);
                    let track_id = player
                        .get("trackId")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !name.is_empty() && !track_id.is_empty() {
                        let micros = (position * 1_000_000.0).round() as i64;
                        let micros_text = micros.to_string();
                        call_player_method(
                            &name,
                            "SetPosition",
                            Some("ox"),
                            &[track_id, &micros_text],
                        );
                    }
                }
            }
            update_players(&mut state);
        }
        _ => {}
    }
    publish(ctx, &mut state);
    true
}

fn poll_interval(state: &MediaRuntime) -> Duration {
    let playing = state
        .players
        .iter()
        .any(|player| player.get("isPlaying").and_then(Value::as_bool).unwrap_or(false));
    if playing {
        Duration::from_millis(500)
    } else if state.players.is_empty() {
        Duration::from_millis(2000)
    } else {
        Duration::from_millis(1500)
    }
}

pub fn run(ctx: Ctx) {
    loop {
        let delay = {
            let mut state = lock_state();
            update_players(&mut state);
            publish(&ctx, &mut state);
            poll_interval(&state)
        };
        thread::sleep(delay);
    }
}
