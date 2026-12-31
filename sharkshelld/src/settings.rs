use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

use serde_json::{json, Map, Value};

use crate::{cache_dir, home};

static SETTINGS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static LOAD_CACHE: OnceLock<Mutex<Option<CachedLoad>>> = OnceLock::new();
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

fn bump_generation() {
    GENERATION.fetch_add(1, Ordering::Release);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    ino: u64,
    ctime: i64,
    ctime_nsec: i64,
}

struct CachedLoad {
    path: PathBuf,
    stamp: Option<FileStamp>,
    value: Option<Arc<Value>>,
}

fn stamp_from_metadata(meta: &fs::Metadata) -> FileStamp {
    FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
        ino: meta.ino(),
        ctime: meta.ctime(),
        ctime_nsec: meta.ctime_nsec(),
    }
}

pub fn file_stamp() -> Option<FileStamp> {
    fs::metadata(settings_path())
        .ok()
        .map(|meta| stamp_from_metadata(&meta))
}

fn load_cache() -> MutexGuard<'static, Option<CachedLoad>> {
    LOAD_CACHE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn invalidate_cache() {
    *load_cache() = None;
}

fn settings_lock() -> MutexGuard<'static, ()> {
    SETTINGS_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub fn settings_dir() -> PathBuf {
    home().join(".config/sharkshell")
}

pub fn settings_path() -> PathBuf {
    settings_dir().join("settings.jsonc")
}

pub fn defaults() -> Value {
    json!({
        "appearance": {
            "wallpaper": "",
            "wallpaperPosition": { "x": 0.5, "y": 0.5 },
            "lockWallpaper": "",
            "lockWallpaperPosition": { "x": 0.5, "y": 0.5 },
            "pauseWallpaper": "off",
            "darkMode": true,
            "iconTheme": "sharkshell-material",
            "blurRadius": 16.0,
            "cornerRadius": 16.0,
            "transparency": false,
            "transparencyAmount": 0.15,
            "staticRgb": false,
        },
        "visualizer": {
            "mode": "bars",
            "bars": 48,
            "width": 140,
            "thickness": 1,
            "fps": 15,
            "waveSmoothing": 0.5,
            "topbar": false,
            "followMusic": false,
        },
        "power": {
            "profile": "balanced",
            "keyboardBrightness": -1.0,
            "lockTimeout": 300,
            "screenOffDelay": 300,
            "lockedScreenOffDelay": 60,
            "suspendTimeout": 900,
        },
        "account": {
            "avatar": "",
        },
        "quickSettings": {
            "tiles": [
                { "id": "wifi", "span": 2, "slot": 0 },
                { "id": "bluetooth", "span": 1, "slot": 2 },
            ],
        },
        "desktop": {
            "iconsHidden": false,
            "iconPositions": {},
        },
        "apps": {
            "defaultTerminal": "",
            "launcherPinned": [],
        },
        "wallpaperPicker": {
            "directories": "",
        },
        "system": {
            "renderer": "auto",
        },
    })
}

fn strip_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escape = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

pub fn strip_jsonc(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escape = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' {
                    out.push('\n');
                }
                i += 1;
            }
            if i + 1 < chars.len() {
                i += 2;
            } else {
                i = chars.len();
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    strip_trailing_commas(&out)
}

pub fn parse_jsonc(text: &str) -> Option<Value> {
    let clean = strip_jsonc(text);
    serde_json::from_str(&clean).ok()
}

fn merge_over(base: &Value, loaded: &Value) -> Value {
    match (base, loaded) {
        (Value::Object(base_map), Value::Object(loaded_map)) => {
            let mut out = Map::new();
            for (key, value) in base_map {
                out.insert(key.clone(), value.clone());
            }
            for (key, value) in loaded_map {
                let merged = match out.get(key) {
                    Some(base_value) => merge_over(base_value, value),
                    None => value.clone(),
                };
                out.insert(key.clone(), merged);
            }
            Value::Object(out)
        }
        _ => loaded.clone(),
    }
}

pub fn with_defaults(raw: Value) -> Value {
    let base = defaults();
    if raw.is_object() {
        merge_over(&base, &raw)
    } else {
        base
    }
}

