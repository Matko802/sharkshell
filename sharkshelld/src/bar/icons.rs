use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

use crate::bar::model::Color;

const MATERIAL_FONT_BYTES: &[u8] = include_bytes!("../../fonts/material-icons.ttf");
const MATERIAL_OUTLINED_FONT_BYTES: &[u8] = include_bytes!("../../fonts/material-icons-outlined.otf");

const SYMBOL_PATHS: &[(&str, &str)] = &[
    ("remove", "M6 13q-0.425 0 -0.713 -0.287T5 12q0 -0.425 0.287 -0.713T6 11h12q0.425 0 0.713 0.287T19 12q0 0.425 -0.287 0.713T18 13H6Z"),
    ("collapse_content", "M9 15H6q-0.425 0 -0.713 -0.287T5 14q0 -0.425 0.287 -0.713T6 13h4q0.425 0 0.713 0.287T11 14v4q0 0.425 -0.287 0.713T10 19q-0.425 0 -0.713 -0.287T9 18v-3Zm6 -6h3q0.425 0 0.713 0.287T19 10q0 0.425 -0.287 0.713T18 11H14q-0.425 0 -0.713 -0.287T13 10v-4q0 -0.425 0.287 -0.713T14 5q0.425 0 0.713 0.287T15 6v3Z"),
    ("expand_content", "M7 17h3q0.425 0 0.713 0.287T11 18q0 0.425 -0.287 0.713T10 19H6q-0.425 0 -0.713 -0.287T5 18v-4q0 -0.425 0.287 -0.713T6 13q0.425 0 0.713 0.287T7 14v3Zm10 -10H14q-0.425 0 -0.713 -0.287T13 6q0 -0.425 0.287 -0.713T14 5h4q0.425 0 0.713 0.287T19 6v4q0 0.425 -0.287 0.713T18 11q-0.425 0 -0.713 -0.287T17 10v-3Z"),
];

pub fn material_symbol_path(name: &str) -> Option<&'static str> {
    SYMBOL_PATHS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, path)| *path)
}

pub(crate) struct CachedGlyph {
    pub(crate) metrics: Metrics,
    pub(crate) bitmap: Rc<[u8]>,
    pub(crate) advance: f32,
}

pub struct Fonts {
    pub text: Option<Font>,
    pub material: Option<Font>,
    pub material_outlined: Option<Font>,
    glyphs: RefCell<HashMap<(u8, u32, u32), Rc<CachedGlyph>>>,
}

impl Fonts {
    pub fn load() -> Self {
        let material = load_material_font().and_then(|bytes| {
            Font::from_bytes(bytes, FontSettings::default()).ok()
        });
        let material_outlined = load_material_outlined_font().and_then(|bytes| {
            Font::from_bytes(bytes, FontSettings::default()).ok()
        });
        let text = load_text_font().or_else(|| {
            load_material_font().and_then(|bytes| Font::from_bytes(bytes, FontSettings::default()).ok())
        });
        Fonts {
            text,
            material,
            material_outlined,
            glyphs: RefCell::new(HashMap::new()),
        }
    }

    fn glyph_slot(&self, slot: u8, ch: char, px: f32) -> Option<Rc<CachedGlyph>> {
        let key = (slot, ch as u32, px.to_bits());
        if let Some(cached) = self.glyphs.borrow().get(&key) {
            return Some(cached.clone());
        }
        let font = match slot {
            0 => self.text.as_ref()?,
            1 => self.material.as_ref()?,
            _ => self.material_outlined.as_ref()?,
        };
        let (metrics, bitmap) = font.rasterize(ch, px);
        let glyph = Rc::new(CachedGlyph {
            metrics,
            bitmap: Rc::from(bitmap),
            advance: metrics.advance_width,
        });
        let mut cache = self.glyphs.borrow_mut();
        if cache.len() >= 2048 {
            cache.clear();
            cache.shrink_to_fit();
        }
        cache.insert(key, glyph.clone());
        Some(glyph)
    }

    pub(crate) fn glyph(&self, material: bool, ch: char, px: f32) -> Option<Rc<CachedGlyph>> {
        self.glyph_slot(if material { 1 } else { 0 }, ch, px)
    }

    pub(crate) fn glyph_outlined(&self, ch: char, px: f32) -> Option<Rc<CachedGlyph>> {
        self.glyph_slot(2, ch, px)
    }
}

