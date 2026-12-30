use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::UNIX_EPOCH;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{cache_dir, Ctx};

enum MediaEvent {
    ClipThumb(String),
    Wallpapers { dir: String, folders: Vec<Value>, images: Vec<Value> },
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn preview(line: &str) -> &str {
    match line.split_once('\t') {
        Some((_, rest)) => rest,
        None => line,
    }
}

fn id_of(line: &str) -> &str {
    match line.split_once('\t') {
        Some((id, _)) => id,
        None => line,
    }
}

fn is_image_line(line: &str) -> bool {
    let prev = preview(line);
    if !prev.starts_with("[[ binary data") {
        return false;
    }
    let lower = prev.to_lowercase();
    ["png", "jpeg", "jpg", "gif", "bmp", "webp"]
        .iter()
        .any(|ext| {
            lower
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|part| part == *ext)
        })
}

fn is_emoji_char(ch: char) -> bool {
    let code = ch as u32;
    matches!(
        code,
        0x2600..=0x27BF
            | 0x2B00..=0x2BFF
            | 0x1F000..=0x1FAFF
            | 0xFE0F
            | 0x200D
            | 0x2122
            | 0x203C
            | 0x2049
    )
}

fn is_emoji_only(text: &str) -> bool {
    let chars: Vec<char> = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    if chars.is_empty() {
        return false;
    }
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if is_emoji_char(ch) {
            index += 1;
            continue;
        }
        if ch == '#' || ch == '*' || ch.is_ascii_digit() {
            let mut next = index + 1;
            if next < chars.len() && chars[next] == '\u{FE0F}' {
                next += 1;
            }
            if next < chars.len() && chars[next] == '\u{20E3}' {
                index = next + 1;
                continue;
            }
        }
        return false;
    }
    true
}

fn list_clipboard() -> Vec<String> {
    let output = match Command::new("cliphist").arg("list").output() {
        Ok(output) => output,
        Err(_) => return Vec::new(),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| !is_emoji_only(preview(line)))
        .map(String::from)
        .collect()
}

fn clipboard_thumb_dir() -> PathBuf {
    cache_dir().join("quickshell/clipboard")
}

fn clipboard_thumb_path(id: &str) -> PathBuf {
    clipboard_thumb_dir().join(format!("{}.png", id))
}

fn generate_clipboard_thumb(line: &str) {
    let id = id_of(line);
    if id.is_empty() {
        return;
    }
    let dir = clipboard_thumb_dir();
    let _ = fs::create_dir_all(&dir);
    let target = clipboard_thumb_path(id);
    if let Ok(meta) = fs::metadata(&target) {
        if meta.len() > 0 {
            return;
        }
    }
    let command = format!(
        "printf '%s\\n' {} | cliphist decode | magick - -resize '256x256>' {} 2>/dev/null",
        shell_quote(line),
        shell_quote(&target.to_string_lossy())
    );
    let _ = Command::new("sh")
        .args(["-c", &command])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !target.exists() {
        let _ = fs::remove_file(&target);
    }
}

fn image_ext(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_lowercase()
}

fn wallpaper_kind(path: &Path) -> Option<&'static str> {
    let ext = image_ext(path);
    match ext.as_str() {
        "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "ogv" | "mpg" | "mpeg" | "m2ts"
        | "mts" | "ts" | "3gp" | "3g2" | "flv" | "wmv" | "asf" | "vob" | "divx" | "f4v"
        | "rm" | "rmvb" | "mxf" | "m2v" | "m1v" | "apng" => Some("video"),
        "gif" => Some("animated"),
        "jpg" | "jpeg" | "png" | "bmp" | "webp" => Some("image"),
        _ => None,
    }
}

fn wallpaper_thumb_dir() -> PathBuf {
    cache_dir().join("quickshell/image-selector")
}