pub fn try_load() -> Option<Arc<Value>> {
    let path = settings_path();
    let stamp = fs::metadata(&path).ok().map(|meta| stamp_from_metadata(&meta));
    if let Some(cached) = load_cache().as_ref() {
        if cached.path == path && cached.stamp == stamp {
            return cached.value.clone();
        }
    }
    let value = (|| {
        let text = fs::read_to_string(&path).ok()?;
        let raw = parse_jsonc(&text)?;
        if !raw.is_object() {
            return None;
        }
        Some(Arc::new(with_defaults(raw)))
    })();
    *load_cache() = Some(CachedLoad {
        path,
        stamp,
        value: value.clone(),
    });
    bump_generation();
    value
}

pub fn load() -> Arc<Value> {
    try_load().unwrap_or_else(|| Arc::new(defaults()))
}

fn load_for_write() -> Option<Value> {
    let path = settings_path();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(defaults()),
        Err(_) => return None,
    };
    if text.trim().is_empty() {
        return Some(defaults());
    }
    let raw = parse_jsonc(&text)?;
    if !raw.is_object() {
        return None;
    }
    Some(with_defaults(raw))
}

fn scalar(value: &Value) -> bool {
    !matches!(value, Value::Object(_) | Value::Array(_))
}

fn ordered_keys<'a>(map: &'a Map<String, Value>, path: &[&str]) -> Vec<&'a str> {
    let mut keys: Vec<&'a str> = map.keys().map(String::as_str).collect();
    if path == ["quickSettings", "tiles"] {
        keys.sort_by(|left, right| {
            let rank = |key: &str| match key {
                "id" => 0,
                "span" => 1,
                "slot" => 2,
                _ => 3,
            };
            rank(left).cmp(&rank(right)).then_with(|| left.cmp(right))
        });
    } else {
        keys.sort();
    }
    keys
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_value(out: &mut String, value: &Value, depth: usize, path: &[&str]) -> Option<()> {
    match value {
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return Some(());
            }
            let keys = ordered_keys(map, path);
            if depth >= 2 && map.values().all(scalar) {
                out.push_str("{ ");
                for (index, key) in keys.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&serde_json::to_string(key).ok()?);
                    out.push_str(": ");
                    out.push_str(&serde_json::to_string(&map[*key]).ok()?);
                }
                out.push_str(" }");
                return Some(());
            }
            out.push_str("{\n");
            for (index, key) in keys.iter().enumerate() {
                indent(out, depth + 1);
                out.push_str(&serde_json::to_string(key).ok()?);
                out.push_str(": ");
                let mut child_path = path.to_vec();
                child_path.push(key);
                write_value(out, &map[*key], depth + 1, &child_path)?;
                if index + 1 < keys.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(out, depth);
            out.push('}');
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return Some(());
            }
            let mut ordered: Vec<&Value> = items.iter().collect();
            if path == ["quickSettings", "tiles"] {
                ordered.sort_by_key(|item| {
                    item.get("slot")
                        .and_then(Value::as_i64)
                        .unwrap_or(i64::MAX)
                });
            }
            out.push_str("[\n");
            for (index, item) in ordered.iter().enumerate() {
                indent(out, depth + 1);
                write_value(out, item, depth + 1, path)?;
                if index + 1 < ordered.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(out, depth);
            out.push(']');
        }
        _ => out.push_str(&serde_json::to_string(value).ok()?),
    }
    Some(())
}

fn serialize(doc: &Value) -> Option<String> {
    let mut text = String::new();
    write_value(&mut text, doc, 0, &[])?;
    text.push('\n');
    Some(text)
}

fn write_document(doc: &Value) -> bool {
    let Some(text) = serialize(doc) else {
        return false;
    };
    let path = settings_path();
    if let Ok(existing) = fs::read_to_string(&path) {
        if existing == text {
            return false;
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("jsonc.tmp");
    if fs::write(&tmp, text).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    invalidate_cache();
    bump_generation();
    true
}

pub fn value<'a>(doc: &'a Value, section: &str, key: &str) -> Option<&'a Value> {
    doc.get(section)?.get(key)
}

pub fn get_bool(doc: &Value, section: &str, key: &str) -> Option<bool> {
    value(doc, section, key).and_then(Value::as_bool)
}

pub fn get_f64(doc: &Value, section: &str, key: &str) -> Option<f64> {
    value(doc, section, key).and_then(Value::as_f64)
}

