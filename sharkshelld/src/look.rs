use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::colors::{
    get_colours_for_wall, scheme_from_seed, seed_hex_for_cached_image, SCHEME_CACHE_VERSION,
};
use crate::cover::{extract_with_palette as extract_cover, palette_from_seed, CoverPalette};
use crate::{cache_dir, home, niri_socket, settings, Ctx};

const BLUR_DEF: f64 = 16.0;
const CORNER_DEF: f64 = 16.0;
const RADIUS_MAX: f64 = 32.0;
const AMOUNT_DEF: f64 = 0.15;
const AMOUNT_MAX: f64 = 0.5;
pub(crate) const DEFAULT_ICON_THEME: &str = "sharkshell-material";
const GENERATED_ICON_THEME: &str = "sharkshell-material";

fn sharkshell_cache() -> PathBuf {
    cache_dir().join("sharkshell")
}

fn sharkshell_config() -> PathBuf {
    home().join(".config/sharkshell")
}

fn niri_dir() -> PathBuf {
    sharkshell_config().join("niri")
}

fn write_file(path: &Path, text: &str) -> bool {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == text {
            return false;
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, text).is_ok()
}

pub(crate) fn icon_theme_name(value: &str) -> String {
    let cleaned = value.trim().replace('\n', "").replace('\r', "");
    if cleaned.is_empty() {
        DEFAULT_ICON_THEME.to_string()
    } else {
        cleaned
    }
}

fn data_home() -> PathBuf {
    env::var("XDG_DATA_HOME")
        .ok()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"))
}

fn icons_data_dir() -> PathBuf {
    data_home().join("icons")
}

fn resolve_source(var: &str, extra: &[PathBuf]) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(value) = env::var(var).ok().filter(|value| !value.is_empty()) {
        candidates.push(PathBuf::from(value));
    }
    candidates.extend(extra.iter().cloned());
    candidates
        .into_iter()
        .find_map(|path| fs::canonicalize(path).ok())
}