fn load_material_font() -> Option<Vec<u8>> {
    if let Ok(path) = env::var("SHARKSHELL_MATERIAL_ICON_FONT") {
        if !path.is_empty() {
            if let Ok(bytes) = fs::read(path) {
                return Some(bytes);
            }
        }
    }
    let home = env::var("HOME").unwrap_or_default();
    let candidates = [
        format!("{}/.config/quickshell/fonts/material-icons.ttf", home),
        format!("{}/.local/share/fonts/material-icons.ttf", home),
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            return Some(bytes);
        }
    }
    Some(MATERIAL_FONT_BYTES.to_vec())
}

fn load_material_outlined_font() -> Option<Vec<u8>> {
    let env_path = env::var("SHARKSHELL_MATERIAL_OUTLINED_FONT").ok();
    let home = env::var("HOME").unwrap_or_default();
    load_material_outlined_font_from(env_path.as_deref(), &home)
}

fn load_material_outlined_font_from(env_path: Option<&str>, home: &str) -> Option<Vec<u8>> {
    if let Some(path) = env_path {
        if !path.is_empty() {
            if let Ok(bytes) = fs::read(path) {
                return Some(bytes);
            }
        }
    }
    let candidates = [
        format!("{}/.config/quickshell/fonts/material-icons-outlined.otf", home),
        format!("{}/.local/share/fonts/material-icons-outlined.otf", home),
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            return Some(bytes);
        }
    }
    Some(MATERIAL_OUTLINED_FONT_BYTES.to_vec())
}

pub fn material_icon_outlined(name: &str) -> bool {
    matches!(name, "coffee-off" | "new-releases")
}

fn load_text_font() -> Option<Font> {
    if let Ok(path) = env::var("SHARKSHELL_TEXT_FONT") {
        if !path.is_empty() {
            if let Ok(bytes) = fs::read(path) {
                if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                    return Some(font);
                }
            }
        }
    }
    let family = env::var("QUICKSHELL_FONT").unwrap_or_else(|_| "DepartureMono Nerd Font".to_string());
    if let Ok(output) = Command::new("fc-match").args(["-f", "%{file}", &family]).output() {
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !path.is_empty() {
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                    return Some(font);
                }
            }
        }
    }
    let dirs = [
        env::var("HOME").map(|h| format!("{}/.local/share/fonts", h)).unwrap_or_default(),
        "/usr/share/fonts".to_string(),
        "/run/current-system/sw/share/fonts".to_string(),
    ];
    for dir in dirs {
        if dir.is_empty() {
            continue;
        }
        if let Some(path) = find_font_file(Path::new(&dir), 0) {
            if let Ok(bytes) = fs::read(path) {
                if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                    return Some(font);
                }
            }
        }
    }
    None
}

fn find_font_file(dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth > 5 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_font_file(&path, depth + 1) {
                return Some(found);
            }
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf") {
                return Some(path);
            }
        }
    }
    None
}