pub fn get_i64(doc: &Value, section: &str, key: &str) -> Option<i64> {
    match value(doc, section, key)? {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|v| v.round() as i64)),
        _ => None,
    }
}

pub fn get_str<'a>(doc: &'a Value, section: &str, key: &str) -> Option<&'a str> {
    value(doc, section, key).and_then(Value::as_str)
}

pub fn get_array<'a>(doc: &'a Value, section: &str, key: &str) -> Option<&'a Vec<Value>> {
    value(doc, section, key).and_then(Value::as_array)
}

pub fn set_value(section: &str, key: &str, value: Value) -> bool {
    let _guard = settings_lock();
    let Some(mut doc) = load_for_write() else {
        return false;
    };
    let Some(root) = doc.as_object_mut() else {
        return false;
    };
    let section_value = root
        .entry(section.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !section_value.is_object() {
        *section_value = Value::Object(Map::new());
    }
    let Some(section_map) = section_value.as_object_mut() else {
        return false;
    };
    if section_map.get(key) == Some(&value) {
        return false;
    }
    section_map.insert(key.to_string(), value);
    write_document(&doc)
}

pub fn set_values(section: &str, patch: &Map<String, Value>) -> bool {
    let _guard = settings_lock();
    let Some(mut doc) = load_for_write() else {
        return false;
    };
    let Some(root) = doc.as_object_mut() else {
        return false;
    };
    let section_value = root
        .entry(section.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !section_value.is_object() {
        *section_value = Value::Object(Map::new());
    }
    let Some(section_map) = section_value.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    for (key, value) in patch {
        if section_map.get(key) != Some(value) {
            section_map.insert(key.clone(), value.clone());
            changed = true;
        }
    }
    if !changed {
        return false;
    }
    write_document(&doc)
}

pub fn set_bool(section: &str, key: &str, value: bool) -> bool {
    set_value(section, key, Value::Bool(value))
}

pub fn set_f64(section: &str, key: &str, value: f64) -> bool {
    match serde_json::Number::from_f64(value) {
        Some(number) => set_value(section, key, Value::Number(number)),
        None => false,
    }
}

pub fn set_i64(section: &str, key: &str, value: i64) -> bool {
    set_value(section, key, json!(value))
}

pub fn set_str(section: &str, key: &str, value: &str) -> bool {
    set_value(section, key, Value::String(value.to_string()))
}

fn legacy_sharkshell_cache() -> PathBuf {
    cache_dir().join("sharkshell")
}

fn legacy_quickshell_cache() -> PathBuf {
    home().join(".cache")
}

fn read_legacy(path: &PathBuf) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn parse_bool(text: &str) -> bool {
    matches!(
        text.trim().to_lowercase().as_str(),
        "1" | "true" | "on" | "yes"
    )
}

fn legacy_bool(path: &PathBuf) -> Option<bool> {
    read_legacy(path).map(|text| parse_bool(&text))
}

fn legacy_f64(path: &PathBuf) -> Option<f64> {
    read_legacy(path)?.parse::<f64>().ok()
}

fn legacy_i64(path: &PathBuf) -> Option<i64> {
    read_legacy(path)?.parse::<i64>().ok()
}

fn legacy_json(path: &PathBuf) -> Option<Value> {
    let text = read_legacy(path)?;
    serde_json::from_str::<Value>(&text).ok()
}

fn has_key(raw: &Option<Value>, section: &str, key: &str) -> bool {
    raw.as_ref()
        .and_then(|doc| doc.get(section))
        .and_then(|section| section.get(key))
        .is_some()
}

fn insert_legacy(
    doc: &mut Value,
    raw: &Option<Value>,
    section: &str,
    key: &str,
    value: Value,
) -> bool {
    if has_key(raw, section, key) {
        let existing = raw
            .as_ref()
            .and_then(|root| root.get(section))
            .and_then(|section| section.get(key));
        let base = defaults();
        let default_value = base.get(section).and_then(|section| section.get(key));
        if existing != default_value {
            return false;
        }
    }
    let Some(root) = doc.as_object_mut() else {
        return false;
    };
    let section_value = root
        .entry(section.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !section_value.is_object() {
        *section_value = Value::Object(Map::new());
    }
    let Some(section_map) = section_value.as_object_mut() else {
        return false;
    };
    if section_map.get(key) == Some(&value) {
        return false;
    }
    section_map.insert(key.to_string(), value);
    true
}

fn legacy_files() -> Vec<PathBuf> {
    let sharkshell = legacy_sharkshell_cache();
    let quickshell = legacy_quickshell_cache();
    let mut paths: Vec<PathBuf> = [
        "dynamic-theme-dark",
        "transparency-level",
        "transparent-mode",
        "blur-radius",
        "corner-radius",
        "static-rgb-enabled",
        "visualizer-follow-music",
        "perf-mode",
        "launcher-pinned.json",
        "qs-tiles.json",
        "lock-timeout",
        "screenoff-delay",
        "locked-screenoff-delay",
        "suspend-timeout",
        "visualizer-mode",
        "visualizer-bars",
        "visualizer-width",
        "visualizer-thickness",
        "visualizer-fps",
        "visualizer-wave-smoothing",
        "visualizer-topbar",
    ]
    .iter()
    .map(|name| sharkshell.join(*name))
    .collect();
    paths.extend(
        [
            "quickshell-avatar",
            "quickshell-wallpaper",
            "quickshell-wallpaper-posx",
            "quickshell-wallpaper-posy",
            "quickshell-lock-wallpaper",
            "quickshell-lock-wallpaper-posx",
            "quickshell-lock-wallpaper-posy",
            "quickshell-wallpaper-pause",
            "quickshell-desktop-grid-cells.json",
            "quickshell-desktop-icons-hidden",
        ]
        .iter()
        .map(|name| quickshell.join(*name)),
    );
    paths.push(home().join(".config/sharkshell/default-terminal"));
    paths.push(home().join(".config/quickshell-wallpaper-dirs"));
    paths
}

pub fn migrate_legacy() -> bool {
    let _guard = settings_lock();
    let path = settings_path();
    let existing_text = fs::read_to_string(&path).ok();
    let raw = existing_text
        .as_deref()
        .and_then(parse_jsonc)
        .filter(Value::is_object);
    if let Some(text) = &existing_text {
        if !text.trim().is_empty() && raw.is_none() {
            return false;
        }
    }
    let mut doc = match &raw {
        Some(value) => with_defaults(value.clone()),
        None => defaults(),
    };
    let sharkshell = legacy_sharkshell_cache();
    let quickshell = legacy_quickshell_cache();

    if let Some(value) = read_legacy(&quickshell.join("quickshell-wallpaper")) {
        insert_legacy(&mut doc, &raw, "appearance", "wallpaper", json!(value));
    }
    let posx = legacy_f64(&quickshell.join("quickshell-wallpaper-posx"))
        .map(|v| v.clamp(0.0, 1.0))
        .unwrap_or(0.5);
    let posy = legacy_f64(&quickshell.join("quickshell-wallpaper-posy"))
        .map(|v| v.clamp(0.0, 1.0))
        .unwrap_or(0.5);
    if quickshell.join("quickshell-wallpaper-posx").exists()
        || quickshell.join("quickshell-wallpaper-posy").exists()
    {
        insert_legacy(
            &mut doc,
            &raw,
            "appearance",
            "wallpaperPosition",
            json!({ "x": posx, "y": posy }),
        );
    }
    if let Some(value) = read_legacy(&quickshell.join("quickshell-lock-wallpaper")) {
        insert_legacy(&mut doc, &raw, "appearance", "lockWallpaper", json!(value));
    }
    let lock_posx = legacy_f64(&quickshell.join("quickshell-lock-wallpaper-posx"))
        .map(|v| v.clamp(0.0, 1.0))
        .unwrap_or(0.5);
    let lock_posy = legacy_f64(&quickshell.join("quickshell-lock-wallpaper-posy"))
        .map(|v| v.clamp(0.0, 1.0))
        .unwrap_or(0.5);
    if quickshell.join("quickshell-lock-wallpaper-posx").exists()
        || quickshell.join("quickshell-lock-wallpaper-posy").exists()
    {
        insert_legacy(
            &mut doc,
            &raw,
            "appearance",
            "lockWallpaperPosition",
            json!({ "x": lock_posx, "y": lock_posy }),
        );
    }
    if let Some(value) = read_legacy(&quickshell.join("quickshell-wallpaper-pause")) {
        if matches!(value.as_str(), "off" | "fullscreen" | "window") {
            insert_legacy(&mut doc, &raw, "appearance", "pauseWallpaper", json!(value));
        }
    }
    if let Some(value) = legacy_bool(&sharkshell.join("dynamic-theme-dark")) {
        insert_legacy(&mut doc, &raw, "appearance", "darkMode", json!(value));
    }
    if let Some(value) = legacy_f64(&sharkshell.join("blur-radius")) {
        insert_legacy(
            &mut doc,
            &raw,
            "appearance",
            "blurRadius",
            json!(value.clamp(0.0, 32.0)),
        );
    }
    if let Some(value) = legacy_f64(&sharkshell.join("corner-radius")) {
        insert_legacy(
            &mut doc,
            &raw,
            "appearance",
            "cornerRadius",
            json!(value.clamp(0.0, 32.0)),
        );
    }
    if let Some(value) = legacy_bool(&sharkshell.join("transparent-mode")) {
        insert_legacy(&mut doc, &raw, "appearance", "transparency", json!(value));
    }
    if let Some(value) = legacy_f64(&sharkshell.join("transparency-level")) {
        insert_legacy(
            &mut doc,
            &raw,
            "appearance",
            "transparencyAmount",
            json!(value.clamp(0.0, 0.5)),
        );
    }
    if let Some(value) = legacy_bool(&sharkshell.join("static-rgb-enabled")) {
        insert_legacy(&mut doc, &raw, "appearance", "staticRgb", json!(value));
    }

    if let Some(value) = read_legacy(&sharkshell.join("visualizer-mode")) {
        if matches!(value.as_str(), "bars" | "wave" | "oscilloscope") {
            insert_legacy(&mut doc, &raw, "visualizer", "mode", json!(value));
        }
    }
    if let Some(value) = legacy_i64(&sharkshell.join("visualizer-bars")) {
        if matches!(value, 24 | 32 | 48 | 64) {
            insert_legacy(&mut doc, &raw, "visualizer", "bars", json!(value));
        }
    }
    if let Some(value) = legacy_i64(&sharkshell.join("visualizer-width")) {
        if matches!(value, 80 | 100 | 120 | 140 | 160 | 180 | 200 | 240) {
            insert_legacy(&mut doc, &raw, "visualizer", "width", json!(value));
        }
    }
    if let Some(value) = legacy_i64(&sharkshell.join("visualizer-thickness")) {
        if matches!(value, 1 | 2 | 3 | 4) {
            insert_legacy(&mut doc, &raw, "visualizer", "thickness", json!(value));
        }
    }
    if let Some(value) = legacy_i64(&sharkshell.join("visualizer-fps")) {
        insert_legacy(
            &mut doc,
            &raw,
            "visualizer",
            "fps",
            json!(value.clamp(1, 60)),
        );
    }
    if let Some(value) = legacy_f64(&sharkshell.join("visualizer-wave-smoothing")) {
        if (0.0..=0.95).contains(&value) {
            insert_legacy(
                &mut doc,
                &raw,
                "visualizer",
                "waveSmoothing",
                json!(value),
            );
        }
    }
    if let Some(value) = legacy_bool(&sharkshell.join("visualizer-topbar")) {
        insert_legacy(&mut doc, &raw, "visualizer", "topbar", json!(value));
    }
    if let Some(value) = legacy_bool(&sharkshell.join("visualizer-follow-music")) {
        insert_legacy(&mut doc, &raw, "visualizer", "followMusic", json!(value));
    }

    if let Some(value) = read_legacy(&sharkshell.join("perf-mode")) {
        if matches!(value.as_str(), "performance" | "balanced" | "power-saver") {
            insert_legacy(&mut doc, &raw, "power", "profile", json!(value));
        }
    }
    if let Some(value) = legacy_i64(&sharkshell.join("lock-timeout")) {
        insert_legacy(
            &mut doc,
            &raw,
            "power",
            "lockTimeout",
            json!(value.clamp(0, 1800)),
        );
    }
    if let Some(value) = legacy_i64(&sharkshell.join("screenoff-delay")) {
        insert_legacy(
            &mut doc,
            &raw,
            "power",
            "screenOffDelay",
            json!(value.clamp(0, 1800)),
        );
    }
    if let Some(value) = legacy_i64(&sharkshell.join("locked-screenoff-delay")) {
        insert_legacy(
            &mut doc,
            &raw,
            "power",
            "lockedScreenOffDelay",
            json!(value.clamp(-1, 3600)),
        );
    }
    if let Some(value) = legacy_i64(&sharkshell.join("suspend-timeout")) {
        insert_legacy(
            &mut doc,
            &raw,
            "power",
            "suspendTimeout",
            json!(value.clamp(0, 3600)),
        );
    }

    if let Some(value) = read_legacy(&quickshell.join("quickshell-avatar")) {
        insert_legacy(&mut doc, &raw, "account", "avatar", json!(value));
    }

    if let Some(value) = legacy_json(&sharkshell.join("qs-tiles.json")) {
        if let Some(items) = value.as_array() {
            insert_legacy(
                &mut doc,
                &raw,
                "quickSettings",
                "tiles",
                Value::Array(
                    items
                        .iter()
                        .filter(|item| item.is_object())
                        .cloned()
                        .collect(),
                ),
            );
        }
    }

    if let Some(value) = legacy_bool(&quickshell.join("quickshell-desktop-icons-hidden")) {
        insert_legacy(
            &mut doc,
            &raw,
            "desktop",
            "iconsHidden",
            json!(value),
        );
    }
    if let Some(value) = legacy_json(&quickshell.join("quickshell-desktop-grid-cells.json")) {
        if value.is_object() {
            insert_legacy(&mut doc, &raw, "desktop", "iconPositions", value);
        }
    }

    if let Some(value) = read_legacy(&home().join(".config/sharkshell/default-terminal")) {
        insert_legacy(&mut doc, &raw, "apps", "defaultTerminal", json!(value));
    }
    if let Some(value) = legacy_json(&sharkshell.join("launcher-pinned.json")) {
        if let Some(items) = value.as_array() {
            insert_legacy(
                &mut doc,
                &raw,
                "apps",
                "launcherPinned",
                Value::Array(
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|item| json!(item))
                        .collect(),
                ),
            );
        }
    }

    if let Some(value) = read_legacy(&home().join(".config/quickshell-wallpaper-dirs")) {
        let first = value.lines().next().unwrap_or("").trim().to_string();
        if !first.is_empty() {
            insert_legacy(
                &mut doc,
                &raw,
                "wallpaperPicker",
                "directories",
                json!(first),
            );
        }
    }

    let changed = match &raw {
        Some(value) => value != &doc,
        None => true,
    };
    if changed && !write_document(&doc) {
        return false;
    }
    if !path.exists() {
        return false;
    }
    for legacy in legacy_files() {
        let _ = fs::remove_file(legacy);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_orders_and_compacts_settings() {
        let doc = json!({
            "visualizer": { "width": 140, "bars": 32 },
            "quickSettings": {
                "tiles": [
                    { "slot": 4, "span": 2, "id": "dnd" },
                    { "slot": 0, "span": 2, "id": "wifi" }
                ]
            },
            "appearance": {
                "wallpaperPosition": { "y": 0.5, "x": 0.5 },
                "darkMode": true
            },
            "desktop": {
                "iconPositions": { "/b": { "row": 1, "col": 2 } }
            }
        });
        let expected = concat!(
            "{\n",
            "  \"appearance\": {\n",
            "    \"darkMode\": true,\n",
            "    \"wallpaperPosition\": { \"x\": 0.5, \"y\": 0.5 }\n",
            "  },\n",
            "  \"desktop\": {\n",
            "    \"iconPositions\": {\n",
            "      \"/b\": { \"col\": 2, \"row\": 1 }\n",
            "    }\n",
            "  },\n",
            "  \"quickSettings\": {\n",
            "    \"tiles\": [\n",
            "      { \"id\": \"wifi\", \"span\": 2, \"slot\": 0 },\n",
            "      { \"id\": \"dnd\", \"span\": 2, \"slot\": 4 }\n",
            "    ]\n",
            "  },\n",
            "  \"visualizer\": {\n",
            "    \"bars\": 32,\n",
            "    \"width\": 140\n",
            "  }\n",
            "}\n"
        );
        assert_eq!(serialize(&doc).as_deref(), Some(expected));
    }
}