fn thumb_key(path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    if let Ok(meta) = fs::metadata(path) {
        hasher.update(meta.len().to_le_bytes());
        if let Ok(modified) = meta.modified() {
            if let Ok(duration) = modified.duration_since(UNIX_EPOCH) {
                hasher.update(duration.as_secs().to_le_bytes());
                hasher.update(duration.subsec_nanos().to_le_bytes());
            }
        }
    }
    let digest = format!("{:x}", hasher.finalize());
    digest[..32].to_string()
}

fn make_wallpaper_thumb(path: &Path, kind: &str, cache_dir: &Path) -> String {
    let _ = fs::create_dir_all(cache_dir);
    let key = thumb_key(path);
    let target = cache_dir.join(format!("{}.jpg", key));
    if let Ok(meta) = fs::metadata(&target) {
        if meta.len() > 0 {
            return target.to_string_lossy().to_string();
        }
    }
    let path_str = path.to_string_lossy().to_string();
    if kind == "video" {
        let tmp = cache_dir.join(format!(
            ".{}.tmp.{}.jpg",
            key,
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        let filter = "scale=768:475:force_original_aspect_ratio=increase,crop=768:475";
        let ok = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-ss",
                "1",
                "-i",
                &path_str,
                "-frames:v",
                "1",
                "-vf",
                filter,
            ])
            .arg(&tmp)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        let ok = ok
            || Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-i", &path_str, "-frames:v", "1", "-vf", filter])
                .arg(&tmp)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
        if ok
            && fs::metadata(&tmp)
                .map(|meta| meta.len() > 0)
                .unwrap_or(false)
        {
            if fs::rename(&tmp, &target).is_ok() {
                return target.to_string_lossy().to_string();
            }
        }
        let _ = fs::remove_file(&tmp);
        return path_str;
    }
    let arg = format!("{}[0]", path_str);
    let ok = Command::new("magick")
        .arg(&arg)
        .args([
            "-auto-orient",
            "-thumbnail",
            "768x475^",
            "-gravity",
            "center",
            "-extent",
            "768x475",
        ])
        .arg(&target)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if ok
        && fs::metadata(&target)
            .map(|meta| meta.len() > 0)
            .unwrap_or(false)
    {
        target.to_string_lossy().to_string()
    } else {
        let _ = fs::remove_file(&target);
        path_str
    }
}

fn scan_wallpapers(dir: &str) -> (Vec<Value>, Vec<Value>) {
    let base = Path::new(dir);
    let mut folders: Vec<(String, String)> = Vec::new();
    if let Ok(entries) = fs::read_dir(base) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let is_dir = fs::metadata(&path).map(|meta| meta.is_dir()).unwrap_or(false);
            if !is_dir {
                continue;
            }
            folders.push((name, path.to_string_lossy().to_string()));
        }
    }
    folders.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    let folder_values: Vec<Value> = folders
        .into_iter()
        .map(|(name, full_path)| json!({"name": name, "fullPath": full_path}))
        .collect();

    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(base) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_file = fs::metadata(&path).map(|meta| meta.is_file()).unwrap_or(false);
            if !is_file || wallpaper_kind(&path).is_none() {
                continue;
            }
            files.push(path);
        }
    }
    files.sort();
    let cache = wallpaper_thumb_dir();
    let mut seen: HashSet<String> = HashSet::new();
    let mut images = Vec::new();
    for path in files {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        if !seen.insert(file_name.clone()) {
            continue;
        }
        let kind = wallpaper_kind(&path).unwrap_or("image");
        let thumb = make_wallpaper_thumb(&path, kind, &cache);
        images.push(json!({
            "filePath": path.to_string_lossy(),
            "fileName": file_name,
            "thumbnailPath": thumb,
            "kind": kind,
        }));
    }
    (folder_values, images)
}

struct MediaState {
    clip_entries: Vec<String>,
    clip_thumbs: HashMap<String, bool>,
    published_clip: String,
}

impl MediaState {
    fn publish_clip(&mut self, ctx: &Ctx) {
        let message = json!({
            "type": "clipboard",
            "entries": self.clip_entries,
            "thumbs": self.clip_thumbs,
        });
        let key = message.to_string();
        if key != self.published_clip {
            self.published_clip = key;
            ctx.publish(message);
        }
    }