pub fn material_codepoint(name: &str) -> Option<u32> {
    let cp = match name {
        "audio-volume-muted" => 0xE04F,
        "audio-volume-low" => 0xE04E,
        "audio-volume-medium" => 0xE04D,
        "audio-volume-high" => 0xE050,
        "network-wired" => 0xE8BE,
        "wifi-none" => 0xE4CA,
        "wifi-weak" => 0xE4CA,
        "wifi-ok" => 0xE4D9,
        "wifi-good" => 0xE63E,
        "wifi-excellent" => 0xE63E,
        "wifi-off" => 0xE648,
        "link-off" => 0xE16F,
        "bat-0" => 0xEBDC,
        "bat-0-chg" => 0xE1A3,
        "bat-10" => 0xEBD9,
        "bat-10-chg" => 0xE1A3,
        "bat-20" => 0xEBE0,
        "bat-20-chg" => 0xE1A3,
        "bat-30" => 0xEBDD,
        "bat-30-chg" => 0xE1A3,
        "bat-40" => 0xEBE2,
        "bat-40-chg" => 0xE1A3,
        "bat-50" => 0xEBD4,
        "bat-50-chg" => 0xE1A3,
        "bat-60" | "bat-70" | "bat-80" | "bat-90" => 0xEBD2,
        "bat-60-chg" | "bat-70-chg" | "bat-80-chg" | "bat-90-chg" => 0xE1A3,
        "bat-100" => 0xE1A4,
        "bat-100-chg" | "bat-charged" => 0xE1A3,
        "bat-caution" => 0xE19C,
        "application-x-executable" => 0xEB8E,
        "wallpaper" => 0xE1BC,
        "user-circle" => 0xE853,
        "camera-photo" => 0xE3B0,
        "rounded-corner" => 0xE920,
        "opacity" => 0xE91C,
        "layers" => 0xE53B,
        "device-desktop" => 0xE30A,
        "player-pause" => 0xE034,
        "dark-mode" => 0xE51C,
        "light-mode" => 0xE518,
        "brightness" => 0xE812,
        "settings" => 0xE8B8,
        "edit" => 0xE3C9,
        "shutdown" => 0xE8AC,
        "logout" => 0xE9BA,
        "reboot" => 0xF053,
        "apps" => 0xE5C4,
        "dialog-information" => 0xE88E,
        "info" => 0xE88E,
        "close" => 0xE5CD,
        "refresh" => 0xE5D5,
        "pan-up" => 0xE5CE,
        "trash" => 0xE872,
        "brightness-low" => 0xE1C6,
        "brightness-high" => 0xE1AC,
        "keyboard" => 0xE312,
        "mic-muted" => 0xE02B,
        "bluetooth" => 0xE1A7,
        "bluetooth-off" => 0xE1A9,
        "wifi-lock" => 0xE899,
        "error" => 0xE000,
        "equalizer" => 0xE01D,
        "tune" => 0xE429,
        "music" => 0xE063,
        "bar-chart" => 0xE26B,
        "waves" => 0xE176,
        "graphic-eq" => 0xE1B8,
        "lock" => 0xE897,
        "folder" => 0xE2C7,
        "notifications" => 0xE7F4,
        "mic" => 0xE029,
        "suspend" => 0xEF44,
        "cpu" => 0xE322,
        "hibernate" => 0xF03D,
        "check" => 0xE5CA,
        "chevron-right" => 0xE5CC,
        "chevron-left" => 0xE5CB,
        "notifications-disabled" => 0xE7F6,
        "do-not-disturb-on" => 0xE644,
        "coffee" => 0xEFEF,
        "coffee-off" => 0xEFEF,
        "clear_all" => 0xE0B8,
        "expand_more" => 0xE5CF,
        "expand_less" => 0xE5CE,
        "content-copy" => 0xE14D,
        "brand-speedtest" => 0xE9E4,
        "database" => 0xE1DB,
        "player-skip-back" => 0xE045,
        "player-skip-forward" => 0xE044,
        "player-play" => 0xE037,
        "new-releases" => 0xE031,
        "search" => 0xE8B6,
        "push_pin" => 0xF10D,
        _ => return None,
    };
    Some(cp)
}

#[derive(Clone, Debug)]
pub struct TrayIconSource {
    pub name: String,
    pub theme_path: String,
    pub pixmaps: Vec<(i32, i32, Vec<u8>)>,
}

pub struct IconCache {
    by_name: HashMap<(String, u32, String), Option<Rc<Pixmap>>>,
    symbols: HashMap<(String, u32, u32), Option<Rc<Pixmap>>>,
    by_path: HashMap<(String, u32), Option<Rc<Pixmap>>>,
    theme_index: HashMap<String, HashMap<String, PathBuf>>,
    desktop_icon: HashMap<String, Option<String>>,
    theme_name: String,
}

impl IconCache {
    pub fn new(theme_name: String) -> Self {
        IconCache {
            by_name: HashMap::new(),
            symbols: HashMap::new(),
            by_path: HashMap::new(),
            theme_index: HashMap::new(),
            desktop_icon: HashMap::new(),
            theme_name,
        }
    }

    pub fn set_theme(&mut self, theme: String) {
        if self.theme_name != theme {
            self.theme_name = theme;
            self.by_name.clear();
            self.by_name.shrink_to_fit();
        }
    }

    pub fn clear(&mut self) {
        self.by_name.clear();
        self.by_name.shrink_to_fit();
        self.symbols.clear();
        self.symbols.shrink_to_fit();
        self.by_path.clear();
        self.by_path.shrink_to_fit();
    }

    pub fn symbol_pixmap(&mut self, name: &str, px: u32, color: Color) -> Option<Rc<Pixmap>> {
        if px == 0 || color.a == 0 {
            return None;
        }
        let packed = ((color.r as u32) << 24)
            | ((color.g as u32) << 16)
            | ((color.b as u32) << 8)
            | color.a as u32;
        let key = (name.to_string(), px, packed);
        if let Some(cached) = self.symbols.get(&key) {
            return cached.clone();
        }
        let rendered = render_symbol(name, px, color).map(Rc::new);
        if rendered.is_some() {
            if self.symbols.len() >= 256 {
                self.symbols.clear();
                self.symbols.shrink_to_fit();
            }
            self.symbols.insert(key, rendered.clone());
        }
        rendered
    }

    pub fn themed_pixmap(&mut self, name: &str, px: u32) -> Option<Rc<Pixmap>> {
        if name.is_empty() {
            return None;
        }
        let key = (name.to_string(), px, self.theme_name.clone());
        if let Some(cached) = self.by_name.get(&key) {
            return cached.clone();
        }
        let rendered = self.resolve_themed(name, px).map(Rc::new);
        if self.by_name.len() >= 512 {
            self.by_name.clear();
            self.by_name.shrink_to_fit();
        }
        self.by_name.insert(key, rendered.clone());
        rendered
    }

