use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};
use zbus::{ObjectPath, Variant as ZValue};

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

fn zvalue_to_json(value: &ZValue<'_>) -> Value {
    match value {
        ZValue::U8(item) => json!(item),
        ZValue::Bool(item) => json!(item),
        ZValue::I16(item) => json!(item),
        ZValue::U16(item) => json!(item),
        ZValue::I32(item) => json!(item),
        ZValue::U32(item) => json!(item),
        ZValue::I64(item) => json!(item),
        ZValue::U64(item) => json!(item),
        ZValue::F64(item) => json!(item),
        ZValue::Str(item) => json!(item.to_string()),
        ZValue::Signature(item) => json!(item.to_string()),
        ZValue::ObjectPath(item) => json!(item.as_str()),
        ZValue::Variant(item) => zvalue_to_json(item),
        ZValue::Array(items) => Value::Array(items.iter().map(zvalue_to_json).collect()),
        ZValue::Dict(items) => {
            let mut map = serde_json::Map::new();
            for (key, item) in items.iter() {
                let key = match key {
                    ZValue::Str(text) => text.to_string(),
                    other => other.to_string(),
                };
                map.insert(key, zvalue_to_json(item));
            }
            Value::Object(map)
        }
        ZValue::Structure(structure) => {
            Value::Array(structure.fields().iter().map(zvalue_to_json).collect())
        }
        _ => Value::Null,
    }
}

fn list_players() -> Vec<String> {
    let Some(connection) = crate::bus::session() else {
        return Vec::new();
    };
    let names = zbus::block_on(async {
        let proxy = zbus::fdo::DBusProxy::new(&connection).await.ok()?;
        proxy.list_names().await.ok()
    });
    let Some(names) = names else {
        return Vec::new();
    };
    let mut out: Vec<String> = names
        .iter()
        .map(|name| name.as_str().to_string())
        .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn get_property(name: &str, interface: &str, property: &str) -> Option<zbus::OwnedVariant> {
    let connection = crate::bus::session()?;
    let interface = zbus::names::InterfaceName::try_from(interface).ok()?;
    zbus::block_on(async {
        let proxy =
            zbus::fdo::PropertiesProxy::new(&connection, name, "/org/mpris/MediaPlayer2")
                .await
                .ok()?;
        proxy.get(interface, property).await.ok()
    })
}

fn variant_string(value: Option<&Value>) -> String {
    let entry = match value {
        Some(entry) => entry,
        None => return String::new(),
    };
    match entry {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<&str>>()
            .join(", "),
        other => other.as_str().unwrap_or("").to_string(),
    }
}

fn variant_i64(value: Option<&Value>) -> Option<i64> {
    let entry = value?;
    entry
        .as_i64()
        .or_else(|| entry.as_u64().and_then(|v| i64::try_from(v).ok()))
        .or_else(|| entry.as_f64().map(|v| v as i64))
        .or_else(|| entry.as_str().and_then(|s| s.parse().ok()))
}

fn collect_player(name: &str) -> Value {
    let metadata = get_property(name, "org.mpris.MediaPlayer2.Player", "Metadata")
        .map(|value| zvalue_to_json(&value));
    let meta_obj = metadata.as_ref();
    let title = variant_string(meta_obj.and_then(|m| m.get("xesam:title")));
    let artist = variant_string(meta_obj.and_then(|m| m.get("xesam:artist")));
    let album = variant_string(meta_obj.and_then(|m| m.get("xesam:album")));
    let art = variant_string(meta_obj.and_then(|m| m.get("mpris:artUrl")));
    let track_id = variant_string(meta_obj.and_then(|m| m.get("mpris:trackid")));
    let length_us = variant_i64(meta_obj.and_then(|m| m.get("mpris:length")));
    let length_supported = length_us.is_some();
    let length = length_us.unwrap_or(0) as f64 / 1_000_000.0;
    let position_value = get_property(name, "org.mpris.MediaPlayer2.Player", "Position")
        .map(|value| zvalue_to_json(&value));
    let position_supported = position_value.is_some();
    let position = variant_i64(position_value.as_ref()).unwrap_or(0) as f64 / 1_000_000.0;
    let status = get_property(name, "org.mpris.MediaPlayer2.Player", "PlaybackStatus")
        .map(|value| zvalue_to_json(&value));
    let playing = matches!(status.as_ref().and_then(Value::as_str), Some("Playing"));
    let identity = get_property(name, "org.mpris.MediaPlayer2", "Identity")
        .map(|value| zvalue_to_json(&value))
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

fn call_player_method(player: &str, method: &str, args: &[&str]) {
    let Some(connection) = crate::bus::session() else {
        return;
    };
    let track = if method == "SetPosition" && !args.is_empty() {
        ObjectPath::try_from(args[0]).ok()
    } else {
        None
    };
    let position: i64 = args.get(1).and_then(|value| value.parse().ok()).unwrap_or(0);
    let _ = zbus::block_on(async {
        let proxy = zbus::Proxy::new(
            &connection,
            player,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await?;
        if method == "SetPosition" {
            if let Some(track) = track {
                proxy
                    .call_method("SetPosition", &(track, position))
                    .await?;
            }
        } else {
            proxy.call_method(method, &()).await?;
        }
        Ok::<(), zbus::Error>(())
    });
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
                    call_player_method(&name, "PlayPause", &[]);
                }
                update_players(&mut state);
            }
        }
        "media.next" => {
            if let Some(player) = current_player(&state).cloned() {
                let name = player_key(&player);
                if !name.is_empty() {
                    call_player_method(&name, "Next", &[]);
                }
            }
            update_players(&mut state);
        }
        "media.previous" => {
            if let Some(player) = current_player(&state).cloned() {
                let name = player_key(&player);
                if !name.is_empty() {
                    call_player_method(&name, "Previous", &[]);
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
                        call_player_method(&name, "SetPosition", &[track_id, &micros_text]);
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
    } else {
        Duration::from_secs(10)
    }
}

fn spawn_signal_thread(rule: &'static str, wake: mpsc::Sender<()>) {
    thread::spawn(move || loop {
        if let Some(connection) = crate::bus::session() {
            let result = zbus::block_on(async {
                let rule = zbus::MatchRule::try_from(rule)?;
                let mut stream =
                    zbus::MessageStream::for_match_rule(rule, &connection, None).await?;
                while stream.next().await.is_some() {
                    if wake.send(()).is_err() {
                        break;
                    }
                }
                Ok::<(), zbus::Error>(())
            });
            if result.is_err() {
                crate::bus::clear_session();
            }
        }
        thread::sleep(Duration::from_secs(5));
    });
}

pub fn run(ctx: Ctx) {
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    spawn_signal_thread(
        "type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'",
        wake_tx.clone(),
    );
    spawn_signal_thread(
        "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/mpris/MediaPlayer2'",
        wake_tx,
    );
    loop {
        let delay = {
            let mut state = lock_state();
            update_players(&mut state);
            publish(&ctx, &mut state);
            poll_interval(&state)
        };
        match wake_rx.recv_timeout(delay) {
            Ok(()) => {
                while wake_rx.try_recv().is_ok() {}
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}