fn ensure_symlink(link: &Path, target: &Path, replace_regular_file: bool) -> bool {
    match fs::symlink_metadata(link) {
        Ok(meta) => {
            let kind = meta.file_type();
            if kind.is_symlink() {
                if fs::read_link(link)
                    .map(|current| current == target)
                    .unwrap_or(false)
                {
                    return false;
                }
                if fs::remove_file(link).is_err() {
                    return false;
                }
            } else if replace_regular_file && kind.is_file() {
                if fs::remove_file(link).is_err() {
                    return false;
                }
            } else {
                return false;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    if let Some(parent) = link.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    std::os::unix::fs::symlink(target, link).is_ok()
}

fn remove_if_symlink(path: &Path) -> bool {
    if fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
    {
        return fs::remove_file(path).is_ok();
    }
    false
}

fn refresh_icon_cache(directory: &Path, ignore_index: bool) {
    if !directory.is_dir() {
        return;
    }
    let mut command = Command::new("gtk-update-icon-cache");
    command.args(["-f", "-q"]);
    if ignore_index {
        command.arg("-t");
    }
    let _ = command
        .arg(directory)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn refresh_icon_caches(icons_dir: &Path) {
    let Ok(entries) = fs::read_dir(icons_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_real_dir = fs::symlink_metadata(&path)
            .map(|meta| meta.file_type().is_dir())
            .unwrap_or(false);
        if !is_real_dir {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.join("index.theme").is_file() {
            refresh_icon_cache(&path, false);
        } else if name == "hicolor" || name == GENERATED_ICON_THEME {
            refresh_icon_cache(&path, true);
        }
    }
}

fn refresh_font_cache(fonts_dir: &Path) {
    let _ = Command::new("fc-cache")
        .arg(fonts_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn sync_runtime_assets() {
    let data = data_home();
    let themes = data.join("themes");
    let icons = data.join("icons");
    let fonts = data.join("fonts");
    let _ = fs::create_dir_all(&themes);
    let _ = fs::create_dir_all(&icons);
    let _ = fs::create_dir_all(&fonts);

    if let Some(target) = resolve_source(
        "SHARKSHELL_ADW_GTK3_THEME",
        &[
            PathBuf::from("/run/current-system/sw/share/themes/adw-gtk3"),
            PathBuf::from("/usr/share/themes/adw-gtk3"),
        ],
    ) {
        ensure_symlink(&themes.join("adw-gtk3"), &target, false);
    }
    if let Some(target) = resolve_source(
        "SHARKSHELL_ADW_GTK3_DARK_THEME",
        &[
            PathBuf::from("/run/current-system/sw/share/themes/adw-gtk3-dark"),
            PathBuf::from("/usr/share/themes/adw-gtk3-dark"),
        ],
    ) {
        ensure_symlink(&themes.join("adw-gtk3-dark"), &target, false);
    }
    let mut icons_changed = false;
    if let Some(target) = resolve_source(
        "SHARKSHELL_ADWAITA_ICON_THEME",
        &[
            PathBuf::from("/run/current-system/sw/share/icons/Adwaita"),
            PathBuf::from("/usr/share/icons/Adwaita"),
        ],
    ) {
        icons_changed |= ensure_symlink(&icons.join("Adwaita"), &target, false);
    }
    for name in ["Papirus", "Papirus-Dark"] {
        icons_changed |= remove_if_symlink(&icons.join(name));
    }

    let mut font_sources = vec![PathBuf::from(
        "/run/current-system/sw/share/fonts/material-icons.ttf",
    )];
    font_sources.push(home().join(".config/quickshell/fonts/material-icons.ttf"));
    let mut font_changed = false;
    if let Some(target) = resolve_source("SHARKSHELL_MATERIAL_ICON_FONT", &font_sources) {
        font_changed = ensure_symlink(&fonts.join("material-icons.ttf"), &target, true);
    }

    if icons_changed {
        let icons = icons.clone();
        thread::spawn(move || refresh_icon_caches(&icons));
    }
    if font_changed {
        let fonts = fonts.clone();
        thread::spawn(move || refresh_font_cache(&fonts));
    }
}

fn ensure_material_icon_theme(state: &LookState) -> bool {
    let dest = icons_data_dir().join(GENERATED_ICON_THEME);
    let fill = theme_role(&state.roles, "on_surface", "#ffffff");
    match crate::icons::ensure_theme(&dest, &fill) {
        Some(changed) => {
            if changed {
                refresh_icon_cache(&dest, false);
            }
            true
        }
        None => false,
    }
}

fn read_trim(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_string())
}

fn is_hex6(value: &str) -> bool {
    let value = value.strip_prefix('#').unwrap_or(value);
    value.len() == 6 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn valid_color(value: &str) -> Option<String> {
    if !is_hex6(value) {
        return None;
    }
    if value.starts_with('#') {
        Some(value.to_lowercase())
    } else {
        Some(format!("#{}", value.to_lowercase()))
    }
}

fn hex_rgb(hex: &str) -> [u8; 3] {
    let value = hex.trim().trim_start_matches('#');
    if value.len() < 6 {
        return [0, 0, 0];
    }
    let r = u8::from_str_radix(&value[0..2], 16).unwrap_or(0);
    let g = u8::from_str_radix(&value[2..4], 16).unwrap_or(0);
    let b = u8::from_str_radix(&value[4..6], 16).unwrap_or(0);
    [r, g, b]
}

fn to_camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for (i, part) in name.split('_').enumerate() {
        if i == 0 {
            out.push_str(part);
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn to_snake(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_uppercase() {
            out.push('_');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn theme_role(roles: &HashMap<String, String>, name: &str, fallback: &str) -> String {
    if let Some(color) = roles.get(name).and_then(|value| valid_color(value)) {
        return color;
    }
    for key in [to_camel(name), to_snake(name)] {
        if let Some(color) = roles.get(&key).and_then(|value| valid_color(value)) {
            return color;
        }
    }
    if let Some(value) = valid_color(fallback) {
        value
    } else {
        fallback.to_string()
    }
}

fn fmt_num(value: f64, digits: usize) -> String {
    let rounded = (value * 10f64.powi(digits as i32)).round() / 10f64.powi(digits as i32);
    let mut text = format!("{:.*}", digits, rounded);
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

fn normalize_scheme(obj: &Value) -> Option<HashMap<String, String>> {
    let colours = obj.get("colours")?.as_object()?;
    let mut roles = HashMap::new();
    for (key, value) in colours {
        let text = match value {
            Value::String(text) => text.clone(),
            _ => continue,
        };
        if text.len() == 6 && text.chars().all(|ch| ch.is_ascii_hexdigit()) {
            roles.insert(key.clone(), format!("#{}", text.to_lowercase()));
        } else if let Some(color) = valid_color(&text) {
            roles.insert(key.clone(), color);
        }
    }
    if !roles.contains_key("background") || !roles.contains_key("primary") {
        return None;
    }
    Some(roles)
}

fn parse_scheme_text(text: &str, expected_mode: Option<&str>) -> Option<Value> {
    let trimmed = text.trim();
    let parsed = serde_json::from_str::<Value>(trimmed).ok().or_else(|| {
        let start = trimmed.find('{')?;
        let end = trimmed.rfind('}')?;
        if end <= start {
            return None;
        }
        serde_json::from_str::<Value>(&trimmed[start..=end]).ok()
    })?;
    if parsed.get("version").and_then(Value::as_str) != Some(SCHEME_CACHE_VERSION) {
        return None;
    }
    if let Some(mode) = expected_mode {
        if let Some(obj_mode) = parsed.get("mode").and_then(Value::as_str) {
            if (obj_mode == "dark" || obj_mode == "light") && obj_mode != mode {
                return None;
            }
        }
    }
    normalize_scheme(&parsed)?;
    Some(parsed)
}

fn apply_scheme_value(state: &mut LookState, obj: &Value) -> bool {
    let roles = match normalize_scheme(obj) {
        Some(roles) => roles,
        None => return false,
    };
    state.roles = roles;
    if let Some(name) = obj.get("name").and_then(Value::as_str) {
        if !name.is_empty() {
            state.scheme = name.to_string();
        }
    }
    if let Some(flavour) = obj.get("flavour").and_then(Value::as_str) {
        if !flavour.is_empty() {
            state.flavour = flavour.to_string();
        }
    }
    if let Some(variant) = obj.get("variant").and_then(Value::as_str) {
        if !variant.is_empty() {
            state.variant = variant.to_string();
        }
    }
    if let Some(seed) = obj.get("seed").and_then(Value::as_str) {
        if let Some(color) = valid_color(seed) {
            state.seed = color;
        }
    }
    true
}

fn apply_scheme_for_wall(state: &mut LookState, obj: &Value, wall: &str) -> bool {
    if !apply_scheme_value(state, obj) {
        return false;
    }
    state.scheme_wall = wall.to_string();
    if obj
        .get("seed")
        .and_then(Value::as_str)
        .and_then(valid_color)
        .is_none()
    {
        let seed = cached_seed_for_wall(wall);
        if !seed.is_empty() {
            state.seed = seed;
        }
    }
    true
}

fn cover_active(state: &LookState) -> bool {
    state.cover_follow && !state.cover_art.is_empty() && state.cover_palette.is_some()
}

fn apply_cover_scheme(state: &mut LookState) -> bool {
    if !cover_active(state) {
        return false;
    }
    let scheme = if state.dark_mode {
        state.cover_dark.clone()
    } else {
        state.cover_light.clone()
    };
    scheme
        .as_ref()
        .map(|obj| apply_scheme_value(state, obj))
        .unwrap_or(false)
}

fn is_video(path: &str) -> bool {
    let lower = path.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    matches!(
        ext,
        "mp4"
            | "m4v"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "ogv"
            | "ogg"
            | "mpg"
            | "mpeg"
            | "m2ts"
            | "mts"
            | "ts"
            | "3gp"
            | "3g2"
            | "flv"
            | "wmv"
            | "asf"
            | "vob"
            | "divx"
            | "f4v"
            | "rm"
            | "rmvb"
            | "mxf"
            | "m2v"
            | "m1v"
    )
}

fn video_frame(path: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    let key = &digest[..32];
    let frame = sharkshell_cache()
        .join("video-frames")
        .join(format!("{}.png", key));
    if let Some(parent) = frame.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let wall_meta = fs::metadata(path).ok();
    let frame_meta = fs::metadata(&frame).ok();
    let stale = match (&frame_meta, &wall_meta) {
        (Some(frame_meta), Some(wall_meta)) => {
            let frame_time = frame_meta.modified().unwrap_or(UNIX_EPOCH);
            let wall_time = wall_meta.modified().unwrap_or(UNIX_EPOCH);
            wall_time > frame_time
        }
        (None, _) => true,
        (_, None) => false,
    };
    if stale || frame_meta.map(|meta| meta.len() == 0).unwrap_or(true) {
        let _ = fs::remove_file(&frame);
        let ok = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-ss", "1", "-i", path, "-frames:v", "1"])
            .arg(&frame)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !ok {
            let _ = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-i", path, "-frames:v", "1"])
                .arg(&frame)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    if fs::metadata(&frame)
        .map(|meta| meta.len() > 0)
        .unwrap_or(false)
    {
        frame.to_string_lossy().to_string()
    } else {
        path.to_string()
    }
}

struct GenResult {
    wall: String,
    mode: String,
    apply: bool,
    result: Option<Value>,
}

struct CoverGenResult {
    art: String,
    palette: Option<CoverPalette>,
    dark: Option<Value>,
    light: Option<Value>,
    liquid_path: Option<String>,
    ratio: f64,
}

fn spawn_cover_generation(
    tx: mpsc::Sender<CoverGenResult>,
    palette_tx: mpsc::Sender<(String, CoverPalette)>,
    art: String,
    flavour: String,
) {
    thread::spawn(move || {
        let art_for_palette = art.clone();
        let extracted = extract_cover(&art, |palette| {
            let _ = palette_tx.send((art_for_palette.clone(), palette.clone()));
        });
        let palette = extracted.as_ref().map(|cover| cover.palette.clone());
        let liquid_path = extracted
            .as_ref()
            .and_then(|cover| cover.liquid_path.clone());
        let ratio = extracted
            .as_ref()
            .map(|cover| cover.ratio)
            .unwrap_or(1.0);
        let (dark, light) = match &palette {
            Some(palette) => (
                Some(scheme_from_seed(
                    "dark",
                    &palette.variant,
                    &flavour,
                    &palette.seed,
                )),
                Some(scheme_from_seed(
                    "light",
                    &palette.variant,
                    &flavour,
                    &palette.seed,
                )),
            ),
            None => (None, None),
        };
        let _ = tx.send(CoverGenResult {
            art,
            palette,
            dark,
            light,
            liquid_path,
            ratio,
        });
    });
}

fn spawn_generation(tx: mpsc::Sender<GenResult>, wall: String, mode: String, apply: bool) {
    thread::spawn(move || {
        let source = if wall.is_empty() {
            String::new()
        } else if is_video(&wall) {
            video_frame(&wall)
        } else {
            wall.clone()
        };
        let result = if source.is_empty() || !Path::new(&source).is_file() {
            None
        } else {
            get_colours_for_wall(
                &source,
                Path::new(&source),
                &mode,
                "auto",
                "default",
                false,
            )
            .ok()
        };
        let _ = tx.send(GenResult {
            wall,
            mode,
            apply,
            result,
        });
    });
}

struct ThemeColors {
    background: String,
    foreground: String,
    cursor: String,
    cursor_text: String,
    sel_bg: String,
    sel_fg: String,
    ansi: [String; 16],
    tab_active_fg: String,
    tab_active_bg: String,
    tab_inactive_fg: String,
    tab_inactive_bg: String,
}

impl ThemeColors {
    fn default_colors() -> Self {
        Self {
            background: "#000000".into(),
            foreground: "#e0e0e0".into(),
            cursor: "#bbbbbb".into(),
            cursor_text: "#000000".into(),
            sel_bg: "#b5d5ff".into(),
            sel_fg: "#000000".into(),
            ansi: [
                "#000000", "#ff5555", "#b2ffd5", "#fbffc2", "#8686ff", "#ff557d", "#25ffba",
                "#999999", "#434343", "#cc4444", "#44cc44", "#cccc44", "#4444cc", "#cc44cc",
                "#44cccc", "#b3b3b3",
            ]
            .map(String::from),
            tab_active_fg: "#444444".into(),
            tab_active_bg: "#b5d5ff".into(),
            tab_inactive_fg: "#e0e0e0".into(),
            tab_inactive_bg: "#000000".into(),
        }
    }

    fn from_state(state: &LookState) -> Self {
        if state.roles.is_empty() {
            return Self::default_colors();
        }
        let mut ansi: [String; 16] = Default::default();
        for i in 0..16 {
            ansi[i] = theme_role(&state.roles, &format!("term{}", i), "#000000");
        }
        Self {
            background: theme_role(&state.roles, "background", "#000000"),
            foreground: theme_role(&state.roles, "on_surface", "#ffffff"),
            cursor: theme_role(&state.roles, "primary", "#bbbbbb"),
            cursor_text: theme_role(&state.roles, "on_primary", "#000000"),
            sel_bg: theme_role(&state.roles, "primary_container", "#b5d5ff"),
            sel_fg: theme_role(&state.roles, "on_primary_container", "#000000"),
            ansi,
            tab_active_fg: theme_role(&state.roles, "inverse_on_surface", "#444444"),
            tab_active_bg: theme_role(&state.roles, "primary", "#b5d5ff"),
            tab_inactive_fg: theme_role(&state.roles, "on_surface_variant", "#ffffff"),
            tab_inactive_bg: theme_role(&state.roles, "surface", "#000000"),
        }
    }
}

fn kitty_text(colors: &ThemeColors) -> String {
    let mut lines = Vec::new();
    lines.push(format!("background {}", colors.background));
    lines.push(format!("foreground {}", colors.foreground));
    lines.push(format!("cursor {}", colors.cursor));
    lines.push(format!("cursor_text_color {}", colors.cursor_text));
    lines.push(format!("url_color {}", colors.cursor));
    lines.push(format!("selection_background {}", colors.sel_bg));
    lines.push(format!("selection_foreground {}", colors.sel_fg));
    for i in 0..16 {
        lines.push(format!("color{} {}", i, colors.ansi[i]));
    }
    lines.push(format!("active_tab_foreground {}", colors.tab_active_fg));
    lines.push(format!("active_tab_background {}", colors.tab_active_bg));
    lines.push(format!("inactive_tab_foreground {}", colors.tab_inactive_fg));
    lines.push(format!("inactive_tab_background {}", colors.tab_inactive_bg));
    lines.join("\n") + "\n"
}

fn foot_hex(hex: &str) -> String {
    let value = hex.trim().trim_start_matches('#');
    if value.len() >= 6 && value[..6].chars().all(|ch| ch.is_ascii_hexdigit()) {
        value[..6].to_lowercase()
    } else {
        "ffffff".to_string()
    }
}

fn foot_text(colors: &ThemeColors, alpha: &str) -> String {
    let mut lines = Vec::new();
    lines.push("[colors-dark]".to_string());
    lines.push(format!("background={}", foot_hex(&colors.background)));
    lines.push(format!("foreground={}", foot_hex(&colors.foreground)));
    lines.push(format!(
        "selection-background={}",
        foot_hex(&colors.sel_bg)
    ));
    lines.push(format!(
        "selection-foreground={}",
        foot_hex(&colors.sel_fg)
    ));
    lines.push(format!("alpha={}", alpha));
    for i in 0..8 {
        lines.push(format!("regular{}={}", i, foot_hex(&colors.ansi[i])));
    }
    for i in 8..16 {
        lines.push(format!("bright{}={}", i - 8, foot_hex(&colors.ansi[i])));
    }
    lines.join("\n") + "\n"
}

fn niri_borders_text(state: &LookState) -> String {
    let active = theme_role(&state.roles, "primary", "#ffffff");
    let inactive = theme_role(&state.roles, "surface_container_highest", "#444444");
    let backdrop = theme_role(&state.roles, "background", "#000000");
    format!(
        "layout {{\n  border {{\n    active-color \"{}ff\"\n    inactive-color \"{}ff\"\n  }}\n}}\noverview {{\n  backdrop-color \"{}\"\n}}\nlayer-rule {{\n  match namespace=\"^sharkshell-wallpaper$\"\n  place-within-backdrop true\n}}\n",
        active.trim_start_matches('#'),
        inactive.trim_start_matches('#'),
        backdrop
    )
}

fn niri_transparency_text(transparent: bool, radius: f64) -> String {
    if !transparent {
        return String::new();
    }
    let mut text = String::new();
    for app_id in ["^(kitty|btop)$", "^foot$"] {
        text.push_str(&format!(
            "window-rule {{\n  match app-id=\"{}\"\n  background-effect {{\n    blur true\n    xray true\n  }}\n}}\n",
            app_id
        ));
    }
    text.push_str(&format!(
        "layer-rule {{\n  match namespace=\"^sharkshell-tray-menu$\"\n  geometry-corner-radius {}\n  background-effect {{\n    blur true\n    xray true\n  }}\n}}\n",
        fmt_num(radius, 1)
    ));
    text
}

fn niri_blur_text(radius: f64) -> String {
    let passes = 1 + (radius / 8.0).round() as i64;
    let offset = format!("{:.1}", (radius / 32.0 * 60.0).round() / 10.0);
    [
        "blur {".to_string(),
        format!("  passes {}", passes),
        format!("  offset {}", offset),
        "  noise 0.03".to_string(),
        "  saturation 1.0".to_string(),
        "}".to_string(),
    ]
    .join("\n")
        + "\n"
}

fn niri_corners_text(radius: f64) -> String {
    let value = fmt_num(radius, 1);
    format!(
        "window-rule {{\n  geometry-corner-radius {}\n  clip-to-geometry true\n}}\nlayer-rule {{\n  match namespace=\"^quickshell\"\n  geometry-corner-radius {}\n}}\n",
        value, value
    )
}

fn niri_keys_text() -> String {
    let mut lines = vec![
        "binds {".to_string(),
        "  XF86PowerOff allow-when-locked=true { spawn \"powermenu\"; }".to_string(),
        "  XF86Calculator { spawn \"calculator\"; }".to_string(),
        "  XF86AudioRaiseVolume allow-when-locked=true { spawn \"sharkshellctl\" \"audio\" \"up\"; }".to_string(),
        "  XF86AudioLowerVolume allow-when-locked=true { spawn \"sharkshellctl\" \"audio\" \"down\"; }".to_string(),
        "  XF86AudioMute allow-when-locked=true { spawn \"sharkshellctl\" \"audio\" \"mute\"; }".to_string(),
        "  XF86AudioPlay allow-when-locked=true { spawn \"playpause\"; }".to_string(),
        "  XF86MonBrightnessUp allow-when-locked=true { spawn \"sharkshellctl\" \"brightness\" \"up\"; }".to_string(),
        "  XF86MonBrightnessDown allow-when-locked=true { spawn \"sharkshellctl\" \"brightness\" \"down\"; }".to_string(),
        "  XF86KbdBrightnessUp allow-when-locked=true { spawn \"sharkshellctl\" \"keyboard-brightness\" \"up\"; }".to_string(),
        "  XF86KbdBrightnessDown allow-when-locked=true { spawn \"sharkshellctl\" \"keyboard-brightness\" \"down\"; }".to_string(),
    ];
    if crate::keyboard_backlight::available() {
        lines.push(
            "  XF86KbdLightOnOff allow-when-locked=true { spawn \"sharkshellctl\" \"keyboard-brightness\" \"up\"; }"
                .to_string(),
        );
    }
    lines.push("}".to_string());
    lines.join("\n") + "\n"
}

fn kitty_transparency_text(transparent: bool, amount: f64) -> String {
    let opacity = if transparent {
        let value = ((1.0 - amount) * 100.0).round() / 100.0;
        fmt_num(value, 2)
    } else {
        "1".to_string()
    };
    format!(
        "background_opacity {}\n",
        opacity
    )
}

fn hex_to_rgb_text(hex: &str) -> String {
    let [r, g, b] = hex_rgb(hex);
    format!("{},{},{}", r, g, b)
}

fn kde_section(name: &str, values: [&str; 11]) -> String {
    let keys = [
        "BackgroundAlternate",
        "BackgroundNormal",
        "DecorationFocus",
        "DecorationHover",
        "ForegroundActive",
        "ForegroundInactive",
        "ForegroundLink",
        "ForegroundNegative",
        "ForegroundNeutral",
        "ForegroundNormal",
        "ForegroundPositive",
    ];
    let mut lines = vec![format!("[{}]", name)];
    for (key, value) in keys.iter().zip(values.iter()) {
        lines.push(format!("{}={}", key, value));
    }
    lines.join("\n")
}

fn kde_colors_text(state: &LookState) -> String {
    let rgb = |name: &str, fallback: &str| -> String {
        hex_to_rgb_text(&theme_role(&state.roles, name, fallback))
    };
    let bg = rgb("background", "#111111");
    let surf = rgb("surface", "#111111");
    let cont_low = rgb("surface_container_low", "#111111");
    let cont = rgb("surface_container", "#111111");
    let cont_high = rgb("surface_container_high", "#111111");
    let on_surf = rgb("on_surface", "#ffffff");
    let on_surf_var = rgb("on_surface_variant", "#888888");
    let on_bg = rgb("on_background", "#ffffff");
    let prim = rgb("primary", "#bbbbbb");
    let on_prim = rgb("on_primary", "#000000");
    let prim_cont = rgb("primary_container", "#bbbbbb");
    let on_prim_cont = rgb("on_primary_container", "#000000");
    let ter = rgb("tertiary", "#888888");
    let err = rgb("error", "#ff5555");
    let on_err = rgb("on_error", "#000000");
    let inv_surf = rgb("inverse_surface", "#ffffff");
    let inv_on_surf = rgb("inverse_on_surface", "#000000");

    let mut out = Vec::new();
    out.push("[General]".to_string());
    out.push("ColorScheme=SharkDynamic".to_string());
    out.push("Name=SharkDynamic".to_string());
    out.push("shadeSortColumn=true".to_string());
    out.push(String::new());
    out.push(kde_section(
        "Colors:Window",
        [
            &cont_low,
            &bg,
            &prim,
            &prim,
            &prim,
            &on_surf_var,
            &prim,
            &err,
            &on_surf,
            &on_bg,
            &ter,
        ],
    ));
    out.push(String::new());
    out.push(kde_section(
        "Colors:View",
        [
            &cont_low,
            &surf,
            &prim,
            &prim,
            &prim,
            &on_surf_var,
            &prim,
            &err,
            &on_surf,
            &on_surf,
            &ter,
        ],
    ));
    out.push(String::new());
    out.push(kde_section(
        "Colors:Button",
        [
            &cont_low,
            &cont_high,
            &prim,
            &prim,
            &prim,
            &on_surf_var,
            &prim,
            &err,
            &on_surf,
            &on_surf,
            &ter,
        ],
    ));
    out.push(String::new());
    out.push(kde_section(
        "Colors:Selection",
        [
            &prim_cont,
            &prim,
            &prim,
            &prim,
            &on_prim,
            &on_prim_cont,
            &on_prim,
            &on_err,
            &on_prim,
            &on_prim,
            &on_prim,
        ],
    ));
    out.push(String::new());
    out.push(kde_section(
        "Colors:Tooltip",
        [
            &inv_surf,
            &inv_surf,
            &prim,
            &prim,
            &inv_on_surf,
            &inv_on_surf,
            &prim,
            &err,
            &inv_on_surf,
            &inv_on_surf,
            &ter,
        ],
    ));
    out.push(String::new());
    out.push(kde_section(
        "Colors:Complementary",
        [
            &cont,
            &cont_high,
            &prim,
            &prim,
            &on_prim,
            &on_surf_var,
            &prim,
            &err,
            &on_surf,
            &on_surf,
            &ter,
        ],
    ));
    out.push(String::new());
    out.push("[ColorEffects:Disabled]".to_string());
    out.push("Color=56,56,56".to_string());
    out.push("ColorAmount=0".to_string());
    out.push("ColorEffect=0".to_string());
    out.push("ContrastAmount=0.65".to_string());
    out.push("ContrastEffect=1".to_string());
    out.push("IntensityAmount=-1".to_string());
    out.push("IntensityEffect=0".to_string());
    out.push(String::new());
    out.push("[ColorEffects:Inactive]".to_string());
    out.push("ChangeSelectionColor=true".to_string());
    out.push("Color=112,111,110".to_string());
    out.push("ColorAmount=0.025".to_string());
    out.push("ColorEffect=2".to_string());
    out.push("ContrastAmount=0.1".to_string());
    out.push("ContrastEffect=2".to_string());
    out.push("Enable=true".to_string());
    out.push("IntensityAmount=0.45".to_string());
    out.push("IntensityEffect=2".to_string());
    out.join("\n") + "\n"
}

fn font_family() -> String {
    env::var("QUICKSHELL_FONT").unwrap_or_else(|_| "DepartureMono Nerd Font".to_string())
}

fn gtk_css_text(state: &LookState, include_variables: bool) -> String {
    let role = |name: &str, fallback: &str| theme_role(&state.roles, name, fallback);
    let surf = role("surface", "#111111");
    let on_surf = role("on_surface", "#ffffff");
    let cont = role("surface_container", "#111111");
    let cont_high = role("surface_container_high", "#111111");
    let cont_low = role("surface_container_low", "#111111");
    let bg = role("background", "#111111");
    let prim = role("primary", "#bbbbbb");
    let on_prim = role("on_primary", "#000000");
    let err = role("error", "#ff5555");
    let on_err = role("on_error", "#000000");
    let ter = role("tertiary", "#888888");
    let on_bg = role("on_background", "#ffffff");
    let dark = state.dark_mode;
    let shade = if dark {
        "rgba(0,0,0,0.36)"
    } else {
        "rgba(0,0,0,0.12)"
    };
    let scroll_outline = if dark {
        "rgba(255,255,255,0.10)"
    } else {
        "rgba(0,0,0,0.10)"
    };
    let vars: Vec<(&str, String)> = vec![
        ("window_bg_color", surf.clone()),
        ("window_fg_color", on_surf.clone()),
        ("view_bg_color", surf.clone()),
        ("view_fg_color", on_surf.clone()),
        ("headerbar_bg_color", cont.clone()),
        ("headerbar_fg_color", on_surf.clone()),
        ("headerbar_border_color", cont.clone()),
        ("headerbar_backdrop_color", cont_low.clone()),
        ("headerbar_shade_color", cont_low.clone()),
        ("card_bg_color", cont.clone()),
        ("card_fg_color", on_surf.clone()),
        ("card_shade_color", cont_low.clone()),
        ("dialog_bg_color", surf.clone()),
        ("dialog_fg_color", on_surf.clone()),
        ("popover_bg_color", cont_high.clone()),
        ("popover_fg_color", on_surf.clone()),
        ("popover_shade_color", cont_low.clone()),
        ("sidebar_bg_color", cont_low.clone()),
        ("sidebar_fg_color", on_surf.clone()),
        ("sidebar_backdrop_color", cont_low.clone()),
        ("sidebar_border_color", cont_low.clone()),
        ("sidebar_shade_color", cont_low.clone()),
        ("secondary_sidebar_bg_color", cont.clone()),
        ("secondary_sidebar_fg_color", on_surf.clone()),
        ("secondary_sidebar_backdrop_color", cont_low.clone()),
        ("secondary_sidebar_shade_color", cont_low.clone()),
        ("accent_bg_color", prim.clone()),
        ("accent_fg_color", on_prim.clone()),
        ("accent_color", prim.clone()),
        ("destructive_bg_color", err.clone()),
        ("destructive_fg_color", on_err.clone()),
        ("destructive_color", err.clone()),
        ("success_bg_color", ter.clone()),
        ("success_fg_color", on_surf.clone()),
        ("success_color", ter.clone()),
        ("warning_bg_color", ter.clone()),
        ("warning_fg_color", on_surf.clone()),
        ("warning_color", ter.clone()),
        ("error_bg_color", err.clone()),
        ("error_fg_color", on_err.clone()),
        ("error_color", err.clone()),
        ("thumbnail_bg_color", cont.clone()),
        ("thumbnail_fg_color", on_surf.clone()),
        ("theme_bg_color", bg),
        ("theme_fg_color", on_bg),
        ("theme_base_color", surf),
        ("theme_text_color", on_surf.clone()),
        ("theme_selected_bg_color", prim),
        ("theme_selected_fg_color", on_prim),
        ("theme_unfocused_bg_color", cont_low),
        ("theme_unfocused_fg_color", on_surf),
        ("shade_color", shade.to_string()),
        ("scrollbar_outline_color", scroll_outline.to_string()),
    ];
    let mut lines = Vec::new();
    for (name, value) in &vars {
        lines.push(format!("@define-color {} {};", name, value));
    }
    if include_variables {
        lines.push(String::new());
        lines.push(":root {".to_string());
        for (name, value) in &vars {
            lines.push(format!("  --{}: {};", name.replace('_', "-"), value));
        }
        lines.push("}".to_string());
    }
    lines.push(String::new());
    lines.push(format!(
        "* {{ border-radius: {}px; }}",
        fmt_num(state.corner_radius, 1)
    ));
    lines.join("\n") + "\n"
}

fn qtengine_json_text(icon_theme: &str) -> String {
    let font = font_family();
    let value = json!({
        "theme": {
            "colorScheme": sharkshell_config().join("kde-dynamic.colors").to_string_lossy(),
            "iconTheme": icon_theme,
            "style": "breeze",
            "font": {"family": font, "size": 11, "weight": -1},
            "fontFixed": {"family": font, "size": 11, "weight": -1},
        },
        "misc": {
            "singleClickActivate": false,
            "menusHaveIcons": true,
            "shortcutsForContextMenus": true,
        }
    });
    serde_json::to_string(&value).unwrap_or_default()
}

fn settings_ini_text(current: &str, dark: bool, icon: &str) -> String {
    let theme = if dark {
        "adw-gtk3-dark"
    } else {
        "adw-gtk3"
    };
    let font = format!("{} 10", font_family());
    let pairs = [
        ("gtk-theme-name", theme.to_string()),
        ("gtk-icon-theme-name", icon.to_string()),
        ("gtk-font-name", font),
        ("gtk-cursor-theme-name", "Adwaita".to_string()),
        ("gtk-cursor-theme-size", "24".to_string()),
        (
            "gtk-application-prefer-dark-theme",
            if dark { "1" } else { "0" }.to_string(),
        ),
    ];
    if current.trim().is_empty() {
        let mut lines = vec!["[Settings]".to_string()];
        for (key, value) in &pairs {
            lines.push(format!("{}={}", key, value));
        }
        return lines.join("\n") + "\n";
    }
    let mut lines: Vec<String> = current.split('\n').map(String::from).collect();
    let mut seen: HashSet<String> = HashSet::new();
    for line in lines.iter_mut() {
        let trimmed = line.trim();
        let (key, _) = match trimmed.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };
        let key = key.trim();
        if let Some((name, value)) = pairs.iter().find(|(name, _)| *name == key) {
            let replacement = format!("{}={}", name, value);
            let name = name.to_string();
            *line = replacement;
            seen.insert(name);
        }
    }
    for (key, value) in &pairs {
        if !seen.contains(*key) {
            lines.push(format!("{}={}", key, value));
        }
    }
    let mut out = lines.join("\n");
    while out.ends_with('\n') {
        out.pop();
    }
    out + "\n"
}

fn flatpak_overrides_text(dark: bool, icon: &str) -> String {
    let theme = if dark {
        "adw-gtk3-dark"
    } else {
        "adw-gtk3"
    };
    [
        "[Context]".to_string(),
        "filesystems=xdg-config/gtk-3.0:ro;xdg-config/gtk-4.0:ro;xdg-config/kdeglobals:ro;xdg-data/color-schemes:ro;xdg-data/themes:ro;xdg-data/icons:ro;/nix/store:ro;".to_string(),
        String::new(),
        "[Environment]".to_string(),
        format!("GTK_THEME={}", theme),
        format!("ICON_THEME={}", icon),
        "QT_QPA_PLATFORMTHEME=kde".to_string(),
    ]
    .join("\n")
        + "\n"
}

fn dconf_push(dark: bool, icon: &str) {
    let scheme = if dark { "dark" } else { "light" };
    let theme = if dark {
        "adw-gtk3-dark"
    } else {
        "adw-gtk3"
    };
    let font = format!("{} 10", font_family());
    let text = format!(
        "[/]\ncolor-scheme='prefer-{}'\ngtk-theme='{}'\nicon-theme='{}'\nfont-name='{}'\nmonospace-font-name='{}'\n",
        scheme, theme, icon, font, font
    );
    let Ok(mut child) = Command::new("dconf")
        .args(["load", "/org/gnome/desktop/interface/"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let _ = child.wait();
}

fn update_ini_sections(current: &str, updates: &[(&str, &str, &str)]) -> String {
    let mut lines: Vec<String> = current.lines().map(String::from).collect();
    for &(section, key, value) in updates {
        let mut start = None;
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                let name = trimmed[1..trimmed.len() - 1].trim();
                if name == section {
                    start = Some(idx);
                    break;
                }
            }
        }
        if let Some(start) = start {
            let mut end = lines.len();
            for (idx, line) in lines.iter().enumerate().skip(start + 1) {
                let trimmed = line.trim();
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    end = idx;
                    break;
                }
            }
            let mut replaced = false;
            for line in lines.iter_mut().take(end).skip(start + 1) {
                let trimmed = line.trim();
                if let Some((existing_key, _)) = trimmed.split_once('=') {
                    if existing_key.trim() == key {
                        *line = format!("{}={}", key, value);
                        replaced = true;
                        break;
                    }
                }
            }
            if !replaced {
                let mut insert_at = end;
                while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
                    insert_at -= 1;
                }
                lines.insert(insert_at, format!("{}={}", key, value));
            }
        } else {
            if !lines.is_empty()
                && !lines
                    .last()
                    .map(|line| line.trim().is_empty())
                    .unwrap_or(false)
            {
                lines.push(String::new());
            }
            lines.push(format!("[{}]", section));
            lines.push(format!("{}={}", key, value));
        }
    }
    let mut out = lines.join("\n");
    while out.ends_with('\n') {
        out.pop();
    }
    out.push('\n');
    out
}

fn push_kde_theme(state: &LookState, icon: &str) {
    let home = home();
    let colors = kde_colors_text(state);
    let _ = write_file(
        &home.join(".local/share/color-schemes/SharkDynamic.colors"),
        &colors,
    );
    let path = home.join(".config/kdeglobals");
    let current = fs::read_to_string(&path).unwrap_or_default();
    let text = update_ini_sections(
        &current,
        &[
            ("Icons", "Theme", icon),
            ("General", "ColorScheme", "SharkDynamic"),
            ("KDE", "ColorScheme", "SharkDynamic"),
        ],
    );
    let _ = write_file(&path, &text);
}

fn theme_signature(state: &LookState) -> String {
    let mut keys: Vec<&String> = state.roles.keys().collect();
    keys.sort();
    let mut sig = format!(
        "{}|{}|{}|",
        state.dark_mode,
        state.icon_theme,
        crate::icons::THEME_VERSION
    );
    for key in keys {
        sig.push_str(key);
        sig.push('=');
        sig.push_str(&state.roles[key]);
        sig.push(';');
    }
    sig.push_str(&format!(
        "{}|{}|{}|{}",
        state.scheme,
        state.flavour,
        state.variant,
        fmt_num(state.corner_radius, 1)
    ));
    sig
}

fn app_theme_outputs_ready() -> bool {
    let home = home();
    let files = [
        home.join(".config/gtk-3.0/gtk.css"),
        home.join(".config/gtk-4.0/gtk.css"),
        home.join(".config/gtk-3.0/settings.ini"),
        home.join(".config/gtk-4.0/settings.ini"),
        home.join(".config/qtengine/config.json"),
        home.join(".local/share/flatpak/overrides/global"),
        home.join(".config/kdeglobals"),
        home.join(".local/share/color-schemes/SharkDynamic.colors"),
        sharkshell_config().join("kde-dynamic.colors"),
    ];
    files.iter().all(|path| path.is_file())
}

fn push_app_theme(state: &LookState) {
    let home = home();
    let gen_dir = sharkshell_config();
    let icon = if state.icon_theme == GENERATED_ICON_THEME
        && !ensure_material_icon_theme(state)
    {
        "Adwaita"
    } else {
        state.icon_theme.as_str()
    };
    let _ = write_file(&gen_dir.join("kde-dynamic.colors"), &kde_colors_text(state));
    push_kde_theme(state, icon);
    let _ = write_file(
        &home.join(".config/qtengine/config.json"),
        &qtengine_json_text(icon),
    );
    let _ = write_file(
        &home.join(".config/gtk-3.0/gtk.css"),
        &gtk_css_text(state, false),
    );
    let _ = write_file(
        &home.join(".config/gtk-4.0/gtk.css"),
        &gtk_css_text(state, true),
    );
    for dir in ["gtk-3.0", "gtk-4.0"] {
        let path = home.join(".config").join(dir).join("settings.ini");
        let current = fs::read_to_string(&path).unwrap_or_default();
        let text = settings_ini_text(&current, state.dark_mode, icon);
        let _ = write_file(&path, &text);
    }
    let _ = write_file(
        &home.join(".local/share/flatpak/overrides/global"),
        &flatpak_overrides_text(state.dark_mode, icon),
    );
    dconf_push(state.dark_mode, icon);
    let _ = write_file(
        &sharkshell_cache().join("app-theme.sig"),
        &theme_signature(state),
    );
}

fn reset_app_theme(icon_theme: &str) {
    let home = home();
    let icon = icon_theme_name(icon_theme);
    let _ = fs::remove_file(home.join(".config/qtengine/config.json"));
    let _ = fs::remove_file(sharkshell_config().join("kde-dynamic.colors"));
    let _ = fs::remove_file(home.join(".local/share/color-schemes/SharkDynamic.colors"));
    let _ = fs::remove_file(home.join(".config/gtk-3.0/gtk.css"));
    let _ = fs::remove_file(home.join(".config/gtk-4.0/gtk.css"));
    for dir in ["gtk-3.0", "gtk-4.0"] {
        let path = home.join(".config").join(dir).join("settings.ini");
        let current = fs::read_to_string(&path).unwrap_or_default();
        let text = settings_ini_text(&current, true, &icon);
        let _ = write_file(&path, &text);
    }
    let _ = write_file(
        &home.join(".local/share/flatpak/overrides/global"),
        &flatpak_overrides_text(true, &icon),
    );
    let path = home.join(".config/kdeglobals");
    let current = fs::read_to_string(&path).unwrap_or_default();
    let text = update_ini_sections(&current, &[("Icons", "Theme", icon.as_str())]);
    let _ = write_file(&path, &text);
    dconf_push(true, &icon);
}

fn schedule_reloads(state: &mut LookState, kitty: bool, niri: bool) {
    let now = Instant::now();
    if kitty {
        state.kitty_reload_at = Some(now + Duration::from_millis(500));
    }
    if niri {
        state.niri_reload_at = Some(now + Duration::from_millis(500));
    }
}

fn reload_kitty() {
    let _ = Command::new("pkill")
        .args(["-USR1", "kitty"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn reload_niri() {
    let mut command = Command::new("niri");
    command.args(["msg", "action", "load-config-file"]);
    if let Some(socket) = niri_socket() {
        command.env("NIRI_SOCKET", socket);
    }
    let _ = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct LookState {
    dark_mode: bool,
    icon_theme: String,
    roles: HashMap<String, String>,
    seed: String,
    scheme: String,
    flavour: String,
    variant: String,
    scheme_wall: String,
    wallpaper: String,
    scheme_text_dark: String,
    scheme_text_light: String,
    scheme_wall_dark: String,
    scheme_wall_light: String,
    generating: bool,
    wallpaper_pending: bool,
    gen_wall: String,
    gen_mode: String,
    prewarm_inflight: bool,
    retry_at: Option<Instant>,
    retry_wall: String,
    cover_follow: bool,
    cover_art: String,
    cover_path: String,
    cover_ratio: f64,
    cover_palette: Option<CoverPalette>,
    cover_dark: Option<Value>,
    cover_light: Option<Value>,
    cover_generating: bool,
    cover_gen_art: String,
    cover_retry_at: Option<Instant>,
    cover_retry_art: String,
    transparency: bool,
    amount: f64,
    blur_radius: f64,
    corner_radius: f64,
    rgb_enabled: bool,
    rgb_available: bool,
    rgb_device: usize,
    rgb_led_count: usize,
    rgb_last_signature: String,
    rgb_palette: Vec<String>,
    rgb_apply_tx: mpsc::Sender<(usize, String)>,
    rgb_next_detect: Instant,
    last_theme_sig: String,
    last_theme_publish: String,
    last_trans_publish: String,
    last_blur_publish: String,
    last_corner_publish: String,
    last_rgb_publish: String,
    trans_seq: i64,
    amount_seq: i64,
    blur_seq: i64,
    corner_seq: i64,
    kitty_reload_at: Option<Instant>,
    niri_reload_at: Option<Instant>,
    next_watch: Instant,
    settings_mtime: Option<SystemTime>,
}

impl LookState {
    fn load() -> Self {
        let cache = sharkshell_cache();
        let settings_mtime = fs::metadata(settings::settings_path())
            .and_then(|meta| meta.modified())
            .ok();
        let doc = settings::load();
        let dark_mode = settings::get_bool(&doc, "appearance", "darkMode").unwrap_or(true);
        let icon_theme = icon_theme_name(
            settings::get_str(&doc, "appearance", "iconTheme").unwrap_or(DEFAULT_ICON_THEME),
        );
        let scheme_wall = read_trim(&cache.join("dynamic-scheme-wall")).unwrap_or_default();
        let scheme_text_dark =
            fs::read_to_string(cache.join("dynamic-scheme-dark.json")).unwrap_or_default();
        let scheme_text_light =
            fs::read_to_string(cache.join("dynamic-scheme-light.json")).unwrap_or_default();
        let scheme_wall_dark =
            read_trim(&cache.join("dynamic-scheme-wall-dark")).unwrap_or_default();
        let scheme_wall_light =
            read_trim(&cache.join("dynamic-scheme-wall-light")).unwrap_or_default();
        let amount = settings::get_f64(&doc, "appearance", "transparencyAmount")
            .map(|v| v.clamp(0.0, AMOUNT_MAX))
            .unwrap_or(AMOUNT_DEF);
        let transparency =
            settings::get_bool(&doc, "appearance", "transparency").unwrap_or(false);
        let blur_radius = settings::get_f64(&doc, "appearance", "blurRadius")
            .map(|v| v.clamp(0.0, RADIUS_MAX))
            .unwrap_or(BLUR_DEF);
        let corner_radius = settings::get_f64(&doc, "appearance", "cornerRadius")
            .map(|v| v.clamp(0.0, RADIUS_MAX))
            .unwrap_or(CORNER_DEF);
        let rgb_enabled = settings::get_bool(&doc, "appearance", "staticRgb").unwrap_or(false);
        let cover_follow =
            settings::get_bool(&doc, "visualizer", "followMusic").unwrap_or(false);
        let wallpaper = settings::get_str(&doc, "appearance", "wallpaper")
            .unwrap_or("")
            .to_string();
        let (rgb_apply_tx, rgb_apply_rx) = mpsc::channel::<(usize, String)>();
        thread::spawn(move || {
            while let Ok((mut device, mut color)) = rgb_apply_rx.recv() {
                while let Ok((next_device, next_color)) = rgb_apply_rx.try_recv() {
                    device = next_device;
                    color = next_color;
                }
                let device_text = device.to_string();
                let status = Command::new("openrgb")
                    .args([
                        "--device",
                        &device_text,
                        "--mode",
                        "Static",
                        "--color",
                        &color,
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                if !matches!(status, Ok(status) if status.success()) {
                    let _ = Command::new("openrgb")
                        .args([
                            "--noautoconnect",
                            "--device",
                            &device_text,
                            "--mode",
                            "Static",
                            "--color",
                            &color,
                        ])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            }
        });
        let mut state = Self {
            dark_mode,
            icon_theme,
            roles: HashMap::new(),
            seed: String::new(),
            scheme: "dynamic".into(),
            flavour: "default".into(),
            variant: "tonalspot".into(),
            scheme_wall,
            wallpaper,
            scheme_text_dark,
            scheme_text_light,
            scheme_wall_dark,
            scheme_wall_light,
            generating: false,
            wallpaper_pending: false,
            gen_wall: String::new(),
            gen_mode: String::new(),
            prewarm_inflight: false,
            retry_at: None,
            retry_wall: String::new(),
            cover_follow,
            cover_art: String::new(),
            cover_path: String::new(),
            cover_ratio: 1.0,
            cover_palette: None,
            cover_dark: None,
            cover_light: None,
            cover_generating: false,
            cover_gen_art: String::new(),
            cover_retry_at: None,
            cover_retry_art: String::new(),
            transparency,
            amount,
            blur_radius,
            corner_radius,
            rgb_enabled,
            rgb_available: false,
            rgb_device: 0,
            rgb_led_count: 1,
            rgb_last_signature: String::new(),
            rgb_palette: Vec::new(),
            rgb_apply_tx,
            rgb_next_detect: Instant::now(),
            last_theme_sig: String::new(),
            last_theme_publish: String::new(),
            last_trans_publish: String::new(),
            last_blur_publish: String::new(),
            last_corner_publish: String::new(),
            last_rgb_publish: String::new(),
            trans_seq: 0,
            amount_seq: 0,
            blur_seq: 0,
            corner_seq: 0,
            kitty_reload_at: None,
            niri_reload_at: None,
            next_watch: Instant::now() + Duration::from_millis(400),
            settings_mtime,
        };
        let mode = if dark_mode { "dark" } else { "light" };
        let (active_text, active_wall) = if dark_mode {
            (state.scheme_text_dark.clone(), state.scheme_wall_dark.clone())
        } else {
            (state.scheme_text_light.clone(), state.scheme_wall_light.clone())
        };
        let active = parse_scheme_text(&active_text, Some(mode))
            .map(|parsed| (parsed, active_wall))
            .or_else(|| {
                let fallback =
                    fs::read_to_string(cache.join("dynamic-scheme.json")).unwrap_or_default();
                let fallback_wall =
                    read_trim(&cache.join("dynamic-scheme-wall")).unwrap_or_default();
                parse_scheme_text(&fallback, Some(mode)).map(|parsed| (parsed, fallback_wall))
            });
        if let Some((parsed, wall)) = active {
            let _ = apply_scheme_for_wall(&mut state, &parsed, &wall);
            if state.seed.is_empty() {
                state.seed = cached_seed_for_wall(&state.scheme_wall);
            }
        }
        state.rgb_palette = rgb_palette_for_state(&state);
        let sig = theme_signature(&state);
        let cached_sig = read_trim(&cache.join("app-theme.sig")).unwrap_or_default();
        let icon_ready = state.icon_theme != GENERATED_ICON_THEME
            || crate::icons::theme_ready(
                &icons_data_dir().join(GENERATED_ICON_THEME),
                &theme_role(&state.roles, "on_surface", "#ffffff"),
            );
        if cached_sig == sig && icon_ready && app_theme_outputs_ready() {
            state.last_theme_sig = sig;
        }
        state
    }

    fn theme_snapshot(&self) -> Value {
        json!({
            "type": "theme",
            "roles": self.roles,
            "darkMode": self.dark_mode,
            "iconTheme": self.icon_theme,
            "generating": self.generating,
            "appsThemed": !self.roles.is_empty(),
            "scheme": self.scheme,
            "flavour": self.flavour,
            "variant": self.variant,
            "schemeWall": self.scheme_wall,
            "coverPath": self.cover_path,
            "coverRatio": self.cover_ratio,
        })
    }

    fn trans_snapshot(&self) -> Value {
        json!({
            "type": "transparency",
            "transparent": self.transparency,
            "amount": self.amount,
            "transparent_seq": self.trans_seq,
            "amount_seq": self.amount_seq,
            "ready": true,
        })
    }

    fn blur_snapshot(&self) -> Value {
        json!({
            "type": "blur",
            "radius": self.blur_radius,
            "radius_seq": self.blur_seq,
            "ready": true,
        })
    }

    fn corner_snapshot(&self) -> Value {
        json!({
            "type": "corner",
            "radius": self.corner_radius,
            "radius_seq": self.corner_seq,
            "ready": true,
        })
    }

    fn rgb_snapshot(&self) -> Value {
        json!({
            "type": "rgb",
            "enabled": self.rgb_enabled,
            "available": self.rgb_available,
            "palette": self.rgb_palette,
            "deviceIndex": self.rgb_device,
            "ledCount": self.rgb_led_count,
        })
    }

    fn publish_all(&mut self, ctx: &Ctx) {
        let message = self.theme_snapshot();
        let key = message.to_string();
        if key != self.last_theme_publish {
            self.last_theme_publish = key;
            ctx.publish(message);
        }
        let message = self.trans_snapshot();
        let key = message.to_string();
        if key != self.last_trans_publish {
            self.last_trans_publish = key;
            ctx.publish(message);
        }
        let message = self.blur_snapshot();
        let key = message.to_string();
        if key != self.last_blur_publish {
            self.last_blur_publish = key;
            ctx.publish(message);
        }
        let message = self.corner_snapshot();
        let key = message.to_string();
        if key != self.last_corner_publish {
            self.last_corner_publish = key;
            ctx.publish(message);
        }
        let message = self.rgb_snapshot();
        let key = message.to_string();
        if key != self.last_rgb_publish {
            self.last_rgb_publish = key;
            ctx.publish(message);
        }
    }
}

fn palette_pair_colors(pair: &(String, String)) -> Vec<String> {
    let mut out = Vec::new();
    for color in [&pair.0, &pair.1] {
        if let Some(value) = valid_color(color) {
            if !out.contains(&value) {
                out.push(value);
            }
        }
    }
    out
}

fn roles_rgb_palette(roles: &HashMap<String, String>) -> Vec<String> {
    let primary = theme_role(roles, "primary", "");
    let container = theme_role(roles, "primary_container", "");
    let mut out = palette_pair_colors(&(primary, container));
    if out.is_empty() {
        let primary = theme_role(roles, "primary", "#ffffff");
        out = palette_pair_colors(&(primary, String::new()));
    }
    out
}

fn seed_rgb_palette(seed: &str, variant: &str) -> Vec<String> {
    let Some(seed) = valid_color(seed) else {
        return Vec::new();
    };
    if variant == "monochrome" || seed == "#4285f4" {
        if let Some(palette) = palette_from_seed(&seed) {
            let mut out = palette_pair_colors(&palette.pair);
            if out.len() == 2 {
                let a = hex_rgb(&out[0]);
                let b = hex_rgb(&out[1]);
                let sa = u16::from(a[0]) + u16::from(a[1]) + u16::from(a[2]);
                let sb = u16::from(b[0]) + u16::from(b[1]) + u16::from(b[2]);
                if sa < sb {
                    out.swap(0, 1);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        return vec!["#ffffff".to_string()];
    }
    vec![seed]
}

fn rgb_palette_for_state(state: &LookState) -> Vec<String> {
    if cover_active(state) {
        if let Some(palette) = &state.cover_palette {
            let out = seed_rgb_palette(&palette.seed, &palette.variant);
            if !out.is_empty() {
                return out;
            }
        }
    }
    if !state.seed.is_empty() {
        let out = seed_rgb_palette(&state.seed, &state.variant);
        if !out.is_empty() {
            return out;
        }
    }
    if !state.roles.is_empty() {
        let out = roles_rgb_palette(&state.roles);
        if !out.is_empty() {
            return out;
        }
    }
    vec![rgb_color(state)]
}

fn workspace_rgb_color(roles: &HashMap<String, String>) -> String {
    theme_role(roles, "primary", "#ffffff")
}

fn cached_seed_for_wall(wall: &str) -> String {
    if wall.is_empty() {
        return String::new();
    }
    let source = if is_video(wall) {
        video_frame(wall)
    } else {
        wall.to_string()
    };
    seed_hex_for_cached_image(&source, Path::new(&source))
        .and_then(|seed| valid_color(&seed))
        .unwrap_or_default()
}

fn rgb_color(state: &LookState) -> String {
    if !state.seed.is_empty() {
        state.seed.clone()
    } else {
        workspace_rgb_color(&state.roles)
    }
}

fn rgb_static_color(state: &LookState) -> String {
    state
        .rgb_palette
        .first()
        .cloned()
        .unwrap_or_else(|| rgb_color(state))
}

fn intense_led_color(hex: &str) -> [u8; 3] {
    let [r, g, b] = hex_rgb(hex);
    let rf = f64::from(r) / 255.0;
    let gf = f64::from(g) / 255.0;
    let bf = f64::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let sat_in = if max > 0.0 { delta / max } else { 0.0 };
    if sat_in < 0.15 {
        let gray = (max * 255.0).round().clamp(0.0, 255.0) as u8;
        return [gray, gray, gray];
    }
    let mut hue = if max == rf {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    let sat = (sat_in * 1.6 + 0.2).min(1.0);
    let val = (max * 0.35 + 0.58).clamp(0.72, 0.94);
    let c = val * sat;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let m = val - c;
    let (rp, gp, bp) = if hue < 60.0 {
        (c, x, 0.0)
    } else if hue < 120.0 {
        (x, c, 0.0)
    } else if hue < 180.0 {
        (0.0, c, x)
    } else if hue < 240.0 {
        (0.0, x, c)
    } else if hue < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let to_byte = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [to_byte(rp), to_byte(gp), to_byte(bp)]
}

fn rgb_apply_now(state: &mut LookState) {
    if !state.rgb_enabled || !state.rgb_available {
        return;
    }
    let [r, g, b] = intense_led_color(&rgb_static_color(state));
    let joined = format!("{:02X}{:02X}{:02X}", r, g, b);
    let signature = format!("s:{}:{}", state.rgb_device, joined);
    if signature == state.rgb_last_signature {
        return;
    }
    state.rgb_last_signature = signature;
    let _ = state.rgb_apply_tx.send((state.rgb_device, joined));
}

fn refresh_rgb_palette(state: &mut LookState) {
    let palette = rgb_palette_for_state(state);
    if palette == state.rgb_palette {
        return;
    }
    state.rgb_palette = palette;
    rgb_apply_now(state);
}

fn parse_openrgb_devices(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut current: Option<(usize, usize)> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some((idx, _rest)) = trimmed.split_once(':') {
            if !idx.is_empty() && idx.chars().all(|ch| ch.is_ascii_digit()) {
                if let Some(item) = current.take() {
                    out.push(item);
                }
                let index = idx.parse::<usize>().unwrap_or(0);
                current = Some((index, 1));
                continue;
            }
        }
        if let Some(item) = current.as_mut() {
            if let Some(pos) = line.find("LEDs:") {
                let rest = &line[pos + 5..];
                let count = rest.matches('\'').count() / 2;
                if count > 0 {
                    item.1 = count;
                }
            }
        }
    }
    if let Some(item) = current {
        out.push(item);
    }
    out
}

fn run_openrgb_detect(args: &[&str]) -> Option<Vec<(usize, usize)>> {
    let output = Command::new("timeout").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let devices = parse_openrgb_devices(&text);
    if devices.is_empty() {
        None
    } else {
        Some(devices)
    }
}

fn detect_rgb_devices() -> Option<Vec<(usize, usize)>> {
    run_openrgb_detect(&["4", "openrgb", "--list-detailed"])
        .or_else(|| run_openrgb_detect(&["15", "openrgb", "--noautoconnect", "--list-detailed"]))
}

fn spawn_rgb_detect(tx: mpsc::Sender<Option<Vec<(usize, usize)>>>) {
    thread::spawn(move || {
        let result = detect_rgb_devices();
        let _ = tx.send(result);
    });
}

fn apply_rgb_detect(state: &mut LookState, result: Option<Vec<(usize, usize)>>) {
    if let Some(devices) = result {
        let device = devices[0].0;
        let led_count = devices[0].1.max(1);
        let changed = !state.rgb_available
            || state.rgb_device != device
            || state.rgb_led_count != led_count;
        state.rgb_available = true;
        state.rgb_device = device;
        state.rgb_led_count = led_count;
        if changed {
            state.rgb_last_signature.clear();
        }
        if state.rgb_enabled {
            rgb_apply_now(state);
        }
    } else {
        state.rgb_available = false;
        state.rgb_last_signature.clear();
        state.rgb_next_detect = Instant::now() + Duration::from_secs(60);
    }
}

fn save_theme_cache(state: &mut LookState, obj: &Value, mode: &str, wall: &str) {
    let text = serde_json::to_string(obj).unwrap_or_default();
    let cache = sharkshell_cache();
    let active_mode = if state.dark_mode { "dark" } else { "light" };
    if mode == active_mode {
        let _ = write_file(&cache.join("dynamic-scheme.json"), &text);
        let _ = write_file(&cache.join("dynamic-scheme-wall"), wall);
        let _ = write_file(&cache.join("dynamic-scheme-mode"), mode);
    }
    if mode == "dark" {
        state.scheme_text_dark = text.clone();
        state.scheme_wall_dark = wall.to_string();
        let _ = write_file(&cache.join("dynamic-scheme-dark.json"), &text);
        let _ = write_file(&cache.join("dynamic-scheme-wall-dark"), wall);
    } else {
        state.scheme_text_light = text.clone();
        state.scheme_wall_light = wall.to_string();
        let _ = write_file(&cache.join("dynamic-scheme-light.json"), &text);
        let _ = write_file(&cache.join("dynamic-scheme-wall-light"), wall);
    }
}

fn prewarm(state: &mut LookState, tx: &mpsc::Sender<GenResult>) {
    if state.generating || state.prewarm_inflight {
        return;
    }
    if state.scheme_wall.is_empty()
        || state.wallpaper.is_empty()
        || state.wallpaper != state.scheme_wall
    {
        return;
    }
    let other_mode = if state.dark_mode { "light" } else { "dark" };
    let (other_text, other_wall) = if state.dark_mode {
        (&state.scheme_text_light, &state.scheme_wall_light)
    } else {
        (&state.scheme_text_dark, &state.scheme_wall_dark)
    };
    if !other_text.is_empty() && other_wall == &state.scheme_wall {
        return;
    }
    state.prewarm_inflight = true;
    spawn_generation(
        tx.clone(),
        state.scheme_wall.clone(),
        other_mode.to_string(),
        false,
    );
}

fn regenerate(state: &mut LookState, tx: &mpsc::Sender<GenResult>) {
    if state.wallpaper.is_empty() {
        return;
    }
    if state.generating {
        state.wallpaper_pending = true;
        return;
    }
    state.wallpaper_pending = false;
    state.generating = true;
    state.gen_wall = state.wallpaper.clone();
    state.gen_mode = if state.dark_mode { "dark" } else { "light" }.to_string();
    state.retry_at = None;
    let mode = state.gen_mode.clone();
    let wall = state.gen_wall.clone();
    spawn_generation(tx.clone(), wall, mode, true);
}

fn restore_wallpaper_theme(state: &mut LookState, tx: &mpsc::Sender<GenResult>) {
    let mode = if state.dark_mode { "dark" } else { "light" };
    let (cached_text, cached_wall) = if state.dark_mode {
        (&state.scheme_text_dark, &state.scheme_wall_dark)
    } else {
        (&state.scheme_text_light, &state.scheme_wall_light)
    };
    let applied = !state.wallpaper.is_empty()
        && cached_wall == &state.wallpaper
        && parse_scheme_text(cached_text, Some(mode))
            .map(|obj| {
                let wall = state.wallpaper.clone();
                apply_scheme_for_wall(state, &obj, &wall)
            })
            .unwrap_or(false);
    if applied {
        state.last_theme_sig.clear();
        prewarm(state, tx);
    } else if !state.wallpaper.is_empty() {
        regenerate(state, tx);
    }
}

fn set_cover_art(
    state: &mut LookState,
    art: String,
    cover_tx: &mpsc::Sender<CoverGenResult>,
    palette_tx: &mpsc::Sender<(String, CoverPalette)>,
    gen_tx: &mpsc::Sender<GenResult>,
) -> bool {
    let art = art.trim().to_string();
    if art == state.cover_art {
        return false;
    }
    state.cover_art = art.clone();
    state.cover_retry_at = None;
    state.cover_retry_art.clear();
    if art.is_empty() {
        let had_palette = state.cover_palette.is_some();
        state.cover_palette = None;
        state.cover_dark = None;
        state.cover_light = None;
        state.cover_path.clear();
        state.cover_ratio = 1.0;
        state.cover_generating = false;
        state.cover_gen_art.clear();
        if had_palette {
            restore_wallpaper_theme(state, gen_tx);
            refresh_rgb_palette(state);
        }
        return true;
    }
    if !state.cover_follow {
        state.cover_palette = None;
        state.cover_dark = None;
        state.cover_light = None;
        state.cover_path.clear();
        state.cover_ratio = 1.0;
        state.cover_generating = false;
        state.cover_gen_art.clear();
        return true;
    }
    if state.cover_generating && state.cover_gen_art == art {
        return true;
    }
    state.cover_generating = true;
    state.cover_gen_art = art.clone();
    spawn_cover_generation(
        cover_tx.clone(),
        palette_tx.clone(),
        art,
        state.flavour.clone(),
    );
    true
}

fn set_cover_follow(
    state: &mut LookState,
    enabled: bool,
    cover_tx: &mpsc::Sender<CoverGenResult>,
    palette_tx: &mpsc::Sender<(String, CoverPalette)>,
    gen_tx: &mpsc::Sender<GenResult>,
) -> bool {
    if state.cover_follow == enabled {
        return false;
    }
    state.cover_follow = enabled;
    state.cover_retry_at = None;
    state.cover_retry_art.clear();
    state.cover_generating = false;
    state.cover_gen_art.clear();
    if !enabled {
        let had_palette = state.cover_palette.is_some();
        state.cover_palette = None;
        state.cover_dark = None;
        state.cover_light = None;
        state.cover_path.clear();
        state.cover_ratio = 1.0;
        if had_palette {
            restore_wallpaper_theme(state, gen_tx);
            refresh_rgb_palette(state);
        }
        return true;
    }
    if !state.cover_art.is_empty() {
        state.cover_generating = true;
        state.cover_gen_art = state.cover_art.clone();
        spawn_cover_generation(
            cover_tx.clone(),
            palette_tx.clone(),
            state.cover_art.clone(),
            state.flavour.clone(),
        );
    }
    true
}

fn set_dark_internal(state: &mut LookState, dark: bool, tx: &mpsc::Sender<GenResult>) {
    if state.dark_mode == dark {
        return;
    }
    state.dark_mode = dark;
    state.last_theme_sig.clear();
    let mode = if dark { "dark" } else { "light" };
    let cached_text = if dark {
        &state.scheme_text_dark
    } else {
        &state.scheme_text_light
    };
    let cached_wall = if dark {
        &state.scheme_wall_dark
    } else {
        &state.scheme_wall_light
    };
    let cover = cover_active(state);
    let applied = if cover {
        apply_cover_scheme(state)
    } else if !state.wallpaper.is_empty()
        && cached_wall == &state.wallpaper
        && parse_scheme_text(cached_text, Some(mode))
            .map(|obj| {
                let wall = state.wallpaper.clone();
                apply_scheme_for_wall(state, &obj, &wall)
            })
            .unwrap_or(false)
    {
        true
    } else {
        false
    };
    if !applied && !cover && !state.wallpaper.is_empty() {
        regenerate(state, tx);
    }
    if applied {
        refresh_rgb_palette(state);
        if !cover {
            prewarm(state, tx);
        }
    }
}

fn watch_inputs(
    state: &mut LookState,
    tx: &mpsc::Sender<GenResult>,
    cover_tx: &mpsc::Sender<CoverGenResult>,
    palette_tx: &mpsc::Sender<(String, CoverPalette)>,
) -> bool {
    let stamp = fs::metadata(settings::settings_path())
        .and_then(|meta| meta.modified())
        .ok();
    if stamp == state.settings_mtime {
        return false;
    }
    state.settings_mtime = stamp;
    let Some(doc) = settings::try_load() else {
        return false;
    };
    let mut dirty = false;

    let dark = settings::get_bool(&doc, "appearance", "darkMode").unwrap_or(state.dark_mode);
    if dark != state.dark_mode {
        set_dark_internal(state, dark, tx);
        dirty = true;
    }
    if let Some(value) = settings::get_str(&doc, "appearance", "iconTheme") {
        let value = icon_theme_name(value);
        if value != state.icon_theme {
            state.icon_theme = value;
            dirty = true;
        }
    }
    if let Some(value) = settings::get_f64(&doc, "appearance", "transparencyAmount") {
        let value = value.clamp(0.0, AMOUNT_MAX);
        if (value - state.amount).abs() > 0.0001 {
            state.amount = value;
            dirty = true;
        }
    }
    let transparency =
        settings::get_bool(&doc, "appearance", "transparency").unwrap_or(state.transparency);
    if transparency != state.transparency {
        state.transparency = transparency;
        dirty = true;
    }
    if let Some(value) = settings::get_f64(&doc, "appearance", "blurRadius") {
        let value = value.clamp(0.0, RADIUS_MAX);
        if (value - state.blur_radius).abs() > 0.0001 {
            state.blur_radius = value;
            dirty = true;
        }
    }
    if let Some(value) = settings::get_f64(&doc, "appearance", "cornerRadius") {
        let value = value.clamp(0.0, RADIUS_MAX);
        if (value - state.corner_radius).abs() > 0.0001 {
            state.corner_radius = value;
            dirty = true;
        }
    }
    let enabled =
        settings::get_bool(&doc, "appearance", "staticRgb").unwrap_or(state.rgb_enabled);
    if enabled != state.rgb_enabled {
        state.rgb_enabled = enabled;
        state.rgb_last_signature.clear();
        if enabled {
            if state.rgb_available {
                rgb_apply_now(state);
            } else {
                state.rgb_next_detect = Instant::now();
            }
        }
        dirty = true;
    }
    let follow =
        settings::get_bool(&doc, "visualizer", "followMusic").unwrap_or(state.cover_follow);
    if follow != state.cover_follow
        && set_cover_follow(state, follow, cover_tx, palette_tx, tx)
    {
        dirty = true;
    }
    if dirty {
        refresh_rgb_palette(state);
    }
    dirty
}

const MATUGEN_ROLES: [&str; 48] = [
    "primary",
    "on_primary",
    "primary_container",
    "on_primary_container",
    "inverse_primary",
    "secondary",
    "on_secondary",
    "secondary_container",
    "on_secondary_container",
    "tertiary",
    "on_tertiary",
    "tertiary_container",
    "on_tertiary_container",
    "background",
    "on_background",
    "surface",
    "on_surface",
    "surface_variant",
    "on_surface_variant",
    "surface_tint",
    "inverse_surface",
    "inverse_on_surface",
    "error",
    "on_error",
    "error_container",
    "on_error_container",
    "outline",
    "outline_variant",
    "scrim",
    "surface_bright",
    "surface_container",
    "surface_container_high",
    "surface_container_highest",
    "surface_container_low",
    "surface_container_lowest",
    "surface_dim",
    "primary_fixed",
    "primary_fixed_dim",
    "on_primary_fixed",
    "on_primary_fixed_variant",
    "secondary_fixed",
    "secondary_fixed_dim",
    "on_secondary_fixed",
    "on_secondary_fixed_variant",
    "tertiary_fixed",
    "tertiary_fixed_dim",
    "on_tertiary_fixed",
    "on_tertiary_fixed_variant",
];

fn camel_role(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for ch in name.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            for up in ch.to_uppercase() {
                out.push(up);
            }
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn matugen_properties_text(dark: &Value, light: &Value) -> Option<String> {
    let dark_roles = normalize_scheme(dark)?;
    let light_roles = normalize_scheme(light)?;
    let source = dark
        .get("seed")
        .and_then(Value::as_str)
        .and_then(valid_color)
        .or_else(|| dark_roles.get("primaryPaletteKeyColor").cloned())
        .or_else(|| light_roles.get("primaryPaletteKeyColor").cloned())?;
    let mut lines = vec![format!("source_color={}", source)];
    for (mode, roles) in [("light", &light_roles), ("dark", &dark_roles)] {
        for role in MATUGEN_ROLES {
            if let Some(color) = roles.get(&camel_role(role)) {
                lines.push(format!("{}.{}={}", mode, role, color));
            }
        }
    }
    Some(lines.join("\n") + "\n")
}

fn push_matugen_colors(state: &LookState) -> bool {
    if state.scheme_wall_dark.is_empty()
        || state.scheme_wall_dark != state.scheme_wall_light
    {
        return false;
    }
    let Some(dark) = parse_scheme_text(&state.scheme_text_dark, Some("dark")) else {
        return false;
    };
    let Some(light) = parse_scheme_text(&state.scheme_text_light, Some("light")) else {
        return false;
    };
    let Some(text) = matugen_properties_text(&dark, &light) else {
        return false;
    };
    write_file(
        &home().join(".config/metrolist/matugen.properties"),
        &text,
    )
}

fn apply_outputs(ctx: &Ctx, state: &mut LookState) {
    let colors = ThemeColors::from_state(state);
    let alpha = if state.transparency {
        fmt_num(((1.0 - state.amount) * 100.0).round() / 100.0, 2)
    } else {
        "1".to_string()
    };
    let mut kitty_changed = false;
    let mut niri_changed = false;

    let config = sharkshell_config();
    let kitty_dynamic = config.join("kitty/kitty-dynamic.conf");
    let foot_dynamic = config.join("foot/foot-dynamic.ini");
    let kitty_trans = config.join("kitty/kitty-transparency.conf");
    let border_file = niri_dir().join("borders.kdl");
    let trans_file = niri_dir().join("transparency.kdl");
    let blur_file = niri_dir().join("blur.kdl");
    let corners_file = niri_dir().join("corners.kdl");
    let keys_file = niri_dir().join("keys.kdl");

    if write_file(&kitty_dynamic, &kitty_text(&colors)) {
        kitty_changed = true;
    }
    if write_file(&foot_dynamic, &foot_text(&colors, &alpha)) {
        kitty_changed = true;
    }
    if write_file(&border_file, &niri_borders_text(state)) {
        niri_changed = true;
    }

    if write_file(
        &trans_file,
        &niri_transparency_text(state.transparency, state.corner_radius),
    ) {
        niri_changed = true;
    }
    if write_file(&blur_file, &niri_blur_text(state.blur_radius)) {
        niri_changed = true;
    }
    if write_file(&corners_file, &niri_corners_text(state.corner_radius)) {
        niri_changed = true;
    }
    if write_file(&keys_file, &niri_keys_text()) {
        niri_changed = true;
    }
    if write_file(
        &kitty_trans,
        &kitty_transparency_text(state.transparency, state.amount),
    ) {
        kitty_changed = true;
    }

    let _ = push_matugen_colors(state);

    let theme_sig = theme_signature(state);
    if theme_sig != state.last_theme_sig {
        state.last_theme_sig = theme_sig;
        push_app_theme(state);
    }

    if kitty_changed || niri_changed {
        schedule_reloads(state, kitty_changed, niri_changed);
    }
    let _ = ctx;
}

fn coalesce_key(message: &Value) -> Option<&'static str> {
    match message.get("op").and_then(Value::as_str).unwrap_or("") {
        "blur.set" | "blur.setRadius" | "blur.reset" => Some("blur"),
        "corner.set" | "corner.setRadius" | "corner.reset" => Some("corner"),
        "transparency.setAmount" | "transparency.setLevel" | "transparency.resetAmount" => {
            Some("transparency.amount")
        }
        "transparency.setTransparent"
        | "transparency.set"
        | "transparency.enable"
        | "transparency.disable" => Some("transparency.enabled"),
        _ => None,
    }
}

pub fn run(ctx: Ctx, rx: mpsc::Receiver<Value>) {
    let (gen_tx, gen_rx) = mpsc::channel::<GenResult>();
    let (cover_tx, cover_rx) = mpsc::channel::<CoverGenResult>();
    let (palette_tx, palette_rx) = mpsc::channel::<(String, CoverPalette)>();
    let (rgb_tx, rgb_rx) = mpsc::channel::<Option<Vec<(usize, usize)>>>();
    sync_runtime_assets();
    let mut state = LookState::load();
    if state.roles.is_empty() && !state.wallpaper.is_empty() {
        regenerate(&mut state, &gen_tx);
    }
    state.publish_all(&ctx);
    apply_outputs(&ctx, &mut state);
    state.rgb_next_detect = Instant::now() + Duration::from_secs(60);
    spawn_rgb_detect(rgb_tx.clone());
    let mut rgb_detecting = true;

    loop {
        let mut changed = false;
        let mut publish = false;
        let wait = if state.cover_generating || state.generating || state.prewarm_inflight {
            Duration::from_millis(5)
        } else {
            Duration::from_millis(400)
        };
        match rx.recv_timeout(wait) {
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
                    let op = message.get("op").and_then(Value::as_str).unwrap_or("");
                    match op {
                        "look.sync" | "theme.sync" => {
                            let wall = message
                                .get("wallpaper")
                                .or_else(|| message.get("path"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if !wall.is_empty() && wall != state.wallpaper {
                                state.wallpaper = wall;
                                let mode = if state.dark_mode { "dark" } else { "light" };
                                let cached_text = if state.dark_mode {
                                    &state.scheme_text_dark
                                } else {
                                    &state.scheme_text_light
                                };
                                let cached_wall = if state.dark_mode {
                                    &state.scheme_wall_dark
                                } else {
                                    &state.scheme_wall_light
                                };
                                let use_cached = cached_wall == &state.wallpaper
                                    && parse_scheme_text(cached_text, Some(mode))
                                        .map(|obj| {
                                            let wall = state.wallpaper.clone();
                                            apply_scheme_for_wall(&mut state, &obj, &wall)
                                        })
                                        .unwrap_or(false);
                                if use_cached {
                                    state.last_theme_sig.clear();
                                    if cover_active(&state) {
                                        let _ = apply_cover_scheme(&mut state);
                                    }
                                    prewarm(&mut state, &gen_tx);
                                } else if state.roles.is_empty()
                                    || state.scheme_wall != state.wallpaper
                                {
                                    regenerate(&mut state, &gen_tx);
                                }
                                refresh_rgb_palette(&mut state);
                                changed = true;
                            }
                        }
                        "look.wallpaper" | "theme.wallpaper" => {
                            let wall = message
                                .get("path")
                                .or_else(|| message.get("wallpaper"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if wall != state.wallpaper {
                                state.wallpaper = wall;
                                settings::set_str("appearance", "wallpaper", &state.wallpaper);
                                let mode = if state.dark_mode { "dark" } else { "light" };
                                let cached_text = if state.dark_mode {
                                    &state.scheme_text_dark
                                } else {
                                    &state.scheme_text_light
                                };
                                let cached_wall = if state.dark_mode {
                                    &state.scheme_wall_dark
                                } else {
                                    &state.scheme_wall_light
                                };
                                let use_cached = !state.wallpaper.is_empty()
                                    && cached_wall == &state.wallpaper
                                    && parse_scheme_text(cached_text, Some(mode))
                                        .map(|obj| {
                                            let wall = state.wallpaper.clone();
                                            apply_scheme_for_wall(&mut state, &obj, &wall)
                                        })
                                        .unwrap_or(false);
                                if use_cached {
                                    state.last_theme_sig.clear();
                                    if cover_active(&state) {
                                        let _ = apply_cover_scheme(&mut state);
                                    }
                                    prewarm(&mut state, &gen_tx);
                                } else if !state.wallpaper.is_empty() {
                                    regenerate(&mut state, &gen_tx);
                                }
                                refresh_rgb_palette(&mut state);
                                ctx.broadcast(&json!({
                                    "type": "wallpaper",
                                    "path": state.wallpaper,
                                }));
                                changed = true;
                            }
                        }
                        "look.art" | "look.cover" | "theme.art" | "media.art" => {
                            let art = message
                                .get("art")
                                .or_else(|| message.get("artUrl"))
                                .or_else(|| message.get("url"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if set_cover_art(&mut state, art, &cover_tx, &palette_tx, &gen_tx) {
                                changed = true;
                            }
                        }
                        "theme.regenerate"
                        | "look.regenerate"
                        | "dynamictheme.regenerate" => {
                            state.scheme_wall.clear();
                            regenerate(&mut state, &gen_tx);
                            changed = true;
                        }
                        "theme.setDark" | "look.setDark" | "dynamictheme.setDark" => {
                            let dark = message
                                .get("dark")
                                .or_else(|| message.get("value"))
                                .and_then(Value::as_bool)
                                .unwrap_or(!state.dark_mode);
                            set_dark_internal(&mut state, dark, &gen_tx);
                            settings::set_bool("appearance", "darkMode", dark);
                            changed = true;
                        }
                        "theme.toggleDark" | "dynamictheme.toggleDark" => {
                            let dark = !state.dark_mode;
                            set_dark_internal(&mut state, dark, &gen_tx);
                            settings::set_bool("appearance", "darkMode", dark);
                            changed = true;
                        }
                        "theme.setIconTheme" | "look.setIconTheme" | "apptheme.setIconTheme" => {
                            let value = message
                                .get("theme")
                                .or_else(|| message.get("name"))
                                .or_else(|| message.get("value"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let value = icon_theme_name(value);
                            if value != state.icon_theme {
                                state.icon_theme = value;
                                settings::set_str("appearance", "iconTheme", &state.icon_theme);
                                state.last_theme_sig.clear();
                                changed = true;
                            }
                        }
                        "theme.refreshFoot" | "look.refreshFoot" | "transparency.refreshFoot" => {
                            changed = true;
                        }
                        "transparency.setTransparent"
                        | "transparency.set"
                        | "transparency.enable"
                        | "transparency.disable" => {
                            let value = match op {
                                "transparency.enable" => true,
                                "transparency.disable" => false,
                                _ => message
                                    .get("value")
                                    .or_else(|| message.get("transparent"))
                                    .and_then(Value::as_bool)
                                    .unwrap_or(!state.transparency),
                            };
                            if value != state.transparency {
                                state.transparency = value;
                                settings::set_bool("appearance", "transparency", value);
                                changed = true;
                            }
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.trans_seq = state.trans_seq.max(seq);
                            state.last_trans_publish.clear();
                            publish = true;
                        }
                        "transparency.toggle" => {
                            let value = !state.transparency;
                            state.transparency = value;
                            settings::set_bool("appearance", "transparency", value);
                            changed = true;
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.trans_seq = state.trans_seq.max(seq);
                            state.last_trans_publish.clear();
                            publish = true;
                        }
                        "transparency.setAmount" | "transparency.setLevel" => {
                            let value = message
                                .get("value")
                                .or_else(|| message.get("amount"))
                                .and_then(Value::as_f64)
                                .unwrap_or(state.amount);
                            let value = (value.clamp(0.0, AMOUNT_MAX) * 100.0).round() / 100.0;
                            if (value - state.amount).abs() > 0.0001 {
                                state.amount = value;
                                settings::set_f64("appearance", "transparencyAmount", value);
                                changed = true;
                            }
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.amount_seq = state.amount_seq.max(seq);
                            state.last_trans_publish.clear();
                            publish = true;
                        }
                        "transparency.resetAmount" => {
                            if (state.amount - AMOUNT_DEF).abs() > 0.0001 {
                                state.amount = AMOUNT_DEF;
                                settings::set_f64("appearance", "transparencyAmount", AMOUNT_DEF);
                                changed = true;
                            }
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.amount_seq = state.amount_seq.max(seq);
                            state.last_trans_publish.clear();
                            publish = true;
                        }
                        "blur.set" | "blur.setRadius" => {
                            let value = message
                                .get("value")
                                .or_else(|| message.get("radius"))
                                .and_then(Value::as_f64)
                                .unwrap_or(state.blur_radius);
                            let value = (value.clamp(0.0, RADIUS_MAX) * 10.0).round() / 10.0;
                            if (value - state.blur_radius).abs() > 0.0001 {
                                state.blur_radius = value;
                                settings::set_f64("appearance", "blurRadius", value);
                                changed = true;
                            }
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.blur_seq = state.blur_seq.max(seq);
                            state.last_blur_publish.clear();
                            publish = true;
                        }
                        "blur.reset" => {
                            if (state.blur_radius - BLUR_DEF).abs() > 0.0001 {
                                state.blur_radius = BLUR_DEF;
                                settings::set_f64("appearance", "blurRadius", BLUR_DEF);
                                changed = true;
                            }
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.blur_seq = state.blur_seq.max(seq);
                            state.last_blur_publish.clear();
                            publish = true;
                        }
                        "corner.set" | "corner.setRadius" => {
                            let value = message
                                .get("value")
                                .or_else(|| message.get("radius"))
                                .and_then(Value::as_f64)
                                .unwrap_or(state.corner_radius);
                            let value = (value.clamp(0.0, RADIUS_MAX) * 10.0).round() / 10.0;
                            if (value - state.corner_radius).abs() > 0.0001 {
                                state.corner_radius = value;
                                settings::set_f64("appearance", "cornerRadius", value);
                                changed = true;
                            }
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.corner_seq = state.corner_seq.max(seq);
                            state.last_corner_publish.clear();
                            publish = true;
                        }
                        "corner.reset" => {
                            if (state.corner_radius - CORNER_DEF).abs() > 0.0001 {
                                state.corner_radius = CORNER_DEF;
                                settings::set_f64("appearance", "cornerRadius", CORNER_DEF);
                                changed = true;
                            }
                            let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                            state.corner_seq = state.corner_seq.max(seq);
                            state.last_corner_publish.clear();
                            publish = true;
                        }
                        "apptheme.push" => {
                            push_app_theme(&state);
                            changed = true;
                        }
                        "apptheme.reset" => {
                            reset_app_theme(&state.icon_theme);
                            state.last_theme_sig.clear();
                            changed = true;
                        }
                        "rgb.setEnabled" => {
                            let value = message
                                .get("value")
                                .or_else(|| message.get("enabled"))
                                .and_then(Value::as_bool)
                                .unwrap_or(!state.rgb_enabled);
                            if value != state.rgb_enabled {
                                state.rgb_enabled = value;
                                settings::set_bool("appearance", "staticRgb", value);
                                state.rgb_last_signature.clear();
                                if value {
                                    if state.rgb_available {
                                        rgb_apply_now(&mut state);
                                    } else {
                                        state.rgb_next_detect = Instant::now();
                                    }
                                }
                                changed = true;
                            }
                        }
                        "rgb.sync" | "rgb.get" => {
                            ctx.publish(state.rgb_snapshot());
                            if !state.rgb_available && !rgb_detecting {
                                state.rgb_next_detect = Instant::now() + Duration::from_secs(5);
                                spawn_rgb_detect(rgb_tx.clone());
                                rgb_detecting = true;
                            }
                        }
                        "rgb.detect" => {
                            if !rgb_detecting {
                                state.rgb_next_detect = Instant::now() + Duration::from_secs(5);
                                spawn_rgb_detect(rgb_tx.clone());
                                rgb_detecting = true;
                            }
                        }
                        _ => {}
                        }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        while let Ok(result) = gen_rx.try_recv() {
            if result.apply {
                state.generating = false;
                let active_mode = if state.dark_mode { "dark" } else { "light" };
                let has_result = result.result.is_some();
                let mut applied_active = false;
                if let Some(obj) = result.result {
                    if result.wall == state.wallpaper && !result.wall.is_empty() {
                        if result.mode == active_mode {
                            if apply_scheme_for_wall(&mut state, &obj, &result.wall) {
                                state.retry_wall.clear();
                                save_theme_cache(
                                    &mut state,
                                    &obj,
                                    &result.mode,
                                    &result.wall,
                                );
                                state.last_theme_sig.clear();
                                if cover_active(&state) {
                                    let _ = apply_cover_scheme(&mut state);
                                }
                                refresh_rgb_palette(&mut state);
                                applied_active = true;
                            }
                        } else {
                            save_theme_cache(
                                &mut state,
                                &obj,
                                &result.mode,
                                &result.wall,
                            );
                        }
                    }
                } else if result.wall == state.wallpaper
                    && !state.wallpaper.is_empty()
                {
                    if state.retry_wall != result.wall {
                        state.retry_wall = result.wall.clone();
                        state.retry_at =
                            Some(Instant::now() + Duration::from_millis(2500));
                    }
                }
                if applied_active {
                    state.wallpaper_pending = false;
                } else if state.wallpaper_pending {
                    state.wallpaper_pending = false;
                    if !state.wallpaper.is_empty() {
                        if cover_active(&state) {
                            regenerate(&mut state, &gen_tx);
                        } else {
                            restore_wallpaper_theme(&mut state, &gen_tx);
                        }
                    }
                } else if !state.wallpaper.is_empty()
                    && !cover_active(&state)
                    && !(!has_result && result.wall == state.wallpaper)
                {
                    restore_wallpaper_theme(&mut state, &gen_tx);
                }
                changed = true;
            } else {
                state.prewarm_inflight = false;
                if let Some(obj) = result.result {
                    if result.wall == state.wallpaper {
                        save_theme_cache(
                            &mut state,
                            &obj,
                            &result.mode,
                            &result.wall,
                        );
                        changed = true;
                    }
                }
            }
        }

        while let Ok(result) = rgb_rx.try_recv() {
            rgb_detecting = false;
            apply_rgb_detect(&mut state, result);
            changed = true;
        }

        while let Ok((art, palette)) = palette_rx.try_recv() {
            if !state.cover_follow || art != state.cover_art || art != state.cover_gen_art {
                continue;
            }
            state.cover_palette = Some(palette);
            refresh_rgb_palette(&mut state);
        }

        while let Ok(result) = cover_rx.try_recv() {
            if !state.cover_follow
                || result.art != state.cover_art
                || result.art != state.cover_gen_art
            {
                continue;
            }
            state.cover_generating = false;
            state.cover_gen_art.clear();
            match result.palette {
                Some(palette) => {
                    state.cover_palette = Some(palette);
                    state.cover_dark = result.dark;
                    state.cover_light = result.light;
                    state.cover_path = result.liquid_path.unwrap_or_default();
                    state.cover_ratio = result.ratio;
                    state.cover_retry_at = None;
                    state.cover_retry_art.clear();
                    if apply_cover_scheme(&mut state) {
                        state.last_theme_sig.clear();
                        refresh_rgb_palette(&mut state);
                        changed = true;
                    }
                    publish = true;
                }
                None => {
                    state.cover_retry_art = result.art;
                    state.cover_retry_at =
                        Some(Instant::now() + Duration::from_millis(5000));
                }
            }
        }

        let now = Instant::now();
        if now >= state.next_watch {
            state.next_watch = now + Duration::from_millis(400);
            if watch_inputs(&mut state, &gen_tx, &cover_tx, &palette_tx) {
                publish = true;
            }
        }
        if let Some(retry_at) = state.retry_at {
            if now >= retry_at {
                state.retry_at = None;
                if state.wallpaper == state.retry_wall
                    && !state.wallpaper.is_empty()
                {
                    regenerate(&mut state, &gen_tx);
                    publish = true;
                }
            }
        }
        if let Some(retry_at) = state.cover_retry_at {
            if now >= retry_at {
                state.cover_retry_at = None;
                if state.cover_follow
                    && !state.cover_art.is_empty()
                    && state.cover_art == state.cover_retry_art
                    && !state.cover_generating
                {
                    state.cover_generating = true;
                    state.cover_gen_art = state.cover_art.clone();
                    spawn_cover_generation(
                        cover_tx.clone(),
                        palette_tx.clone(),
                        state.cover_art.clone(),
                        state.flavour.clone(),
                    );
                    state.cover_retry_art.clear();
                }
            }
        }
        if state.rgb_enabled
            && !state.rgb_available
            && !rgb_detecting
            && now >= state.rgb_next_detect
        {
            state.rgb_next_detect = now + Duration::from_secs(60);
            spawn_rgb_detect(rgb_tx.clone());
            rgb_detecting = true;
        }
        if let Some(at) = state.kitty_reload_at {
            if now >= at {
                state.kitty_reload_at = None;
                reload_kitty();
            }
        }
        if let Some(at) = state.niri_reload_at {
            if now >= at {
                state.niri_reload_at = None;
                reload_niri();
            }
        }
        if changed {
            apply_outputs(&ctx, &mut state);
        }
        if !state.generating && !state.prewarm_inflight {
            prewarm(&mut state, &gen_tx);
        }
        if publish || changed {
            state.publish_all(&ctx);
        }
    }
}