    pub fn file_pixmap(&mut self, path: &Path, px: u32) -> Option<Rc<Pixmap>> {
        let key = (path.to_string_lossy().to_string(), px);
        if let Some(cached) = self.by_path.get(&key) {
            return cached.clone();
        }
        let rendered = render_icon_file(path, px).map(Rc::new);
        if rendered.is_some() {
            if self.by_path.len() >= 512 {
                self.by_path.clear();
                self.by_path.shrink_to_fit();
            }
            self.by_path.insert(key, rendered.clone());
        }
        rendered
    }

    fn resolve_themed(&mut self, name: &str, px: u32) -> Option<Pixmap> {
        if let Some(raw) = name.strip_prefix("file://") {
            let path = PathBuf::from(raw);
            if path.is_file() {
                if let Some(pix) = render_icon_file(&path, px) {
                    return Some(pix);
                }
            }
        }
        if name.starts_with('/') {
            let path = PathBuf::from(name);
            if path.is_file() {
                if let Some(pix) = render_icon_file(&path, px) {
                    return Some(pix);
                }
            }
        }
        let mut names = vec![name];
        if let Some(stem) = icon_stem(name) {
            names.push(stem);
        }
        let themes = self.icon_themes();
        for candidate in &names {
            for theme in &themes {
                if let Some(path) = self.lookup_in_theme(theme, candidate) {
                    if let Some(pix) = render_icon_file(&path, px) {
                        return Some(pix);
                    }
                }
            }
            let dirs = pixmap_dirs();
            if let Some(path) = find_pixmap_file(&dirs, candidate) {
                if let Some(pix) = render_icon_file(&path, px) {
                    return Some(pix);
                }
            }
        }
        for candidate in &names {
            for theme in &themes {
                for path in self.prefixed_paths(theme, candidate) {
                    if let Some(pix) = render_icon_file(&path, px) {
                        return Some(pix);
                    }
                }
            }
            for path in find_prefixed_pixmap_files(&pixmap_dirs(), candidate) {
                if let Some(pix) = render_icon_file(&path, px) {
                    return Some(pix);
                }
            }
        }
        None
    }