    fn refresh_clipboard(&mut self, ctx: &Ctx, tx: &mpsc::Sender<MediaEvent>) {
        self.clip_entries = list_clipboard();
        let mut missing = Vec::new();
        for line in &self.clip_entries {
            if !is_image_line(line) {
                continue;
            }
            let id = id_of(line).to_string();
            let path = clipboard_thumb_path(&id);
            let exists = fs::metadata(&path)
                .map(|meta| meta.len() > 0)
                .unwrap_or(false);
            if exists {
                self.clip_thumbs.insert(id, true);
            } else {
                self.clip_thumbs.remove(&id);
                missing.push(line.clone());
            }
        }
        let valid_ids: HashSet<String> = self
            .clip_entries
            .iter()
            .filter(|line| is_image_line(line))
            .map(|line| id_of(line).to_string())
            .collect();
        self.clip_thumbs.retain(|id, _| valid_ids.contains(id));
        self.publish_clip(ctx);
        if !missing.is_empty() {
            let tx = tx.clone();
            thread::spawn(move || {
                for line in missing {
                    generate_clipboard_thumb(&line);
                    let id = id_of(&line).to_string();
                    let path = clipboard_thumb_path(&id);
                    if fs::metadata(&path)
                        .map(|meta| meta.len() > 0)
                        .unwrap_or(false)
                    {
                        let _ = tx.send(MediaEvent::ClipThumb(id));
                    }
                }
            });
        }
    }
}

pub fn run(ctx: Ctx, rx: mpsc::Receiver<Value>) {
    let (event_tx, event_rx) = mpsc::channel::<MediaEvent>();
    let mut state = MediaState {
        clip_entries: Vec::new(),
        clip_thumbs: HashMap::new(),
        published_clip: String::new(),
    };

    loop {
        let handle_message = |ctx: &Ctx, state: &mut MediaState, message: Value| {
            let op = message.get("op").and_then(Value::as_str).unwrap_or("");
            match op {
                "clipboard.refresh" | "clipboard.list" => {
                    state.published_clip.clear();
                    state.refresh_clipboard(ctx, &event_tx);
                }
                "clipboard.paste" => {
                    let line = message
                        .get("line")
                        .or_else(|| message.get("entry"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !line.is_empty() {
                        let command = format!(
                            "printf '%s\\n' {} | cliphist decode | wl-copy && gamescope-clipboard --push",
                            shell_quote(line)
                        );
                        let _ = Command::new("sh")
                            .args(["-c", &command])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                    }
                }
                "clipboard.delete" => {
                    let line = message
                        .get("line")
                        .or_else(|| message.get("entry"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !line.is_empty() {
                        let command = format!(
                            "printf '%s\\n' {} | cliphist delete",
                            shell_quote(line)
                        );
                        let _ = Command::new("sh")
                            .args(["-c", &command])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                        state.clip_entries.retain(|entry| entry != line);
                        let id = id_of(line).to_string();
                        state.clip_thumbs.remove(&id);
                        state.publish_clip(ctx);
                        state.refresh_clipboard(ctx, &event_tx);
                    }
                }
                "wallpaper.list" | "wallpaper.scan" => {
                    let dir = message
                        .get("dir")
                        .or_else(|| message.get("path"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if !dir.is_empty() {
                        let tx = event_tx.clone();
                        thread::spawn(move || {
                            let (folders, images) = scan_wallpapers(&dir);
                            let _ = tx.send(MediaEvent::Wallpapers { dir, folders, images });
                        });
                    }
                }
                _ => {}
            }
        };

        match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(message) => handle_message(&ctx, &mut state, message),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        loop {
            match event_rx.try_recv() {
                Ok(MediaEvent::ClipThumb(id)) => {
                    state.clip_thumbs.insert(id, true);
                    state.publish_clip(&ctx);
                }
                Ok(MediaEvent::Wallpapers { dir, folders, images }) => {
                    ctx.publish(json!({
                        "type": "wallpapers",
                        "dir": dir,
                        "folders": folders,
                        "images": images,
                    }));
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
    }
}