    fn icon_themes(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        queue.push_back(self.theme_name.clone());
        let mut fallback_added = false;
        loop {
            let Some(theme) = queue.pop_front() else {
                if fallback_added {
                    break;
                }
                fallback_added = true;
                for fallback in ["sharkshell-material", "Adwaita", "hicolor"] {
                    if !seen.contains(fallback) {
                        queue.push_back(fallback.to_string());
                    }
                }
                for installed in installed_icon_themes() {
                    if !seen.contains(&installed) {
                        queue.push_back(installed);
                    }
                }
                continue;
            };
            if !seen.insert(theme.clone()) {
                continue;
            }
            out.push(theme.clone());
            for base in icon_base_dirs() {
                let index = base.join(&theme).join("index.theme");
                if let Ok(text) = fs::read_to_string(&index) {
                    for line in text.lines() {
                        let Some(rest) = line.strip_prefix("Inherits=") else {
                            continue;
                        };
                        for inherited in rest.split([',', ';']) {
                            let inherited = inherited.trim();
                            if !inherited.is_empty() && !seen.contains(inherited) {
                                queue.push_back(inherited.to_string());
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn ensure_theme_index(&mut self, theme: &str) {
        if self.theme_index.contains_key(theme) {
            return;
        }
        let mut index = HashMap::new();
        for base in icon_base_dirs() {
            let root = base.join(theme);
            if root.is_dir() {
                walk_icons(&root, &mut index, 0);
            }
        }
        self.theme_index.insert(theme.to_string(), index);
    }

    fn lookup_in_theme(&mut self, theme: &str, name: &str) -> Option<PathBuf> {
        self.ensure_theme_index(theme);
        self.theme_index
            .get(theme)
            .and_then(|map| map.get(name))
            .cloned()
    }

    fn prefixed_paths(&mut self, theme: &str, name: &str) -> Vec<PathBuf> {
        self.ensure_theme_index(theme);
        let Some(map) = self.theme_index.get(theme) else {
            return Vec::new();
        };
        let dot = format!("{name}.");
        let dash = format!("{name}-");
        let mut keys: Vec<&String> = map
            .keys()
            .filter(|key| key.starts_with(&dot) || key.starts_with(&dash))
            .collect();
        keys.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.as_str().cmp(b.as_str())));
        keys.into_iter().filter_map(|key| map.get(key).cloned()).collect()
    }

    pub fn app_icon_pixmap(&mut self, app_id: &str, px: u32) -> Option<Rc<Pixmap>> {
        let icon_name = self.app_icon_name(app_id);
        if let Some(name) = icon_name {
            if let Some(pix) = self.themed_pixmap(&name, px) {
                return Some(pix);
            }
        }
        if let Some(pix) = self.themed_pixmap(app_id, px) {
            return Some(pix);
        }
        self.themed_pixmap("application-x-executable", px)
    }

    fn app_icon_name(&mut self, app_id: &str) -> Option<String> {
        if let Some(cached) = self.desktop_icon.get(app_id) {
            return cached.clone();
        }
        let key = app_id.to_lowercase();
        let mut best: Option<(i32, String)> = None;
        for dir in application_dirs() {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !name.ends_with(".desktop") {
                    continue;
                }
                let stem = name.trim_end_matches(".desktop").to_lowercase();
                let text = match fs::read_to_string(&path) {
                    Ok(text) => text,
                    Err(_) => continue,
                };
                let mut desktop_name = String::new();
                let mut exec = String::new();
                let mut icon = String::new();
                for line in text.lines() {
                    if let Some(value) = line.strip_prefix("Name=") {
                        if desktop_name.is_empty() {
                            desktop_name = value.trim().to_string();
                        }
                    } else if let Some(value) = line.strip_prefix("Exec=") {
                        if exec.is_empty() {
                            exec = value.trim().to_string();
                        }
                    } else if let Some(value) = line.strip_prefix("Icon=") {
                        if icon.is_empty() {
                            icon = value.trim().to_string();
                        }
                    }
                }
                if icon.is_empty() {
                    continue;
                }
                let exec_bin = exec
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_matches('"')
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .to_lowercase();
                let name_lower = desktop_name.to_lowercase();
                let score = if stem == key {
                    100
                } else if exec_bin == key {
                    90
                } else if name_lower == key {
                    80
                } else if stem.contains(&key) || key.contains(&stem) {
                    50
                } else if !name_lower.is_empty() && key.contains(&name_lower) {
                    40
                } else if !exec_bin.is_empty() && key.contains(&exec_bin) {
                    35
                } else {
                    0
                };
                if score > 0 && best.as_ref().map_or(true, |(s, _)| score > *s) {
                    best = Some((score, icon));
                }
            }
        }
        let result = best.map(|(_, icon)| icon);
        self.desktop_icon.insert(app_id.to_string(), result.clone());
        result
    }

    pub fn tray_pixmap(&mut self, source: &TrayIconSource, px: u32) -> Option<Rc<Pixmap>> {
        if !source.name.is_empty() {
            if !source.theme_path.is_empty() {
                for ext in ["svg", "png"] {
                    let path = PathBuf::from(format!("{}/{}.{}", source.theme_path, source.name, ext));
                    if path.is_file() {
                        if let Some(pix) = self.file_pixmap(&path, px) {
                            return Some(pix);
                        }
                    }
                }
            }
            if let Some(pix) = self.themed_pixmap(&source.name, px) {
                return Some(pix);
            }
        }
        if let Some(pix) = pixmaps_to_pixmap(&source.pixmaps, px) {
            return Some(Rc::new(pix));
        }
        if let Some(pix) = self.themed_pixmap("application-x-executable", px) {
            return Some(pix);
        }
        None
    }
}

fn icon_stem(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    for ext in [".svg", ".png"] {
        if lower.ends_with(ext) {
            let stem = &name[..name.len() - ext.len()];
            if !stem.is_empty() {
                return Some(stem);
            }
        }
    }
    None
}

fn pixmap_dirs() -> Vec<PathBuf> {
    let home = env::var("HOME").unwrap_or_default();
    let mut dirs = Vec::new();
    if !home.is_empty() {
        dirs.push(PathBuf::from(&home).join(".local/share/pixmaps"));
    }
    if let Ok(data_home) = env::var("XDG_DATA_HOME") {
        if !data_home.is_empty() {
            dirs.push(PathBuf::from(data_home).join("pixmaps"));
        }
    }
    if let Ok(data_dirs) = env::var("XDG_DATA_DIRS") {
        for entry in data_dirs.split(':') {
            if !entry.is_empty() {
                dirs.push(PathBuf::from(entry).join("pixmaps"));
            }
        }
    }
    if !home.is_empty() {
        dirs.push(PathBuf::from(&home).join(".local/share/flatpak/exports/share/pixmaps"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/pixmaps"));
    for path in ["/usr/share/pixmaps", "/usr/local/share/pixmaps", "/run/current-system/sw/share/pixmaps"] {
        let p = PathBuf::from(path);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

fn pixmap_file_candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".svg") || lower.ends_with(".png") {
        return vec![dir.join(name)];
    }
    vec![dir.join(format!("{name}.svg")), dir.join(format!("{name}.png"))]
}

fn find_pixmap_file(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    for dir in dirs {
        for file in pixmap_file_candidates(dir, name) {
            if file.is_file() {
                return Some(file);
            }
        }
    }
    None
}

fn find_prefixed_pixmap_files(dirs: &[PathBuf], name: &str) -> Vec<PathBuf> {
    let dot = format!("{name}.");
    let dash = format!("{name}-");
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut dir_files: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                let Some(ext) = path.extension().and_then(|value| value.to_str()) else {
                    return false;
                };
                if !ext.eq_ignore_ascii_case("svg") && !ext.eq_ignore_ascii_case("png") {
                    return false;
                }
                path.file_stem()
                    .and_then(|value| value.to_str())
                    .map(|stem| stem.starts_with(&dot) || stem.starts_with(&dash))
                    .unwrap_or(false)
            })
            .collect();
        dir_files.sort();
        out.extend(dir_files);
    }
    out
}

fn installed_icon_themes() -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for base in icon_base_dirs() {
        let Ok(entries) = fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || !path.join("index.theme").is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if seen.insert(name.to_string()) {
                out.push(name.to_string());
            }
        }
    }
    out.sort();
    out
}

fn icon_base_dirs() -> Vec<PathBuf> {
    let home = env::var("HOME").unwrap_or_default();
    let mut dirs = Vec::new();
    if !home.is_empty() {
        dirs.push(PathBuf::from(&home).join(".local/share/icons"));
        dirs.push(PathBuf::from(&home).join(".icons"));
    }
    if let Ok(data_home) = env::var("XDG_DATA_HOME") {
        if !data_home.is_empty() {
            dirs.push(PathBuf::from(data_home).join("icons"));
        }
    }
    if let Ok(data_dirs) = env::var("XDG_DATA_DIRS") {
        for entry in data_dirs.split(':') {
            if !entry.is_empty() {
                dirs.push(PathBuf::from(entry).join("icons"));
            }
        }
    }
    if !home.is_empty() {
        dirs.push(PathBuf::from(&home).join(".local/share/flatpak/exports/share/icons"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/icons"));
    for path in ["/usr/share/icons", "/usr/local/share/icons", "/run/current-system/sw/share/icons"] {
        let p = PathBuf::from(path);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

fn application_dirs() -> Vec<PathBuf> {
    let home = env::var("HOME").unwrap_or_default();
    let mut dirs = Vec::new();
    if !home.is_empty() {
        dirs.push(PathBuf::from(&home).join(".local/share/applications"));
    }
    if let Ok(data_home) = env::var("XDG_DATA_HOME") {
        if !data_home.is_empty() {
            dirs.push(PathBuf::from(data_home).join("applications"));
        }
    }
    if let Ok(data_dirs) = env::var("XDG_DATA_DIRS") {
        for entry in data_dirs.split(':') {
            if !entry.is_empty() {
                dirs.push(PathBuf::from(entry).join("applications"));
            }
        }
    }
    for path in ["/usr/share/applications", "/run/current-system/sw/share/applications"] {
        let p = PathBuf::from(path);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

fn walk_icons(dir: &Path, index: &mut HashMap<String, PathBuf>, depth: usize) {
    if depth > 6 {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path.is_dir() {
            walk_icons(&path, index, depth + 1);
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = name
            .strip_suffix(".svg")
            .or_else(|| name.strip_suffix(".png"))
        else {
            continue;
        };
        let is_svg = name.ends_with(".svg");
        let better = match index.get(stem) {
            None => true,
            Some(existing) => {
                let existing_svg = existing.extension().and_then(|e| e.to_str()) == Some("svg");
                match (existing_svg, is_svg) {
                    (false, true) => true,
                    (true, false) => false,
                    _ => {
                        let score = |p: &Path| {
                            let s = p.to_string_lossy();
                            let size = s
                                .split('/')
                                .filter_map(|part| {
                                    let n = part.trim_end_matches("x@2");
                                    let n = n.split('x').next().unwrap_or(n);
                                    n.parse::<u32>().ok()
                                })
                                .max()
                                .unwrap_or(0);
                            size
                        };
                        score(&path) > score(existing)
                    }
                }
            }
        };
        if better {
            index.insert(stem.to_string(), path);
        }
    }
}

fn render_icon_file(path: &Path, px: u32) -> Option<Pixmap> {
    if px == 0 {
        return None;
    }
    let data = fs::read(path).ok()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("svg") {
        return render_svg(&data, px);
    }
    if ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") || ext.eq_ignore_ascii_case("webp") {
        let img = image::load_from_memory(&data).ok()?.to_rgba8();
        return rgba_to_fitted_pixmap(img.width(), img.height(), img.as_raw(), px);
    }
    render_svg(&data, px).or_else(|| {
        let img = image::load_from_memory(&data).ok()?.to_rgba8();
        rgba_to_fitted_pixmap(img.width(), img.height(), img.as_raw(), px)
    })
}

fn render_symbol(name: &str, px: u32, color: Color) -> Option<Pixmap> {
    let path = material_symbol_path(name)?;
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\"><path fill=\"#{:02x}{:02x}{:02x}\" fill-opacity=\"{:.5}\" d=\"{}\"/></svg>",
        color.r,
        color.g,
        color.b,
        color.a as f32 / 255.0,
        path
    );
    render_svg(svg.as_bytes(), px)
}

fn render_svg(data: &[u8], px: u32) -> Option<Pixmap> {
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let w = size.width().max(1.0);
    let h = size.height().max(1.0);
    let scale = px as f32 / w.max(h);
    let mut pix = Pixmap::new(px, px)?;
    let dx = ((px as f32 - w * scale) / 2.0).round();
    let dy = ((px as f32 - h * scale) / 2.0).round();
    let ts = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    resvg::render(&tree, ts, &mut pix.as_mut());
    Some(pix)
}

fn rgba_to_fitted_pixmap(w: u32, h: u32, data: &[u8], px: u32) -> Option<Pixmap> {
    if w == 0 || h == 0 || data.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let mut src = Pixmap::new(w, h)?;
    for (dst, src_px) in src.data_mut().chunks_exact_mut(4).zip(data.chunks_exact(4)) {
        let a = src_px[3] as u32;
        dst[0] = (src_px[0] as u32 * a / 255) as u8;
        dst[1] = (src_px[1] as u32 * a / 255) as u8;
        dst[2] = (src_px[2] as u32 * a / 255) as u8;
        dst[3] = src_px[3];
    }
    if w == px && h == px {
        return Some(src);
    }
    let mut out = Pixmap::new(px, px)?;
    let k = px as f32 / w.max(h) as f32;
    let (dx, dy) = (
        ((px as f32 - w as f32 * k) / 2.0).round(),
        ((px as f32 - h as f32 * k) / 2.0).round(),
    );
    out.draw_pixmap(
        0,
        0,
        src.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        },
        Transform::from_row(k, 0.0, 0.0, k, dx, dy),
        None,
    );
    Some(out)
}

fn pixmaps_to_pixmap(list: &[(i32, i32, Vec<u8>)], px: u32) -> Option<Pixmap> {
    let (w, h, data) = list
        .iter()
        .filter(|(w, h, d)| {
            (1..=1024).contains(w)
                && (1..=1024).contains(h)
                && d.len() as u64 >= (*w as u64) * (*h as u64) * 4
        })
        .min_by_key(|(w, _, _)| ((*w as i64) - px as i64).abs() + if (*w as u32) < px { 1000 } else { 0 })?;
    let w = *w as u32;
    let h = *h as u32;
    let mut src = Pixmap::new(w, h)?;
    for (i, dst) in src.data_mut().chunks_exact_mut(4).enumerate() {
        let a = data[i * 4] as u32;
        let r = data[i * 4 + 1] as u32;
        let g = data[i * 4 + 2] as u32;
        let b = data[i * 4 + 3] as u32;
        dst[0] = (r * a / 255) as u8;
        dst[1] = (g * a / 255) as u8;
        dst[2] = (b * a / 255) as u8;
        dst[3] = a as u8;
    }
    if w == px && h == px {
        return Some(src);
    }
    let mut out = Pixmap::new(px, px)?;
    let k = px as f32 / w.max(h) as f32;
    let (dx, dy) = (
        ((px as f32 - w as f32 * k) / 2.0).round(),
        ((px as f32 - h as f32 * k) / 2.0).round(),
    );
    out.draw_pixmap(
        0,
        0,
        src.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        },
        Transform::from_row(k, 0.0, 0.0, k, dx, dy),
        None,
    );
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_menu_icons_are_mapped() {
        for name in [
            "notifications-disabled",
            "coffee",
            "coffee-off",
            "clear_all",
            "expand_more",
            "expand_less",
            "brand-speedtest",
            "database",
            "player-skip-back",
            "player-skip-forward",
            "player-play",
            "chevron-left",
        ] {
            assert!(material_codepoint(name).is_some(), "missing {name}");
        }
        assert_eq!(material_codepoint("not-a-real-icon"), None);
    }

    #[test]
    fn lock_power_and_settings_icons_are_mapped() {
        assert_eq!(material_codepoint("logout"), Some(0xE9BA));
        assert_eq!(material_codepoint("reboot"), Some(0xF053));
        assert_eq!(material_codepoint("apps"), Some(0xE5C4));
        assert_eq!(material_codepoint("dialog-information"), Some(0xE88E));
        let fonts = Fonts::load();
        assert!(fonts.material.is_some());
        for name in ["logout", "reboot", "apps", "dialog-information"] {
            let ch = char::from_u32(material_codepoint(name).unwrap()).unwrap();
            let glyph = fonts.glyph(true, ch, 18.0).unwrap();
            assert!(
                glyph.metrics.width > 0
                && glyph.metrics.height > 0
                && glyph.bitmap.iter().any(|pixel| *pixel > 0),
                "glyph did not render: {name}"
            );
        }
    }

    #[test]
    fn dnd_uses_do_not_disturb_icon() {
        assert_eq!(material_codepoint("do-not-disturb-on"), Some(0xE644));
    }

    #[test]
    fn coffee_off_uses_outlined_font() {
        assert!(material_icon_outlined("coffee-off"));
        assert!(!material_icon_outlined("coffee"));
        let fonts = Fonts::load();
        assert!(fonts.material_outlined.is_some());
        let glyph = fonts.glyph_outlined('\u{efef}', 18.0).unwrap();
        assert!(glyph.metrics.width > 0 && glyph.metrics.height > 0);
        assert!(glyph.bitmap.iter().any(|pixel| *pixel > 0));
    }

    #[test]
    fn new_control_center_glyphs_render() {
        let fonts = Fonts::load();
        assert!(fonts.material.is_some());
        for name in [
            "edit",
            "shutdown",
            "brightness-low",
            "brightness-high",
            "mic-muted",
            "bluetooth",
            "bluetooth-off",
            "wifi-lock",
            "link-off",
            "pan-up",
            "trash",
        ] {
            let ch = char::from_u32(material_codepoint(name).unwrap()).unwrap();
            let glyph = fonts.glyph(true, ch, 18.0).unwrap();
            assert!(
                glyph.metrics.width > 0
                && glyph.metrics.height > 0
                && glyph.bitmap.iter().any(|pixel| *pixel > 0),
                "glyph did not render: {name}"
            );
        }
    }

    #[test]
    fn symbol_paths_render_at_control_center_sizes() {
        assert_eq!(material_codepoint("remove"), None);
        assert_eq!(material_codepoint("expand_content"), None);
        assert_eq!(material_codepoint("collapse_content"), None);
        for name in ["remove", "expand_content", "collapse_content"] {
            assert!(material_symbol_path(name).is_some(), "missing path {name}");
            for px in [13, 20, 22] {
                let pix = render_symbol(name, px, Color::rgba(255, 255, 255, 255)).unwrap();
                assert_eq!((pix.width(), pix.height()), (px, px));
                assert!(pix.data().iter().any(|value| *value > 0), "{name} at {px}");
            }
        }
        let expand = render_symbol("expand_content", 24, Color::rgba(255, 255, 255, 255)).unwrap();
        let zoom = render_symbol("zoom_out_map", 24, Color::rgba(255, 255, 255, 255));
        assert!(zoom.is_none());
        assert!(expand.data().iter().any(|value| *value > 0));
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (24.0f32, 24.0f32, 0.0f32, 0.0f32);
        for py in 0..24u32 {
            for px in 0..24u32 {
                if expand.pixel(px, py).map_or(false, |p| p.alpha() > 0) {
                    min_x = min_x.min(px as f32);
                    min_y = min_y.min(py as f32);
                    max_x = max_x.max(px as f32);
                    max_y = max_y.max(py as f32);
                }
            }
        }
        assert!(min_x >= 4.0 && max_x <= 19.0);
        assert!(min_y >= 4.0 && max_y <= 19.0);
    }

    #[test]
    fn outlined_font_falls_back_to_bundled_bytes() {
        let bytes = load_material_outlined_font_from(None, "/nonexistent-sharkshell-home").unwrap();
        assert_eq!(bytes, MATERIAL_OUTLINED_FONT_BYTES);
        let font = Font::from_bytes(bytes, FontSettings::default()).unwrap();
        let (metrics, bitmap) = font.rasterize('\u{efef}', 18.0);
        assert!(metrics.width > 0 && metrics.height > 0);
        assert!(bitmap.iter().any(|pixel| *pixel > 0));
    }
}
